use crate::archive::{Archive, EntryMeta, Source};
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
            password,
            password_declined: false,
            policy,
            dir_times: Vec::new(),
        };
        let mut report = Report::default();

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
        let (rel, sanitized) = match safe_relative_path(&meta.name, cfg!(windows)) {
            Ok(r) => r,
            Err(e) => return Ok(Outcome::Skipped(e.to_string())),
        };
        let mut target = dest.join(rel);

        if meta.is_dir {
            fs::create_dir_all(&target)?;
            if let Some(t) = meta.modified.and_then(to_systime) {
                ctx.dir_times.push((target, t));
            }
            return Ok(Outcome::Done);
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
                ConflictPolicy::Skip | ConflictPolicy::Ask => return Ok(Outcome::Skipped("Already exists".into())),
                ConflictPolicy::Rename => target = unique_path(&target),
                ConflictPolicy::Overwrite => {}
            }
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }

        let part = part_path(&target);
        let outcome = self.with_password(meta, ctx, |a, c| {
            let result = File::create(&part).map_err(EngineError::from).and_then(|mut f| a.read_one(meta, c, &mut f));
            if result.is_err() {
                let _ = fs::remove_file(&part);
            }
            result
        })?;
        if !matches!(outcome, Outcome::Done) {
            return Ok(outcome);
        }
        fs::rename(&part, &target)?;
        if let Some(t) = meta.modified.and_then(to_systime) {
            let _ = set_mtime(&target, t);
        }
        if sanitized {
            let rel = target.strip_prefix(dest).unwrap_or(&target);
            return Ok(Outcome::Renamed(rel.to_string_lossy().into_owned()));
        }
        Ok(Outcome::Done)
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
                EngineError::ChecksumMismatch if meta.encrypted => "Wrong password, or the data is corrupted".into(),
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
        })
    }

    /// Up to `max` bytes from the start of a file entry, for a quick preview. The CRC is checked
    /// only when the whole entry fits in `max`.
    pub fn read_preview(&mut self, index: usize, max: usize, password: Option<&[u8]>) -> Result<Vec<u8>, EngineError> {
        let meta = self.entries.get(index).ok_or_else(|| EngineError::Invalid(format!("no entry #{index}")))?.clone();
        if meta.is_dir {
            return Ok(Vec::new());
        }
        let pw = if meta.encrypted { password } else { None };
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
}

fn to_systime(t: NaiveDateTime) -> Option<SystemTime> {
    Local.from_local_datetime(&t).earliest().map(SystemTime::from)
}

fn set_mtime(path: &Path, t: SystemTime) -> io::Result<()> {
    fs::set_times(path, fs::FileTimes::new().set_modified(t))
}
