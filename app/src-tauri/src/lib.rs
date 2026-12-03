use serde::Serialize;
use std::sync::{Arc, Mutex};
use tauri::State;
use tauri::async_runtime::spawn_blocking;
use tauri::ipc::Channel;
use zipdec_engine::{Archive, CancelToken, ConflictPolicy, ExtractRequest, Issue, Progress, Report};

#[derive(Default)]
struct AppState {
    archive: Arc<Mutex<Option<Archive>>>,
    cancel: Mutex<CancelToken>,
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
    cancelled: bool,
    bytes: u64,
    dest: String,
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
async fn open_archive(state: State<'_, AppState>, path: String) -> Result<ArchiveInfo, String> {
    let slot = state.archive.clone();
    spawn_blocking(move || {
        let archive = Archive::open(&path).map_err(|e| e.to_string())?;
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

#[tauri::command]
async fn extract_all(state: State<'_, AppState>, dest: String, on_progress: Channel<ProgressMsg>) -> Result<ReportMsg, String> {
    let slot = state.archive.clone();
    let cancel = CancelToken::default();
    *state.cancel.lock().unwrap() = cancel.clone();
    spawn_blocking(move || {
        let mut guard = slot.try_lock().map_err(busy)?;
        let archive = guard.as_mut().ok_or("No archive is open.")?;
        let sink = |p: &Progress| {
            let _ = on_progress.send(ProgressMsg {
                bytes_done: p.bytes_done,
                bytes_total: p.bytes_total,
                entries_done: p.entries_done,
                entries_total: p.entries_total,
                current: p.current.clone(),
                elapsed_ms: p.elapsed.as_millis() as u64,
            });
        };
        // shortcut: never overwrites (renames instead) until the Phase 3 conflict dialog exists.
        let req = ExtractRequest { dest: dest.clone().into(), conflict: ConflictPolicy::Rename, ..Default::default() };
        let r: Report = archive.extract(&req, &sink, &cancel);
        Ok(ReportMsg { ok: r.ok, skipped: issues(r.skipped), failed: issues(r.failed), cancelled: r.cancelled, bytes: r.bytes, dest })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Archive passed on the command line (Open with / double-click on a .zip), if any.
#[tauri::command]
fn initial_path() -> Option<String> {
    std::env::args().skip(1).find(|a| !a.starts_with('-'))
}

#[tauri::command]
fn cancel(state: State<'_, AppState>) {
    state.cancel.lock().unwrap().cancel();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![open_archive, extract_all, cancel, initial_path])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
