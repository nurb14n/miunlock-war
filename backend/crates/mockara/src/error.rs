//! Error client Mockara Gateway.

use thiserror::Error;

/// Error client Mockara Gateway.
#[derive(Debug, Error)]
pub enum Error {
    /// API key belum diisi (kredensial tidak lengkap).
    #[error("mockara API key belum diisi")]
    Unconfigured,
    /// Request ke gateway gagal (jaringan/TLS).
    #[error("mockara request gagal: {0}")]
    Request(#[from] reqwest::Error),
    /// Respons gateway bukan JSON yang bisa diparse.
    #[error("mockara response bukan JSON: {0}")]
    InvalidJson(#[from] serde_json::Error),
    /// Gateway menjawab dengan status error (mis. order_id sudah dipakai
    /// dengan amount berbeda, project tidak aktif, dll).
    #[error("mockara HTTP {status}: {message}")]
    Http { status: u16, message: String },
}

pub type Result<T> = std::result::Result<T, Error>;
