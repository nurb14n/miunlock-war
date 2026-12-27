//! Konfigurasi layanan.
//!
//! Nilai default adalah keputusan operasional yang sudah disepakati; file
//! contoh di `deploy/config.example.toml` harus selalu sama dengan default.

use std::path::Path;

use serde::Deserialize;
use thiserror::Error;

use miunlock_war_core::offset::OffsetPolicy;

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub limits: LimitsConfig,
    pub war: WarConfig,
    pub timing: TimingConfig,
    pub credits: CreditsConfig,
    pub payments: PaymentsConfig,
    pub notify: NotifyConfig,
    pub security: SecurityConfig,
    pub storage: StorageConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LimitsConfig {
    pub max_accounts_per_user: u32,
    pub max_accounts_per_instance: u32,
    pub max_concurrent_wars: u32,
    pub credits_per_account_per_war: u32,
}

impl Default for LimitsConfig {
    fn default() -> Self {
        Self {
            max_accounts_per_user: 3,
            max_accounts_per_instance: 3,
            max_concurrent_wars: 2,
            credits_per_account_per_war: 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WarConfig {
    pub stop_on_account_error: bool,
    pub max_post_attempts: u32,
    pub retry_delay_ms: u64,
    /// Jeda khusus setelah kode 5 ("coba lagi dalam satu menit").
    pub retry_in_a_minute_delay_ms: u64,
    pub warmup_secs: u64,
    pub calibrate_before_secs: u64,
}

impl Default for WarConfig {
    fn default() -> Self {
        Self {
            stop_on_account_error: true,
            max_post_attempts: 3,
            retry_delay_ms: 500,
            retry_in_a_minute_delay_ms: 60_000,
            warmup_secs: 10,
            calibrate_before_secs: 60,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TimingConfig {
    pub ntp_server: String,
    pub calibration_samples: u32,
    pub safety_margin_ms: i64,
    pub fallback_offset_ms: i64,
    pub offset_min_ms: i64,
    pub offset_max_ms: i64,
    pub offset_step_ms: i64,
}

impl Default for TimingConfig {
    fn default() -> Self {
        let policy = OffsetPolicy::default();
        Self {
            ntp_server: "ntp1.aliyun.com".to_string(),
            calibration_samples: 7,
            safety_margin_ms: 0,
            fallback_offset_ms: 0,
            offset_min_ms: policy.min_ms,
            offset_max_ms: policy.max_ms,
            offset_step_ms: policy.step_ms,
        }
    }
}

impl TimingConfig {
    #[must_use]
    pub fn offset_policy(&self) -> OffsetPolicy {
        OffsetPolicy {
            min_ms: self.offset_min_ms,
            max_ms: self.offset_max_ms,
            step_ms: self.offset_step_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CreditsConfig {
    pub refund_on_failure: bool,
    pub refund_on_unknown: UnknownRefundPolicy,
}

impl Default for CreditsConfig {
    fn default() -> Self {
        Self {
            refund_on_failure: true,
            refund_on_unknown: UnknownRefundPolicy::Reconcile,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UnknownRefundPolicy {
    /// Cek STATUS_URL dulu; refund hanya bila tidak menunjukkan sukses.
    #[default]
    Reconcile,
    /// Langsung refund tanpa rekonsiliasi.
    Refund,
    /// Tahan credit sampai admin memutuskan.
    Hold,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PaymentsConfig {
    pub provider: PaymentProvider,
    pub expiry_minutes: u32,
    /// Alamat bind webhook; publikasikan lewat reverse proxy.
    pub webhook_bind: String,
}

impl Default for PaymentsConfig {
    fn default() -> Self {
        Self {
            provider: PaymentProvider::Midtrans,
            expiry_minutes: 15,
            webhook_bind: "127.0.0.1:8081".to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PaymentProvider {
    #[default]
    Midtrans,
    Manual,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NotifyConfig {
    /// Tujuan notifikasi hasil war: `@username` channel atau id numerik.
    /// Kosong berarti notifikasi dimatikan.
    pub telegram_channel: String,
    /// `owner/repo` GitHub untuk pengumuman rilis APK; kosong = nonaktif.
    pub release_repo: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SecurityConfig {
    /// Legacy: dipertahankan agar config lama tetap valid. Bot hanya melayani admin.
    pub allowed_user_ids: Vec<i64>,
    /// Satu-satunya pengguna bot Telegram (admin).
    pub admin_user_ids: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StorageConfig {
    /// Direktori database SQLite dan file sesi.
    pub data_dir: String,
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            data_dir: "data".to_string(),
        }
    }
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("gagal membaca config: {0}")]
    Io(#[from] std::io::Error),

    #[error("config tidak valid: {0}")]
    Parse(#[from] toml::de::Error),
}

impl Config {
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        let raw = std::fs::read_to_string(path)?;
        Self::from_toml_str(&raw)
    }

    pub fn from_toml_str(raw: &str) -> Result<Self, ConfigError> {
        Ok(toml::from_str(raw)?)
    }

    #[must_use]
    pub fn offset_policy(&self) -> OffsetPolicy {
        self.timing.offset_policy()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = include_str!("../../../deploy/config.example.toml");

    #[test]
    fn defaults_match_agreed_values() {
        let config = Config::default();
        assert_eq!(config.limits.max_accounts_per_user, 3);
        assert_eq!(config.limits.max_accounts_per_instance, 3);
        assert_eq!(config.limits.max_concurrent_wars, 2);
        assert_eq!(config.limits.credits_per_account_per_war, 1);
        assert!(config.war.stop_on_account_error);
        assert_eq!(config.war.max_post_attempts, 3);
        assert_eq!(config.timing.offset_min_ms, -5000);
        assert_eq!(config.timing.offset_max_ms, 100);
        assert_eq!(config.timing.offset_step_ms, 5);
        assert!(config.credits.refund_on_failure);
        assert_eq!(config.payments.provider, PaymentProvider::Midtrans);
        assert!(config.security.allowed_user_ids.is_empty());
        assert!(config.security.admin_user_ids.is_empty());
        assert_eq!(config.storage.data_dir, "data");
    }

    #[test]
    fn example_file_parses_to_defaults() {
        assert_eq!(Config::from_toml_str(EXAMPLE).unwrap(), Config::default());
    }

    #[test]
    fn offset_policy_comes_from_timing() {
        assert_eq!(Config::default().offset_policy(), OffsetPolicy::default());
    }

    #[test]
    fn unknown_fields_are_rejected() {
        let error = Config::from_toml_str("[limits]\nunknown_key = 1\n").unwrap_err();
        assert!(error.to_string().contains("unknown_key"));
    }

    #[test]
    fn invalid_provider_is_rejected() {
        assert!(Config::from_toml_str("[payments]\nprovider = \"bitcredit\"\n").is_err());
    }

    #[test]
    fn partial_config_uses_defaults() {
        let config = Config::from_toml_str("[security]\nallowed_user_ids = [42]\n").unwrap();
        assert_eq!(config.security.allowed_user_ids, vec![42]);
        assert_eq!(config.limits, LimitsConfig::default());
    }
}
