use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};
use tempfile::TempDir;
use zipdec_engine::*;

fn quiet(_: &Progress) {}

fn fixture(build: impl FnOnce(&Path) -> zip::result::ZipResult<()>) -> (TempDir, PathBuf) {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("fixture.zip");
    build(&path).unwrap();
    (dir, path)
}

fn extract_to(archive: &mut Archive, dest: &Path, password: Option<&str>) -> Report {
    let req = ExtractRequest { dest: dest.into(), password: password.map(|p| p.as_bytes().to_vec()), ..Default::default() };
    archive.extract(&req, &quiet, &CancelToken::default(), &())
}

/// Every file under `dir`, relative, sorted.
fn walk(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            out.push(p.strip_prefix(dir).unwrap().to_string_lossy().replace('\\', "/"));
            if p.is_dir() {
                stack.push(p);
            }
        }
    }
    out.sort();
    out
}

#[test]
fn small_archive_lists_and_extracts_everything() {
    let (tmp, path) = fixture(gen_fixtures::small);
    let mut a = Archive::open(&path).unwrap();
    let s = a.summary().clone();
    assert_eq!((s.file_count, s.dir_count), (6, 1));
    assert_eq!(s.comment, "small fixture");
    assert!(a.entries().iter().any(|e| e.method == "Xz"), "{:?}", a.entries());

    let dest = tmp.path().join("out");
    let r = extract_to(&mut a, &dest, None);
    assert!(r.is_clean(), "{r:?}");
    for (name, _, data) in gen_fixtures::small_files() {
        assert_eq!(fs::read(dest.join(name)).unwrap(), data, "{name}");
    }
    assert!(dest.join("empty-dir").is_dir(), "empty directory preserved");

    let expected: SystemTime = chrono::NaiveDate::from_ymd_opt(2020, 1, 2).unwrap().and_hms_opt(3, 4, 6).unwrap()
        .and_local_timezone(chrono::Local).unwrap().into();
    for p in [dest.join("deflate.txt"), dest.join("empty-dir")] {
        assert_eq!(fs::metadata(&p).unwrap().modified().unwrap(), expected, "mtime of {}", p.display());
    }
    assert!(!walk(&dest).iter().any(|p| p.ends_with(PART_SUFFIX)));
}

#[test]
fn test_mode_verifies_without_writing() {
    let (_tmp, path) = fixture(gen_fixtures::small);
    let r = Archive::open(&path).unwrap().test(None, &quiet, &CancelToken::default(), &());
    assert!(r.is_clean(), "{r:?}");
    assert_eq!(r.ok, 7);
}

#[test]
fn hundred_thousand_entries_use_zip64_and_list_fast() {
    let (tmp, path) = fixture(|p| gen_fixtures::many_entries(p, 100_000));
    let t = Instant::now();
    let mut a = Archive::open(&path).unwrap();
    let listed = t.elapsed();
    assert_eq!(a.entries().len(), 100_000);
    eprintln!("opened 100k entries in {listed:?}");
    assert!(listed.as_secs_f64() < 3.0, "listing took {listed:?}");

    let r = extract_to(&mut a, &tmp.path().join("out"), None);
    assert!(r.is_clean(), "{:?}", &r.failed[..r.failed.len().min(3)]);
    assert_eq!(r.ok, 100_000);
}

#[test]
fn aes_and_zipcrypto_need_the_right_password() {
    for build in [gen_fixtures::aes as fn(&Path) -> _, gen_fixtures::zipcrypto] {
        let (tmp, path) = fixture(build);
        let mut a = Archive::open(&path).unwrap();
        assert_eq!(a.summary().encrypted_count, 1);

        let r = extract_to(&mut a, &tmp.path().join("none"), None);
        assert_eq!(r.skipped[0].reason, "A password is required");

        let r = extract_to(&mut a, &tmp.path().join("wrong"), Some("nope"));
        assert_eq!(r.skipped.len(), 1);
        assert!(r.skipped[0].reason.contains("password"), "{r:?}");
        assert!(walk(&tmp.path().join("wrong")).is_empty() || !tmp.path().join("wrong/secret.txt").exists());

        let dest = tmp.path().join("right");
        let r = extract_to(&mut a, &dest, Some(gen_fixtures::PASSWORD));
        assert!(r.is_clean(), "{r:?}");
        assert_eq!(fs::read(dest.join("secret.txt")).unwrap(), gen_fixtures::SECRET_TEXT);
    }
}

