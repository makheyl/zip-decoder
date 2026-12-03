use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;
use zipdec_engine::*;

use gen_fixtures::{Pack, SevenZ};

fn quiet(_: &Progress) {}

/// Answers password questions from a script and counts them.
#[derive(Default)]
struct Script {
    passwords: RefCell<Vec<Option<&'static str>>>,
    asked: RefCell<Vec<bool>>,
}

impl Prompter for Script {
    fn password(&self, _name: &str, wrong: bool) -> Option<Vec<u8>> {
        self.asked.borrow_mut().push(wrong);
        self.passwords.borrow_mut().remove(0).map(|p| p.as_bytes().to_vec())
    }
}

fn extract(a: &mut Archive, dest: &Path, prompter: &dyn Prompter) -> Report {
    let req = ExtractRequest { dest: dest.into(), ..Default::default() };
    a.extract(&req, &quiet, &CancelToken::default(), prompter)
}

fn check_multi(dest: &Path) {
    for (name, data) in gen_fixtures::multi_files() {
        assert_eq!(fs::read(dest.join(name)).unwrap(), data, "{name}");
    }
}

fn rar(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/rar").join(name)
}

// --- 7z ---

#[test]
fn sevenz_plain_and_solid() {
    for variant in [SevenZ::Plain, SevenZ::Solid] {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("a.7z");
        gen_fixtures::sevenz(&path, variant).unwrap();
        let mut a = Archive::open(&path).unwrap();
        assert_eq!(a.summary().format, "7z");
        assert_eq!((a.summary().file_count, a.summary().dir_count), (3, 1));
        let dest = tmp.path().join("out");
        let r = extract(&mut a, &dest, &());
        assert!(r.is_clean(), "{r:?}");
        check_multi(&dest);
        assert!(a.test(None, &quiet, &CancelToken::default(), &()).is_clean());
    }
}

#[test]
fn sevenz_selection_from_a_solid_block() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("a.7z");
    gen_fixtures::sevenz(&path, SevenZ::Solid).unwrap();
    let mut a = Archive::open(&path).unwrap();
    let idx = a.entries().iter().find(|e| e.name == "top.txt").unwrap().index;
    let dest = tmp.path().join("out");
    let req = ExtractRequest { dest: dest.clone(), selection: Some(vec![idx]), ..Default::default() };
    let r = a.extract(&req, &quiet, &CancelToken::default(), &());
    assert_eq!((r.ok, r.failed.len()), (1, 0), "{r:?}");
    assert_eq!(fs::read(dest.join("top.txt")).unwrap(), b"top level\n");
    assert!(!dest.join("docs/readme.txt").exists());
    assert_eq!(a.read_preview(idx, 3, None).unwrap(), b"top");
}

#[test]
fn sevenz_encrypted_asks_until_the_password_is_right() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("a.7z");
    gen_fixtures::sevenz(&path, SevenZ::Encrypted).unwrap();
    let mut a = Archive::open(&path).unwrap();
    assert_eq!(a.summary().encrypted_count, 3);

    let r = extract(&mut a, &tmp.path().join("none"), &());
    assert_eq!(r.skipped.len(), 3, "{r:?}");
    assert!(r.skipped.iter().all(|i| i.reason == "A password is required"));

    let script = Script { passwords: RefCell::new(vec![Some("nope"), Some(gen_fixtures::PASSWORD)]), ..Default::default() };
    let dest = tmp.path().join("out");
    let r = extract(&mut a, &dest, &script);
    assert!(r.is_clean(), "{r:?}");
    assert_eq!(*script.asked.borrow(), [false, true]);
    check_multi(&dest);
}

