//! Formats other than ZIP: 7z, RAR, TAR (plain or compressed) and single compressed files
//! (`notes.txt.gz`). Their libraries give entries in archive order rather than by index, so
//! extraction walks them in order through a [`SeqHandler`].

use crate::EngineError;
use crate::archive::{EntryMeta, decode_name, to_naive};
use crate::parts::MultiFile;
use chrono::{Local, NaiveDateTime, TimeZone};
use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};

// UnRAR's C++ code calls advapi32 (CryptGenRandom, RegOpenKeyExW, OpenProcessToken) but the
// unrar_sys crate doesn't link it, so Windows builds fail without this.
#[cfg(windows)]
#[link(name = "advapi32")]
unsafe extern "system" {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Codec {
    None,
    Gzip,
    Bzip2,
    Xz,
    Zstd,
}

impl Codec {
    fn from_magic(h: &[u8]) -> Option<Codec> {
        Some(match h {
            [0x1f, 0x8b, ..] => Codec::Gzip,
            [b'B', b'Z', b'h', ..] => Codec::Bzip2,
            [0xfd, b'7', b'z', b'X', b'Z', 0, ..] => Codec::Xz,
            [0x28, 0xb5, 0x2f, 0xfd, ..] => Codec::Zstd,
            _ => return None,
        })
    }

    fn decoder<'a>(self, r: impl Read + 'a) -> io::Result<Box<dyn Read + 'a>> {
        Ok(match self {
            Codec::None => Box::new(r),
            Codec::Gzip => Box::new(flate2::read::MultiGzDecoder::new(r)),
            Codec::Bzip2 => Box::new(bzip2::read::MultiBzDecoder::new(r)),
            Codec::Xz => Box::new(lzma_rust2::XzReader::new(r, true)),
            Codec::Zstd => Box::new(zstd::stream::read::Decoder::new(r)?),
        })
    }

    fn label(self) -> &'static str {
        match self {
            Codec::None => "",
            Codec::Gzip => "gzip",
            Codec::Bzip2 => "bzip2",
            Codec::Xz => "xz",
            Codec::Zstd => "zstd",
        }
    }

    /// File-name suffixes a single compressed file usually has.
    fn suffixes(self) -> &'static [&'static str] {
        match self {
            Codec::None => &[],
            Codec::Gzip => &[".gz", ".gzip"],
            Codec::Bzip2 => &[".bz2", ".bzip2"],
            Codec::Xz => &[".xz"],
            Codec::Zstd => &[".zst", ".zstd"],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Zip,
    SevenZ,
    Rar,
    Tar(Codec),
    /// One compressed file, not an archive: `notes.txt.gz`.
    Single(Codec),
}

impl Kind {
    pub fn label(self) -> String {
        match self {
            Kind::Zip => "ZIP".into(),
            Kind::SevenZ => "7z".into(),
            Kind::Rar => "RAR".into(),
            Kind::Tar(Codec::None) => "TAR".into(),
            Kind::Tar(c) => format!("TAR + {}", c.label()),
            Kind::Single(c) => c.label().into(),
        }
    }

    /// Whether entry data may need a password that must be known before reading starts.
    pub fn needs_upfront_password(self) -> bool {
        matches!(self, Kind::SevenZ | Kind::Rar)
    }
}

/// Decide the format from the file's first bytes, not its name.
pub(crate) fn detect(parts: &[PathBuf]) -> io::Result<Kind> {
    let mut head = Vec::with_capacity(512);
    MultiFile::open(parts)?.take(512).read_to_end(&mut head)?;
    if head.starts_with(b"7z\xBC\xAF\x27\x1C") {
        return Ok(Kind::SevenZ);
    }
    if head.starts_with(b"Rar!\x1A\x07") {
        return Ok(Kind::Rar);
    }
    if let Some(codec) = Codec::from_magic(&head) {
        let mut inner = Vec::with_capacity(512);
        let _ = codec.decoder(BufReader::new(MultiFile::open(parts)?))?.take(512).read_to_end(&mut inner);
        return Ok(if is_tar_header(&inner) { Kind::Tar(codec) } else { Kind::Single(codec) });
    }
    Ok(if is_tar_header(&head) { Kind::Tar(Codec::None) } else { Kind::Zip })
}

/// A 512-byte tar header: "ustar" magic, or (old v7 tars) a valid header checksum.
fn is_tar_header(b: &[u8]) -> bool {
    if b.len() < 512 {
        return false;
    }
    if &b[257..262] == b"ustar" {
        return true;
    }
    let stored = std::str::from_utf8(&b[148..156]).ok().map(|s| s.trim_matches(|c: char| c == '\0' || c == ' ')).and_then(|s| u32::from_str_radix(s, 8).ok());
    let sum: u32 = b[..512].iter().enumerate().map(|(i, &x)| if (148..156).contains(&i) { b' ' as u32 } else { x as u32 }).sum();
    stored == Some(sum) && b[..100].iter().any(|&c| c != 0)
}

/// What a non-ZIP archive needs to be read again.
pub(crate) struct Seq {
    pub kind: Kind,
    pub parts: Vec<PathBuf>,
    /// 7z index, kept so each run doesn't re-read (and re-decrypt) the header.
    sevenz: Option<sevenz_rust2::Archive>,
}

/// List the entries of a non-ZIP archive. `password` is needed up front only for archives
/// whose file list itself is encrypted. The bool is true when a damaged (e.g. truncated) tar or
/// compressed file could only be listed up to the damage.
pub(crate) fn open(
    kind: Kind,
    parts: Vec<PathBuf>,
    password: Option<&[u8]>,
    encoding: Option<&'static encoding_rs::Encoding>,
) -> Result<(Seq, Vec<EntryMeta>, bool), EngineError> {
    let mut sevenz = None;
    let mut damaged = false;
    let entries = match kind {
        Kind::SevenZ => {
            let mut r = BufReader::new(MultiFile::open(&parts)?);
            let archive = sevenz_rust2::Archive::read(&mut r, &sevenz_password(password)?).map_err(sevenz_err)?;
            let entries = archive
                .files
                .iter()
                .enumerate()
                .map(|(i, f)| EntryMeta {
                    index: i,
                    name: f.name.clone(),
                    is_dir: f.is_directory,
                    size: f.size,
                    compressed_size: f.compressed_size,
                    method: "7z".into(),
                    encrypted: archive.is_file_encrypted(i),
                    modified: f.has_last_modified_date.then(|| nt_to_naive(f.last_modified_date.into())).flatten(),
                    crc32: f.crc as u32,
                    skip_reason: f.is_anti_item.then(|| "Deletion marker (nothing to extract)".into()),
                })
                .collect();
            sevenz = Some(archive);
            entries
        }
        Kind::Rar => {
            let first = rar_first_part(&parts[0]);
            let listing = match password {
                Some(pw) => unrar::Archive::with_password(&first, pw).open_for_listing(),
                None => unrar::Archive::new(&first).open_for_listing(),
            }
            .map_err(rar_err)?;
            let mut entries = Vec::new();
            for h in listing {
                let h = h.map_err(rar_err)?;
                let dos = zip::DateTime::try_from_msdos((h.file_time >> 16) as u16, h.file_time as u16).ok();
                entries.push(EntryMeta {
                    index: entries.len(),
                    name: h.filename.to_string_lossy().replace('\\', "/"),
                    is_dir: h.is_directory(),
                    size: h.unpacked_size,
                    compressed_size: h.unpacked_size,
                    method: "RAR".into(),
                    encrypted: h.is_encrypted(),
                    modified: dos.and_then(to_naive),
                    crc32: h.file_crc,
                    skip_reason: None,
                });
            }
            entries
        }
        Kind::Tar(codec) => {
            let mut entries = Vec::new();
            let mut ar = tar::Archive::new(codec.decoder(BufReader::new(MultiFile::open(&parts)?))?);
            for e in ar.entries().map_err(EngineError::from_read)? {
                let Ok(e) = e else {
                    damaged = true;
                    break;
                };
                let Some(item) = tar_item(&e) else { continue };
                let h = e.header();
                let size = if item == TarItem::File { e.size() } else { 0 };
                entries.push(EntryMeta {
                    index: entries.len(),
                    name: decode_name(&e.path_bytes(), None, encoding),
                    is_dir: item == TarItem::Dir,
                    size,
                    // Tar has no per-file compressed size; using the plain size keeps the
                    // per-entry zip-bomb ratio from misfiring. The whole-archive check still works.
                    compressed_size: size,
                    method: Kind::Tar(codec).label(),
                    encrypted: false,
                    modified: h.mtime().ok().and_then(unix_to_naive),
                    crc32: 0,
                    skip_reason: (item == TarItem::Link).then(|| "Links are not extracted".into()),
                });
            }
            entries
        }
        Kind::Single(codec) => {
            // The size is only known by decompressing once.
            let mut r = codec.decoder(BufReader::new(MultiFile::open(&parts)?))?;
            let mut counter = Counter(0);
            damaged = io::copy(&mut r, &mut counter).is_err();
            let size = counter.0;
            let file_name = parts[0].file_name().unwrap_or_default().to_string_lossy();
            let lower = file_name.to_ascii_lowercase();
            let name = codec
                .suffixes()
                .iter()
                .find(|s| lower.ends_with(*s))
                .map(|s| file_name[..file_name.len() - s.len()].to_string())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| format!("{file_name}.out"));
            vec![EntryMeta {
                index: 0,
                name,
                is_dir: false,
                size,
                compressed_size: MultiFile::open(&parts)?.len(),
                method: codec.label().into(),
                encrypted: false,
                modified: None,
                crc32: 0,
                skip_reason: None,
            }]
        }
        Kind::Zip => unreachable!("ZIP is read by the zip crate"),
    };
    if damaged && entries.is_empty() {
        return Err(EngineError::Corrupt("nothing readable in this archive".into()));
    }
    Ok((Seq { kind, parts, sevenz }, entries, damaged))
}

