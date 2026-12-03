use crate::EngineError;
use chrono::NaiveDateTime;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use zip::ZipArchive;

#[derive(Debug, Clone)]
pub struct EntryMeta {
    pub index: usize,
    /// Decoded name: UTF-8 if valid, otherwise CP437.
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub compressed_size: u64,
    pub method: String,
    pub encrypted: bool,
    /// As stored in the archive: local time, 2-second precision.
    pub modified: Option<NaiveDateTime>,
    pub crc32: u32,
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
}

pub struct Archive {
    pub(crate) path: PathBuf,
    pub(crate) zip: ZipArchive<BufReader<File>>,
    pub(crate) entries: Vec<EntryMeta>,
    summary: Summary,
}

impl Archive {
    /// Reads only the central directory; entry data is streamed later.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, EngineError> {
        let path = path.as_ref().to_path_buf();
        let file = File::open(&path)?;
        let archive_size = file.metadata()?.len();
        let zip = ZipArchive::new(BufReader::with_capacity(64 * 1024, file))?;

        let mut summary = Summary {
            archive_size,
            entry_count: zip.len(),
            comment: String::from_utf8_lossy(zip.comment()).into_owned(),
            ..Summary::default()
        };
        let mut entries = Vec::with_capacity(zip.len());
        for index in 0..zip.len() {
            let e = zip.by_index_data(index)?;
            let name = match e.name() {
                Ok(n) => n.into_owned(),
                Err(_) => String::from_utf8_lossy(e.name_raw()).into_owned(),
            };
            let meta = EntryMeta {
                index,
                is_dir: e.is_dir(),
                size: e.size(),
                compressed_size: e.compressed_size(),
                method: e.compression().to_string(),
                encrypted: e.encrypted(),
                modified: e.last_modified().and_then(to_naive),
                crc32: e.crc32(),
                name,
            };
            if meta.is_dir {
                summary.dir_count += 1;
            } else {
                summary.file_count += 1;
                summary.total_size += meta.size;
            }
            summary.compressed_size += meta.compressed_size;
            summary.encrypted_count += meta.encrypted as usize;
            entries.push(meta);
        }
        tracing::info!(path = %path.display(), entries = entries.len(), "opened archive");
        Ok(Self { path, zip, entries, summary })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// A folder next to the archive, named after it: `dir/photos.zip` -> `dir/photos`.
    pub fn default_dest(&self) -> PathBuf {
        self.path.with_extension("")
    }

    pub fn summary(&self) -> &Summary {
        &self.summary
    }

    pub fn entries(&self) -> &[EntryMeta] {
        &self.entries
    }
}

fn to_naive(d: zip::DateTime) -> Option<NaiveDateTime> {
    chrono::NaiveDate::from_ymd_opt(d.year().into(), d.month().into(), d.day().into())?
        .and_hms_opt(d.hour().into(), d.minute().into(), d.second().into())
}
