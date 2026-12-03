use crate::archive::{Archive, EntryMeta, Source};
use crate::formats::{Action, Seq, SeqHandler};
use crate::paths::{part_path, safe_relative_path, unique_path};
use crate::progress::{CancelToken, ProgressSink, Tracker};
use crate::EngineError;
use chrono::{Local, NaiveDateTime, TimeZone};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use zip::ZipReadOptions;
use zip::read::read_zipfile_from_stream_with_options;

const BUF_SIZE: usize = 1 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConflictPolicy {
    #[default]
    Overwrite,
    Skip,
    Rename,
    /// Ask the [`Prompter`] for each existing file (until it answers "apply to all").
    Ask,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConflictChoice {
    /// Overwrite, Skip or Rename. (`Ask` is treated as Skip.)
    pub policy: ConflictPolicy,
    pub apply_to_all: bool,
}

/// Questions the engine asks while it runs. Calls block the worker thread until answered.
/// `()` is a prompter that never answers: no passwords, and Skip for conflicts.
pub trait Prompter {
    /// An entry would overwrite an existing file. `None` cancels the whole run.
    fn conflict(&self, _name: &str) -> Option<ConflictChoice> {
        Some(ConflictChoice { policy: ConflictPolicy::Skip, apply_to_all: true })
    }
    /// An encrypted entry needs a password; `wrong` is true when the last one failed.
    /// `None` gives up: this and later encrypted entries are skipped without asking again.
    fn password(&self, _name: &str, _wrong: bool) -> Option<Vec<u8>> {
        None
    }
}

impl Prompter for () {}

#[derive(Debug, Clone, Default)]
pub struct ExtractRequest {
    pub dest: PathBuf,
    /// Entry indices to extract; `None` means all.
    pub selection: Option<Vec<usize>>,
    pub conflict: ConflictPolicy,
    pub password: Option<Vec<u8>>,
    /// Extract even if [`Archive::bomb_warning`] flags the selection.
    pub allow_bomb: bool,
}

#[derive(Debug, Clone)]
pub struct Issue {
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default)]
pub struct Report {
    /// Entries extracted (or verified, for a test run).
    pub ok: usize,
    pub skipped: Vec<Issue>,
    pub failed: Vec<Issue>,
    /// Extracted under a different name because the original isn't allowed on this system;
    /// `reason` holds the new relative path.
    pub renamed: Vec<Issue>,
    pub cancelled: bool,
    pub bytes: u64,
    /// Set when nothing was extracted because the selection looks like a zip bomb and
    /// `allow_bomb` was false. Show it to the user and retry with `allow_bomb` if they agree.
    pub bomb_warning: Option<String>,
}

impl Report {
    pub fn is_clean(&self) -> bool {
        self.failed.is_empty() && self.skipped.is_empty() && !self.cancelled
    }
}

enum Outcome {
    Done,
    /// Done, but saved under this relative path instead of the entry's own name.
    Renamed(String),
    Skipped(String),
}

/// State for one extract/test run.
struct Ctx<'a> {
    tracker: Tracker<'a>,
    cancel: &'a CancelToken,
    prompter: &'a dyn Prompter,
    buf: Vec<u8>,
    password: Option<Vec<u8>>,
    password_declined: bool,
    policy: ConflictPolicy,
    dir_times: Vec<(PathBuf, SystemTime)>,
}

impl Archive {
    /// Extract entries to `req.dest`. Per-entry problems go into the report; this never aborts early
    /// except on cancel.
    pub fn extract(&mut self, req: &ExtractRequest, sink: &dyn ProgressSink, cancel: &CancelToken, prompter: &dyn Prompter) -> Report {
        if !req.allow_bomb {
            if let Some(w) = self.bomb_warning(req.selection.as_deref()) {
                return Report { bomb_warning: Some(w), ..Report::default() };
            }
        }
        self.run(req.selection.as_deref(), req.password.clone(), Some(&req.dest), req.conflict, sink, cancel, prompter)
    }

