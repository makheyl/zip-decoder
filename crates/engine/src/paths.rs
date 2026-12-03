use crate::EngineError;
use std::path::{Path, PathBuf};

/// Turn an entry name into a relative path that cannot escape the destination (Zip Slip).
/// Both `/` and `\` count as separators, since archives made on Windows use either.
pub(crate) fn safe_relative_path(name: &str) -> Result<PathBuf, EngineError> {
    if name.contains('\0') {
        return Err(EngineError::UnsafePath("contains a NUL byte"));
    }
    if name.starts_with(['/', '\\']) {
        return Err(EngineError::UnsafePath("absolute path"));
    }
    let mut out = PathBuf::new();
    for (i, part) in name.split(['/', '\\']).enumerate() {
        match part {
            "" | "." => continue,
            ".." => return Err(EngineError::UnsafePath("contains '..'")),
            p if i == 0 && p.len() >= 2 && p.as_bytes()[1] == b':' => {
                return Err(EngineError::UnsafePath("drive letter"));
            }
            p => out.push(p),
        }
    }
    if out.as_os_str().is_empty() {
        return Err(EngineError::UnsafePath("empty name"));
    }
    Ok(out)
}

/// `dir/name.ext` -> `dir/name (1).ext`, `dir/name (2).ext`, ... first one that doesn't exist.
pub(crate) fn unique_path(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy()));
    (1..)
        .map(|n| path.with_file_name(format!("{stem} ({n}){}", ext.as_deref().unwrap_or(""))))
        .find(|p| !p.exists())
        .expect("unbounded range")
}

/// `file.txt` -> `file.txt.zdpart`
pub(crate) fn part_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(crate::PART_SUFFIX);
    PathBuf::from(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_escapes() {
        for bad in ["../x", "a/../../x", "/etc/passwd", "\\win", "..\\x", "C:/x", "c:x", "", "./", "a\0b"] {
            assert!(safe_relative_path(bad).is_err(), "{bad:?} should be blocked");
        }
    }

    #[test]
    fn keeps_normal_paths() {
        assert_eq!(safe_relative_path("a/b/c.txt").unwrap(), Path::new("a").join("b").join("c.txt"));
        assert_eq!(safe_relative_path("a\\b.txt").unwrap(), Path::new("a").join("b.txt"));
        assert_eq!(safe_relative_path("./dir/").unwrap(), Path::new("dir"));
    }
}