#[test]
fn sevenz_encrypted_file_list_needs_the_password_to_open() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("a.7z");
    gen_fixtures::sevenz(&path, SevenZ::EncryptedHeader).unwrap();
    assert!(matches!(Archive::open(&path), Err(EngineError::PasswordRequired)));
    let opts = OpenOptions { password: Some(gen_fixtures::PASSWORD.into()), ..Default::default() };
    let mut a = Archive::open_with(&path, &opts).unwrap();
    let dest = tmp.path().join("out");
    let r = extract(&mut a, &dest, &());
    assert!(r.is_clean(), "{r:?}");
    check_multi(&dest);
}

// --- tar and single compressed files ---

#[test]
fn tar_with_every_compression() {
    for (pack, ext, label) in [
        (Pack::None, "tar", "TAR"),
        (Pack::Gzip, "tar.gz", "TAR + gzip"),
        (Pack::Bzip2, "tar.bz2", "TAR + bzip2"),
        (Pack::Xz, "tar.xz", "TAR + xz"),
        (Pack::Zstd, "tar.zst", "TAR + zstd"),
    ] {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join(format!("photos.{ext}"));
        gen_fixtures::tar(&path, pack).unwrap();
        let mut a = Archive::open(&path).unwrap();
        assert_eq!(a.summary().format, label);
        assert_eq!(a.default_dest(), tmp.path().join("photos"), "{label}");
        assert_eq!(a.entries().len(), 5, "{label}: {:?}", a.entries().iter().map(|e| &e.name).collect::<Vec<_>>());

        let dest = tmp.path().join("out");
        let r = extract(&mut a, &dest, &());
        assert_eq!(r.failed.len(), 0, "{label}: {r:?}");
        assert_eq!(r.skipped.len(), 1, "{label}: the symlink");
        assert_eq!(r.skipped[0].reason, "Links are not extracted");
        check_multi(&dest);

        let expected: std::time::SystemTime = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_577_934_246);
        assert_eq!(fs::metadata(dest.join("top.txt")).unwrap().modified().unwrap(), expected, "{label} mtime");

        let top = a.entries().iter().find(|e| e.name == "top.txt").unwrap().index;
        assert_eq!(a.read_preview(top, 100, None).unwrap(), b"top level\n");
    }
}

#[test]
fn single_compressed_files_unpack_next_to_themselves() {
    for (pack, ext) in [(Pack::Gzip, "gz"), (Pack::Bzip2, "bz2"), (Pack::Xz, "xz"), (Pack::Zstd, "zst")] {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join(format!("notes.txt.{ext}"));
        gen_fixtures::single(&path, pack).unwrap();
        let mut a = Archive::open(&path).unwrap();
        assert_eq!(a.entries().len(), 1);
        assert_eq!(a.entries()[0].name, "notes.txt", "{ext}");
        assert_eq!(a.entries()[0].size, gen_fixtures::SINGLE_TEXT.len() as u64);
        assert_eq!(a.default_dest(), tmp.path());
        let r = extract(&mut a, tmp.path(), &());
        assert!(r.is_clean(), "{ext}: {r:?}");
        assert_eq!(fs::read(tmp.path().join("notes.txt")).unwrap(), gen_fixtures::SINGLE_TEXT);
    }
}

#[test]
fn format_comes_from_the_content_not_the_name() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("misnamed.zip");
    gen_fixtures::tar(&path, Pack::Gzip).unwrap();
    assert_eq!(Archive::open(&path).unwrap().summary().format, "TAR + gzip");
    let seven = tmp.path().join("archive.bin");
    gen_fixtures::sevenz(&seven, SevenZ::Plain).unwrap();
    assert_eq!(Archive::open(&seven).unwrap().summary().format, "7z");
}

