//! Split archives: finding all the parts, and reading them as one stream.

use crate::EngineError;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SplitKind {
    /// One ordinary file.
    Single,
    /// `name.zip.001`, `.002`, ...: a plain byte split; joined, it's a normal archive.
    Concat,
    /// `name.z01`, `.z02`, ..., `name.zip`: a spanned ZIP whose index uses per-part offsets.
    Spanned,
}

/// Every file of the archive `path` belongs to, in order. Opening any part finds the rest.
pub(crate) fn find_parts(path: &Path) -> Result<(SplitKind, Vec<PathBuf>), EngineError> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();

    // name.zip.001 (or any name.NNN)
    if ext.len() == 3 && ext.bytes().all(|b| b.is_ascii_digit()) {
        let base = path.with_extension("");
        let parts = numbered(&base, |n| format!("{n:03}"), 1);
        check_contiguous(&parts, &base, |n| format!("{n:03}"))?;
        return match parts.len() {
            0 => Err(missing(&base, "001")),
            _ => Ok((SplitKind::Concat, parts)),
        };
    }

    // name.zip / name.z01..: spanned if name.z01 exists
    let spanned_part = ext.len() == 3 && ext.starts_with('z') && ext[1..].bytes().all(|b| b.is_ascii_digit());
    if ext == "zip" || spanned_part {
        let base = path.with_extension("");
        let mut parts = numbered(&base, |n| format!("z{n:02}"), 1);
        if !parts.is_empty() {
            check_contiguous(&parts, &base, |n| format!("z{n:02}"))?;
            let last = base.with_extension("zip");
            if !last.exists() {
                return Err(missing(&base, "zip"));
            }
            parts.push(last);
            return Ok((SplitKind::Spanned, parts));
        }
        if spanned_part {
            return Err(missing(&base, "z01"));
        }
    }
    Ok((SplitKind::Single, vec![path.to_path_buf()]))
}

/// base.<ext(1)>, base.<ext(2)>, ... while they exist.
fn numbered(base: &Path, ext: impl Fn(u32) -> String, from: u32) -> Vec<PathBuf> {
    (from..).map(|n| append_ext(base, &ext(n))).take_while(|p| p.exists()).collect()
}

/// A gap (part 3 missing but part 4 present) is an error, not a shorter archive.
fn check_contiguous(found: &[PathBuf], base: &Path, ext: impl Fn(u32) -> String) -> Result<(), EngineError> {
    let next = found.len() as u32 + 1;
    if append_ext(base, &ext(next + 1)).exists() {
        return Err(missing(base, &ext(next)));
    }
    Ok(())
}

fn append_ext(base: &Path, ext: &str) -> PathBuf {
    let mut s = base.as_os_str().to_owned();
    s.push(".");
    s.push(ext);
    PathBuf::from(s)
}

fn missing(base: &Path, ext: &str) -> EngineError {
    let name = append_ext(base, ext);
    EngineError::Invalid(format!(
        "this is a split archive and part \"{}\" is missing. Put all parts in the same folder.",
        name.file_name().unwrap_or_default().to_string_lossy()
    ))
}

/// Several files read and seeked as one.
pub(crate) struct MultiFile {
    files: Vec<File>,
    /// Start offset of each file in the joined stream, plus the total length at the end.
    starts: Vec<u64>,
    pos: u64,
}

impl MultiFile {
    pub fn open(paths: &[PathBuf]) -> io::Result<Self> {
        let mut files = Vec::with_capacity(paths.len());
        let mut starts = vec![0u64];
        for p in paths {
            let f = File::open(p)?;
            starts.push(starts.last().unwrap() + f.metadata()?.len());
            files.push(f);
        }
        Ok(Self { files, starts, pos: 0 })
    }

    pub fn len(&self) -> u64 {
        *self.starts.last().unwrap()
    }
}

impl Read for MultiFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len() || buf.is_empty() {
            return Ok(0);
        }
        // The part holding `pos`: the last start <= pos.
        let i = self.starts.partition_point(|&s| s <= self.pos) - 1;
        let in_part = self.pos - self.starts[i];
        let left = (self.starts[i + 1] - self.pos) as usize;
        let f = &mut self.files[i];
        f.seek(SeekFrom::Start(in_part))?;
        let want = buf.len().min(left);
        let n = f.read(&mut buf[..want])?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for MultiFile {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(d) => self.len().checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos = target.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "seek before start"))?;
        Ok(self.pos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multifile_reads_and_seeks_across_parts() {
        let dir = tempfile::tempdir().unwrap();
        let paths: Vec<_> = ["abc", "", "defg", "h"]
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let p = dir.path().join(format!("p{i}"));
                std::fs::write(&p, s).unwrap();
                p
            })
            .collect();
        let mut m = MultiFile::open(&paths).unwrap();
        let mut all = String::new();
        m.read_to_string(&mut all).unwrap();
        assert_eq!(all, "abcdefgh");
        m.seek(SeekFrom::Start(2)).unwrap();
        let mut two = [0u8; 2];
        m.read_exact(&mut two).unwrap();
        assert_eq!(&two, b"cd");
        assert_eq!(m.seek(SeekFrom::End(-1)).unwrap(), 7);
        assert!(m.seek(SeekFrom::Current(-100)).is_err());
    }

    #[test]
    fn finds_parts_from_any_of_them() {
        let dir = tempfile::tempdir().unwrap();
        let touch = |n: &str| std::fs::write(dir.path().join(n), b"x").unwrap();
        for n in ["a.z01", "a.z02", "a.zip", "b.zip.001", "b.zip.002", "c.zip"] {
            touch(n);
        }
        let names = |p: &str| {
            let (kind, parts) = find_parts(&dir.path().join(p)).unwrap();
            (kind, parts.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>())
        };
        let spanned = (SplitKind::Spanned, vec!["a.z01".to_string(), "a.z02".into(), "a.zip".into()]);
        assert_eq!(names("a.zip"), spanned);
        assert_eq!(names("a.z02"), spanned);
        assert_eq!(names("b.zip.002"), (SplitKind::Concat, vec!["b.zip.001".into(), "b.zip.002".into()]));
        assert_eq!(names("c.zip"), (SplitKind::Single, vec!["c.zip".into()]));

        touch("d.z01");
        touch("d.z03");
        touch("d.zip");
        let err = find_parts(&dir.path().join("d.zip")).unwrap_err().to_string();
        assert!(err.contains("d.z02"), "{err}");
        touch("e.z01");
        assert!(find_parts(&dir.path().join("e.z01")).unwrap_err().to_string().contains("e.zip"));
    }
}
