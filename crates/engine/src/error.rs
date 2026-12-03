use std::io;
use zip::result::ZipError;

/// Every engine error has a message fit to show a user as-is.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("File error: {0}")]
    Io(#[from] io::Error),
    #[error("Not a supported archive (ZIP, 7z, RAR, TAR), or it is damaged: {0}")]
    Invalid(String),
    #[error("Unsupported: {0}")]
    Unsupported(String),
    #[error("A password is required")]
    PasswordRequired,
    #[error("Wrong password")]
    InvalidPassword,
    #[error("Wrong password, or the data is corrupted")]
    WrongPasswordOrCorrupt,
    #[error("Checksum mismatch: the data is corrupted")]
    ChecksumMismatch,
    #[error("Data is damaged: {0}")]
    Corrupt(String),
    #[error("Blocked: unsafe path ({0})")]
    UnsafePath(&'static str),
    #[error("Cancelled")]
    Cancelled,
}

impl From<ZipError> for EngineError {
    fn from(e: ZipError) -> Self {
        match e {
            ZipError::Io(e) => Self::from_read(e),
            ZipError::InvalidArchive(m) => Self::Invalid(m.into_owned()),
            ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED) => Self::PasswordRequired,
            ZipError::UnsupportedArchive(m) => Self::Unsupported(m.to_string()),
            ZipError::InvalidPassword => Self::InvalidPassword,
            ZipError::CompressionMethodNotSupported(id) => {
                Self::Unsupported(format!("compression method {id}"))
            }
            other => Self::Invalid(other.to_string()),
        }
    }
}

impl EngineError {
    /// Classify an I/O error raised while *reading* archive data (not while writing to disk).
    pub(crate) fn from_read(e: io::Error) -> Self {
        let msg = e.to_string();
        if msg.contains("Invalid checksum") {
            Self::ChecksumMismatch
        } else if e.kind() == io::ErrorKind::UnexpectedEof {
            Self::Corrupt("unexpected end of archive (truncated?)".into())
        } else if e.kind() == io::ErrorKind::InvalidData || e.kind() == io::ErrorKind::Other {
            Self::Corrupt(msg)
        } else {
            Self::Io(e)
        }
    }
}
