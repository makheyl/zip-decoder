use crate::EngineError;
use crate::formats::{self, Kind, Seq};
use crate::parts::{MultiFile, SplitKind, find_parts};
use chrono::NaiveDateTime;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use zip::ZipArchive;
use zip::read::{HasZipMetadata, read_zipfile_from_stream};

#[derive(Debug, Clone)]
pub struct EntryMeta {
    pub index: usize,
    /// Decoded name: UTF-8 if valid, otherwise the override encoding, otherwise CP437.
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub compressed_size: u64,
    pub method: String,
    pub encrypted: bool,
    /// As stored in the archive: local time, 2-second precision.
    pub modified: Option<NaiveDateTime>,
    pub crc32: u32,
    /// Listed but never extracted, with the reason (tar links, 7z deletion markers).
    pub skip_reason: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Summary {
    pub archive_size: u64,
    pub entry_count: usize,
    pub file_count: usize,
    pub dir_count: usize,
    pub total_size: u64,
    pub compressed_size: u64,
    pub encrypted_count: usize,
    pub comment: String,
    /// The central directory was missing or damaged; entries were found by scanning the file.
    pub recovered: bool,
    /// Number of files the archive is split into (1 for a normal archive).
    pub parts: usize,
    /// "ZIP", "7z", "RAR", "TAR", "TAR + gzip", "gzip", ...
    pub format: String,
}

#[derive(Debug, Clone, Default)]
pub struct OpenOptions {
    /// Encoding for names that aren't valid UTF-8, as a WHATWG label ("shift_jis", "gbk",
    /// "big5", "euc-kr", "windows-1251", ...). `None` means CP437, the ZIP default.
    pub encoding: Option<String>,
    /// For archives whose file list itself is encrypted (7z, RAR). Opening one without it fails
    /// with [`EngineError::PasswordRequired`]; it is also used for extraction.
    pub password: Option<String>,
}

/// Where entry data is read from.
pub(crate) enum Source {
    /// Normal archive: random access through the central directory.
    Index(ZipArchive<BufReader<MultiFile>>),
    /// Damaged archive: entries found by scanning for local headers; one offset per entry.
    Scan { file: BufReader<MultiFile>, offsets: Vec<u64> },
    /// 7z, RAR, TAR and single compressed files: read in archive order.
    Seq(Seq),
}

pub struct Archive {
    pub(crate) path: PathBuf,
    dest_base: PathBuf,
    pub(crate) source: Source,
    pub(crate) entries: Vec<EntryMeta>,
    summary: Summary,
    /// Password given when opening; the default for extraction.
    pub(crate) open_password: Option<Vec<u8>>,
}

/// Warn before extracting when the output would be at least this big...
const BOMB_MIN_SIZE: u64 = 1 << 30;
/// ...and this many times larger than the archive file (catches overlapping-entry bombs too)...
const BOMB_TOTAL_RATIO: u64 = 100;
/// ...or when one entry alone expands this much.
const BOMB_ENTRY_RATIO: u64 = 1000;

impl Archive {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, EngineError> {
        Self::open_with(path, &OpenOptions::default())
    }

