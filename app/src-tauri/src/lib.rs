use serde::{Deserialize, Serialize};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use tauri::State;
use tauri::async_runtime::spawn_blocking;
use tauri::ipc::{Channel, Response};
use tauri::Manager;
use zipdec_engine::{
    Archive, BruteSpec, CancelToken, ConflictChoice, ConflictPolicy, ExtractRequest, Issue, OpenOptions, Progress, Prompter,
    RecoverOutcome, RecoverProgress, RecoverRequest, Report,
};

#[derive(Default)]
struct AppState {
    archive: Arc<Mutex<Option<Archive>>>,
    cancel: Mutex<CancelToken>,
    /// Where the UI's answers to the running job's questions go.
    answers: Mutex<Option<Sender<Answer>>>,
}

/// Everything a running job tells the window.
#[derive(Serialize, Clone)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum JobEvent {
    Progress(ProgressMsg),
    AskConflict { name: String },
    AskPassword { name: String, wrong: bool },
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
enum ConflictAction {
    Overwrite,
    Skip,
    Rename,
}

/// The window's answer to a question. `Cancel` (or a closed channel) unblocks any question.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Answer {
    Conflict {
        action: ConflictAction,
        #[serde(rename = "applyToAll")]
        apply_to_all: bool,
    },
    Password { password: Option<String> },
    Cancel,
}

/// Asks the window and blocks the worker thread until it answers.
struct UiPrompter {
    events: Channel<JobEvent>,
    answers: Receiver<Answer>,
}

impl Prompter for UiPrompter {
    fn conflict(&self, name: &str) -> Option<ConflictChoice> {
        self.events.send(JobEvent::AskConflict { name: name.into() }).ok()?;
        match self.answers.recv() {
            Ok(Answer::Conflict { action, apply_to_all }) => {
                let policy = match action {
                    ConflictAction::Overwrite => ConflictPolicy::Overwrite,
                    ConflictAction::Skip => ConflictPolicy::Skip,
                    ConflictAction::Rename => ConflictPolicy::Rename,
                };
                Some(ConflictChoice { policy, apply_to_all })
            }
            _ => None,
        }
    }

    fn password(&self, name: &str, wrong: bool) -> Option<Vec<u8>> {
        self.events.send(JobEvent::AskPassword { name: name.into(), wrong }).ok()?;
        match self.answers.recv() {
            Ok(Answer::Password { password: Some(p) }) => Some(p.into_bytes()),
            _ => None,
        }
    }
}

