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

fn extract(a: &mut Archive, req: ExtractRequest) -> Report {
    a.extract(&req, &quiet, &CancelToken::default(), &())
}

fn files_under(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push(p.strip_prefix(dir).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out.sort();
    out
}

// --- Damaged archives ---

#[test]
fn missing_central_directory_is_recovered_by_scanning() {
    let (tmp, path) = fixture(gen_fixtures::damaged_index);
    let mut a = Archive::open(&path).unwrap();
    assert!(a.summary().recovered);
    assert_eq!(a.entries().len(), 7, "{:?}", a.entries().iter().map(|e| &e.name).collect::<Vec<_>>());

    let dest = tmp.path().join("out");
    let r = extract(&mut a, ExtractRequest { dest: dest.clone(), ..Default::default() });
    assert!(r.is_clean(), "{r:?}");
    for (name, _, data) in gen_fixtures::small_files() {
        assert_eq!(fs::read(dest.join(name)).unwrap(), data, "{name}");
    }
}

#[test]
fn truncated_archive_extracts_what_survives() {
    let (tmp, path) = fixture(gen_fixtures::truncated);
    let mut a = Archive::open(&path).unwrap();
    assert!(a.summary().recovered);
    let n = a.entries().len();
    assert!(n >= 2, "found {n} entries");

    let dest = tmp.path().join("out");
    let r = extract(&mut a, ExtractRequest { dest: dest.clone(), ..Default::default() });
    assert_eq!(r.ok + r.failed.len() + r.skipped.len(), n, "{r:?}");
    assert!(r.ok >= 2, "the entries before the cut extract: {r:?}");
    assert!(!files_under(&dest).iter().any(|f| f.ends_with(PART_SUFFIX)));
    // Whatever was extracted is byte-for-byte right.
    for (name, _, data) in gen_fixtures::small_files() {
        if let Ok(got) = fs::read(dest.join(name)) {
            assert_eq!(got, data, "{name}");
        }
    }
}

#[test]
fn random_bytes_are_not_an_archive() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("noise.zip");
    fs::write(&path, (0..50_000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect::<Vec<_>>()).unwrap();
    let err = Archive::open(&path).err().expect("should not open");
    assert!(err.to_string().contains("ZIP"), "{err}");
}

// --- Filename encodings ---

#[test]
fn shift_jis_names_need_the_encoding_override() {
    let (tmp, path) = fixture(gen_fixtures::shift_jis);
    let names = |a: &Archive| a.entries().iter().map(|e| e.name.clone()).collect::<Vec<_>>();

    let default = Archive::open(&path).unwrap();
    assert_ne!(names(&default), gen_fixtures::SJIS_NAMES, "CP437 fallback garbles them");

    let opts = OpenOptions { encoding: Some("shift_jis".into()), ..Default::default() };
    let mut a = Archive::open_with(&path, &opts).unwrap();
    assert_eq!(names(&a), gen_fixtures::SJIS_NAMES);

    let dest = tmp.path().join("out");
    let r = extract(&mut a, ExtractRequest { dest: dest.clone(), ..Default::default() });
    assert!(r.is_clean(), "{r:?}");
    for name in gen_fixtures::SJIS_NAMES {
        assert_eq!(fs::read_to_string(dest.join(name)).unwrap(), *name);
    }
}

#[test]
fn unknown_encoding_is_a_clear_error() {
    let (_tmp, path) = fixture(gen_fixtures::small);
    let err = Archive::open_with(&path, &OpenOptions { encoding: Some("klingon".into()), ..Default::default() }).err().unwrap();
    assert!(err.to_string().contains("klingon"), "{err}");
}

// --- Zip bombs ---

#[test]
fn zip_bomb_needs_explicit_permission() {
    let (tmp, path) = fixture(gen_fixtures::bomb);
    let mut a = Archive::open(&path).unwrap();
    assert!(a.bomb_warning(None).is_some());

    let dest = tmp.path().join("out");
    let r = extract(&mut a, ExtractRequest { dest: dest.clone(), ..Default::default() });
    let warning = r.bomb_warning.expect("blocked");
    assert!(warning.contains("zip bomb"), "{warning}");
    assert_eq!(r.ok, 0);
    assert!(!dest.exists(), "nothing written");

    // The harmless file alone is fine.
    let readme = a.entries().iter().find(|e| e.name == "readme.txt").unwrap().index;
    assert!(a.bomb_warning(Some(&[readme])).is_none());
    let r = extract(&mut a, ExtractRequest { dest: dest.clone(), selection: Some(vec![readme]), ..Default::default() });
    assert!(r.is_clean(), "{r:?}");
}

#[test]
fn normal_archives_are_not_flagged() {
    let (_tmp, path) = fixture(gen_fixtures::small);
    assert!(Archive::open(&path).unwrap().bomb_warning(None).is_none());
}

// --- Windows file names ---

#[test]
fn names_windows_cannot_use_are_renamed_there() {
    let (tmp, path) = fixture(gen_fixtures::windows_unsafe);
    let dest = tmp.path().join("out");
    let r = extract(&mut Archive::open(&path).unwrap(), ExtractRequest { dest: dest.clone(), ..Default::default() });
    assert!(r.failed.is_empty() && r.skipped.is_empty(), "{r:?}");
    assert_eq!(r.ok, gen_fixtures::windows_names().len());

    let long = gen_fixtures::long_path_name();
    assert!(dest.join(&long).as_os_str().len() > 260);
    assert_eq!(fs::read(dest.join(&long)).unwrap(), b"data\n", "path over 260 characters");

    if cfg!(windows) {
        let renamed: Vec<_> = r.renamed.iter().map(|i| (i.name.as_str(), i.reason.replace('\\', "/"))).collect();
        assert_eq!(
            renamed,
            [
                ("CON.txt", "_CON.txt".to_string()),
                ("aux/inner.txt", "_aux/inner.txt".to_string()),
                ("what?.txt", "what_.txt".to_string()),
                ("trailing.", "trailing_".to_string()),
            ]
        );
        assert!(dest.join("_CON.txt").exists());
    } else {
        assert!(r.renamed.is_empty(), "{r:?}");
        assert!(dest.join("what?.txt").exists());
    }
}