    /// Reads only the central directory; entry data is streamed later. If the central directory
    /// is unreadable, falls back to scanning the file for entries.
    pub fn open_with(path: impl AsRef<Path>, opts: &OpenOptions) -> Result<Self, EngineError> {
        let path = path.as_ref().to_path_buf();
        let encoding = match &opts.encoding {
            Some(label) => Some(
                encoding_rs::Encoding::for_label(label.as_bytes())
                    .ok_or_else(|| EngineError::Unsupported(format!("unknown encoding '{label}'")))?,
            ),
            None => None,
        };
        let (kind, parts) = find_parts(&path)?;
        let reader = MultiFile::open(&parts)?;
        let archive_size = reader.len();
        let open_password = opts.password.as_ref().map(|p| p.as_bytes().to_vec());

        let format = formats::detect(&parts)?;
        if format != Kind::Zip {
            let parts_count = parts.len();
            let (seq, entries, damaged) = formats::open(format, parts, open_password.as_deref(), encoding)?;
            let summary = summarize(&entries, archive_size, String::new(), damaged, parts_count, format.label());
            tracing::info!(path = %path.display(), entries = entries.len(), format = %summary.format, "opened archive");
            // A single compressed file (`notes.txt.gz`) unpacks next to itself, as gunzip does.
            let dest = match format {
                Kind::Single(_) => path.parent().map(Path::to_path_buf).unwrap_or_default(),
                _ => dest_base(&path, kind),
            };
            return Ok(Self { dest_base: dest, path, source: Source::Seq(seq), entries, summary, open_password });
        }

        // A spanned archive's index stores per-part offsets, which the zip crate can't follow;
        // its local headers are contiguous across parts, so scan those instead.
        let indexed = match kind {
            SplitKind::Spanned => Err(EngineError::Unsupported("spanned archive".into())),
            _ => ZipArchive::new(BufReader::with_capacity(64 * 1024, reader)).map_err(EngineError::from),
        };
        let (source, entries, comment) = match indexed {
            Ok(zip) => {
                let mut entries = Vec::with_capacity(zip.len());
                for index in 0..zip.len() {
                    let e = zip.by_index_data(index)?;
                    let name = decode_name(e.name_raw(), e.name().ok().as_deref(), encoding);
                    entries.push(meta_from(index, name, &e));
                }
                let comment = String::from_utf8_lossy(zip.comment()).into_owned();
                (Source::Index(zip), entries, comment)
            }
            Err(err) => {
                if kind != SplitKind::Spanned {
                    tracing::warn!(path = %path.display(), %err, "central directory unreadable; scanning for entries");
                }
                let (offsets, entries) = scan(&parts, encoding)?;
                if entries.is_empty() {
                    return Err(err);
                }
                let file = BufReader::with_capacity(64 * 1024, MultiFile::open(&parts)?);
                (Source::Scan { file, offsets }, entries, String::new())
            }
        };

        let recovered = kind != SplitKind::Spanned && matches!(source, Source::Scan { .. });
        let summary = summarize(&entries, archive_size, comment, recovered, parts.len(), "ZIP".into());
        tracing::info!(path = %path.display(), entries = entries.len(), recovered = summary.recovered, "opened archive");
        Ok(Self { dest_base: dest_base(&path, kind), path, source, entries, summary, open_password })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// A folder next to the archive, named after it: `dir/photos.zip` -> `dir/photos`.
    pub fn default_dest(&self) -> PathBuf {
        self.dest_base.clone()
    }

    pub fn summary(&self) -> &Summary {
        &self.summary
    }

    pub fn entries(&self) -> &[EntryMeta] {
        &self.entries
    }

    /// A message if extracting `selection` (`None` = all) looks like a zip bomb.
    pub fn bomb_warning(&self, selection: Option<&[usize]>) -> Option<String> {
        let mut total: u64 = 0;
        let mut worst: Option<&EntryMeta> = None;
        let picked: Box<dyn Iterator<Item = &EntryMeta>> = match selection {
            Some(s) => Box::new(s.iter().filter_map(|&i| self.entries.get(i))),
            None => Box::new(self.entries.iter()),
        };
        for e in picked.filter(|e| !e.is_dir) {
            total = total.saturating_add(e.size);
            if e.size >= BOMB_MIN_SIZE && e.size / e.compressed_size.max(1) >= BOMB_ENTRY_RATIO {
                worst = Some(e);
            }
        }
        let archive = self.summary.archive_size.max(1);
        if total >= BOMB_MIN_SIZE && total / archive >= BOMB_TOTAL_RATIO {
            return Some(format!(
                "This archive is {} but would expand to {} ({}× larger). Archives like this are often zip bombs meant to fill your disk.",
                human(archive),
                human(total),
                total / archive
            ));
        }
        worst.map(|e| {
            format!(
                "\"{}\" is {} compressed but would expand to {} ({}× larger). Files like this are often zip bombs meant to fill your disk.",
                e.name,
                human(e.compressed_size),
                human(e.size),
                e.size / e.compressed_size.max(1)
            )
        })
    }
}

fn summarize(entries: &[EntryMeta], archive_size: u64, comment: String, recovered: bool, parts: usize, format: String) -> Summary {
    let mut s = Summary { archive_size, entry_count: entries.len(), comment, recovered, parts, format, ..Summary::default() };
    for e in entries {
        if e.is_dir {
            s.dir_count += 1;
        } else {
            s.file_count += 1;
            s.total_size += e.size;
        }
        s.compressed_size += e.compressed_size;
        s.encrypted_count += e.encrypted as usize;
    }
    s
}

/// Folder to extract into by default: next to the archive, named after it. `photos.zip.001`,
/// `photos.z01` and `photos.tar.gz` all give `photos`.
fn dest_base(path: &Path, kind: SplitKind) -> PathBuf {
    let mut p = path.with_extension("");
    if kind == SplitKind::Concat {
        p = p.with_extension("");
    }
    if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("tar")) {
        p = p.with_extension("");
    }
    p
}

fn meta_from(index: usize, name: String, e: &impl HasZipMetadata) -> EntryMeta {
    let d = e.get_metadata();
    EntryMeta {
        index,
        is_dir: name.ends_with('/') || name.ends_with('\\'),
        size: d.uncompressed_size,
        compressed_size: d.compressed_size,
        method: d.compression_method.to_string(),
        encrypted: d.flags.is_encrypted(),
        modified: d.last_modified_time.and_then(to_naive),
        crc32: d.crc32,
        name,
        skip_reason: None,
    }
}

/// UTF-8 names stay as they are; others use the override encoding, or the zip crate's CP437.
pub(crate) fn decode_name(raw: &[u8], zip_decoded: Option<&str>, encoding: Option<&'static encoding_rs::Encoding>) -> String {
    match (std::str::from_utf8(raw), encoding, zip_decoded) {
        (Ok(s), _, _) => s.to_owned(),
        (Err(_), Some(enc), _) => enc.decode_without_bom_handling(raw).0.into_owned(),
        (Err(_), None, Some(s)) => s.to_owned(),
        (Err(_), None, None) => String::from_utf8_lossy(raw).into_owned(),
    }
}

const LOCAL_HEADER: &[u8; 4] = b"PK\x03\x04";

/// Find entries in a damaged archive by looking for local file headers. Signatures that fall
/// inside an entry that was already read are ignored.
fn scan(parts: &[PathBuf], encoding: Option<&'static encoding_rs::Encoding>) -> Result<(Vec<u64>, Vec<EntryMeta>), EngineError> {
    let candidates = find_signatures(&mut BufReader::new(MultiFile::open(parts)?), LOCAL_HEADER)?;
    let mut file = BufReader::new(MultiFile::open(parts)?);
    let (mut offsets, mut entries) = (Vec::new(), Vec::new());
    let mut next_free = 0u64;
    for offset in candidates {
        if offset < next_free {
            continue;
        }
        file.seek(SeekFrom::Start(offset))?;
        let mut counting = Counting { inner: &mut file, pos: offset };
        let Ok(Some(entry)) = read_zipfile_from_stream(&mut counting) else { continue };
        let name = decode_name(entry.name_raw(), entry.name().ok().as_deref(), encoding);
        entries.push(meta_from(entries.len(), name, &entry));
        offsets.push(offset);
        drop(entry); // skips past the entry's data
        next_free = counting.pos;
    }
    Ok((offsets, entries))
}

/// Offsets of every occurrence of `sig` in the stream.
fn find_signatures(r: &mut impl Read, sig: &[u8]) -> io::Result<Vec<u64>> {
    let mut found = Vec::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut carry = 0usize; // bytes kept from the previous chunk so a signature can span chunks
    let mut base = 0u64; // file offset of buf[0]
    loop {
        let n = r.read(&mut buf[carry..])?;
        if n == 0 {
            return Ok(found);
        }
        let len = carry + n;
        for i in 0..len.saturating_sub(sig.len() - 1) {
            if &buf[i..i + sig.len()] == sig {
                found.push(base + i as u64);
            }
        }
        carry = (sig.len() - 1).min(len);
        buf.copy_within(len - carry..len, 0);
        base += (len - carry) as u64;
    }
}

struct Counting<R> {
    inner: R,
    pos: u64,
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.pos += n as u64;
        Ok(n)
    }
}

