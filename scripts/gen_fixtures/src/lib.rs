//! Builds the test archives. Used by the engine tests and by the `gen_fixtures` binary.

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{AesMode, CompressionMethod, DateTime, ZipWriter};

pub const PASSWORD: &str = "s3cret";

/// 2020-01-02 03:04:06 local time (ZIP stores even seconds only).
pub fn fixed_time() -> DateTime {
    DateTime::from_date_and_time(2020, 1, 2, 3, 4, 6).unwrap()
}

fn opts() -> SimpleFileOptions {
    SimpleFileOptions::default().last_modified_time(fixed_time())
}

fn writer(path: &Path) -> io::Result<ZipWriter<BufWriter<File>>> {
    Ok(ZipWriter::new(BufWriter::new(File::create(path)?)))
}

/// Contents used by `small`: (name, method, bytes).
pub fn small_files() -> Vec<(&'static str, CompressionMethod, Vec<u8>)> {
    let text = b"Hello from Zip Decoder.\n".repeat(200);
    vec![
        ("stored.txt", CompressionMethod::Stored, b"stored, not compressed\n".to_vec()),
        ("deflate.txt", CompressionMethod::Deflated, text.clone()),
        ("nested/deeper/bzip2.txt", CompressionMethod::Bzip2, text.clone()),
        ("nested/zstd.txt", CompressionMethod::Zstd, text.clone()),
        ("nested/xz.txt", CompressionMethod::Xz, text),
        ("utf8-名前.txt", CompressionMethod::Deflated, "unicode name\n".as_bytes().to_vec()),
    ]
}

/// Mixed compression methods, nested folders and one empty folder.
pub fn small(path: &Path) -> zip::result::ZipResult<()> {
    let mut z = writer(path)?;
    z.add_directory("empty-dir/", opts())?;
    for (name, method, data) in small_files() {
        z.start_file(name, opts().compression_method(method))?;
        z.write_all(&data)?;
    }
    z.set_comment("small fixture")?;
    z.finish()?;
    Ok(())
}

/// `n` tiny stored files: more than 65,535 entries forces ZIP64.
pub fn many_entries(path: &Path, n: usize) -> zip::result::ZipResult<()> {
    let mut z = writer(path)?;
    let o = opts().compression_method(CompressionMethod::Stored);
    for i in 0..n {
        z.start_file(format!("d{:03}/f{i:06}.txt", i % 1000), o)?;
        z.write_all(b"x")?;
    }
    z.finish()?;
    Ok(())
}

/// One entry of `size` zero bytes, ZIP64 when over 4 GiB. Compresses to a few MB.
pub fn zip64_large(path: &Path, size: u64) -> zip::result::ZipResult<()> {
    let mut z = writer(path)?;
    let o = opts().compression_method(CompressionMethod::Deflated).compression_level(Some(1)).large_file(true);
    z.start_file("zeros.bin", o)?;
    let chunk = vec![0u8; 1 << 20];
    let mut left = size;
    while left > 0 {
        let n = left.min(chunk.len() as u64) as usize;
        z.write_all(&chunk[..n])?;
        left -= n as u64;
    }
    z.finish()?;
    Ok(())
}

pub const SECRET_TEXT: &[u8] = b"top secret contents\n";

pub fn aes(path: &Path) -> zip::result::ZipResult<()> {
    let mut z = writer(path)?;
    z.start_file("secret.txt", opts().with_aes_encryption(AesMode::Aes256, PASSWORD))?;
    z.write_all(SECRET_TEXT)?;
    z.finish()?;
    Ok(())
}

pub fn zipcrypto(path: &Path) -> zip::result::ZipResult<()> {
    zipcrypto_with(path, PASSWORD)
}

/// A ZipCrypto archive with a chosen password.
pub fn zipcrypto_with(path: &Path, password: &str) -> zip::result::ZipResult<()> {
    use zip::unstable::write::FileOptionsExt;
    let mut z = writer(path)?;
    let o = FileOptionsExt::with_deprecated_encryption(opts(), password.as_bytes())?;
    z.start_file("secret.txt", o)?;
    z.write_all(SECRET_TEXT)?;
    z.finish()?;
    Ok(())
}

/// Entries that try to escape the destination, plus one safe file.
pub const SLIP_NAMES: &[&str] = &["../evil.txt", "a/../../evil2.txt", "/abs-evil.txt", "..\\win-evil.txt", "C:/drive-evil.txt"];