/// One entry as a compact array: [name, size, compressed, method, encrypted, isDir, modified].
/// Arrays instead of objects keep the IPC payload small for 100k+ entries.
type EntryRow = (String, u64, u64, String, bool, bool, Option<String>);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ArchiveInfo {
    path: String,
    name: String,
    default_dest: String,
    archive_size: u64,
    total_size: u64,
    compressed_size: u64,
    file_count: usize,
    encrypted_count: usize,
    comment: String,
    /// The archive's index was damaged; entries were found by scanning.
    recovered: bool,
    /// Number of files a split archive is made of (1 if not split).
    parts: usize,
    /// "ZIP", "7z", "RAR", "TAR + gzip", ...
    format: String,
    entries: Vec<EntryRow>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ProgressMsg {
    bytes_done: u64,
    bytes_total: u64,
    entries_done: usize,
    entries_total: usize,
    current: String,
    elapsed_ms: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReportMsg {
    ok: usize,
    skipped: Vec<IssueMsg>,
    failed: Vec<IssueMsg>,
    renamed: Vec<IssueMsg>,
    cancelled: bool,
    bytes: u64,
    dest: String,
    bomb_warning: Option<String>,
}

#[derive(Serialize)]
struct IssueMsg {
    name: String,
    reason: String,
}

fn issues(v: Vec<Issue>) -> Vec<IssueMsg> {
    v.into_iter().map(|i| IssueMsg { name: i.name, reason: i.reason }).collect()
}

fn busy<T>(_: T) -> String {
    "Another operation is still running. Please wait or cancel it.".into()
}

#[tauri::command]
async fn open_archive(state: State<'_, AppState>, path: String, encoding: Option<String>, password: Option<String>) -> Result<ArchiveInfo, String> {
    let slot = state.archive.clone();
    spawn_blocking(move || {
        let archive = Archive::open_with(&path, &OpenOptions { encoding, password }).map_err(|e| {
            tracing::warn!(%path, error = %e, "could not open archive");
            e.to_string()
        })?;
        let s = archive.summary();
        let info = ArchiveInfo {
            name: archive.path().file_name().unwrap_or_default().to_string_lossy().into_owned(),
            default_dest: archive.default_dest().to_string_lossy().into_owned(),
            archive_size: s.archive_size,
            total_size: s.total_size,
            compressed_size: s.compressed_size,
            file_count: s.file_count,
            encrypted_count: s.encrypted_count,
            comment: s.comment.clone(),
            recovered: s.recovered,
            parts: s.parts,
            format: s.format.clone(),
            entries: archive
                .entries()
                .iter()
                .map(|e| {
                    let modified = e.modified.map(|t| t.format("%Y-%m-%d %H:%M").to_string());
                    (e.name.clone(), e.size, e.compressed_size, e.method.clone(), e.encrypted, e.is_dir, modified)
                })
                .collect(),
            path,
        };
        *slot.lock().map_err(|_| "Internal error: state lock poisoned")? = Some(archive);
        Ok(info)
    })
    .await
    .map_err(|e| e.to_string())?
}

type JobFn = dyn FnOnce(&mut Archive, &dyn zipdec_engine::ProgressSink, &CancelToken, &dyn Prompter) -> Report + Send;

/// Run `job` on a worker thread with progress, cancel and questions wired to the window.
async fn run_job(state: State<'_, AppState>, on_event: Channel<JobEvent>, dest: String, job: Box<JobFn>) -> Result<ReportMsg, String> {
    let slot = state.archive.clone();
    let cancel = CancelToken::default();
    *state.cancel.lock().unwrap() = cancel.clone();
    let (tx, rx) = mpsc::channel();
    *state.answers.lock().unwrap() = Some(tx);
    spawn_blocking(move || {
        let mut guard = slot.try_lock().map_err(busy)?;
        let archive = guard.as_mut().ok_or("No archive is open.")?;
        let sink = |p: &Progress| {
            let _ = on_event.send(JobEvent::Progress(ProgressMsg {
                bytes_done: p.bytes_done,
                bytes_total: p.bytes_total,
                entries_done: p.entries_done,
                entries_total: p.entries_total,
                current: p.current.clone(),
                elapsed_ms: p.elapsed.as_millis() as u64,
            }));
        };
        let prompter = UiPrompter { events: on_event.clone(), answers: rx };
        let r = job(archive, &sink, &cancel, &prompter);
        Ok(ReportMsg {
            ok: r.ok,
            skipped: issues(r.skipped),
            failed: issues(r.failed),
            renamed: issues(r.renamed),
            cancelled: r.cancelled,
            bytes: r.bytes,
            dest,
            bomb_warning: r.bomb_warning,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Extract `selection` (entry indices; `None` = all) into `dest`, asking the window about
/// passwords and existing files through `on_event`.
#[tauri::command]
async fn extract(
    state: State<'_, AppState>,
    dest: String,
    selection: Option<Vec<usize>>,
    allow_bomb: bool,
    on_event: Channel<JobEvent>,
) -> Result<ReportMsg, String> {
    let req = ExtractRequest { dest: dest.clone().into(), selection, conflict: ConflictPolicy::Ask, allow_bomb, ..Default::default() };
    run_job(state, on_event, dest, Box::new(move |a, sink, cancel, prompter| a.extract(&req, sink, cancel, prompter))).await
}

/// Decompress and CRC-check every entry without writing anything.
#[tauri::command]
async fn test_archive(state: State<'_, AppState>, on_event: Channel<JobEvent>) -> Result<ReportMsg, String> {
    run_job(state, on_event, String::new(), Box::new(|a, sink, cancel, prompter| a.test(None, sink, cancel, prompter))).await
}

/// The first `max_bytes` of an entry, for the preview pane.
#[tauri::command]
async fn preview(state: State<'_, AppState>, index: usize, max_bytes: usize, password: Option<String>) -> Result<Response, String> {
    let slot = state.archive.clone();
    spawn_blocking(move || {
        let mut guard = slot.try_lock().map_err(busy)?;
        let archive = guard.as_mut().ok_or("No archive is open.")?;
        let bytes = archive.read_preview(index, max_bytes, password.as_deref().map(str::as_bytes)).map_err(|e| e.to_string())?;
        Ok(Response::new(bytes))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct RecoverProgressMsg {
    tried: u64,
    total: Option<u64>,
    current: String,
    elapsed_ms: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RecoverResult {
    /// The password, if one was found.
    found: Option<String>,
    cancelled: bool,
}

/// Number of candidates a given search would try, for the "before you start" estimate.
/// `None` means too many to count (a custom wordlist, or a keyspace past u64).
#[tauri::command]
fn recover_estimate(charset: String, min_len: usize, max_len: usize, has_wordlist: bool) -> Option<u64> {
    let brute = (!charset.is_empty() && max_len >= min_len).then(|| BruteSpec { charset, min_len, max_len });
    let wordlist = has_wordlist.then(|| std::path::PathBuf::from("x"));
    zipdec_engine::candidate_total(&RecoverRequest { wordlist, brute })
}

/// Try to recover the password of the archive at `path`. Reports progress through `on_progress`;
/// the existing `cancel` command stops it.
#[tauri::command]
async fn recover_password(
    state: State<'_, AppState>,
    path: String,
    encoding: Option<String>,
    wordlist: Option<String>,
    charset: String,
    min_len: usize,
    max_len: usize,
    on_progress: Channel<RecoverProgressMsg>,
) -> Result<RecoverResult, String> {
    let cancel = CancelToken::default();
    *state.cancel.lock().unwrap() = cancel.clone();
    spawn_blocking(move || {
        let brute = (!charset.is_empty() && max_len >= min_len).then(|| BruteSpec { charset, min_len, max_len });
        let req = RecoverRequest { wordlist: wordlist.map(Into::into), brute };
        let opts = OpenOptions { encoding, password: None };
        let progress = |p: &RecoverProgress| {
            let _ = on_progress.send(RecoverProgressMsg {
                tried: p.tried,
                total: p.total,
                current: p.current.clone(),
                elapsed_ms: p.elapsed.as_millis() as u64,
            });
        };
        match zipdec_engine::recover(&path, &opts, &req, &progress, &cancel).map_err(|e| e.to_string())? {
            RecoverOutcome::Found(pw) => Ok(RecoverResult { found: Some(pw), cancelled: false }),
            RecoverOutcome::Exhausted => Ok(RecoverResult { found: None, cancelled: false }),
            RecoverOutcome::Cancelled => Ok(RecoverResult { found: None, cancelled: true }),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Folder holding the app's log files.
#[tauri::command]
fn log_dir(app: tauri::AppHandle) -> Result<String, String> {
    app.path().app_log_dir().map(|p| p.to_string_lossy().into_owned()).map_err(|e| e.to_string())
}

/// The window's answer to the running job's latest question.
#[tauri::command]
fn answer(state: State<'_, AppState>, answer: Answer) {
    if let Some(tx) = state.answers.lock().unwrap().as_ref() {
        let _ = tx.send(answer);
    }
}

/// Archive passed on the command line (Open with / double-click on a .zip), if any.
#[tauri::command]
fn initial_path() -> Option<String> {
    std::env::args().skip(1).find(|a| !a.starts_with('-'))
}

#[tauri::command]
fn cancel(state: State<'_, AppState>) {
    state.cancel.lock().unwrap().cancel();
    // Unblock a question the job may be waiting on.
    if let Some(tx) = state.answers.lock().unwrap().as_ref() {
        let _ = tx.send(Answer::Cancel);
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        .setup(|app| {
            init_logging(&app.path().app_log_dir()?);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![open_archive, extract, test_archive, preview, recover_password, recover_estimate, answer, cancel, initial_path, log_dir])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

/// Daily log files in the app's log folder (last 7 kept); panics are logged too.
fn init_logging(dir: &std::path::Path) {
    let Ok(appender) = tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("zip-decoder")
        .filename_suffix("log")
        .max_log_files(7)
        .build(dir)
    else {
        return; // No log folder: run without a log file rather than fail to start.
    };
    let _ = tracing_subscriber::fmt()
        .with_writer(std::sync::Mutex::new(appender))
        .with_ansi(false)
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .try_init();
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!(%info, "panic");
        default_hook(info);
    }));
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "Zip Decoder started");
}
