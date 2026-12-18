//! Pure setup rules. The CLI and game adapters own their respective I/O.
mod model;
mod selection;
pub use model::*;
pub use selection::{Filter, Selection, select};

use sha2::{Digest, Sha256};

#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct Error {
    pub code: &'static str,
    pub message: String,
    pub exit: u8,
}

impl Error {
    pub fn new(code: &'static str, message: impl Into<String>, exit: u8) -> Self {
        Self {
            code,
            message: message.into(),
            exit,
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new("INVALID_MANIFEST", message, 2)
    }

    pub fn mismatch(file: &str) -> Self {
        Self::new(
            "HASH_MISMATCH",
            format!("{file} does not match the lock. Restore the original bytes."),
            5,
        )
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::new(
            "IO_ERROR",
            format!("Local file operation failed ({})", error.kind()),
            7,
        )
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Hash the compact, sorted list of portable paths and their exact file hashes.
pub fn release_digest(index: std::collections::BTreeMap<&str, String>) -> Result<String> {
    let pairs = index.into_iter().collect::<Vec<_>>();
    let canonical =
        serde_json::to_vec(&pairs).map_err(|_| Error::invalid("Invalid portable index"))?;
    Ok(format!("sha256:{}", sha256(&canonical)))
}