pub fn zip_slip(path: &Path) -> zip::result::ZipResult<()> {
    let mut z = writer(path)?;
    for name in SLIP_NAMES {
        z.start_file_with_options(opts().name(name.as_bytes()))?;
        z.write_all(b"should never be written\n")?;
    }
    z.start_file("ok.txt", opts())?;
    z.write_all(b"fine\n")?;
    z.finish()?;
    Ok(())
}

/// Two stored files; one byte of `bad.txt`'s data is flipped so its CRC fails.
pub fn corrupt_crc(path: &Path) -> zip::result::ZipResult<()> {
    let o = opts().compression_method(CompressionMethod::Stored);
    let mut z = writer(path)?;
    z.start_file("good.txt", o)?;
    z.write_all(b"good data\n")?;
    z.start_file("bad.txt", o)?;
    z.write_all(b"CORRUPT-ME data\n")?;
    z.finish()?;
    let mut bytes = std::fs::read(path)?;
    let pos = bytes.windows(10).position(|w| w == b"CORRUPT-ME").expect("marker");
    bytes[pos] ^= 0xFF;
    std::fs::write(path, bytes)?;
    Ok(())
}

/// The `small` archive cut in half: the central directory is gone.
pub fn truncated(path: &Path) -> zip::result::ZipResult<()> {
    small(path)?;
    let bytes = std::fs::read(path)?;
    std::fs::write(path, &bytes[..bytes.len() / 2])?;
    Ok(())
}

/// Names stored as raw Shift_JIS bytes (no UTF-8 flag), as old Japanese Windows tools did.
/// `表` and `ソ` end in byte 0x5C, which CP437 reads as a backslash.
pub const SJIS_NAMES: &[&str] = &["日本語/ソフト.txt", "表.txt"];

pub fn shift_jis(path: &Path) -> zip::result::ZipResult<()> {
    let mut z = writer(path)?;
    for name in SJIS_NAMES {
        let (raw, _, _) = encoding_rs::SHIFT_JIS.encode(name);
        z.start_file_with_options(opts().name(&raw))?;
        z.write_all(name.as_bytes())?;
    }
    z.finish()?;
    Ok(())
}

pub const BOMB_SIZE: u64 = 1100 << 20;

/// A small readme plus `BOMB_SIZE` bytes of zeros that compress to about 1 MB.
pub fn bomb(path: &Path) -> zip::result::ZipResult<()> {
    let mut z = writer(path)?;
    z.start_file("readme.txt", opts())?;
    z.write_all(b"harmless\n")?;
    let o = opts().compression_method(CompressionMethod::Deflated).compression_level(Some(1));
    z.start_file("zeros.bin", o)?;
    let chunk = vec![0u8; 1 << 20];
    for _ in 0..(BOMB_SIZE >> 20) {
        z.write_all(&chunk)?;
    }
    z.finish()?;
    Ok(())
}

/// Long directory names: the file's path is over 300 characters.
pub fn long_path_name() -> String {
    let dir = "d".repeat(60);
    format!("{dir}1/{dir}2/{dir}3/{dir}4/{dir}5/file.txt")
}

/// Names that are legal on macOS/Linux but not on Windows, plus a very long path.
pub fn windows_names() -> Vec<String> {
    let mut v: Vec<String> = ["CON.txt", "aux/inner.txt", "what?.txt", "trailing.", "ok.txt"].map(String::from).into();
    v.push(long_path_name());
    v
}

pub fn windows_unsafe(path: &Path) -> zip::result::ZipResult<()> {
    let mut z = writer(path)?;
    for name in windows_names() {
        z.start_file(name, opts())?;
        z.write_all(b"data\n")?;
    }
    z.finish()?;
    Ok(())
}

/// The `small` archive with its end-of-central-directory record wiped: the index is gone but
/// all file data is intact.
pub fn damaged_index(path: &Path) -> zip::result::ZipResult<()> {
    small(path)?;
    let mut bytes = std::fs::read(path)?;
    let pos = bytes.windows(4).rposition(|w| w == b"PK\x05\x06").expect("EOCD");
    bytes[pos..pos + 4].copy_from_slice(b"XXXX");
    std::fs::write(path, bytes)?;
    Ok(())
}