    /// Decompress every entry and verify its CRC without writing anything.
    pub fn test(&mut self, password: Option<&[u8]>, sink: &dyn ProgressSink, cancel: &CancelToken, prompter: &dyn Prompter) -> Report {
        self.run(None, password.map(<[u8]>::to_vec), None, ConflictPolicy::Skip, sink, cancel, prompter)
    }

    #[allow(clippy::too_many_arguments)]
    fn run(
        &mut self,
        selection: Option<&[usize]>,
        password: Option<Vec<u8>>,
        dest: Option<&Path>,
        policy: ConflictPolicy,
        sink: &dyn ProgressSink,
        cancel: &CancelToken,
        prompter: &dyn Prompter,
    ) -> Report {
        let indices: Vec<usize> = match selection {
            Some(s) => s.iter().copied().filter(|&i| i < self.entries.len()).collect(),
            None => (0..self.entries.len()).collect(),
        };
        let total = indices.iter().map(|&i| &self.entries[i]).filter(|e| !e.is_dir).map(|e| e.size).sum();
        let mut ctx = Ctx {
            tracker: Tracker::new(sink, total, indices.len()),
            cancel,
            prompter,
            buf: vec![0u8; BUF_SIZE],
            password: password.or_else(|| self.open_password.clone()),
            password_declined: false,
            policy,
            dir_times: Vec::new(),
        };
        let mut report = Report::default();

        if let Source::Seq(seq) = &self.source {
            run_seq(seq, &self.entries, &indices, dest, &mut ctx, &mut report);
        } else {
        for i in indices {
            if cancel.is_cancelled() {
                report.cancelled = true;
                break;
            }
            let meta = self.entries[i].clone();
            ctx.tracker.start_entry(&meta.name);
            let result = match dest {
                Some(dest) => self.extract_one(&meta, dest, &mut ctx),
                None => self.with_password(&meta, &mut ctx, |a, c| a.read_one(&meta, c, &mut io::sink())),
            };
            ctx.tracker.finish_entry();
            match result {
                Ok(Outcome::Done) => report.ok += 1,
                Ok(Outcome::Renamed(to)) => {
                    report.ok += 1;
                    report.renamed.push(Issue { name: meta.name, reason: to });
                }
                Ok(Outcome::Skipped(reason)) => report.skipped.push(Issue { name: meta.name, reason }),
                Err(EngineError::Cancelled) => {
                    report.cancelled = true;
                    break;
                }
                Err(e) => {
                    let reason = e.to_string();
                    tracing::warn!(entry = %meta.name, %reason, "entry failed");
                    report.failed.push(Issue { name: meta.name, reason });
                }
            }
        }
        }
        // Directory mtimes last: writing files into a directory changes its mtime.
        for (dir, t) in ctx.dir_times.iter().rev() {
            let _ = set_mtime(dir, *t);
        }
        report.bytes = ctx.tracker.bytes_done();
        ctx.tracker.finish();
        tracing::info!(ok = report.ok, failed = report.failed.len(), skipped = report.skipped.len(), cancelled = report.cancelled, "run finished");
        report
    }

    fn extract_one(&mut self, meta: &EntryMeta, dest: &Path, ctx: &mut Ctx) -> Result<Outcome, EngineError> {
        let file = match plan_file(meta, dest, ctx)? {
            Plan::Ready(outcome) => return Ok(outcome),
            Plan::File(f) => f,
        };
        let outcome = self.with_password(meta, ctx, |a, c| {
            let result = File::create(&file.part).map_err(EngineError::from).and_then(|mut f| a.read_one(meta, c, &mut f));
            if result.is_err() {
                let _ = fs::remove_file(&file.part);
            }
            result
        })?;
        match outcome {
            Outcome::Done => finish_file(meta, &file),
            other => Ok(other),
        }
    }

