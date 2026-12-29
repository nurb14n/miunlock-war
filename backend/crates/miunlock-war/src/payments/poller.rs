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
use crate::store::shopeepay::ShopeePayInvoice;

/// Interval polling transaksi.
pub const POLL_INTERVAL_MS: u64 = 15_000;
/// Jendela waktu (detik) yang dicari tiap poll.
pub const POLL_LOOKBACK_SECS: i64 = 120;
/// Masa tenggang pencocokan pembayaran terlambat: pembayaran QRIS yang
/// masuk setelah invoice kedaluwarsa 30 menit tetapi dalam 24 jam
/// sesudahnya tetap dikreditkan otomatis. Lewat dari itu admin diberi
/// tahu untuk penanganan manual (uang sudah masuk ke merchant).
pub const LATE_PAYMENT_GRACE_MS: i64 = 24 * 60 * 60 * 1000;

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
        match poll_once(&db, &client, &bot, &admin_ids).await {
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

fn format_wib(epoch_ms: i64) -> String {
    // Waktu transaksi memakai GMT+7; format_gmt8(core) tinggal digeser 1 jam.
    miunlock_war_core::time::format_gmt8(epoch_ms - 3_600_000).replace("GMT+8", "GMT+7")
}

async fn notify_unmatched_late_payment(
    db: &Db,
    bot: &Bot,
    admin_ids: &[i64],
    tx: &shopeepay::ShopeePayTransaction,
    invoice: &ShopeePayInvoice,
) {
    if admin_ids.is_empty() {
        return;
    }
    let email = db
        .client_email(invoice.tg_user_id)
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    let text = format!(
        "PERINGATAN: Pembayaran QRIS terlambat tidak ter-credit otomatis.\n\n         Transaksi: {}\n         Nominal: Rp{}\n         Waktu transaksi: {}\n         Kemungkinan invoice: #{} (user {}, nominal Rp{}, status {})\n\n         Uang sudah masuk ke merchant. Periksa manual: creditkan ke klien          lewat /grantclient bila memang pembayaran invoice ini, atau abaikan          bila bukan order Miunlock War.",
        tx.transaction_id,
        tx.amount_idr,
        format_wib(tx.create_time * 1000),
        invoice.id,
        if email.is_empty() {
            format!("id {}", invoice.tg_user_id)
        } else {
            email
        },
        invoice.amount_idr,
        invoice.status,
    );
    for admin_id in admin_ids {
        if let Err(error) = bot.send_message(ChatId(*admin_id), &text).await {
            tracing::warn!(
                "gagal mengirim notifikasi pembayaran terlambat ke admin {admin_id}: {error}"
            );
        }
    }
}

async fn poll_once(
    db: &Db,
    client: &ShopeePayClient,
    bot: &Bot,
    admin_ids: &[i64],
) -> Result<(), PollError> {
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
        // Cari invoice pending dengan nominal ini: utamakan yang masih
        // aktif, lalu yang baru kedaluwarsa dalam masa tenggang.
        let active = db
            .invoice_by_amount(tx.amount_idr)
            .await
            .map_err(|e| PollError::Other(e.to_string()))?;
        let matched = match active {
            Some(invoice) => Some(invoice),
            None => db
                .invoice_by_amount_recently_expired(tx.amount_idr, now_ms - LATE_PAYMENT_GRACE_MS)
                .await
                .map_err(|e| PollError::Other(e.to_string()))?,
        };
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
        } else if let Ok(Some(historical)) = db.invoice_by_amount_any(tx.amount_idr).await {
            // Pembayaran terlambat di luar masa tenggang: uang sudah masuk
            // tetapi tidak ter-credit otomatis. Beri tahu admin sekali per
            // transaksi ini (dedup shopeepay_seen mencegah pengulangan).
            notify_unmatched_late_payment(db, bot, admin_ids, &tx, &historical).await;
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