#[test]
fn zip_slip_entries_are_blocked() {
    let (tmp, path) = fixture(gen_fixtures::zip_slip);
    let dest = tmp.path().join("deep/out");
    let r = extract_to(&mut Archive::open(&path).unwrap(), &dest, None);
    assert_eq!(r.ok, 1);
    assert_eq!(r.skipped.len(), gen_fixtures::SLIP_NAMES.len(), "{r:?}");
    assert!(r.skipped.iter().all(|i| i.reason.starts_with("Blocked")));
    assert_eq!(walk(&dest), ["ok.txt"]);
    assert_eq!(walk(&tmp.path().join("deep")), ["out", "out/ok.txt"], "nothing written outside dest");
}

#[test]
fn crc_mismatch_is_reported_and_leaves_no_file() {
    let (tmp, path) = fixture(gen_fixtures::corrupt_crc);
    let dest = tmp.path().join("out");
    let r = extract_to(&mut Archive::open(&path).unwrap(), &dest, None);
    assert_eq!(r.ok, 1);
    assert_eq!(r.failed.len(), 1);
    assert_eq!(r.failed[0].name, "bad.txt");
    assert!(r.failed[0].reason.contains("Checksum"), "{r:?}");
    assert_eq!(walk(&dest), ["good.txt"]);
}

#[test]
fn truncated_archive_is_an_error_not_a_panic() {
    let (_tmp, path) = fixture(gen_fixtures::truncated);
    let err = Archive::open(&path).err().expect("truncated archive should not open (recovery is Phase 4)");
    assert!(err.to_string().contains("ZIP"), "{err}");
}

#[test]
fn cancel_stops_cleanly() {
    let (tmp, path) = fixture(|p| gen_fixtures::many_entries(p, 5_000));
    let cancel = CancelToken::default();
    let c = cancel.clone();
    let cancel_on_first = move |p: &Progress| {
        if p.entries_done > 0 {
            c.cancel();
        }
    };
    let dest = tmp.path().join("out");
    let req = ExtractRequest { dest: dest.clone(), ..Default::default() };
    let r = Archive::open(&path).unwrap().extract(&req, &cancel_on_first, &cancel, &());
    assert!(r.cancelled);
    assert!(r.ok < 5_000);
    assert!(!walk(&dest).iter().any(|p| p.ends_with(PART_SUFFIX)));
}

#[test]
fn selection_and_conflict_policies() {
    let (tmp, path) = fixture(gen_fixtures::small);
    let mut a = Archive::open(&path).unwrap();
    let idx = a.entries().iter().find(|e| e.name == "stored.txt").unwrap().index;
    let dest = tmp.path().join("out");
    let mut req = ExtractRequest { dest: dest.clone(), selection: Some(vec![idx]), ..Default::default() };

    assert_eq!(a.extract(&req, &quiet, &CancelToken::default(), &()).ok, 1);
    assert_eq!(walk(&dest), ["stored.txt"]);

    req.conflict = ConflictPolicy::Skip;
    let r = a.extract(&req, &quiet, &CancelToken::default(), &());
    assert_eq!((r.ok, r.skipped.len()), (0, 1));

    req.conflict = ConflictPolicy::Rename;
    a.extract(&req, &quiet, &CancelToken::default(), &());
    assert_eq!(walk(&dest), ["stored (1).txt", "stored.txt"]);
}

/// 4.5 GiB uncompressed. Slow; run with `cargo test --release -- --ignored`.
#[test]
#[ignore]
fn zip64_entry_over_4gib_streams() {
    let size = 4_608u64 << 20;
    let (_tmp, path) = fixture(|p| gen_fixtures::zip64_large(p, size));
    let mut a = Archive::open(&path).unwrap();
    assert_eq!(a.entries()[0].size, size);
    let r = a.test(None, &quiet, &CancelToken::default(), &());
    assert!(r.is_clean(), "{r:?}");
    assert_eq!(r.bytes, size);
}
