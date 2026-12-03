use crate::archive::{Archive, EntryMeta};
use crate::paths::{part_path, safe_relative_path, unique_path};
use crate::progress::{CancelToken, ProgressSink, Tracker};
use crate::EngineError;
use chrono::{Local, NaiveDateTime, TimeZone};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use zip::ZipReadOptions;

const BUF_SIZE: usize = 1 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConflictPolicy {
    #[default]
    Overwrite,
    Skip,
    Rename,
}

#[derive(Debug, Clone, Default)]
pub struct ExtractRequest {
    pub dest: PathBuf,
    /// Entry indices to extract; `None` means all.
    pub selection: Option<Vec<usize>>,
    pub conflict: ConflictPolicy,
    pub password: Option<Vec<u8>>,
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
    pub cancelled: bool,
    pub bytes: u64,
}

impl Report {
    pub fn is_clean(&self) -> bool {
        self.failed.is_empty() && self.skipped.is_empty() && !self.cancelled
    }
}

enum Outcome {
    Done,
    Skipped(String),
}

impl Archive {
    /// Extract entries to `req.dest`. Per-entry problems go into the report; this never aborts early
    /// except on cancel.
    pub fn extract(&mut self, req: &ExtractRequest, sink: &dyn ProgressSink, cancel: &CancelToken) -> Report {
        self.run(req.selection.as_deref(), req.password.as_deref(), Some((&req.dest, req.conflict)), sink, cancel)
    }

    /// Decompress every entry and verify its CRC without writing anything.
    pub fn test(&mut self, password: Option<&[u8]>, sink: &dyn ProgressSink, cancel: &CancelToken) -> Report {
        self.run(None, password, None, sink, cancel)
    }

    fn run(
        &mut self,
        selection: Option<&[usize]>,
        password: Option<&[u8]>,
        dest: Option<(&Path, ConflictPolicy)>,
        sink: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> Report {
        let indices: Vec<usize> = match selection {
            Some(s) => s.iter().copied().filter(|&i| i < self.entries.len()).collect(),
            None => (0..self.entries.len()).collect(),
        };
        let total = indices.iter().map(|&i| &self.entries[i]).filter(|e| !e.is_dir).map(|e| e.size).sum();
        let mut tracker = Tracker::new(sink, total, indices.len());
        let mut report = Report::default();
        let mut dir_times = Vec::new();
        let mut buf = vec![0u8; BUF_SIZE];

        for i in indices {
            if cancel.is_cancelled() {
                report.cancelled = true;
                break;
            }
            let meta = self.entries[i].clone();
            tracker.start_entry(&meta.name);
            let result = match dest {
                Some((dest, policy)) => self.extract_one(&meta, password, dest, policy, &mut buf, &mut tracker, cancel, &mut dir_times),
                None => self.read_one(&meta, password, &mut io::sink(), &mut buf, &mut tracker, cancel).map(|_| Outcome::Done),
            };
            tracker.finish_entry();
            match result {
                Ok(Outcome::Done) => report.ok += 1,
                Ok(Outcome::Skipped(reason)) => report.skipped.push(Issue { name: meta.name, reason }),
                Err(EngineError::Cancelled) => {
                    report.cancelled = true;
                    break;
                }
                Err(e) => {
                    let reason = match e {
                        EngineError::ChecksumMismatch if meta.encrypted && password.is_some() => {
                            "Wrong password, or the data is corrupted".to_string()
                        }
                        e => e.to_string(),
                    };
                    tracing::warn!(entry = %meta.name, %reason, "entry failed");
                    report.failed.push(Issue { name: meta.name, reason });
                }
            }
        }
        // Directory mtimes last: writing files into a directory changes its mtime.
        for (dir, t) in dir_times.into_iter().rev() {
            let _ = set_mtime(&dir, t);
        }
        report.bytes = tracker.bytes_done();
        tracker.finish();
        tracing::info!(ok = report.ok, failed = report.failed.len(), skipped = report.skipped.len(), cancelled = report.cancelled, "run finished");
        report
    }

    #[allow(clippy::too_many_arguments)]
    fn extract_one(
        &mut self,
        meta: &EntryMeta,
        password: Option<&[u8]>,
        dest: &Path,
        policy: ConflictPolicy,
        buf: &mut [u8],
        tracker: &mut Tracker,
        cancel: &CancelToken,
        dir_times: &mut Vec<(PathBuf, SystemTime)>,
    ) -> Result<Outcome, EngineError> {
        let rel = match safe_relative_path(&meta.name) {
            Ok(r) => r,
            Err(e) => return Ok(Outcome::Skipped(e.to_string())),
        };
        let mut target = dest.join(rel);

        if meta.is_dir {
            fs::create_dir_all(&target)?;
            if let Some(t) = meta.modified.and_then(to_systime) {
                dir_times.push((target, t));
            }
            return Ok(Outcome::Done);
        }
        if target.exists() {
            match policy {
                ConflictPolicy::Skip => return Ok(Outcome::Skipped("Already exists".into())),
                ConflictPolicy::Rename => target = unique_path(&target),
                ConflictPolicy::Overwrite => {}
            }
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }

        let part = part_path(&target);
        let result = File::create(&part)
            .map_err(EngineError::from)
            .and_then(|mut f| self.read_one(meta, password, &mut f, buf, tracker, cancel));
        if let Err(e) = result {
            let _ = fs::remove_file(&part);
            return Err(e);
        }
        fs::rename(&part, &target)?;
        if let Some(t) = meta.modified.and_then(to_systime) {
            let _ = set_mtime(&target, t);
        }
        Ok(Outcome::Done)
    }

    /// Stream one entry into `out` in fixed-size chunks. The zip reader verifies the CRC at EOF.
    fn read_one(
        &mut self,
        meta: &EntryMeta,
        password: Option<&[u8]>,
        out: &mut dyn Write,
        buf: &mut [u8],
        tracker: &mut Tracker,
        cancel: &CancelToken,
    ) -> Result<(), EngineError> {
        if meta.is_dir {
            return Ok(());
        }
        let pw = if meta.encrypted { password } else { None };
        let mut entry = self.zip.by_index_with_options(meta.index, ZipReadOptions::new().password(pw))?;
        let mut written: u64 = 0;
        loop {
            if cancel.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
            let n = match entry.read(buf) {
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
            out.write_all(&buf[..n])?;
            tracker.add_bytes(n as u64);
        }
    }
}

fn to_systime(t: NaiveDateTime) -> Option<SystemTime> {
    Local.from_local_datetime(&t).earliest().map(SystemTime::from)
}

fn set_mtime(path: &Path, t: SystemTime) -> io::Result<()> {
    fs::set_times(path, fs::FileTimes::new().set_modified(t))
}