/// Counts bytes written, for sizing a compressed file without keeping its data.
struct Counter(u64);

impl io::Write for Counter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0 += buf.len() as u64;
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TarItem {
    File,
    Dir,
    Link,
}

/// Which tar entries are listed. Metadata records (PAX, GNU long names) are handled by the
/// tar crate; devices and FIFOs are left out.
fn tar_item<R: Read>(e: &tar::Entry<R>) -> Option<TarItem> {
    let t = e.header().entry_type();
    if t.is_dir() {
        Some(TarItem::Dir)
    } else if t.is_file() || t.is_contiguous() || t.is_gnu_sparse() {
        Some(TarItem::File)
    } else if t.is_symlink() || t.is_hard_link() {
        Some(TarItem::Link)
    } else {
        None
    }
}

/// What to do with an entry, as decided by the handler.
pub(crate) enum Action {
    Skip,
    Read,
    Stop,
}

/// Receives entries in archive order during an extract, test or preview run.
pub(crate) trait SeqHandler {
    /// Decide what to do with entry `idx`.
    fn entry(&mut self, idx: usize) -> Result<Action, EngineError>;
    /// Consume the entry's data (stream formats).
    fn data(&mut self, idx: usize, data: &mut dyn Read) -> Result<(), EngineError>;
    /// RAR writes files itself: the path to write entry `idx` to, or `None` to only test it.
    fn rar_target(&mut self, idx: usize) -> Option<PathBuf>;
    /// Entry `idx` is finished: its data is complete and verified, or it failed.
    fn done(&mut self, idx: usize, result: Result<(), EngineError>);
}

