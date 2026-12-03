use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use tempfile::TempDir;
use zipdec_engine::*;

fn silent(_: &RecoverProgress) {}

fn fixture(build: impl FnOnce(&Path) -> zip::result::ZipResult<()>) -> (TempDir, PathBuf) {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("fixture.zip");
    build(&path).unwrap();
    (dir, path)
}

fn wordlist(dir: &Path, lines: &[&str]) -> PathBuf {
    let p = dir.join("words.txt");
    fs::write(&p, lines.join("\n")).unwrap();
    p
}

fn run(path: &Path, req: RecoverRequest) -> RecoverOutcome {
    recover(path, &OpenOptions::default(), &req, &silent, &CancelToken::default()).unwrap()
}

fn rar(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/rar").join(name)
}

#[test]
fn wordlist_finds_the_password_for_every_encrypted_format() {
    // Content-encrypted ZIP (ZipCrypto and AES) and 7z, all with password "s3cret".
    for build in [gen_fixtures::zipcrypto as fn(&Path) -> _, gen_fixtures::aes] {
        let (tmp, path) = fixture(build);
        let req = RecoverRequest { wordlist: Some(wordlist(tmp.path(), &["nope", "s3cret", "late"])), brute: None };
        assert_eq!(run(&path, req), RecoverOutcome::Found("s3cret".into()));
    }
    let tmp = TempDir::new().unwrap();
    let seven = tmp.path().join("a.7z");
    gen_fixtures::sevenz(&seven, gen_fixtures::SevenZ::Encrypted).unwrap();
    let req = RecoverRequest { wordlist: Some(wordlist(tmp.path(), &["x", "s3cret"])), brute: None };
    assert_eq!(run(&seven, req), RecoverOutcome::Found("s3cret".into()));
}

#[test]
fn works_when_the_file_list_itself_is_encrypted() {
    // 7z -p header encryption: the archive can't even be opened without the password.
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("a.7z");
    gen_fixtures::sevenz(&path, gen_fixtures::SevenZ::EncryptedHeader).unwrap();
    assert!(matches!(Archive::open(&path), Err(EngineError::PasswordRequired)));
    let req = RecoverRequest { wordlist: Some(wordlist(tmp.path(), &["wrong", "s3cret"])), brute: None };
    assert_eq!(run(&path, req), RecoverOutcome::Found("s3cret".into()));
}

#[test]
fn brute_force_finds_a_short_password() {
    for build in [gen_fixtures::short_zipcrypto as fn(&Path) -> _, gen_fixtures::short_aes] {
        let (_tmp, path) = fixture(build);
        let req = RecoverRequest { wordlist: None, brute: Some(BruteSpec { charset: "0123456789".into(), min_len: 1, max_len: 2 }) };
        assert_eq!(run(&path, req), RecoverOutcome::Found(gen_fixtures::SHORT_PASSWORD.into()));
    }
}

#[test]
fn rar_recovery() {
    // crypted.rar's password is "unrar".
    let tmp = TempDir::new().unwrap();
    let req = RecoverRequest { wordlist: Some(wordlist(tmp.path(), &["a", "b", "unrar"])), brute: None };
    assert_eq!(run(&rar("crypted.rar"), req), RecoverOutcome::Found("unrar".into()));
}

#[test]
fn exhausted_when_the_password_is_not_in_the_space() {
    let (_tmp, path) = fixture(gen_fixtures::short_aes); // password "42"
    let req = RecoverRequest { wordlist: None, brute: Some(BruteSpec { charset: "abc".into(), min_len: 1, max_len: 2 }) };
    assert_eq!(run(&path, req), RecoverOutcome::Exhausted);
}

#[test]
fn cancel_stops_the_search() {
    let (_tmp, path) = fixture(gen_fixtures::short_aes);
    let cancel = CancelToken::default();
    let seen = AtomicU64::new(0);
    // A huge space so it would never finish; cancel after the first progress tick.
    let req = RecoverRequest { wordlist: None, brute: Some(BruteSpec { charset: "0123456789abcdef".into(), min_len: 1, max_len: 8 }) };
    let c = cancel.clone();
    let progress = |p: &RecoverProgress| {
        seen.store(p.tried, Ordering::Relaxed);
        c.cancel();
    };
    let outcome = recover(&path, &OpenOptions::default(), &req, &progress, &cancel).unwrap();
    assert_eq!(outcome, RecoverOutcome::Cancelled);
}

#[test]
fn an_archive_without_a_password_is_an_error() {
    let (_tmp, path) = fixture(gen_fixtures::small);
    let req = RecoverRequest { wordlist: None, brute: Some(BruteSpec { charset: "a".into(), min_len: 1, max_len: 1 }) };
    let err = recover(&path, &OpenOptions::default(), &req, &silent, &CancelToken::default()).unwrap_err();
    assert!(err.to_string().contains("password-protected"), "{err}");
}

#[test]
fn builtin_wordlist_catches_a_common_password() {
    // No wordlist file, no brute: only the built-in list runs.
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("common.zip");
    gen_fixtures::zipcrypto_with(&path, "password").unwrap();
    assert_eq!(run(&path, RecoverRequest::default()), RecoverOutcome::Found("password".into()));
}
