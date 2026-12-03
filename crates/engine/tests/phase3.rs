use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;
use zipdec_engine::*;

fn quiet(_: &Progress) {}

fn fixture(build: impl FnOnce(&Path) -> zip::result::ZipResult<()>) -> (TempDir, PathBuf) {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("fixture.zip");
    build(&path).unwrap();
    (dir, path)
}

/// Answers questions from a script and records what was asked.
#[derive(Default)]
struct Script {
    passwords: RefCell<Vec<Option<&'static str>>>,
    conflicts: RefCell<Vec<Option<ConflictChoice>>>,
    asked: RefCell<Vec<String>>,
}

impl Prompter for Script {
    fn conflict(&self, name: &str) -> Option<ConflictChoice> {
        self.asked.borrow_mut().push(format!("conflict {name}"));
        self.conflicts.borrow_mut().remove(0)
    }
    fn password(&self, name: &str, wrong: bool) -> Option<Vec<u8>> {
        self.asked.borrow_mut().push(format!("password {name} wrong={wrong}"));
        self.passwords.borrow_mut().remove(0).map(|p| p.as_bytes().to_vec())
    }
}

fn extract(path: &Path, dest: &Path, conflict: ConflictPolicy, prompter: &dyn Prompter) -> Report {
    let req = ExtractRequest { dest: dest.into(), conflict, ..Default::default() };
    Archive::open(path).unwrap().extract(&req, &quiet, &CancelToken::default(), prompter)
}

#[test]
fn password_prompt_retries_until_right() {
    for build in [gen_fixtures::aes as fn(&Path) -> _, gen_fixtures::zipcrypto] {
        let (tmp, path) = fixture(build);
        let script = Script { passwords: RefCell::new(vec![Some("wrong"), Some(gen_fixtures::PASSWORD)]), ..Default::default() };
        let dest = tmp.path().join("out");
        let r = extract(&path, &dest, ConflictPolicy::Ask, &script);
        assert!(r.is_clean(), "{r:?}");
        assert_eq!(fs::read(dest.join("secret.txt")).unwrap(), gen_fixtures::SECRET_TEXT);
        assert_eq!(*script.asked.borrow(), ["password secret.txt wrong=false", "password secret.txt wrong=true"]);
        assert_eq!(r.bytes, gen_fixtures::SECRET_TEXT.len() as u64, "failed attempts are not counted");
    }
}

#[test]
fn declining_the_password_skips_without_asking_again() {
    let (tmp, path) = fixture(gen_fixtures::aes);
    let script = Script { passwords: RefCell::new(vec![None]), ..Default::default() };
    let r = extract(&path, &tmp.path().join("out"), ConflictPolicy::Ask, &script);
    assert_eq!((r.ok, r.skipped.len(), r.failed.len()), (0, 1, 0));
    assert_eq!(script.asked.borrow().len(), 1);
    assert!(!tmp.path().join("out/secret.txt").exists());
}

#[test]
fn test_mode_asks_for_password_too() {
    let (_tmp, path) = fixture(gen_fixtures::zipcrypto);
    let script = Script { passwords: RefCell::new(vec![Some(gen_fixtures::PASSWORD)]), ..Default::default() };
    let r = Archive::open(&path).unwrap().test(None, &quiet, &CancelToken::default(), &script);
    assert!(r.is_clean(), "{r:?}");
}

#[test]
fn ask_conflict_per_file_then_apply_to_all() {
    let (tmp, path) = fixture(gen_fixtures::small);
    let dest = tmp.path().join("out");
    extract(&path, &dest, ConflictPolicy::Overwrite, &());
    fs::write(dest.join("stored.txt"), b"mine").unwrap();
    fs::write(dest.join("deflate.txt"), b"mine").unwrap();

    let choice = |policy, apply_to_all| Some(ConflictChoice { policy, apply_to_all });
    let script = Script {
        conflicts: RefCell::new(vec![choice(ConflictPolicy::Skip, false), choice(ConflictPolicy::Overwrite, true)]),
        ..Default::default()
    };
    let r = extract(&path, &dest, ConflictPolicy::Ask, &script);
    assert_eq!(script.asked.borrow().len(), 2, "apply-to-all stops further questions: {:?}", script.asked.borrow());
    assert_eq!(r.skipped.len(), 1);
    assert_eq!(fs::read(dest.join(&r.skipped[0].name)).unwrap(), b"mine", "skipped file untouched");
    let other = if r.skipped[0].name == "stored.txt" { "deflate.txt" } else { "stored.txt" };
    assert_ne!(fs::read(dest.join(other)).unwrap().as_slice(), b"mine".as_slice(), "overwritten after apply-to-all");
}

#[test]
fn cancelling_a_conflict_question_stops_the_run() {
    let (tmp, path) = fixture(gen_fixtures::small);
    let dest = tmp.path().join("out");
    extract(&path, &dest, ConflictPolicy::Overwrite, &());
    let script = Script { conflicts: RefCell::new(vec![None]), ..Default::default() };
    let r = extract(&path, &dest, ConflictPolicy::Ask, &script);
    assert!(r.cancelled);
    assert_eq!(script.asked.borrow().len(), 1);
}

#[test]
fn preview_reads_a_capped_prefix_and_needs_passwords() {
    let (_tmp, path) = fixture(gen_fixtures::small);
    let mut a = Archive::open(&path).unwrap();
    let idx = |a: &Archive, n: &str| a.entries().iter().find(|e| e.name == n).unwrap().index;
    let deflate = idx(&a, "deflate.txt");
    let full = gen_fixtures::small_files().into_iter().find(|f| f.0 == "deflate.txt").unwrap().2;
    assert_eq!(a.read_preview(deflate, 1 << 20, None).unwrap(), full);
    assert_eq!(a.read_preview(deflate, 10, None).unwrap(), &full[..10]);
    assert!(a.read_preview(idx(&a, "empty-dir/"), 10, None).unwrap().is_empty());
    assert!(a.read_preview(999, 10, None).is_err());

    let (_tmp, path) = fixture(gen_fixtures::aes);
    let mut a = Archive::open(&path).unwrap();
    assert!(matches!(a.read_preview(0, 100, None), Err(EngineError::PasswordRequired)));
    assert_eq!(a.read_preview(0, 100, Some(gen_fixtures::PASSWORD.as_bytes())).unwrap(), gen_fixtures::SECRET_TEXT);
}