    /// Run `attempt`, asking for a (new) password and retrying while an encrypted entry fails
    /// because of the password.
    fn with_password(
        &mut self,
        meta: &EntryMeta,
        ctx: &mut Ctx,
        mut attempt: impl FnMut(&mut Self, &mut Ctx) -> Result<(), EngineError>,
    ) -> Result<Outcome, EngineError> {
        loop {
            let bytes_before = ctx.tracker.bytes_done();
            let err = match attempt(self, ctx) {
                Ok(()) => return Ok(Outcome::Done),
                Err(e) => e,
            };
            // ZipCrypto has no password check, so a wrong password often shows up as a bad CRC.
            let reason = match err {
                EngineError::InvalidPassword | EngineError::PasswordRequired if meta.encrypted => err.to_string(),
                EngineError::ChecksumMismatch if meta.encrypted => EngineError::WrongPasswordOrCorrupt.to_string(),
                e => return Err(e),
            };
            ctx.tracker.set_bytes_done(bytes_before);
            if !ctx.password_declined {
                if let Some(pw) = ctx.prompter.password(&meta.name, ctx.password.is_some()) {
                    ctx.password = Some(pw);
                    continue;
                }
                ctx.password_declined = true;
            }
            return Ok(Outcome::Skipped(reason));
        }
    }

    /// Index of the cheapest entry to test a password against: the smallest encrypted file.
    pub fn password_target(&self) -> Option<usize> {
        self.entries
            .iter()
            .filter(|e| e.encrypted && !e.is_dir && e.skip_reason.is_none())
            .min_by_key(|e| e.size)
            .map(|e| e.index)
    }

    /// Whether `password` decrypts entry `index` (by fully decoding it; the CRC is checked at EOF).
    pub fn password_works(&mut self, index: usize, password: &[u8]) -> bool {
        let Some(meta) = self.entries.get(index).cloned() else { return false };
        if meta.is_dir {
            return false;
        }
        if let Source::Seq(seq) = &self.source {
            return seq.password_works(index, password);
        }
        match self.open_entry(&meta, Some(password)) {
            Ok(mut reader) => io::copy(&mut reader, &mut io::sink()).is_ok(),
            Err(_) => false,
        }
    }

    /// A decompressing reader for one entry. The zip reader verifies the CRC when it reaches EOF.
    fn open_entry<'s>(&'s mut self, meta: &EntryMeta, password: Option<&'s [u8]>) -> Result<Box<dyn Read + 's>, EngineError> {
        let opts = ZipReadOptions::new().password(password);
        Ok(match &mut self.source {
            Source::Index(zip) => Box::new(zip.by_index_with_options(meta.index, opts)?),
            Source::Scan { file, offsets } => {
                file.seek(SeekFrom::Start(offsets[meta.index]))?;
                let found = read_zipfile_from_stream_with_options(file, opts)?;
                Box::new(found.ok_or_else(|| EngineError::Corrupt("entry header not found".into()))?)
            }
            Source::Seq(_) => unreachable!("non-ZIP formats are read in order, not by index"),
        })
    }

    /// Up to `max` bytes from the start of a file entry, for a quick preview. The CRC is checked
    /// only when the whole entry fits in `max`.
    pub fn read_preview(&mut self, index: usize, max: usize, password: Option<&[u8]>) -> Result<Vec<u8>, EngineError> {
        let meta = self.entries.get(index).ok_or_else(|| EngineError::Invalid(format!("no entry #{index}")))?.clone();
        if meta.is_dir {
            return Ok(Vec::new());
        }
        let pw_owned = if meta.encrypted { password.map(<[u8]>::to_vec).or_else(|| self.open_password.clone()) } else { None };
        let pw = pw_owned.as_deref();
        if let Source::Seq(seq) = &self.source {
            return seq.preview(index, meta.size, max, pw);
        }
        let mut out = Vec::with_capacity(max.min(meta.size as usize));
        self.open_entry(&meta, pw)?.take(max as u64).read_to_end(&mut out).map_err(EngineError::from_read)?;
        Ok(out)
    }

