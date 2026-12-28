//! Error types for the ShopeePay partner API client.

use thiserror::Error;

/// Error yang bisa terjadi saat berinteraksi dengan API ShopeePay Partner.
#[derive(Debug, Error)]
pub enum Error {
    #[error("transpor HTTP: {0}")]
    Http(#[from] reqwest::Error),

    #[error("respons bukan objek JSON")]
    InvalidJson,

    #[error("kode error {code}: {reason}")]
    ApiError { code: String, reason: String },

    #[error("sesi ShopeePay mati (kode {0}); perlu token baru")]
    SessionDead(String),

    #[error("cursor polling tidak maju; hasil dianggap tidak lengkap")]
    CursorStuck,
}

pub type Result<T> = std::result::Result<T, Error>;
