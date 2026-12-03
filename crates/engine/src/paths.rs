use crate::EngineError;
use std::borrow::Cow;
use std::path::{Path, PathBuf};

/// Turn an entry name into a relative path that cannot escape the destination (Zip Slip).
/// Both `/` and `\` count as separators, since archives made on Windows use either.
/// With `windows_safe`, each component is also made legal on Windows; the bool says whether
/// anything had to change.
pub(crate) fn safe_relative_path(name: &str, windows_safe: bool) -> Result<(PathBuf, bool), EngineError> {
    if name.contains('\0') {
        return Err(EngineError::UnsafePath("contains a NUL byte"));
    }
    if name.starts_with(['/', '\\']) {
        return Err(EngineError::UnsafePath("absolute path"));
    }
    let mut out = PathBuf::new();
    let mut changed = false;
    for (i, part) in name.split(['/', '\\']).enumerate() {
        match part {
            "" | "." => continue,
            ".." => return Err(EngineError::UnsafePath("contains '..'")),
            p if i == 0 && p.len() >= 2 && p.as_bytes()[1] == b':' => {
                return Err(EngineError::UnsafePath("drive letter"));
            }
            p if windows_safe => {
                let safe = windows_safe_component(p);
                changed |= matches!(safe, Cow::Owned(_));
                out.push(&*safe);
            }
            p => out.push(p),
        }
    }
    if out.as_os_str().is_empty() {
        return Err(EngineError::UnsafePath("empty name"));
    }
    Ok((out, changed))
}

const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3",
    "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Make one path component legal on Windows: replace `<>:"|?*` and control characters, and
/// trailing dots and spaces, with `_`; prefix reserved device names (`CON`, `nul.txt`, ...) with `_`.
pub(crate) fn windows_safe_component(c: &str) -> Cow<'_, str> {
    let mut s: String = c.chars().map(|ch| if ch < ' ' || "<>:\"|?*".contains(ch) { '_' } else { ch }).collect();
    let keep = s.trim_end_matches(['.', ' ']).len();
    if keep < s.len() {
        let tail = s.len() - keep;
        s.replace_range(keep.., &"_".repeat(tail));
    }
    let stem = s.split('.').next().unwrap_or("").trim_end();
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem)) {
        s.insert(0, '_');
    }
    if s == c { Cow::Borrowed(c) } else { Cow::Owned(s) }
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
            assert!(safe_relative_path(bad, false).is_err(), "{bad:?} should be blocked");
            assert!(safe_relative_path(bad, true).is_err(), "{bad:?} should be blocked (windows)");
        }
    }

    #[test]
    fn keeps_normal_paths() {
        assert_eq!(safe_relative_path("a/b/c.txt", true).unwrap(), (Path::new("a").join("b").join("c.txt"), false));
        assert_eq!(safe_relative_path("a\\b.txt", false).unwrap().0, Path::new("a").join("b.txt"));
        assert_eq!(safe_relative_path("./dir/", false).unwrap().0, Path::new("dir"));
    }

    #[test]
    fn windows_names() {
        for (input, expected) in [
            ("CON", "_CON"),
            ("con.txt", "_con.txt"),
            ("Lpt9.log", "_Lpt9.log"),
            ("NUL .txt", "_NUL .txt"),
            ("what?.txt", "what_.txt"),
            ("a<b>c:d\"e|f*g", "a_b_c_d_e_f_g"),
            ("tab\there", "tab_here"),
            ("trailing. ", "trailing__"),
            ("...", "___"),
            ("CONSOLE.txt", "CONSOLE.txt"),
            ("normal name.txt", "normal name.txt"),
        ] {
            assert_eq!(windows_safe_component(input), expected, "{input:?}");
        }
        let (p, changed) = safe_relative_path("dir/aux/file?.txt", true).unwrap();
        assert!(changed);
        assert_eq!(p, Path::new("dir").join("_aux").join("file_.txt"));
    }
}