    /// Stream one entry into `out` in fixed-size chunks. The zip reader verifies the CRC at EOF.
    fn read_one(&mut self, meta: &EntryMeta, ctx: &mut Ctx, out: &mut dyn Write) -> Result<(), EngineError> {
        if meta.is_dir {
            return Ok(());
        }
        let pw = if meta.encrypted { ctx.password.clone() } else { None };
        let mut entry = self.open_entry(meta, pw.as_deref())?;
        copy_stream(meta, &mut entry, out, ctx)
    }
}

/// Copy an entry's data in fixed-size chunks, checking for cancel and counting progress.
fn copy_stream(meta: &EntryMeta, entry: &mut dyn Read, out: &mut dyn Write, ctx: &mut Ctx) -> Result<(), EngineError> {
    let mut written: u64 = 0;
    loop {
        if ctx.cancel.is_cancelled() {
            return Err(EngineError::Cancelled);
        }
        let n = match entry.read(&mut ctx.buf) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(EngineError::from_read(e)),
        };
        written += n as u64;
        // Guard against headers that understate the size (zip bombs that lie).
        if written > meta.size {
            return Err(EngineError::Corrupt("entry is larger than its header says".into()));
        }
        out.write_all(&ctx.buf[..n])?;
        ctx.tracker.add_bytes(n as u64);
    }
}

/// A file entry's final path and the temporary path it is written to first.
struct FilePlan {
    dest: PathBuf,
    target: PathBuf,
    part: PathBuf,
    /// The name had to change to be legal on this system.
    sanitized: bool,
}

enum Plan {
    /// Nothing to write (folder created, blocked path, skipped conflict).
    Ready(Outcome),
    File(FilePlan),
}

