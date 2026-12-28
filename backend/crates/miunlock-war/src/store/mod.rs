//! Lapisan penyimpanan SQLite.
//!
//! Semua query memakai `sqlx` runtime (bukan makro yang butuh DATABASE_URL saat
//! build). Pragma koneksi (WAL, foreign key, busy timeout) diset di sini.

pub mod accounts;
pub mod ledger;
pub mod packages;
pub mod shopeepay;
pub mod users;
pub mod war_runs;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use thiserror::Error;

/// Pembungkus pool SQLite.
#[derive(Debug, Clone)]
pub struct Db {
    pool: SqlitePool,
}

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("database: {0}")]
    Database(#[from] sqlx::Error),

    #[error("migrasi database gagal: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),

    #[error("saldo credit tidak cukup")]
    InsufficientCredits,

    #[error("jumlah credit harus lebih dari 0")]
    InvalidAmount,

    #[error("label akun sudah dipakai")]
    DuplicateLabel,

    #[error("transisi status tidak valid: {from} -> {to}")]
    InvalidTransition { from: String, to: String },

    #[error("sesi: {0}")]
    Session(#[from] migate::Error),

    #[error("email sudah terdaftar")]
    EmailTaken,

    #[error("kunci idempotensi sudah dipakai dengan pemilik/nominal berbeda")]
    IdempotencyMismatch,
}

impl Db {
    /// Buka (atau buat) database file dan terapkan pragma koneksi.
    pub async fn connect(path: &str) -> Result<Self, sqlx::Error> {
        let options = connect_options().filename(path).create_if_missing(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(options)
            .await?;
        Ok(Self { pool })
    }

    /// Database in-memory untuk test; satu koneksi agar skema tetap terlihat.
    pub async fn connect_in_memory() -> Result<Self, sqlx::Error> {
        let options = connect_options().filename(":memory:");
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await?;
        Ok(Self { pool })
    }

    /// Jalankan migrasi yang tertanam di binary.
    pub async fn migrate(&self) -> Result<(), sqlx::migrate::MigrateError> {
        sqlx::migrate!("./migrations").run(&self.pool).await
    }

    pub(crate) fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// Transaksi `BEGIN IMMEDIATE`: ambil write-lock sejak awal.
    ///
    /// DEFERRED bawaan sqlx hanya mengambil snapshot baca; dua transaksi
    /// cek-lalu-tulis konkuren akan gagal dengan `SQLITE_BUSY_SNAPSHOT`
    /// yang tidak di-retry `busy_timeout`.
    pub(crate) async fn begin_immediate(
        &self,
    ) -> Result<sqlx::Transaction<'static, sqlx::Sqlite>, sqlx::Error> {
        self.pool.begin_with("BEGIN IMMEDIATE").await
    }
}

fn connect_options() -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(Duration::from_secs(5))
        .foreign_keys(true)
}

/// Waktu sekarang dalam epoch milidetik.
#[must_use]
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

pub(crate) fn is_unique_violation(error: &sqlx::Error) -> bool {
    matches!(error, sqlx::Error::Database(db) if db.is_unique_violation())
}

#[cfg(test)]
pub(crate) async fn test_db() -> Db {
    let db = Db::connect_in_memory().await.unwrap();
    db.migrate().await.unwrap();
    db
}

#[cfg(test)]
pub(crate) async fn test_user(db: &Db, tg_id: i64) -> i64 {
    db.upsert_user(tg_id, "tester").await.unwrap()
}