fn small_bytes(dir: &Path) -> zip::result::ZipResult<Vec<u8>> {
    let tmp = dir.join(".small.tmp");
    small(&tmp)?;
    let bytes = std::fs::read(&tmp)?;
    std::fs::remove_file(&tmp)?;
    Ok(bytes)
}

/// `small` cut into raw pieces `name.zip.001`, `.002`, ... (as 7-Zip's "split to volumes" does).
/// Returns the paths of the parts.
pub fn split_concat(dir: &Path, name: &str, part_size: usize) -> zip::result::ZipResult<Vec<std::path::PathBuf>> {
    let bytes = small_bytes(dir)?;
    let mut parts = Vec::new();
    for (i, chunk) in bytes.chunks(part_size).enumerate() {
        let p = dir.join(format!("{name}.zip.{:03}", i + 1));
        std::fs::write(&p, chunk)?;
        parts.push(p);
    }
    Ok(parts)
}

/// `small` laid out like a spanned archive: `name.z01`, `name.z02`, ..., `name.zip`, starting with
/// the spanning signature, index offsets rewritten per part. The index is approximate (Info-ZIP
/// rejects it); it only has to look spanned, since the engine reads spanned archives by scanning.
/// Returns the paths of the parts.
pub fn split_spanned(dir: &Path, name: &str, part_size: usize) -> zip::result::ZipResult<Vec<std::path::PathBuf>> {
    let mut data = b"PK\x07\x08".to_vec();
    data.extend(small_bytes(dir)?);
    let u16_at = |d: &[u8], i: usize| u16::from_le_bytes([d[i], d[i + 1]]) as usize;
    let u32_at = |d: &[u8], i: usize| u32::from_le_bytes(d[i..i + 4].try_into().unwrap()) as u64;
    let eocd = data.windows(4).rposition(|w| w == b"PK\x05\x06").expect("EOCD");
    let cd = u32_at(&data, eocd + 16) as usize + 4;
    let entries = u16_at(&data, eocd + 10);
    let split_at = |abs: u64| ((abs / part_size as u64) as u16, (abs % part_size as u64) as u32);
    let mut at = cd;
    for _ in 0..entries {
        assert_eq!(&data[at..at + 4], b"PK\x01\x02");
        let (d, r) = split_at(u32_at(&data, at + 42) + 4);
        data[at + 34..at + 36].copy_from_slice(&d.to_le_bytes());
        data[at + 42..at + 46].copy_from_slice(&r.to_le_bytes());
        at += 46 + u16_at(&data, at + 28) + u16_at(&data, at + 30) + u16_at(&data, at + 32);
    }
    let last_disk = ((data.len() - 1) / part_size) as u16;
    let (cd_disk, cd_rel) = split_at(cd as u64);
    data[eocd + 4..eocd + 6].copy_from_slice(&last_disk.to_le_bytes());
    data[eocd + 6..eocd + 8].copy_from_slice(&cd_disk.to_le_bytes());
    data[eocd + 16..eocd + 20].copy_from_slice(&cd_rel.to_le_bytes());

    let chunks: Vec<_> = data.chunks(part_size).collect();
    let mut parts = Vec::new();
    for (i, chunk) in chunks.iter().enumerate() {
        let ext = if i + 1 == chunks.len() { "zip".to_string() } else { format!("z{:02}", i + 1) };
        let p = dir.join(format!("{name}.{ext}"));
        std::fs::write(&p, chunk)?;
        parts.push(p);
    }
    Ok(parts)
}

// --- Other formats -------------------------------------------------------------------------

/// Files used by the 7z and tar fixtures: (name, contents). Folders are implied by the names.
pub fn multi_files() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("docs/readme.txt", b"Hello from a non-ZIP archive.\n".repeat(50)),
        ("docs/nested/data.bin", (0..5000u32).map(|i| (i * 31 % 251) as u8).collect()),
        ("top.txt", b"top level\n".to_vec()),
    ]
}

/// 7z fixture variants.
#[derive(Clone, Copy)]
pub enum SevenZ {
    Plain,
    /// All files in one compression block.
    Solid,
    /// AES-256 encrypted content, file list visible.
    Encrypted,
    /// AES-256 encrypted content and file list.
    EncryptedHeader,
}