/// Decide where an entry goes: block unsafe paths, create folders, settle name conflicts.
fn plan_file(meta: &EntryMeta, dest: &Path, ctx: &mut Ctx) -> Result<Plan, EngineError> {
    let (rel, sanitized) = match safe_relative_path(&meta.name, cfg!(windows)) {
        Ok(r) => r,
        Err(e) => return Ok(Plan::Ready(Outcome::Skipped(e.to_string()))),
    };
    let mut target = dest.join(rel);

    if meta.is_dir {
        fs::create_dir_all(&target)?;
        if let Some(t) = meta.modified.and_then(to_systime) {
            ctx.dir_times.push((target, t));
        }
        return Ok(Plan::Ready(Outcome::Done));
    }
    if target.exists() {
        let mut policy = ctx.policy;
        if policy == ConflictPolicy::Ask {
            let choice = ctx.prompter.conflict(&meta.name).ok_or(EngineError::Cancelled)?;
            if choice.apply_to_all {
                ctx.policy = choice.policy;
            }
            policy = choice.policy;
        }
        match policy {
            ConflictPolicy::Skip | ConflictPolicy::Ask => return Ok(Plan::Ready(Outcome::Skipped("Already exists".into()))),
            ConflictPolicy::Rename => target = unique_path(&target),
            ConflictPolicy::Overwrite => {}
        }
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let part = part_path(&target);
    Ok(Plan::File(FilePlan { dest: dest.to_path_buf(), target, part, sanitized }))
}

/// Move a fully written and verified entry into place.
fn finish_file(meta: &EntryMeta, f: &FilePlan) -> Result<Outcome, EngineError> {
    fs::rename(&f.part, &f.target)?;
    if let Some(t) = meta.modified.and_then(to_systime) {
        let _ = set_mtime(&f.target, t);
    }
    if f.sanitized {
        let rel = f.target.strip_prefix(&f.dest).unwrap_or(&f.target);
        return Ok(Outcome::Renamed(rel.to_string_lossy().into_owned()));
    }
    Ok(Outcome::Done)
}

/// Extract or test a non-ZIP archive, whose entries come in archive order.
fn run_seq(seq: &Seq, entries: &[EntryMeta], indices: &[usize], dest: Option<&Path>, ctx: &mut Ctx, report: &mut Report) {
    let mut selected = vec![false; entries.len()];
    for &i in indices {
        selected[i] = true;
    }
    let rejected = ensure_seq_password(seq, entries, &selected, ctx);
    let password = ctx.password.clone();
    let mut run = SeqRun {
        entries,
        remaining: indices.len(),
        finished: vec![false; entries.len()],
        selected,
        dest,
        ctx,
        report,
        current: None,
        entry_bytes: 0,
        rejected,
        stop: false,
    };
    if let Err(e) = seq.visit(password.as_deref(), &mut run) {
        if let Some(f) = run.current.take() {
            let _ = fs::remove_file(&f.part);
        }
        // Without a password a 7z reader can't even start an encrypted block: skip the encrypted
        // entries, still create folders. Any other error means the archive itself broke
        // (truncated, unreadable part), and entries not reached fail too.
        let no_password = matches!(e, EngineError::PasswordRequired) && password.is_none();
        let reason = e.to_string();
        if !no_password {
            tracing::warn!(%reason, "archive walk stopped");
        }
        for i in 0..entries.len() {
            if !run.selected[i] || run.finished[i] {
                continue;
            }
            let meta = &entries[i];
            run.ctx.tracker.start_entry(&meta.name);
            let result = match (no_password, dest) {
                (true, _) if meta.encrypted => Ok(Outcome::Skipped(reason.clone())),
                (true, Some(dest)) if meta.is_dir => plan_file(meta, dest, run.ctx).map(|_| Outcome::Done),
                (true, None) if meta.is_dir => Ok(Outcome::Done),
                _ => {
                    run.ctx.tracker.finish_entry();
                    run.finished[i] = true;
                    run.report.failed.push(Issue { name: meta.name.clone(), reason: reason.clone() });
                    continue;
                }
            };
            run.finish(i, result);
        }
    }
}

/// For 7z and RAR the password must be known before reading starts. Ask for one if a selected
/// entry is encrypted, and check it on that entry; ask again while it's wrong. Returns whether
/// the user gave up after a wrong password.
fn ensure_seq_password(seq: &Seq, entries: &[EntryMeta], selected: &[bool], ctx: &mut Ctx) -> bool {
    if !seq.kind.needs_upfront_password() {
        return false;
    }
    let Some(first) = (0..entries.len()).find(|&i| selected[i] && entries[i].encrypted && entries[i].skip_reason.is_none()) else {
        return false;
    };
    let mut wrong = false;
    loop {
        if let Some(pw) = &ctx.password {
            if seq.password_works(first, pw) {
                return false;
            }
            wrong = true;
            ctx.password = None;
        }
        match ctx.prompter.password(&entries[first].name, wrong) {
            Some(pw) => ctx.password = Some(pw),
            None => return wrong,
        }
    }
}

struct SeqRun<'r, 'c> {
    entries: &'r [EntryMeta],
    selected: Vec<bool>,
    finished: Vec<bool>,
    remaining: usize,
    dest: Option<&'r Path>,
    ctx: &'r mut Ctx<'c>,
    report: &'r mut Report,
    /// The file being written, when extracting.
    current: Option<FilePlan>,
    /// Progress bytes before the current entry, to roll back on failure.
    entry_bytes: u64,
    /// The password was refused and the user gave up.
    rejected: bool,
    stop: bool,
}

impl SeqRun<'_, '_> {
    fn finish(&mut self, idx: usize, result: Result<Outcome, EngineError>) {
        self.ctx.tracker.finish_entry();
        self.finished[idx] = true;
        self.remaining -= 1;
        let name = self.entries[idx].name.clone();
        match result {
            Ok(Outcome::Done) => self.report.ok += 1,
            Ok(Outcome::Renamed(to)) => {
                self.report.ok += 1;
                self.report.renamed.push(Issue { name, reason: to });
            }
            Ok(Outcome::Skipped(reason)) => self.report.skipped.push(Issue { name, reason }),
            Err(EngineError::Cancelled) => {
                self.report.cancelled = true;
                self.stop = true;
            }
            Err(e) => {
                let reason = e.to_string();
                tracing::warn!(entry = %name, %reason, "entry failed");
                self.report.failed.push(Issue { name, reason });
            }
        }
    }
}

impl SeqHandler for SeqRun<'_, '_> {
    fn entry(&mut self, idx: usize) -> Result<Action, EngineError> {
        if self.stop || self.remaining == 0 {
            return Ok(Action::Stop);
        }
        if !self.selected.get(idx).copied().unwrap_or(false) {
            return Ok(Action::Skip);
        }
        if self.ctx.cancel.is_cancelled() {
            self.report.cancelled = true;
            self.stop = true;
            return Ok(Action::Stop);
        }
        let meta = &self.entries[idx];
        self.ctx.tracker.start_entry(&meta.name);
        self.entry_bytes = self.ctx.tracker.bytes_done();
        let early = if let Some(reason) = &meta.skip_reason {
            Some(Ok(Outcome::Skipped(reason.clone())))
        } else if meta.encrypted && self.ctx.password.is_none() {
            let reason = if self.rejected { EngineError::InvalidPassword } else { EngineError::PasswordRequired };
            Some(Ok(Outcome::Skipped(reason.to_string())))
        } else {
            match self.dest {
                None => meta.is_dir.then_some(Ok(Outcome::Done)),
                Some(dest) => match plan_file(meta, dest, self.ctx) {
                    Ok(Plan::Ready(outcome)) => Some(Ok(outcome)),
                    Ok(Plan::File(f)) => {
                        self.current = Some(f);
                        None
                    }
                    Err(e) => Some(Err(e)),
                },
            }
        };
        match early {
            Some(result) => {
                self.finish(idx, result);
                Ok(if self.stop { Action::Stop } else { Action::Skip })
            }
            None => Ok(Action::Read),
        }
    }

    fn data(&mut self, idx: usize, data: &mut dyn Read) -> Result<(), EngineError> {
        let meta = &self.entries[idx];
        match &self.current {
            Some(f) => {
                let mut out = File::create(&f.part)?;
                copy_stream(meta, data, &mut out, self.ctx)
            }
            None => copy_stream(meta, data, &mut io::sink(), self.ctx),
        }
    }

    fn rar_target(&mut self, _idx: usize) -> Option<PathBuf> {
        self.current.as_ref().map(|f| f.part.clone())
    }

    fn done(&mut self, idx: usize, result: Result<(), EngineError>) {
        let meta = &self.entries[idx];
        let file = self.current.take();
        let outcome = match result {
            Ok(()) => {
                // RAR writes files itself, so count its bytes once it's done.
                if self.ctx.tracker.bytes_done() == self.entry_bytes {
                    self.ctx.tracker.add_bytes(meta.size);
                }
                match &file {
                    Some(f) => finish_file(meta, f),
                    None => Ok(Outcome::Done),
                }
            }
            Err(e) => {
                if let Some(f) = &file {
                    let _ = fs::remove_file(&f.part);
                }
                self.ctx.tracker.set_bytes_done(self.entry_bytes);
                Err(match e {
                    EngineError::ChecksumMismatch | EngineError::InvalidPassword if meta.encrypted => EngineError::WrongPasswordOrCorrupt,
                    e => e,
                })
            }
        };
        self.finish(idx, outcome);
    }
}

fn to_systime(t: NaiveDateTime) -> Option<SystemTime> {
    Local.from_local_datetime(&t).earliest().map(SystemTime::from)
}

fn set_mtime(path: &Path, t: SystemTime) -> io::Result<()> {
    fs::set_times(path, fs::FileTimes::new().set_modified(t))
}
