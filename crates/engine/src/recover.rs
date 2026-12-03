//! Password recovery for archives you own but have lost the password to.
//!
//! This tries a wordlist (a small built-in common-password list, plus an optional file) and then
//! an optional bounded brute force. It stops at the first password that decrypts the archive.
//! It is NOT a way to break strong passwords: AES, 7z and RAR run the password through a slow
//! key-derivation step (only thousands of guesses per second), so an exhaustive search is only
//! feasible for short passwords or ones already in a list. [`candidate_total`] reports the size so
//! a caller can show an estimate and refuse hopeless runs.

use crate::{Archive, CancelToken, EngineError, OpenOptions};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Built-in list of common passwords, always tried first.
const BUILTIN: &str = include_str!("common_passwords.txt");

/// Exhaustive search over `charset` for every length in `min_len..=max_len`.
#[derive(Debug, Clone)]
pub struct BruteSpec {
    pub charset: String,
    pub min_len: usize,
    pub max_len: usize,
}

#[derive(Debug, Clone, Default)]
pub struct RecoverRequest {
    /// Extra passwords to try, one per line, after the built-in list.
    pub wordlist: Option<PathBuf>,
    /// Brute force to run after the wordlists.
    pub brute: Option<BruteSpec>,
}

#[derive(Debug, Clone)]
pub struct RecoverProgress {
    pub tried: u64,
    /// Total candidates, when known (no custom wordlist, no keyspace overflow).
    pub total: Option<u64>,
    pub current: String,
    pub elapsed: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoverOutcome {
    Found(String),
    /// Every candidate was tried without success.
    Exhausted,
    Cancelled,
}

/// Number of candidates a request will try, or `None` when it can't be counted ahead of time
/// (a custom wordlist of unknown length, or a brute-force keyspace that overflows `u64`).
pub fn candidate_total(req: &RecoverRequest) -> Option<u64> {
    if req.wordlist.is_some() {
        return None;
    }
    let mut total = builtin_candidates().count() as u64;
    if let Some(b) = &req.brute {
        total = total.checked_add(brute_keyspace(b)?)?;
    }
    Some(total)
}

/// Σ len(charset)^L for L in min..=max. `None` on overflow.
pub fn brute_keyspace(b: &BruteSpec) -> Option<u64> {
    let n = dedup_chars(&b.charset).len() as u64;
    if n == 0 {
        return Some(0);
    }
    let mut total: u64 = 0;
    for len in b.min_len..=b.max_len {
        total = total.checked_add(n.checked_pow(u32::try_from(len).ok()?)?)?;
    }
    Some(total)
}

/// Try candidates against the archive at `path` until one works, the list is exhausted, or
/// `cancel` fires. `progress` is called roughly ten times a second, plus once at the end.
pub fn recover(
    path: impl AsRef<Path>,
    opts: &OpenOptions,
    req: &RecoverRequest,
    progress: &dyn Fn(&RecoverProgress),
    cancel: &CancelToken,
) -> Result<RecoverOutcome, EngineError> {
    let path = path.as_ref();
    let mut test = make_tester(path, opts)?;
    let total = candidate_total(req);
    let start = Instant::now();
    let mut tried: u64 = 0;
    let mut last = Instant::now() - Duration::from_secs(1);
    let mut outcome = RecoverOutcome::Exhausted;

    for cand in candidates(req)? {
        if cancel.is_cancelled() {
            outcome = RecoverOutcome::Cancelled;
            break;
        }
        if last.elapsed() >= Duration::from_millis(100) {
            last = Instant::now();
            progress(&RecoverProgress { tried, total, current: cand.clone(), elapsed: start.elapsed() });
        }
        tried += 1;
        if test(&cand) {
            outcome = RecoverOutcome::Found(cand);
            break;
        }
    }
    progress(&RecoverProgress { tried, total, current: String::new(), elapsed: start.elapsed() });
    tracing::info!(tried, found = matches!(outcome, RecoverOutcome::Found(_)), "recovery finished");
    Ok(outcome)
}

/// Builds a closure that reports whether one password opens the archive. Chooses the cheap path
/// (test one entry of an already-open archive) or, for archives whose file list is itself
/// encrypted, re-opening the archive per guess.
fn make_tester(path: &Path, opts: &OpenOptions) -> Result<Box<dyn FnMut(&str) -> bool>, EngineError> {
    match Archive::open_with(path, opts) {
        Ok(mut archive) => {
            let target = archive
                .password_target()
                .ok_or_else(|| EngineError::Invalid("this archive isn't password-protected".into()))?;
            Ok(Box::new(move |pw: &str| archive.password_works(target, pw.as_bytes())))
        }
        // The file list itself is encrypted (7z -p, RAR -hp): opening only succeeds with the
        // right password, so each guess is a fresh open.
        Err(EngineError::PasswordRequired) => {
            let path = path.to_path_buf();
            let encoding = opts.encoding.clone();
            Ok(Box::new(move |pw: &str| {
                let opts = OpenOptions { encoding: encoding.clone(), password: Some(pw.to_string()) };
                Archive::open_with(&path, &opts).is_ok()
            }))
        }
        Err(e) => Err(e),
    }
}

fn builtin_candidates() -> impl Iterator<Item = String> {
    BUILTIN.lines().map(str::trim_end).filter(|l| !l.is_empty()).map(str::to_string)
}

/// Built-in list, then the user's wordlist file (if any), then brute force (if any).
fn candidates(req: &RecoverRequest) -> Result<Box<dyn Iterator<Item = String>>, EngineError> {
    let mut it: Box<dyn Iterator<Item = String>> = Box::new(builtin_candidates());
    if let Some(file) = &req.wordlist {
        let f = File::open(file).map_err(|e| EngineError::Io(e))?;
        let lines = BufReader::new(f).lines().map_while(Result::ok).filter(|l| !l.is_empty());
        it = Box::new(it.chain(lines));
    }
    if let Some(b) = &req.brute {
        it = Box::new(it.chain(BruteForce::new(b)));
    }
    Ok(it)
}

fn dedup_chars(charset: &str) -> Vec<char> {
    let mut seen = Vec::new();
    for c in charset.chars() {
        if !seen.contains(&c) {
            seen.push(c);
        }
    }
    seen
}

/// Odometer over `chars`: all strings of length `min_len`, then `min_len + 1`, up to `max_len`.
struct BruteForce {
    chars: Vec<char>,
    max_len: usize,
    idx: Vec<usize>,
    done: bool,
}

impl BruteForce {
    fn new(spec: &BruteSpec) -> Self {
        let chars = dedup_chars(&spec.charset);
        BruteForce {
            done: chars.is_empty() || spec.max_len < spec.min_len,
            idx: vec![0; spec.min_len],
            max_len: spec.max_len,
            chars,
        }
    }

