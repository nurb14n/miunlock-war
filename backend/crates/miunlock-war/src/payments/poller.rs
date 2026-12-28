//! Poller transaksi ShopeePay (QRIS statis) → match ke invoice → kredit.

use std::sync::Arc;
use std::time::Duration;

use shopeepay::{ShopeePayClient, TransactionFilter};

use crate::store::Db;

/// Interval polling transaksi.
pub const POLL_INTERVAL_MS: u64 = 15_000;
/// Jendela waktu (detik) yang dicari tiap poll.
pub const POLL_LOOKBACK_SECS: i64 = 120;

/// Jalankan poller selamanya. Dipanggil dari `main` setelah state dibuat.
pub async fn run(db: Db, client: Arc<ShopeePayClient>) {
    loop {
        if let Err(error) = poll_once(&db, &client).await {
            tracing::warn!("shopeepay poller gagal: {error:#}");
        }
        tokio::time::sleep(Duration::from_millis(POLL_INTERVAL_MS)).await;
    }
}

async fn poll_once(db: &Db, client: &ShopeePayClient) -> Result<(), anyhow::Error> {
    if !client.is_configured() {
        return Ok(());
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
        .map_err(|e| anyhow::anyhow!("{e}"))?;

    for tx in transactions {
        if !tx.completed {
            continue;
        }
        if db.shopeepay_seen(&tx.transaction_id).await.unwrap_or(false) {
            continue;
        }
        // cari invoice pending dengan nominal ini
        let matched = db.invoice_by_amount(tx.amount_idr).await?;
        db.mark_shopeepay_seen(
            &tx.transaction_id,
            tx.amount_idr,
            tx.create_time,
            matched.as_ref().map(|inv| inv.id),
        )
        .await?;
        if let Some(invoice) = matched {
            db.mark_invoice_paid(invoice.id, &tx.transaction_id).await?;
        }
    }
    Ok(())
}
