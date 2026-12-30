//! Poller transaksi Mockara Gateway (QRIS dinamis dari Midtrans via proxy).
//!
//! Polling sinkron (`sync=true`) tiap 15 detik untuk setiap invoice yang
//! sudah punya `order_id`; settlement → invoice paid → kredit.

use std::sync::Arc;
use std::time::Duration;

use mockara::{MockaraClient, Transaction};
use teloxide::prelude::*;
use teloxide::types::ChatId;

use crate::store::Db;

/// Interval polling transaksi.
pub const POLL_INTERVAL_MS: u64 = 15_000;
/// Masa tenggang pencocokan pembayaran terlambat: pembayaran yang masuk
/// setelah invoice kedaluwarsa 30 menit tetapi dalam 24 jam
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
    /// Token API key kosong/kedaluwarsa — admin perlu tahu.
    SessionDead(String),
    /// Error lain (jaringan, database) — cukup masuk log.
    Other(String),
}

/// Jalankan poller selamanya. Dipanggil dari `main` setelah state dibuat.
pub async fn run(db: Db, client: Arc<MockaraClient>, bot: Bot, admin_ids: Vec<i64>) {
    let mut alert = TokenAlert::default();
    loop {
        match poll_once(&db, &client, &bot, &admin_ids).await {
            Ok(()) => alert.on_success(),
            Err(PollError::SessionDead(detail)) => {
                tracing::warn!("token Mockara Gateway tidak valid: {detail}");
                if alert.on_session_dead() {
                    notify_admins(&bot, &admin_ids, &detail).await;
                }
            }
            Err(PollError::Other(message)) => {
                tracing::warn!("mockara poller gagal: {message}");
            }
        }
        tokio::time::sleep(Duration::from_millis(POLL_INTERVAL_MS)).await;
    }
}

async fn notify_admins(bot: &Bot, admin_ids: &[i64], detail: &str) {
    if admin_ids.is_empty() {
        tracing::warn!(
            "token Mockara Gateway mati tetapi tidak ada admin terkonfigurasi untuk diberi tahu"
        );
        return;
    }
    let text = format!(
        "PERINGATAN: API key Mockara Gateway tidak valid.\n\n\
         Poller pembayaran QRIS berhenti mencocokkan transaksi sampai kredensial diperbarui.\n\n\
         Perbarui MOCKARA_API_KEY di /opt/miunlock-war/deploy/docker/miunlock-war.env \
         (ambil dari dashboard Mockara Gateway), lalu restart container:\n\
         docker restart miunlock-war\n\n\
         Detail: {detail}"
    );
    for admin_id in admin_ids {
        if let Err(error) = bot.send_message(ChatId(*admin_id), &text).await {
            tracing::warn!("gagal mengirim notifikasi token ke admin {admin_id}: {error}");
        }
    }
}

async fn notify_unmatched_late_payment(_db: &Db, bot: &Bot, admin_ids: &[i64], tx: &Transaction) {
    if admin_ids.is_empty() {
        return;
    }
    let text = format!(
        "PERINGATAN: Pembayaran QRIS dengan order {} tidak cocok invoice.\n\n\
         Transaksi: {}\n         Nominal: Rp{}\n         Status: {}\n\n\
         Uang sudah masuk ke merchant. Periksa manual: creditkan ke klien \
         lewat /grantclient bila memang pembayaran invoice ini, atau abaikan \
         bila bukan order Miunlock War.",
        tx.order_id, tx.transaction_id, tx.amount, tx.status,
    );
    for admin_id in admin_ids {
        if let Err(error) = bot.send_message(ChatId(*admin_id), &text).await {
            tracing::warn!("gagal mengirim notifikasi ke admin {admin_id}: {error}");
        }
    }
}

async fn poll_once(
    db: &Db,
    client: &MockaraClient,
    bot: &Bot,
    admin_ids: &[i64],
) -> Result<(), PollError> {
    if !client.is_configured() {
        return Err(PollError::SessionDead(
            "MOCKARA_API_KEY belum diisi".to_string(),
        ));
    }

    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(0))
        .unwrap_or(0);
    let invoices = db
        .pending_invoices_with_order()
        .await
        .map_err(|e| PollError::Other(e.to_string()))?;

    for invoice in invoices {
        // Masa tenggang: invoice kedaluwarsa lewat dari grace tidak
        // lagi dicocokkan (uang sudah masuk ke merchant).
        if invoice.expires_at_ms <= now_ms && now_ms - invoice.expires_at_ms > LATE_PAYMENT_GRACE_MS
        {
            continue;
        }
        let Some(order_id) = invoice.order_id.clone() else {
            continue;
        };

        let tx = match client.get_transaction(&order_id, true).await {
            Ok(tx) => tx,
            Err(error) => {
                tracing::warn!("mockara get_transaction gagal untuk order {order_id}: {error}");
                continue;
            }
        };
        if tx.status != "settlement" {
            continue;
        }
        if db.payment_seen(&tx.transaction_id).await.unwrap_or(false) {
            continue;
        }

        // Dedup: transaksi sudah diproses, dicatat sebagai seen.
        let matched = match db.payment_invoice_by_order_id(&order_id).await {
            Ok(Some(invoice)) => Some(invoice),
            Ok(None) => None,
            Err(error) => return Err(PollError::Other(error.to_string())),
        };
        db.mark_payment_seen(
            &tx.transaction_id,
            tx.amount,
            matched.as_ref().map(|inv| inv.id),
        )
        .await
        .map_err(|e| PollError::Other(e.to_string()))?;

        if let Some(invoice) = matched {
            if invoice.status == "pending" {
                db.mark_invoice_paid(invoice.id, &tx.transaction_id)
                    .await
                    .map_err(|e| PollError::Other(e.to_string()))?;
            }
        } else {
            notify_unmatched_late_payment(db, bot, admin_ids, &tx).await;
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
        assert!(!alert.on_session_dead());
        alert.on_success();
        assert!(
            alert.on_session_dead(),
            "episode baru setelah pulih harus notifikasi lagi"
        );
        assert!(!alert.on_session_dead());
    }
}
