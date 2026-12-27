//! Error pada lapisan HTTP Mi Community.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("request gagal: {0}")]
    Http(#[from] reqwest::Error),

    #[error("status HTTP tidak diharapkan: {0}")]
    Status(reqwest::StatusCode),

    #[error("respons bukan JSON valid: {0}")]
    Json(#[from] serde_json::Error),
}

impl Error {
    /// Error koneksi sebelum request terkirim (connect/DNS/proxy), aman diulang.
    #[must_use]
    pub fn is_pre_send(&self) -> bool {
        match self {
            Self::Http(error) => error.is_connect(),
            Self::Status(_) | Self::Json(_) => false,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;
