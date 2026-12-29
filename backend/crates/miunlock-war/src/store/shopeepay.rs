//! Invoice ShopeePay statis + matching transaksi polling.

use super::{Db, StoreError, now_ms};

/// Hasil matching satu transaksi ShopeePay terhadap invoice yang ada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchOutcome {
    /// Invoice ditemukan dan dikreditkan.
    Matched {
        invoice_id: i64,
        tg_user_id: i64,
        credits: i64,
        transaction_id: String,
    },
    /// Transaksi tidak cocok dengan invoice mana pun.
    NoMatch {
        transaction_id: String,
        amount_idr: i64,
    },
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ShopeePayInvoice {
    pub id: i64,
    pub tg_user_id: i64,
    pub package_id: i64,
    pub credits: i64,
    pub amount_idr: i64,
    pub status: String,
    pub expires_at_ms: i64,
    pub paid_at_ms: Option<i64>,
    pub transaction_id: Option<String>,
    pub created_at_ms: i64,
    pub payment_link: Option<String>,
    pub payment_link_deeplink: Option<String>,
    pub payment_link_expires_at_ms: Option<i64>,
}

impl Db {
    /// Buat invoice pending untuk user + paket. Nominal unik per user:
    /// `price + (tg_user_id % 900) + 1`.
    ///
    /// Hanya satu invoice pending per (user, paket); bila sudah ada,
    /// return yang lama (idempoten).
    pub async fn create_shopeepay_invoice(
        &self,
        tg_user_id: i64,
        package_id: i64,
        ttl_ms: i64,
    ) -> Result<ShopeePayInvoice, StoreError> {
        let package = self
            .package_by_id(package_id)
            .await?
            .ok_or(StoreError::InvalidAmount)?;

        let amount = package.price_idr + ((tg_user_id % 900) + 1);
        let now = now_ms();
        let expires_at = now + ttl_ms.max(60_000);

        // Cari invoice pending yang masih berlaku dulu. Bila harga paket
        // berubah sejak invoice lama dibuat, expire invoice lama dan buat
        // yang baru agar nominalnya selalu memakai harga terkini.
        if let Some(existing) = self
            .pending_shopeepay_invoice(tg_user_id, package_id)
            .await?
        {
            if existing.amount_idr == amount {
                return Ok(existing);
            }
            self.expire_shopeepay_invoice(existing.id).await?;
        }

        let result = sqlx::query(
            "INSERT INTO shopeepay_invoices
                (tg_user_id, package_id, credits, amount_idr, expires_at_ms,
                 created_at_ms, updated_at_ms)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(tg_user_id)
        .bind(package_id)
        .bind(package.credits)
        .bind(amount)
        .bind(expires_at)
        .bind(now)
        .bind(now)
        .execute(self.pool())
        .await?;

        let id = result.last_insert_rowid();
        self.shopeepay_invoice_by_id(id)
            .await?
            .ok_or(StoreError::InvalidAmount)
    }

    /// Invoice pending user untuk paket tertentu (masih dalam TTL).
    pub async fn pending_shopeepay_invoice(
        &self,
        tg_user_id: i64,
        package_id: i64,
    ) -> Result<Option<ShopeePayInvoice>, sqlx::Error> {
        sqlx::query_as::<_, ShopeePayInvoice>(
            "SELECT id, tg_user_id, package_id, credits, amount_idr, status,
                    expires_at_ms, paid_at_ms, transaction_id, created_at_ms, payment_link, payment_link_deeplink, payment_link_expires_at_ms
             FROM shopeepay_invoices
             WHERE tg_user_id = ? AND package_id = ? AND status = 'pending'
               AND expires_at_ms > ?
             ORDER BY id DESC LIMIT 1",
        )
        .bind(tg_user_id)
        .bind(package_id)
        .bind(now_ms())
        .fetch_optional(self.pool())
        .await
    }

    /// Daftar invoice pending user (masih dalam TTL).
    pub async fn pending_invoices_for_user(
        &self,
        tg_user_id: i64,
    ) -> Result<Vec<ShopeePayInvoice>, sqlx::Error> {
        sqlx::query_as::<_, ShopeePayInvoice>(
            "SELECT id, tg_user_id, package_id, credits, amount_idr, status,
                    expires_at_ms, paid_at_ms, transaction_id, created_at_ms, payment_link, payment_link_deeplink, payment_link_expires_at_ms
             FROM shopeepay_invoices
             WHERE tg_user_id = ? AND status = 'pending' AND expires_at_ms > ?
             ORDER BY id DESC",
        )
        .bind(tg_user_id)
        .bind(now_ms())
        .fetch_all(self.pool())
        .await
    }

    /// Daftar invoice yang sudah dibayar (untuk riwayat).
    pub async fn paid_invoices_for_user(
        &self,
        tg_user_id: i64,
        limit: i64,
    ) -> Result<Vec<ShopeePayInvoice>, sqlx::Error> {
        sqlx::query_as::<_, ShopeePayInvoice>(
            "SELECT id, tg_user_id, package_id, credits, amount_idr, status,
                    expires_at_ms, paid_at_ms, transaction_id, created_at_ms, payment_link, payment_link_deeplink, payment_link_expires_at_ms
             FROM shopeepay_invoices
             WHERE tg_user_id = ? AND status = 'paid'
             ORDER BY paid_at_ms DESC LIMIT ?",
        )
        .bind(tg_user_id)
        .bind(limit)
        .fetch_all(self.pool())
        .await
    }

    /// Cari invoice pending sesuai nominal (hasil polling transaksi).
    pub async fn invoice_by_amount(
        &self,
        amount_idr: i64,
    ) -> Result<Option<ShopeePayInvoice>, sqlx::Error> {
        sqlx::query_as::<_, ShopeePayInvoice>(
            "SELECT id, tg_user_id, package_id, credits, amount_idr, status,
                    expires_at_ms, paid_at_ms, transaction_id, created_at_ms, payment_link, payment_link_deeplink, payment_link_expires_at_ms
             FROM shopeepay_invoices
             WHERE amount_idr = ? AND status = 'pending' AND expires_at_ms > ?
             ORDER BY expires_at_ms ASC LIMIT 1",
        )
        .bind(amount_idr)
        .bind(now_ms())
        .fetch_optional(self.pool())
        .await
    }

    /// Invoice yang baru saja kedaluwarsa tapi masih dalam masa tenggang:
    /// pembayaran QRIS yang datang terlambat tetap bisa dicocokkan ke sini
    /// (QRIS lokal tidak punya kedaluwarsa tertanam seperti payment link).
    pub async fn invoice_by_amount_recently_expired(
        &self,
        amount_idr: i64,
        not_before_ms: i64,
    ) -> Result<Option<ShopeePayInvoice>, sqlx::Error> {
        sqlx::query_as::<_, ShopeePayInvoice>(
            "SELECT id, tg_user_id, package_id, credits, amount_idr, status,
                    expires_at_ms, paid_at_ms, transaction_id, created_at_ms, payment_link, payment_link_deeplink, payment_link_expires_at_ms
             FROM shopeepay_invoices
             WHERE amount_idr = ? AND status = 'pending' AND expires_at_ms <= ?
               AND expires_at_ms > ?
             ORDER BY expires_at_ms DESC LIMIT 1",
        )
        .bind(amount_idr)
        .bind(now_ms())
        .bind(not_before_ms)
        .fetch_optional(self.pool())
        .await
    }

    /// Invoice terbaru dengan nominal ini apa pun statusnya (petunjuk
    /// notifikasi pembayaran terlambat untuk penanganan manual admin).
    pub async fn invoice_by_amount_any(
        &self,
        amount_idr: i64,
    ) -> Result<Option<ShopeePayInvoice>, sqlx::Error> {
        sqlx::query_as::<_, ShopeePayInvoice>(
            "SELECT id, tg_user_id, package_id, credits, amount_idr, status,
                    expires_at_ms, paid_at_ms, transaction_id, created_at_ms, payment_link, payment_link_deeplink, payment_link_expires_at_ms
             FROM shopeepay_invoices
             WHERE amount_idr = ?
             ORDER BY id DESC LIMIT 1",
        )
        .bind(amount_idr)
        .fetch_optional(self.pool())
        .await
    }

    /// Tandai invoice sebagai paid dan kreditkan credit secara idempoten.
    pub async fn mark_invoice_paid(
        &self,
        invoice_id: i64,
        transaction_id: &str,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_immediate().await?;

        let invoice = sqlx::query_as::<_, ShopeePayInvoice>(
            "SELECT id, tg_user_id, package_id, credits, amount_idr, status,
                    expires_at_ms, paid_at_ms, transaction_id, created_at_ms, payment_link, payment_link_deeplink, payment_link_expires_at_ms
             FROM shopeepay_invoices WHERE id = ?",
        )
        .bind(invoice_id)
        .fetch_one(&mut *tx)
        .await?;

        if invoice.status != "pending" {
            tx.commit().await?;
            return Ok(());
        }

        let now = now_ms();
        sqlx::query(
            "UPDATE shopeepay_invoices
             SET status = 'paid', paid_at_ms = ?, transaction_id = ?, updated_at_ms = ?
             WHERE id = ?",
        )
        .bind(now)
        .bind(transaction_id)
        .bind(now)
        .bind(invoice_id)
        .execute(&mut *tx)
        .await?;

        let ledger_key = format!("shopeepay-invoice:{}", invoice.id);
        sqlx::query(
            "INSERT INTO credit_ledger
                (tg_user_id, delta, reason, ref, idempotency_key, created_at_ms)
             VALUES (?, ?, 'shopeepay', ?, ?, ?)
             ON CONFLICT(idempotency_key) DO NOTHING",
        )
        .bind(invoice.tg_user_id)
        .bind(invoice.credits)
        .bind(transaction_id)
        .bind(&ledger_key)
        .bind(now)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(())
    }

    /// Cek apakah transaksi sudah pernah diproses.
    pub async fn shopeepay_seen(&self, transaction_id: &str) -> Result<bool, sqlx::Error> {
        let row: Option<(i64,)> =
            sqlx::query_as("SELECT 1 FROM shopeepay_seen WHERE transaction_id = ?")
                .bind(transaction_id)
                .fetch_optional(self.pool())
                .await?;
        Ok(row.is_some())
    }

    /// Catat transaksi yang sudah diproses (dedup).
    pub async fn mark_shopeepay_seen(
        &self,
        transaction_id: &str,
        amount_idr: i64,
        create_time: i64,
        matched_invoice: Option<i64>,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO shopeepay_seen
                (transaction_id, amount_idr, create_time, matched_invoice, created_at_ms)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT(transaction_id) DO NOTHING",
        )
        .bind(transaction_id)
        .bind(amount_idr)
        .bind(create_time)
        .bind(matched_invoice)
        .bind(now_ms())
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Tandai invoice kedaluwarsa.
    pub async fn expire_shopeepay_invoice(&self, invoice_id: i64) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE shopeepay_invoices SET status = 'expired', updated_at_ms = ?
             WHERE id = ? AND status = 'pending'",
        )
        .bind(now_ms())
        .bind(invoice_id)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Simpan payment link (+ deeplink aplikasi) yang dibuat untuk invoice.
    pub async fn set_invoice_payment_link(
        &self,
        invoice_id: i64,
        link: &str,
        deeplink: Option<&str>,
        expires_at_ms: i64,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE shopeepay_invoices
             SET payment_link = ?, payment_link_deeplink = ?, payment_link_expires_at_ms = ?,
                 updated_at_ms = ?
             WHERE id = ? AND status = 'pending'",
        )
        .bind(link)
        .bind(deeplink)
        .bind(expires_at_ms)
        .bind(now_ms())
        .bind(invoice_id)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Ambil invoice per id.
    pub async fn shopeepay_invoice_by_id(
        &self,
        id: i64,
    ) -> Result<Option<ShopeePayInvoice>, sqlx::Error> {
        sqlx::query_as::<_, ShopeePayInvoice>(
            "SELECT id, tg_user_id, package_id, credits, amount_idr, status,
                    expires_at_ms, paid_at_ms, transaction_id, created_at_ms, payment_link, payment_link_deeplink, payment_link_expires_at_ms
             FROM shopeepay_invoices WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(self.pool())
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::super::{test_db, test_user};
    use super::*;
    use crate::store::packages::CreditPackage;

    async fn package(db: &Db) -> CreditPackage {
        let id = db
            .add_credit_package("10 credit", 10, 10_000)
            .await
            .unwrap();
        db.package_by_id(id).await.unwrap().unwrap()
    }

    #[tokio::test]
    async fn create_invoice_uses_unique_amount_per_user() {
        let db = test_db().await;
        let user = test_user(&db, 42).await;
        let pkg = package(&db).await;

        // user: 10000 + (user_id % 900) + 1
        let expected = 10_000 + (user % 900) + 1;
        let inv = db
            .create_shopeepay_invoice(user, pkg.id, 24 * 60 * 60 * 1000)
            .await
            .unwrap();
        assert_eq!(inv.amount_idr, expected);

        // idempoten: tidak buat invoice baru
        let again = db
            .create_shopeepay_invoice(user, pkg.id, 24 * 60 * 60 * 1000)
            .await
            .unwrap();
        assert_eq!(again.id, inv.id);

        // invoice lain (paket beda) punya nominal berbeda
        let pkg2 = db.add_credit_package("5 credit", 5, 20_000).await.unwrap();
        let inv2 = db
            .create_shopeepay_invoice(user, pkg2, 24 * 60 * 60 * 1000)
            .await
            .unwrap();
        assert_ne!(inv.amount_idr, inv2.amount_idr);
    }

    #[tokio::test]
    async fn price_change_replaces_pending_invoice() {
        let db = test_db().await;
        let user = test_user(&db, 42).await;
        let pkg = package(&db).await;
        let first = db
            .create_shopeepay_invoice(user, pkg.id, 24 * 60 * 60 * 1000)
            .await
            .unwrap();

        // Harga berubah: invoice pending lama di-expire, invoice baru dibuat.
        db.set_package_price(pkg.id, 30_000).await.unwrap();
        let second = db
            .create_shopeepay_invoice(user, pkg.id, 24 * 60 * 60 * 1000)
            .await
            .unwrap();
        assert_ne!(second.id, first.id);
        assert_eq!(second.amount_idr, 30_000 + (user % 900) + 1);
        let stored_first = db.shopeepay_invoice_by_id(first.id).await.unwrap().unwrap();
        assert_eq!(stored_first.status, "expired");

        // Tanpa perubahan harga, invoice yang sama dikembalikan.
        let again = db
            .create_shopeepay_invoice(user, pkg.id, 24 * 60 * 60 * 1000)
            .await
            .unwrap();
        assert_eq!(again.id, second.id);
    }

    #[tokio::test]
    async fn matched_transaction_marks_invoice_paid_and_grants_credit() {
        let db = test_db().await;
        let user = test_user(&db, 42).await;
        let pkg = package(&db).await;
        let inv = db
            .create_shopeepay_invoice(user, pkg.id, 24 * 60 * 60 * 1000)
            .await
            .unwrap();

        // transaksi dengan nominal yang sama
        let seen_before = db.shopeepay_seen("tx-1").await.unwrap();
        assert!(!seen_before);

        // invoice_by_amount menemukan invoice
        let matched = db.invoice_by_amount(inv.amount_idr).await.unwrap().unwrap();
        assert_eq!(matched.id, inv.id);

        // tandai transaksi sebagai seen, lalu paid
        db.mark_shopeepay_seen("tx-1", inv.amount_idr, 0, Some(inv.id))
            .await
            .unwrap();
        db.mark_invoice_paid(inv.id, "tx-1").await.unwrap();

        // kredit masuk
        assert_eq!(db.balance(user).await.unwrap(), 10);

        // dedup: transaksi lain dengan nominal sama tidak cocok lagi (invoice sudah paid)
        let stored = db.shopeepay_invoice_by_id(inv.id).await.unwrap().unwrap();
        assert_eq!(stored.status, "paid");
    }

    #[tokio::test]
    async fn repeat_purchase_after_paid_works() {
        let db = test_db().await;
        let user = test_user(&db, 42).await;
        let pkg = package(&db).await;

        let first = db
            .create_shopeepay_invoice(user, pkg.id, 24 * 60 * 60 * 1000)
            .await
            .unwrap();
        db.mark_invoice_paid(first.id, "tx-repeat-1").await.unwrap();
        assert_eq!(db.balance(user).await.unwrap(), 10);

        // Pembelian kedua untuk paket yang sama harus bisa dibuat dan lunas lagi.
        let second = db
            .create_shopeepay_invoice(user, pkg.id, 24 * 60 * 60 * 1000)
            .await
            .unwrap();
        assert_ne!(second.id, first.id);
        db.mark_invoice_paid(second.id, "tx-repeat-2")
            .await
            .unwrap();
        assert_eq!(db.balance(user).await.unwrap(), 20);

        // Dan invoice ketiga juga bisa lewat jalur expire (ganti harga).
        db.set_package_price(pkg.id, 30_000).await.unwrap();
        let third = db
            .create_shopeepay_invoice(user, pkg.id, 24 * 60 * 60 * 1000)
            .await
            .unwrap();
        assert_eq!(third.amount_idr, 30_000 + (user % 900) + 1);
        db.set_package_price(pkg.id, 100).await.unwrap();
        let fourth = db
            .create_shopeepay_invoice(user, pkg.id, 24 * 60 * 60 * 1000)
            .await
            .unwrap();
        assert_ne!(fourth.id, third.id);
        assert_eq!(
            db.shopeepay_invoice_by_id(third.id)
                .await
                .unwrap()
                .unwrap()
                .status,
            "expired"
        );
    }

    #[tokio::test]
    async fn stored_payment_link_roundtrips() {
        let db = test_db().await;
        let user = test_user(&db, 42).await;
        let pkg = package(&db).await;
        let inv = db
            .create_shopeepay_invoice(user, pkg.id, 24 * 60 * 60 * 1000)
            .await
            .unwrap();
        assert!(inv.payment_link.is_none());

        db.set_invoice_payment_link(
            inv.id,
            "https://shopeepay.co.id/checkout/ABC",
            Some("https://app.shopeepay.co.id/u/pay_checkout"),
            123_456,
        )
        .await
        .unwrap();
        let stored = db.shopeepay_invoice_by_id(inv.id).await.unwrap().unwrap();
        assert_eq!(
            stored.payment_link.as_deref(),
            Some("https://shopeepay.co.id/checkout/ABC")
        );
        assert_eq!(stored.payment_link_expires_at_ms, Some(123_456));
    }

    #[tokio::test]
    async fn recently_expired_invoice_is_found_within_grace_only() {
        let db = test_db().await;
        let user = test_user(&db, 42).await;
        let pkg = package(&db).await;
        let inv = db
            .create_shopeepay_invoice(user, pkg.id, 24 * 60 * 60 * 1000)
            .await
            .unwrap();

        // Lewatkan kedaluwarsa 1 menit lalu: aktif tidak ketemu, tenggang ketemu.
        sqlx::query("UPDATE shopeepay_invoices SET expires_at_ms = ? WHERE id = ?")
            .bind(now_ms() - 60_000)
            .bind(inv.id)
            .execute(db.pool())
            .await
            .unwrap();
        assert!(
            db.invoice_by_amount(inv.amount_idr)
                .await
                .unwrap()
                .is_none()
        );
        let grace_start = now_ms() - 24 * 60 * 60 * 1000;
        let found = db
            .invoice_by_amount_recently_expired(inv.amount_idr, grace_start)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.id, inv.id);
        assert!(
            db.invoice_by_amount_any(inv.amount_idr)
                .await
                .unwrap()
                .is_some()
        );

        // Lebih tua dari masa tenggang: tidak lagi dicocokkan otomatis.
        sqlx::query("UPDATE shopeepay_invoices SET expires_at_ms = ? WHERE id = ?")
            .bind(now_ms() - 25 * 60 * 60 * 1000)
            .bind(inv.id)
            .execute(db.pool())
            .await
            .unwrap();
        assert!(
            db.invoice_by_amount_recently_expired(inv.amount_idr, grace_start)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn unmatched_transaction_is_marked_seen_without_match() {
        let db = test_db().await;

        // transaksi dengan nominal yang tidak ada invoice
        db.mark_shopeepay_seen("tx-x", 999_999, 0, None)
            .await
            .unwrap();
        assert!(db.shopeepay_seen("tx-x").await.unwrap());
    }
}
