use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;
use zipdec_engine::*;

fn quiet(_: &Progress) {}

fn extract_all(path: &Path, dest: &Path) -> Report {
    let req = ExtractRequest { dest: dest.into(), ..Default::default() };
    Archive::open(path).unwrap().extract(&req, &quiet, &CancelToken::default(), &())
}

fn check_small(dest: &Path) {
    for (name, _, data) in gen_fixtures::small_files() {
        assert_eq!(fs::read(dest.join(name)).unwrap(), data, "{name}");
    }
    assert!(dest.join("empty-dir").is_dir());
}

type Split = fn(&Path, &str, usize) -> zip::result::ZipResult<Vec<PathBuf>>;

#[test]
fn split_archives_open_from_any_part_and_extract() {
    for (kind, build) in [("concat", gen_fixtures::split_concat as Split), ("spanned", gen_fixtures::split_spanned)] {
        let tmp = TempDir::new().unwrap();
        let parts = build(tmp.path(), "photos", 400).unwrap();
        assert!(parts.len() >= 3, "{kind}: {parts:?}");

        for open_with in [parts.first().unwrap(), parts.last().unwrap()] {
            let a = Archive::open(open_with).unwrap();
            let s = a.summary();
            assert_eq!(s.parts, parts.len(), "{kind}");
            assert!(!s.recovered, "{kind}: a split archive is not a damaged one");
            assert_eq!((s.file_count, s.dir_count), (6, 1), "{kind}");
            assert_eq!(a.default_dest(), tmp.path().join("photos"), "{kind}");
        }

        let dest = tmp.path().join(format!("out-{kind}"));
        let r = extract_all(&parts[0], &dest);
        assert!(r.is_clean(), "{kind}: {r:?}");
        check_small(&dest);
    }
}

#[test]
fn a_missing_part_is_named_in_the_error() {
    for build in [gen_fixtures::split_concat as Split, gen_fixtures::split_spanned] {
        let tmp = TempDir::new().unwrap();
        let parts = build(tmp.path(), "a", 300).unwrap();
        fs::remove_file(&parts[1]).unwrap();
        let missing = parts[1].file_name().unwrap().to_string_lossy().into_owned();
        let err = Archive::open(&parts[0]).err().expect("should fail").to_string();
        assert!(err.contains(&missing), "{err}");
    }
}

#[test]
fn spanned_archive_without_its_last_part() {
    let tmp = TempDir::new().unwrap();
    let parts = gen_fixtures::split_spanned(tmp.path(), "a", 300).unwrap();
    fs::remove_file(parts.last().unwrap()).unwrap();
    let err = Archive::open(&parts[0]).err().expect("should fail").to_string();
    assert!(err.contains("a.zip"), "{err}");
}