pub(crate) fn to_naive(d: zip::DateTime) -> Option<NaiveDateTime> {
    chrono::NaiveDate::from_ymd_opt(d.year().into(), d.month().into(), d.day().into())?
        .and_hms_opt(d.hour().into(), d.minute().into(), d.second().into())
}

fn human(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 { format!("{n} B") } else { format!("{v:.1} {}", UNITS[i]) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_signatures_across_chunk_boundaries() {
        let mut data = vec![0u8; (1 << 20) + 10];
        data[(1 << 20) - 2..(1 << 20) + 2].copy_from_slice(LOCAL_HEADER);
        data[..4].copy_from_slice(LOCAL_HEADER);
        assert_eq!(find_signatures(&mut &data[..], LOCAL_HEADER).unwrap(), [0, (1 << 20) - 2]);
    }

    #[test]
    fn decodes_shift_jis_only_when_not_utf8() {
        let sjis = encoding_rs::SHIFT_JIS;
        assert_eq!(decode_name("名前".as_bytes(), None, Some(sjis)), "名前");
        let (raw, _, _) = sjis.encode("ソフト.txt");
        assert_eq!(decode_name(&raw, Some("cp437 garbage"), Some(sjis)), "ソフト.txt");
        assert_eq!(decode_name(&raw, Some("cp437 garbage"), None), "cp437 garbage");
    }
}