impl Seq {
    /// Walk the entries in order. Per-entry failures go to `done`; an `Err` here means the
    /// walk itself could not go on (unreadable archive, or a handler error such as cancel).
    pub fn visit(&self, password: Option<&[u8]>, h: &mut dyn SeqHandler) -> Result<(), EngineError> {
        match self.kind {
            Kind::Tar(codec) => {
                let mut ar = tar::Archive::new(codec.decoder(BufReader::new(MultiFile::open(&self.parts)?))?);
                let mut idx = 0;
                for e in ar.entries().map_err(EngineError::from_read)? {
                    let mut e = e.map_err(EngineError::from_read)?;
                    if tar_item(&e).is_none() {
                        continue;
                    }
                    match h.entry(idx)? {
                        Action::Stop => break,
                        Action::Skip => {}
                        Action::Read => {
                            let r = h.data(idx, &mut e);
                            h.done(idx, r);
                        }
                    }
                    idx += 1;
                }
                Ok(())
            }
            Kind::Single(codec) => {
                if let Action::Read = h.entry(0)? {
                    let mut r = codec.decoder(BufReader::new(MultiFile::open(&self.parts)?))?;
                    let result = h.data(0, &mut r);
                    h.done(0, result);
                }
                Ok(())
            }
            Kind::SevenZ => self.visit_7z(password, h),
            Kind::Rar => self.visit_rar(password, h),
            Kind::Zip => unreachable!(),
        }
    }

