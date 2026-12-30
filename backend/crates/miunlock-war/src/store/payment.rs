//! Invoice pembayaran via Mockara Gateway (QRIS dinamis dari Midtrans
//! Core API QRIS melalui proxy multi-project).
//!
//! Nominal invoice tetap unik per user (`price + (tg_user_id % 900) + 1`);
//! korelasi transaksi dengan invoice kini lewat `order_id` (kita memilih
//! `order_id` unik saat charge dibuat), bukan lewat nominal.

use super::{Db, StoreError, now_ms};

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct PaymentInvoice {
    pub id: i64,
    pub tg_user_id: i64,
    pub package_id: i64,
    pub credits: i64,
    pub amount_idr: i64,
    pub status: String,
    pub expires_at_ms: i64,
    pub paid_at_ms: Option<i64>,
    pub transaction_id: Option<String>,
    pub order_id: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

impl Db {
    /// Buat invoice pending untuk user + paket. Nominal unik per user:
    /// `price + (tg_user_id % 900) + 1`.
    ///
    /// Hanya satu invoice pending per (user, paket); bila sudah ada,
    /// return yang lama (idempoten).
    pub async fn create_payment_invoice(
        &self,
        tg_user_id: i64,
        package_id: i64,
        ttl_ms: i64,
    ) -> Result<PaymentInvoice, StoreError> {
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
        if let Some(existing) = self.pending_payment_invoice(tg_user_id, package_id).await? {
            if existing.amount_idr == amount {
                return Ok(existing);
            }
            self.expire_payment_invoice(existing.id).await?;
        }

        let result = sqlx::query(
            "INSERT INTO payment_invoices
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
        self.payment_invoice_by_id(id)
            .await?
            .ok_or(StoreError::InvalidAmount)
    }

    /// Invoice pending user untuk paket tertentu (masih dalam TTL).
    pub async fn pending_payment_invoice(
        &self,
        tg_user_id: i64,
        package_id: i64,
    ) -> Result<Option<PaymentInvoice>, sqlx::Error> {
        sqlx::query_as::<_, PaymentInvoice>(
            "SELECT id, tg_user_id, package_id, credits, amount_idr, status,
                    expires_at_ms, paid_at_ms, transaction_id, order_id,
                    created_at_ms, updated_at_ms
             FROM payment_invoices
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
    ) -> Result<Vec<PaymentInvoice>, sqlx::Error> {
        sqlx::query_as::<_, PaymentInvoice>(
            "SELECT id, tg_user_id, package_id, credits, amount_idr, status,
                    expires_at_ms, paid_at_ms, transaction_id, order_id,
                    created_at_ms, updated_at_ms
             FROM payment_invoices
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
    ) -> Result<Vec<PaymentInvoice>, sqlx::Error> {
        sqlx::query_as::<_, PaymentInvoice>(
            "SELECT id, tg_user_id, package_id, credits, amount_idr, status,
                    expires_at_ms, paid_at_ms, transaction_id, order_id,
                    created_at_ms, updated_at_ms
             FROM payment_invoices
             WHERE tg_user_id = ? AND status = 'paid'
             ORDER BY paid_at_ms DESC LIMIT ?",
        )
        .bind(tg_user_id)
        .bind(limit)
        .fetch_all(self.pool())
        .await
    }

    /// Daftar invoice pending yang sudah punya `order_id` (charge sudah
    /// dibuat di gateway).
    pub async fn pending_invoices_with_order(&self) -> Result<Vec<PaymentInvoice>, sqlx::Error> {
        sqlx::query_as::<_, PaymentInvoice>(
            "SELECT id, tg_user_id, package_id, credits, amount_idr, status,
                    expires_at_ms, paid_at_ms, transaction_id, order_id,
                    created_at_ms, updated_at_ms
             FROM payment_invoices
             WHERE status = 'pending' AND order_id IS NOT NULL
             ORDER BY id ASC",
        )
        .fetch_all(self.pool())
        .await
    }

    /// Ambil invoice per id.
    pub async fn payment_invoice_by_id(
        &self,
        id: i64,
    ) -> Result<Option<PaymentInvoice>, sqlx::Error> {
        sqlx::query_as::<_, PaymentInvoice>(
            "SELECT id, tg_user_id, package_id, credits, amount_idr, status,
                    expires_at_ms, paid_at_ms, transaction_id, order_id,
                    created_at_ms, updated_at_ms
             FROM payment_invoices WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(self.pool())
        .await
    }

    /// Ambil invoice per `order_id` (korelasi transaksi gateway).
    pub async fn payment_invoice_by_order_id(
        &self,
        order_id: &str,
    ) -> Result<Option<PaymentInvoice>, sqlx::Error> {
        sqlx::query_as::<_, PaymentInvoice>(
            "SELECT id, tg_user_id, package_id, credits, amount_idr, status,
                    expires_at_ms, paid_at_ms, transaction_id, order_id,
                    created_at_ms, updated_at_ms
             FROM payment_invoices WHERE order_id = ?",
        )
        .bind(order_id)
        .fetch_optional(self.pool())
        .await
    }

    /// Simpan `order_id` + `transaction_id` milik charge Mockara.
    pub async fn set_payment_invoice_order(
        &self,
        invoice_id: i64,
        order_id: &str,
        transaction_id: &str,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE payment_invoices
             SET order_id = ?, transaction_id = ?, updated_at_ms = ?
             WHERE id = ?",
        )
        .bind(order_id)
        .bind(transaction_id)
        .bind(now_ms())
        .bind(invoice_id)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Tandai invoice sebagai paid dan kreditkan credit secara idempoten.
    pub async fn mark_invoice_paid(
        &self,
        invoice_id: i64,
        transaction_id: &str,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_immediate().await?;

        let invoice = sqlx::query_as::<_, PaymentInvoice>(
            "SELECT id, tg_user_id, package_id, credits, amount_idr, status,
                    expires_at_ms, paid_at_ms, transaction_id, order_id,
                    created_at_ms, updated_at_ms
             FROM payment_invoices WHERE id = ?",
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
            "UPDATE payment_invoices
             SET status = 'paid', paid_at_ms = ?, transaction_id = ?, updated_at_ms = ?
             WHERE id = ?",
        )
        .bind(now)
        .bind(transaction_id)
        .bind(now)
        .bind(invoice_id)
        .execute(&mut *tx)
        .await?;

        let ledger_key = format!("mockara-invoice:{}", invoice.id);
        sqlx::query(
            "INSERT INTO credit_ledger
                (tg_user_id, delta, reason, ref, idempotency_key, created_at_ms)
             VALUES (?, ?, 'mockara', ?, ?, ?)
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
    pub async fn payment_seen(&self, transaction_id: &str) -> Result<bool, sqlx::Error> {
        let row: Option<(i64,)> =
            sqlx::query_as("SELECT 1 FROM payment_seen WHERE transaction_id = ?")
                .bind(transaction_id)
                .fetch_optional(self.pool())
                .await?;
        Ok(row.is_some())
    }

    /// Catat transaksi yang sudah diproses (dedup).
    pub async fn mark_payment_seen(
        &self,
        transaction_id: &str,
        amount_idr: i64,
        matched_invoice: Option<i64>,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO payment_seen
                (transaction_id, amount_idr, matched_invoice, created_at_ms)
             VALUES (?, ?, ?, ?)
             ON CONFLICT(transaction_id) DO NOTHING",
        )
        .bind(transaction_id)
        .bind(amount_idr)
        .bind(matched_invoice)
        .bind(now_ms())
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Tandai invoice kedaluwarsa.
    pub async fn expire_payment_invoice(&self, invoice_id: i64) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE payment_invoices SET status = 'expired', updated_at_ms = ?
             WHERE id = ? AND status = 'pending'",
        )
        .bind(now_ms())
        .bind(invoice_id)
        .execute(self.pool())
        .await?;
        Ok(())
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
            .create_payment_invoice(user, pkg.id, 24 * 60 * 60 * 1000)
            .await
            .unwrap();
        assert_eq!(inv.amount_idr, expected);

        // idempoten: tidak buat invoice baru
        let again = db
            .create_payment_invoice(user, pkg.id, 24 * 60 * 60 * 1000)
            .await
            .unwrap();
        assert_eq!(again.id, inv.id);

        // invoice lain (paket beda) punya nominal berbeda
        let pkg2 = db.add_credit_package("5 credit", 5, 20_000).await.unwrap();
        let inv2 = db
            .create_payment_invoice(user, pkg2, 24 * 60 * 60 * 1000)
            .await
            .unwrap();
        assert_ne!(inv2.amount_idr, inv.amount_idr);
    }

    #[tokio::test]
    async fn price_change_replaces_pending_invoice() {
        let db = test_db().await;
        let user = test_user(&db, 42).await;
        let pkg = package(&db).await;
        let first = db
            .create_payment_invoice(user, pkg.id, 24 * 60 * 60 * 1000)
            .await
            .unwrap();

        // Harga berubah: invoice pending lama di-expire, invoice baru dibuat.
        db.set_package_price(pkg.id, 30_000).await.unwrap();
        let second = db
            .create_payment_invoice(user, pkg.id, 24 * 60 * 60 * 1000)
            .await
            .unwrap();
        assert_ne!(second.id, first.id);
        assert_eq!(second.amount_idr, 30_000 + (user % 900) + 1);
        let stored_first = db.payment_invoice_by_id(first.id).await.unwrap().unwrap();
        assert_eq!(stored_first.status, "expired");

        // Tanpa perubahan harga, invoice yang sama dikembalikan.
        let again = db
            .create_payment_invoice(user, pkg.id, 24 * 60 * 60 * 1000)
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
            .create_payment_invoice(user, pkg.id, 24 * 60 * 60 * 1000)
            .await
            .unwrap();
        assert!(!db.payment_seen("tx-1").await.unwrap());

        // Simulasikan charge: korelasi order_id + transaction_id tersimpan.
        db.set_payment_invoice_order(inv.id, "mw-1", "tx-1")
            .await
            .unwrap();

        // Transaksi settlement untuk order mw-1.
        db.mark_payment_seen("tx-1", inv.amount_idr, Some(inv.id))
            .await
            .unwrap();
        db.mark_invoice_paid(inv.id, "tx-1").await.unwrap();

        // kredit masuk
        assert_eq!(db.balance(user).await.unwrap(), 10);

        // dedup: transaksi lain dengan nominal sama tidak cocok lagi (invoice sudah paid)
        let stored = db.payment_invoice_by_id(inv.id).await.unwrap().unwrap();
        assert_eq!(stored.status, "paid");
    }

    #[tokio::test]
    async fn repeat_purchase_after_paid_works() {
        let db = test_db().await;
        let user = test_user(&db, 42).await;
        let pkg = package(&db).await;

        let first = db
            .create_payment_invoice(user, pkg.id, 24 * 60 * 60 * 1000)
            .await
            .unwrap();
        db.mark_invoice_paid(first.id, "tx-repeat-1").await.unwrap();
        assert_eq!(db.balance(user).await.unwrap(), 10);

        // Pembelian kedua untuk paket yang sama harus bisa dibuat dan lunas lagi.
        let second = db
            .create_payment_invoice(user, pkg.id, 24 * 60 * 60 * 1000)
            .await
            .unwrap();
        assert_ne!(second.id, first.id);
        db.mark_invoice_paid(second.id, "tx-repeat-2")
            .await
            .unwrap();
        assert_eq!(db.balance(user).await.unwrap(), 20);

        // Dan invoice ketiga juga bisa lewat expire (ganti harga).
        db.set_package_price(pkg.id, 30_000).await.unwrap();
        let third = db
            .create_payment_invoice(user, pkg.id, 24 * 60 * 60 * 1000)
            .await
            .unwrap();
        assert_eq!(third.amount_idr, 30_000 + (user % 900) + 1);
        db.set_package_price(pkg.id, 100).await.unwrap();
        let fourth = db
            .create_payment_invoice(user, pkg.id, 24 * 60 * 60 * 1000)
            .await
            .unwrap();
        assert_ne!(fourth.id, third.id);
        assert_eq!(
            db.payment_invoice_by_id(third.id)
                .await
                .unwrap()
                .unwrap()
                .status,
            "expired"
        );
    }

    #[tokio::test]
    async fn unmatched_transaction_is_marked_seen_without_match() {
        let db = test_db().await;

        // transaksi dengan nominal yang tidak ada invoice
        db.mark_payment_seen("tx-x", 999_999, None).await.unwrap();
        assert!(db.payment_seen("tx-x").await.unwrap());
    }
}
