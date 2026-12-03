//! Zip Decoder engine: inspect, test and extract ZIP archives. No UI code here.

mod archive;
mod error;
mod extract;
mod formats;
mod parts;
mod paths;
mod progress;
mod recover;

pub use archive::{Archive, EntryMeta, OpenOptions, Summary};
pub use error::EngineError;
pub use extract::{ConflictChoice, ConflictPolicy, ExtractRequest, Issue, Prompter, Report};
pub use progress::{CancelToken, Progress, ProgressSink};
pub use recover::{brute_keyspace, candidate_total, recover, BruteSpec, RecoverOutcome, RecoverProgress, RecoverRequest};

/// Suffix for files still being written; renamed away once an entry is complete.
pub const PART_SUFFIX: &str = ".zdpart";