    fn advance(&mut self) {
        for pos in (0..self.idx.len()).rev() {
            self.idx[pos] += 1;
            if self.idx[pos] < self.chars.len() {
                return;
            }
            self.idx[pos] = 0;
        }
        let next_len = self.idx.len() + 1;
        if next_len > self.max_len {
            self.done = true;
        } else {
            self.idx = vec![0; next_len];
        }
    }
}

impl Iterator for BruteForce {
    type Item = String;

    fn next(&mut self) -> Option<String> {
        if self.done {
            return None;
        }
        let s: String = self.idx.iter().map(|&i| self.chars[i]).collect();
        self.advance();
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brute_force_covers_each_length_in_order() {
        let got: Vec<String> = BruteForce::new(&BruteSpec { charset: "ab".into(), min_len: 1, max_len: 2 }).collect();
        assert_eq!(got, ["a", "b", "aa", "ab", "ba", "bb"]);
    }

    #[test]
    fn brute_force_handles_empty_and_duplicate_charset() {
        assert_eq!(BruteForce::new(&BruteSpec { charset: "".into(), min_len: 1, max_len: 3 }).count(), 0);
        // Duplicate characters are collapsed.
        let got: Vec<String> = BruteForce::new(&BruteSpec { charset: "aa".into(), min_len: 1, max_len: 1 }).collect();
        assert_eq!(got, ["a"]);
    }

    #[test]
    fn keyspace_and_total() {
        // 2 + 4 = 6 for charset "ab", lengths 1..=2.
        assert_eq!(brute_keyspace(&BruteSpec { charset: "ab".into(), min_len: 1, max_len: 2 }), Some(6));
        let builtin = builtin_candidates().count() as u64;
        let req = RecoverRequest { wordlist: None, brute: Some(BruteSpec { charset: "ab".into(), min_len: 1, max_len: 2 }) };
        assert_eq!(candidate_total(&req), Some(builtin + 6));
        // A custom wordlist has unknown length.
        let req = RecoverRequest { wordlist: Some("x".into()), brute: None };
        assert_eq!(candidate_total(&req), None);
    }
}
