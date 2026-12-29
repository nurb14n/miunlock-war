//! Poller transaksi ShopeePay (QRIS statis) → match ke invoice → kredit.
//!
//! Bila token `B:` kedaluwarsa/belum diisi, admin diberi tahu **sekali**
//! lewat Telegram (bukan tiap siklus poll) sampai satu siklus berhasil
//! lagi — token yang mati harus diperbarui manual dari DevTools portal.

use std::sync::Arc;
use std::time::Duration;

use shopeepay::{Error as ShopeeError, ShopeePayClient, TransactionFilter};
use teloxide::prelude::*;
use teloxide::types::ChatId;

use crate::store::Db;

/// Interval polling transaksi.
pub const POLL_INTERVAL_MS: u64 = 15_000;
/// Jendela waktu (detik) yang dicari tiap poll.
pub const POLL_LOOKBACK_SECS: i64 = 120;

/// Penanda episode token mati: notifikasi hanya sekali sampai pulih.
#[derive(Debug, Default)]
pub struct TokenAlert {
    notified: bool,
}

impl TokenAlert {
    /// Kembalikan `true` bila admin perlu diberi tahu sekarang.
    pub fn on_session_dead(&mut self) -> bool {
        if self.notified {
            false
        } else {
            self.notified = true;
            true
        }
    }

    /// Polling berhasil: episode selesai, notifikasi berikutnya boleh lagi.
    pub fn on_success(&mut self) {
        self.notified = false;
    }
}

enum PollError {
    /// Token `B:` kosong/kedaluwarsa — admin perlu tahu.
    SessionDead(String),
    /// Error lain (jaringan, database) — cukup masuk log.
    Other(String),
}

/// Jalankan poller selamanya. Dipanggil dari `main` setelah state dibuat.
pub async fn run(db: Db, client: Arc<ShopeePayClient>, bot: Bot, admin_ids: Vec<i64>) {
    let mut alert = TokenAlert::default();
    loop {
        match poll_once(&db, &client).await {
            Ok(()) => alert.on_success(),
            Err(PollError::SessionDead(detail)) => {
                tracing::warn!("token ShopeePay tidak valid: {detail}");
                if alert.on_session_dead() {
                    notify_admins(&bot, &admin_ids, &detail).await;
                }
            }
            Err(PollError::Other(message)) => {
                tracing::warn!("shopeepay poller gagal: {message}");
            }
        }
        tokio::time::sleep(Duration::from_millis(POLL_INTERVAL_MS)).await;
    }
}

async fn notify_admins(bot: &Bot, admin_ids: &[i64], detail: &str) {
    if admin_ids.is_empty() {
        tracing::warn!(
            "token ShopeePay mati tetapi tidak ada admin terkonfigurasi untuk diberi tahu"
        );
        return;
    }
    let text = format!(
        "PERINGATAN: Token ShopeePay (B:) kemungkinan kedaluwarsa atau belum diisi.\n\n\
         Poller pembayaran QRIS berhenti mencocokkan transaksi sampai token diperbarui.\n\n\
         Perbarui SHOPEEPAY_TOKEN di /opt/miunlock-war/deploy/docker/miunlock-war.env \
         (ambil dari DevTools Partner Portal), lalu restart container:\n\
         docker restart miunlock-war\n\n\
         Detail: {detail}"
    );
    for admin_id in admin_ids {
        if let Err(error) = bot.send_message(ChatId(*admin_id), &text).await {
            tracing::warn!("gagal mengirim notifikasi token ke admin {admin_id}: {error}");
        }
    }
}

async fn poll_once(db: &Db, client: &ShopeePayClient) -> Result<(), PollError> {
    if !client.is_configured() {
        return Err(PollError::SessionDead(
            "SHOPEEPAY_TOKEN belum diisi di env".to_string(),
        ));
    }

    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(0))
        .unwrap_or(0);
    let end_time = now_ms / 1000;
    let start_time = end_time - POLL_LOOKBACK_SECS;

    let filter = TransactionFilter {
        start_time,
        end_time,
    };
    let (transactions, _cursor) = client
        .transactions(&filter, 20)
        .await
        .map_err(|e| match e {
            ShopeeError::SessionDead(code) => PollError::SessionDead(code),
            other => PollError::Other(other.to_string()),
        })?;

    for tx in transactions {
        if !tx.completed {
            continue;
        }
        if db.shopeepay_seen(&tx.transaction_id).await.unwrap_or(false) {
            continue;
        }
        // cari invoice pending dengan nominal ini
        let matched = db
            .invoice_by_amount(tx.amount_idr)
            .await
            .map_err(|e| PollError::Other(e.to_string()))?;
        db.mark_shopeepay_seen(
            &tx.transaction_id,
            tx.amount_idr,
            tx.create_time,
            matched.as_ref().map(|inv| inv.id),
        )
        .await
        .map_err(|e| PollError::Other(e.to_string()))?;
        if let Some(invoice) = matched {
            db.mark_invoice_paid(invoice.id, &tx.transaction_id)
                .await
                .map_err(|e| PollError::Other(e.to_string()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alert_notifies_once_until_next_success() {
        let mut alert = TokenAlert::default();
        assert!(alert.on_session_dead(), "pertama harus notifikasi");
        assert!(!alert.on_session_dead(), "episode sama tidak spam");
        assert!(!alert.on_session_dead());
        alert.on_success();
        assert!(
            alert.on_session_dead(),
            "episode baru setelah pulih harus notifikasi lagi"
        );
        assert!(!alert.on_session_dead());
    }
}
