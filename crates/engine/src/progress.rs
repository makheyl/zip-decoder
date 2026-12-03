use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct Progress {
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub entries_done: usize,
    pub entries_total: usize,
    pub current: String,
    pub elapsed: Duration,
}

/// Receives progress roughly 10 times a second, plus once at the end.
pub trait ProgressSink: Sync {
    fn report(&self, p: &Progress);
}

impl<F: Fn(&Progress) + Sync> ProgressSink for F {
    fn report(&self, p: &Progress) {
        self(p)
    }
}

/// Cheap to clone; share one between the UI and the worker thread.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

pub(crate) struct Tracker<'a> {
    sink: &'a dyn ProgressSink,
    state: Progress,
    start: Instant,
    last: Option<Instant>,
}

const INTERVAL: Duration = Duration::from_millis(100);

impl<'a> Tracker<'a> {
    pub fn new(sink: &'a dyn ProgressSink, bytes_total: u64, entries_total: usize) -> Self {
        Self {
            sink,
            state: Progress {
                bytes_done: 0,
                bytes_total,
                entries_done: 0,
                entries_total,
                current: String::new(),
                elapsed: Duration::ZERO,
            },
            start: Instant::now(),
            last: None,
        }
    }

    pub fn start_entry(&mut self, name: &str) {
        self.state.current.clear();
        self.state.current.push_str(name);
        self.maybe_emit();
    }

    pub fn add_bytes(&mut self, n: u64) {
        self.state.bytes_done += n;
        self.maybe_emit();
    }

    pub fn finish_entry(&mut self) {
        self.state.entries_done += 1;
    }

    pub fn bytes_done(&self) -> u64 {
        self.state.bytes_done
    }

    /// Roll back bytes counted by a failed attempt that will be retried.
    pub fn set_bytes_done(&mut self, n: u64) {
        self.state.bytes_done = n;
    }

    pub fn finish(&mut self) {
        self.emit();
    }

    fn maybe_emit(&mut self) {
        if self.last.is_none_or(|t| t.elapsed() >= INTERVAL) {
            self.emit();
        }
    }

    fn emit(&mut self) {
        let now = Instant::now();
        self.state.elapsed = now - self.start;
        self.last = Some(now);
        self.sink.report(&self.state);
    }
}