pub fn sevenz(path: &Path, variant: SevenZ) -> std::io::Result<()> {
    use sevenz_rust2::encoder_options::AesEncoderOptions;
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter, EncoderMethod, Password};
    let err = |e: sevenz_rust2::Error| std::io::Error::other(e.to_string());
    let mut w = ArchiveWriter::create(path).map_err(err)?;
    if matches!(variant, SevenZ::Encrypted | SevenZ::EncryptedHeader) {
        w.set_content_methods(vec![AesEncoderOptions::new(Password::from(PASSWORD)).into(), EncoderMethod::LZMA2.into()]);
    }
    w.set_encrypt_header(matches!(variant, SevenZ::EncryptedHeader));
    w.push_archive_entry::<&[u8]>(ArchiveEntry::new_directory("docs"), None).map_err(err)?;
    let files = multi_files();
    if let SevenZ::Solid = variant {
        let entries = files.iter().map(|(n, _)| ArchiveEntry::new_file(n)).collect();
        let readers = files.iter().map(|(_, d)| d.as_slice().into()).collect();
        w.push_archive_entries(entries, readers).map_err(err)?;
    } else {
        for (name, data) in &files {
            w.push_archive_entry(ArchiveEntry::new_file(name), Some(data.as_slice())).map_err(err)?;
        }
    }
    w.finish()?;
    Ok(())
}

/// Compression for tar and single-file fixtures.
#[derive(Clone, Copy, Debug)]
pub enum Pack {
    None,
    Gzip,
    Bzip2,
    Xz,
    Zstd,
}

fn packed(path: &Path, pack: Pack) -> std::io::Result<Box<dyn Write>> {
    let f = BufWriter::new(File::create(path)?);
    Ok(match pack {
        Pack::None => Box::new(f),
        Pack::Gzip => Box::new(flate2::write::GzEncoder::new(f, flate2::Compression::fast())),
        Pack::Bzip2 => Box::new(bzip2::write::BzEncoder::new(f, bzip2::Compression::fast())),
        Pack::Xz => Box::new(lzma_rust2::XzWriter::new(f, lzma_rust2::XzOptions::with_preset(1))?.auto_finish()),
        Pack::Zstd => Box::new(zstd::stream::write::Encoder::new(f, 1)?.auto_finish()),
    })
}

/// A tar of `multi_files()` (plus a folder entry and a symlink), compressed with `pack`.
pub fn tar(path: &Path, pack: Pack) -> std::io::Result<()> {
    let mut b = tar::Builder::new(packed(path, pack)?);
    let mtime = 1_577_934_246; // 2020-01-02 03:04:06 UTC
    let mut dir = tar::Header::new_gnu();
    dir.set_entry_type(tar::EntryType::Directory);
    dir.set_mode(0o755);
    dir.set_mtime(mtime);
    dir.set_size(0);
    b.append_data(&mut dir, "docs/", std::io::empty())?;
    for (name, data) in multi_files() {
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(0o644);
        h.set_mtime(mtime);
        b.append_data(&mut h, name, data.as_slice())?;
    }
    let mut link = tar::Header::new_gnu();
    link.set_entry_type(tar::EntryType::Symlink);
    link.set_size(0);
    link.set_mtime(mtime);
    b.append_link(&mut link, "link-to-top", "top.txt")?;
    b.into_inner()?.flush()
}

pub const SINGLE_TEXT: &[u8] = b"just one compressed file\n";

/// One compressed file (not an archive), e.g. `notes.txt.gz`.
pub fn single(path: &Path, pack: Pack) -> std::io::Result<()> {
    let mut w = packed(path, pack)?;
    w.write_all(SINGLE_TEXT)?;
    w.flush()
}

/// A short, guessable password, for testing recovery by brute force.
pub const SHORT_PASSWORD: &str = "42";

/// A ZipCrypto archive whose password is [`SHORT_PASSWORD`] (two digits).
pub fn short_zipcrypto(path: &Path) -> zip::result::ZipResult<()> {
    zipcrypto_with(path, SHORT_PASSWORD)
}

/// An AES-256 archive whose password is [`SHORT_PASSWORD`].
pub fn short_aes(path: &Path) -> zip::result::ZipResult<()> {
    let mut z = writer(path)?;
    z.start_file("secret.txt", opts().with_aes_encryption(AesMode::Aes256, SHORT_PASSWORD))?;
    z.write_all(SECRET_TEXT)?;
    z.finish()?;
    Ok(())
}