#[test]
fn split_7z_volumes() {
    let tmp = TempDir::new().unwrap();
    let whole = tmp.path().join("whole.7z");
    gen_fixtures::sevenz(&whole, SevenZ::Plain).unwrap();
    let bytes = fs::read(&whole).unwrap();
    for (i, chunk) in bytes.chunks(200).enumerate() {
        fs::write(tmp.path().join(format!("vol.7z.{:03}", i + 1)), chunk).unwrap();
    }
    let mut a = Archive::open(tmp.path().join("vol.7z.002")).unwrap();
    assert_eq!(a.summary().format, "7z");
    assert!(a.summary().parts > 1);
    assert_eq!(a.default_dest(), tmp.path().join("vol"));
    let dest = tmp.path().join("out");
    assert!(extract(&mut a, &dest, &()).is_clean());
    check_multi(&dest);
}

// --- RAR (sample archives from the unrar crate) ---

#[test]
fn rar_extracts() {
    let tmp = TempDir::new().unwrap();
    let mut a = Archive::open(rar("version.rar")).unwrap();
    assert_eq!(a.summary().format, "RAR");
    assert_eq!(a.entries().len(), 1);
    let name = a.entries()[0].name.clone();
    let r = extract(&mut a, tmp.path(), &());
    assert!(r.is_clean(), "{r:?}");
    assert_eq!(fs::read_to_string(tmp.path().join(&name)).unwrap(), "unrar-0.4.0");
    assert_eq!(a.read_preview(0, 100, None).unwrap(), b"unrar-0.4.0");

    let mut solid = Archive::open(rar("solid.rar")).unwrap();
    let r = extract(&mut solid, &tmp.path().join("solid"), &());
    assert!(r.is_clean() && r.ok > 0, "{r:?}");
}

#[test]
fn rar_encrypted_asks_until_the_password_is_right() {
    let tmp = TempDir::new().unwrap();
    let mut a = Archive::open(rar("crypted.rar")).unwrap();
    assert_eq!(a.entries()[0].name, ".gitignore");
    assert!(a.entries()[0].encrypted);
    let script = Script { passwords: RefCell::new(vec![Some("nope"), Some("unrar")]), ..Default::default() };
    let r = extract(&mut a, tmp.path(), &script);
    assert!(r.is_clean(), "{r:?}");
    assert_eq!(*script.asked.borrow(), [false, true]);
    assert_eq!(fs::read_to_string(tmp.path().join(".gitignore")).unwrap(), "target\nCargo.lock\n");
}

#[test]
fn rar_encrypted_file_list() {
    assert!(matches!(Archive::open(rar("comment-hpw-password.rar")), Err(EngineError::PasswordRequired)));
    let opts = OpenOptions { password: Some("password".into()), ..Default::default() };
    let mut a = Archive::open_with(rar("comment-hpw-password.rar"), &opts).unwrap();
    assert!(!a.entries().is_empty());
    let tmp = TempDir::new().unwrap();
    let r = extract(&mut a, tmp.path(), &());
    assert!(r.is_clean(), "{r:?}");
}

#[test]
fn truncated_tar_gz_keeps_what_was_readable() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("cut.tar.gz");
    // Gzip the tar, then cut off the last third.
    gen_fixtures::tar(&path, Pack::Gzip).unwrap();
    let bytes = fs::read(&path).unwrap();
    fs::write(&path, &bytes[..bytes.len() * 2 / 3]).unwrap();

    let mut a = Archive::open(&path).unwrap();
    assert!(a.summary().recovered, "flagged as damaged");
    let dest = tmp.path().join("out");
    let r = extract(&mut a, &dest, &());
    assert!(r.ok >= 1, "{r:?}");
    for (name, data) in gen_fixtures::multi_files() {
        if let Ok(got) = fs::read(dest.join(name)) {
            assert_eq!(got, data, "whatever was extracted is complete: {name}");
        }
    }
    assert!(!walk_has_part(&dest));
}

fn walk_has_part(dir: &Path) -> bool {
    fs::read_dir(dir).map_or(false, |rd| {
        rd.flatten().any(|e| {
            let p = e.path();
            p.to_string_lossy().ends_with(PART_SUFFIX) || (p.is_dir() && walk_has_part(&p))
        })
    })
}