    fn visit_7z(&self, password: Option<&[u8]>, h: &mut dyn SeqHandler) -> Result<(), EngineError> {
        let archive = self.sevenz.as_ref().expect("7z index");
        let source = BufReader::new(MultiFile::open(&self.parts)?);
        let mut reader = sevenz_rust2::ArchiveReader::from_archive(archive.clone(), source, sevenz_password(password)?);
        // The library checks an entry's CRC after the callback has read it, so an entry is only
        // reported done when the next one starts (or the walk ends).
        let mut pending: Option<usize> = None;
        let mut next = 0usize;
        let mut fatal = None;
        let walk = reader.for_each_entries_with_decision(|entry, data| {
            if let Some(p) = pending.take() {
                h.done(p, Ok(()));
            }
            let idx = (next..archive.files.len()).find(|&i| archive.files[i].name == entry.name).unwrap_or(next);
            next = idx + 1;
            let decision = match h.entry(idx) {
                Ok(Action::Skip) => sevenz_rust2::EntryDecision::Continue,
                Ok(Action::Stop) => sevenz_rust2::EntryDecision::Stop,
                Ok(Action::Read) => match h.data(idx, data) {
                    Ok(()) => {
                        pending = Some(idx);
                        sevenz_rust2::EntryDecision::Continue
                    }
                    Err(EngineError::Cancelled) => {
                        h.done(idx, Err(EngineError::Cancelled));
                        sevenz_rust2::EntryDecision::Stop
                    }
                    Err(e) => {
                        h.done(idx, Err(e));
                        sevenz_rust2::EntryDecision::Continue
                    }
                },
                Err(e) => {
                    fatal = Some(e);
                    sevenz_rust2::EntryDecision::Stop
                }
            };
            Ok(decision)
        });
        match (walk, pending) {
            (Ok(()), Some(p)) => h.done(p, Ok(())),
            (Err(e), Some(p)) => h.done(p, Err(sevenz_err(e))),
            (Err(e), None) if fatal.is_none() => return Err(sevenz_err(e)),
            _ => {}
        }
        fatal.map_or(Ok(()), Err)
    }

    fn visit_rar(&self, password: Option<&[u8]>, h: &mut dyn SeqHandler) -> Result<(), EngineError> {
        let first = rar_first_part(&self.parts[0]);
        let mut cursor = match password {
            Some(pw) => unrar::Archive::with_password(&first, pw).open_for_processing(),
            None => unrar::Archive::new(&first).open_for_processing(),
        }
        .map_err(rar_err)?;
        let mut idx = 0;
        while let Some(at_file) = cursor.read_header().map_err(rar_err)? {
            cursor = match h.entry(idx)? {
                Action::Stop => break,
                Action::Skip => at_file.skip().map_err(rar_err)?,
                Action::Read => {
                    let done = match h.rar_target(idx) {
                        Some(path) => at_file.extract_to(path),
                        None => at_file.test(),
                    };
                    match done {
                        Ok(next) => {
                            h.done(idx, Ok(()));
                            next
                        }
                        Err(e) => {
                            // UnRAR can't continue past a failed entry in the same session.
                            h.done(idx, Err(rar_err(e)));
                            return Ok(());
                        }
                    }
                }
            };
            idx += 1;
        }
        Ok(())
    }

    /// Up to `max` bytes from the start of entry `idx`.
    pub fn preview(&self, idx: usize, size: u64, max: usize, password: Option<&[u8]>) -> Result<Vec<u8>, EngineError> {
        if self.kind == Kind::Rar {
            // UnRAR only hands over whole files in memory, so cap by the full size.
            if size > max as u64 {
                return Err(EngineError::Unsupported("this file is too large to preview".into()));
            }
            return rar_read(&self.parts[0], idx, password);
        }
        struct Grab {
            idx: usize,
            max: usize,
            out: Option<Result<Vec<u8>, EngineError>>,
        }
        impl SeqHandler for Grab {
            fn entry(&mut self, idx: usize) -> Result<Action, EngineError> {
                Ok(if self.out.is_some() { Action::Stop } else if idx == self.idx { Action::Read } else { Action::Skip })
            }
            fn data(&mut self, _: usize, data: &mut dyn Read) -> Result<(), EngineError> {
                let mut v = Vec::new();
                let r = data.take(self.max as u64).read_to_end(&mut v).map(|_| v).map_err(EngineError::from_read);
                self.out = Some(r);
                Ok(())
            }
            fn rar_target(&mut self, _: usize) -> Option<PathBuf> {
                None
            }
            fn done(&mut self, _: usize, _: Result<(), EngineError>) {}
        }
        let mut g = Grab { idx, max, out: None };
        self.visit(password, &mut g)?;
        g.out.unwrap_or_else(|| Err(EngineError::Invalid(format!("no entry #{idx}"))))
    }

    /// Whether `password` decrypts entry `idx` (by test-decoding it).
    pub fn password_works(&self, idx: usize, password: &[u8]) -> bool {
        struct Probe {
            idx: usize,
            ok: Option<bool>,
        }
        impl SeqHandler for Probe {
            fn entry(&mut self, idx: usize) -> Result<Action, EngineError> {
                Ok(if self.ok.is_some() { Action::Stop } else if idx == self.idx { Action::Read } else { Action::Skip })
            }
            fn data(&mut self, _: usize, data: &mut dyn Read) -> Result<(), EngineError> {
                io::copy(data, &mut io::sink()).map(|_| ()).map_err(EngineError::from_read)
            }
            fn rar_target(&mut self, _: usize) -> Option<PathBuf> {
                None
            }
            fn done(&mut self, _: usize, result: Result<(), EngineError>) {
                self.ok = Some(result.is_ok());
            }
        }
        let mut p = Probe { idx, ok: None };
        let walked = self.visit(Some(password), &mut p);
        walked.is_ok() && p.ok == Some(true)
    }
}

fn rar_read(path: &Path, idx: usize, password: Option<&[u8]>) -> Result<Vec<u8>, EngineError> {
    let first = rar_first_part(path);
    let mut cursor = match password {
        Some(pw) => unrar::Archive::with_password(&first, pw).open_for_processing(),
        None => unrar::Archive::new(&first).open_for_processing(),
    }
    .map_err(rar_err)?;
    let mut i = 0;
    while let Some(at_file) = cursor.read_header().map_err(rar_err)? {
        if i == idx {
            return at_file.read().map(|(bytes, _)| bytes).map_err(rar_err);
        }
        cursor = at_file.skip().map_err(rar_err)?;
        i += 1;
    }
    Err(EngineError::Invalid(format!("no entry #{idx}")))
}

/// UnRAR must start from the first volume of a multi-part RAR.
fn rar_first_part(path: &Path) -> PathBuf {
    unrar::Archive::new(path).first_part_option().unwrap_or_else(|| path.to_path_buf())
}

fn sevenz_password(password: Option<&[u8]>) -> Result<sevenz_rust2::Password, EngineError> {
    match password {
        None => Ok(sevenz_rust2::Password::empty()),
        // 7z passwords are text (stored as UTF-16); ours arrive as UTF-8 bytes.
        Some(pw) => std::str::from_utf8(pw).map(sevenz_rust2::Password::from).map_err(|_| EngineError::InvalidPassword),
    }
}

fn sevenz_err(e: sevenz_rust2::Error) -> EngineError {
    use sevenz_rust2::Error as E;
    match e {
        E::PasswordRequired => EngineError::PasswordRequired,
        E::MaybeBadPassword(_) => EngineError::InvalidPassword,
        E::ChecksumVerificationFailed => EngineError::ChecksumMismatch,
        E::Io(e, _) => EngineError::from_read(e),
        E::FileOpen(e, _) => EngineError::Io(e),
        E::UnsupportedCompressionMethod(m) => EngineError::Unsupported(format!("7z method {m}")),
        other => EngineError::Invalid(other.to_string()),
    }
}

fn rar_err(e: unrar::error::UnrarError) -> EngineError {
    use unrar::error::Code;
    match e.code {
        Code::MissingPassword => EngineError::PasswordRequired,
        Code::BadPassword => EngineError::InvalidPassword,
        Code::BadData => EngineError::ChecksumMismatch,
        Code::EOpen => EngineError::Invalid("a part of this RAR archive is missing or can't be opened".into()),
        Code::ECreate | Code::EWrite | Code::EClose => EngineError::Io(io::Error::other(format!("{:?}", e.code))),
        Code::UnknownFormat | Code::BadArchive => EngineError::Invalid("not a RAR archive this app can read".into()),
        Code::ERead => EngineError::Corrupt("read error (truncated?)".into()),
        other => EngineError::Invalid(format!("RAR error {other:?}")),
    }
}

/// 7z times: 100 ns ticks since 1601, in UTC.
fn nt_to_naive(ticks: u64) -> Option<NaiveDateTime> {
    let secs = (ticks / 10_000_000).checked_sub(11_644_473_600)?;
    unix_to_naive(secs)
}

fn unix_to_naive(secs: u64) -> Option<NaiveDateTime> {
    Local.timestamp_opt(i64::try_from(secs).ok()?, 0).single().map(|t| t.naive_local())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_tar_headers() {
        let mut h = [0u8; 512];
        assert!(!is_tar_header(&h), "all zeros is the end marker, not a header");
        h[..5].copy_from_slice(b"a.txt");
        h[257..262].copy_from_slice(b"ustar");
        assert!(is_tar_header(&h));
        h[257..262].copy_from_slice(b"\0\0\0\0\0");
        let sum: u32 = h.iter().map(|&b| b as u32).sum::<u32>() + 8 * b' ' as u32;
        h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        assert!(is_tar_header(&h), "v7 tar with a valid checksum");
        h[0] = b'b';
        assert!(!is_tar_header(&h), "checksum no longer matches");
    }
}
