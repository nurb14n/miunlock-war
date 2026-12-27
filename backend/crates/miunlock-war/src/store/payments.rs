//! Paket credit dan pembayaran Midtrans.

use super::{Db, StoreError, now_ms};

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct CreditPackage {
    pub id: i64,
    pub name: String,
    pub credits: i64,
    pub price_idr: i64,
    pub active: bool,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Payment {
    pub id: i64,
    pub tg_user_id: i64,
    pub package_id: i64,
    pub credits: i64,
    pub amount_idr: i64,
    pub provider_order_id: String,
    pub transaction_id: Option<String>,
    pub qr_url: Option<String>,
    pub status: String,
    pub expires_at_ms: i64,
    pub paid_at_ms: Option<i64>,
}

/// Efek pemrosesan satu event notifikasi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaymentApply {
    Credited { tg_user_id: i64, credits: i64 },
    Updated,
    Ignored { reason: &'static str },
}

impl Db {
    pub async fn add_credit_package(
        &self,
        name: &str,
        credits: i64,
        price_idr: i64,
    ) -> Result<i64, StoreError> {
        if credits <= 0 || price_idr <= 0 {
            return Err(StoreError::InvalidAmount);
        }
        let now = now_ms();
        let result = sqlx::query(
            "INSERT INTO credit_packages
                (name, credits, price_idr, created_at_ms, updated_at_ms)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(name)
        .bind(credits)
        .bind(price_idr)
        .bind(now)
        .bind(now)
        .execute(self.pool())
        .await?;
        Ok(result.last_insert_rowid())
    }

    pub async fn list_active_packages(&self) -> Result<Vec<CreditPackage>, sqlx::Error> {
        sqlx::query_as::<_, CreditPackage>(
            "SELECT id, name, credits, price_idr, active
             FROM credit_packages WHERE active = 1 ORDER BY sort_order, id",
        )
        .fetch_all(self.pool())
        .await
    }

    pub async fn list_all_packages(&self) -> Result<Vec<CreditPackage>, sqlx::Error> {
        sqlx::query_as::<_, CreditPackage>(
            "SELECT id, name, credits, price_idr, active
             FROM credit_packages ORDER BY sort_order, id",
        )
        .fetch_all(self.pool())
        .await
    }

    pub async fn package_by_id(&self, id: i64) -> Result<Option<CreditPackage>, sqlx::Error> {
        sqlx::query_as::<_, CreditPackage>(
            "SELECT id, name, credits, price_idr, active FROM credit_packages WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(self.pool())
        .await
    }

    pub async fn set_package_active(&self, id: i64, active: bool) -> Result<bool, sqlx::Error> {
        let result =
            sqlx::query("UPDATE credit_packages SET active = ?, updated_at_ms = ? WHERE id = ?")
                .bind(active)
                .bind(now_ms())
                .bind(id)
                .execute(self.pool())
                .await?;
        Ok(result.rows_affected() > 0)
    }

    /// Buat baris pembayaran `pending` dengan snapshot paket.
    pub async fn create_payment(
        &self,
        tg_user_id: i64,
        package: &CreditPackage,
        order_id: &str,
        expires_at_ms: i64,
    ) -> Result<i64, sqlx::Error> {
        let now = now_ms();
        let result = sqlx::query(
            "INSERT INTO payments
                (tg_user_id, package_id, credits, amount_idr, provider,
                 provider_order_id, expires_at_ms, created_at_ms, updated_at_ms)
             VALUES (?, ?, ?, ?, 'midtrans', ?, ?, ?, ?)",
        )
        .bind(tg_user_id)
        .bind(package.id)
        .bind(package.credits)
        .bind(package.price_idr)
        .bind(order_id)
        .bind(expires_at_ms)
        .bind(now)
        .bind(now)
        .execute(self.pool())
        .await?;
        Ok(result.last_insert_rowid())
    }

    pub async fn set_payment_charge(
        &self,
        payment_id: i64,
        transaction_id: &str,
        qr_url: &str,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE payments SET transaction_id = ?, qr_url = ?, updated_at_ms = ?
             WHERE id = ?",
        )
        .bind(transaction_id)
        .bind(qr_url)
        .bind(now_ms())
        .bind(payment_id)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn set_payment_failed(&self, payment_id: i64) -> Result<(), sqlx::Error> {
        // Jangan pernah mundur dari status final (terutama `paid`).
        sqlx::query(
            "UPDATE payments SET status = 'failed', updated_at_ms = ?
             WHERE id = ? AND status NOT IN ('paid', 'refunded', 'expired')",
        )
        .bind(now_ms())
        .bind(payment_id)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn payment_by_order_id(
        &self,
        order_id: &str,
    ) -> Result<Option<Payment>, sqlx::Error> {
        sqlx::query_as::<_, Payment>(
            "SELECT id, tg_user_id, package_id, credits, amount_idr,
                    provider_order_id, transaction_id, qr_url, status,
                    expires_at_ms, paid_at_ms
             FROM payments WHERE provider_order_id = ?",
        )
        .bind(order_id)
        .fetch_optional(self.pool())
        .await
    }

    /// Pembayaran pending yang belum kedaluwarsa untuk satu user.
    pub async fn pending_payment_for_user(
        &self,
        tg_user_id: i64,
    ) -> Result<Option<Payment>, sqlx::Error> {
        sqlx::query_as::<_, Payment>(
            "SELECT id, tg_user_id, package_id, credits, amount_idr,
                    provider_order_id, transaction_id, qr_url, status,
                    expires_at_ms, paid_at_ms
             FROM payments
             WHERE tg_user_id = ? AND status = 'pending' AND expires_at_ms > ?
             ORDER BY id DESC LIMIT 1",
        )
        .bind(tg_user_id)
        .bind(now_ms())
        .fetch_optional(self.pool())
        .await
    }

    pub async fn recent_payments(
        &self,
        tg_user_id: i64,
        limit: i64,
    ) -> Result<Vec<Payment>, sqlx::Error> {
        sqlx::query_as::<_, Payment>(
            "SELECT id, tg_user_id, package_id, credits, amount_idr,
                    provider_order_id, transaction_id, qr_url, status,
                    expires_at_ms, paid_at_ms
             FROM payments WHERE tg_user_id = ? ORDER BY id DESC LIMIT ?",
        )
        .bind(tg_user_id)
        .bind(limit)
        .fetch_all(self.pool())
        .await
    }

    /// Terapkan event notifikasi secara idempoten.
    ///
    /// Kredit credit hanya saat transisi ke `paid`, dalam transaksi yang sama
    /// dengan update status dan pencatatan event. `paid_amount_idr` adalah
    /// nominal otoritatif dari Midtrans; bila ada dan berbeda dari snapshot
    /// baris pembayaran, event ditolak (`amount_mismatch`) tanpa kredit.
    /// Transisi `paid -> refunded` menarik kembali credit sebesar yang
    /// pernah diberikan (kunci `payment:{id}:refund`).
    pub async fn apply_payment_event(
        &self,
        order_id: &str,
        event_id: &str,
        next_status: &str,
        transaction_id: &str,
        raw_callback: &str,
        paid_amount_idr: Option<i64>,
    ) -> Result<PaymentApply, StoreError> {
        let mut tx = self.begin_immediate().await?;

        let payment = sqlx::query_as::<_, Payment>(
            "SELECT id, tg_user_id, package_id, credits, amount_idr,
                    provider_order_id, transaction_id, qr_url, status,
                    expires_at_ms, paid_at_ms
             FROM payments WHERE provider_order_id = ?",
        )
        .bind(order_id)
        .fetch_optional(&mut *tx)
        .await?;

        let Some(payment) = payment else {
            return Ok(PaymentApply::Ignored {
                reason: "not_found",
            });
        };

        if !can_advance(&payment.status, next_status) {
            return Ok(PaymentApply::Ignored { reason: "status" });
        }

        if next_status == "paid" {
            if let Some(paid_amount) = paid_amount_idr {
                if paid_amount != payment.amount_idr {
                    return Ok(PaymentApply::Ignored {
                        reason: "amount_mismatch",
                    });
                }
            }
        }

        let now = now_ms();
        sqlx::query(
            "UPDATE payments SET
                status = ?,
                transaction_id = CASE WHEN ? = '' THEN transaction_id ELSE ? END,
                raw_callback = ?,
                paid_at_ms = CASE WHEN ? = 'paid' THEN ? ELSE paid_at_ms END,
                updated_at_ms = ?
             WHERE id = ?",
        )
        .bind(next_status)
        .bind(transaction_id)
        .bind(transaction_id)
        .bind(raw_callback)
        .bind(next_status)
        .bind(now)
        .bind(now)
        .bind(payment.id)
        .execute(&mut *tx)
        .await?;

        let outcome = if next_status == "paid" {
            let ledger_key = format!("payment:{}", payment.id);
            sqlx::query(
                "INSERT INTO credit_ledger
                    (tg_user_id, delta, reason, ref, idempotency_key, created_at_ms)
                 VALUES (?, ?, 'payment', ?, ?, ?)
                 ON CONFLICT(idempotency_key) DO NOTHING",
            )
            .bind(payment.tg_user_id)
            .bind(payment.credits)
            .bind(order_id)
            .bind(&ledger_key)
            .bind(now)
            .execute(&mut *tx)
            .await?;

            let ledger_id: i64 =
                sqlx::query_scalar("SELECT id FROM credit_ledger WHERE idempotency_key = ?")
                    .bind(&ledger_key)
                    .fetch_one(&mut *tx)
                    .await?;
            sqlx::query("UPDATE payments SET credit_ledger_id = ? WHERE id = ?")
                .bind(ledger_id)
                .bind(payment.id)
                .execute(&mut *tx)
                .await?;

            PaymentApply::Credited {
                tg_user_id: payment.tg_user_id,
                credits: payment.credits,
            }
        } else if next_status == "refunded" && payment.status == "paid" {
            // Tarik kembali credit yang pernah diberikan untuk pembayaran ini.
            sqlx::query(
                "INSERT INTO credit_ledger
                    (tg_user_id, delta, reason, ref, idempotency_key, created_at_ms)
                 VALUES (?, ?, 'payment_refund', ?, ?, ?)
                 ON CONFLICT(idempotency_key) DO NOTHING",
            )
            .bind(payment.tg_user_id)
            .bind(-payment.credits)
            .bind(order_id)
            .bind(format!("payment:{}:refund", payment.id))
            .bind(now)
            .execute(&mut *tx)
            .await?;
            PaymentApply::Updated
        } else {
            PaymentApply::Updated
        };

        sqlx::query(
            "INSERT INTO payment_events (payment_id, event_id, created_at_ms)
             VALUES (?, ?, ?)
             ON CONFLICT(payment_id, event_id) DO NOTHING",
        )
        .bind(payment.id)
        .bind(event_id)
        .bind(now)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(outcome)
    }
}

/// Status tidak boleh mundur dari status final — kecuali `paid -> refunded`
/// (clawback) dan `expired -> paid` yang tertunda oleh urutan event.
fn can_advance(current: &str, next: &str) -> bool {
    if current == next {
        return false;
    }
    match current {
        "paid" => next == "refunded",
        "expired" => next == "paid",
        "refunded" => false,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{test_db, test_user};
    use super::*;

    async fn package(db: &Db) -> CreditPackage {
        let id = db
            .add_credit_package("10 credit", 10, 10_000)
            .await
            .unwrap();
        db.package_by_id(id).await.unwrap().unwrap()
    }

    #[tokio::test]
    async fn package_crud_and_limits() {
        let db = test_db().await;
        let pkg = package(&db).await;
        assert_eq!(db.list_active_packages().await.unwrap().len(), 1);
        assert!(db.set_package_active(pkg.id, false).await.unwrap());
        assert!(db.list_active_packages().await.unwrap().is_empty());
        assert_eq!(db.list_all_packages().await.unwrap().len(), 1);
        assert!(matches!(
            db.add_credit_package("bad", 0, 1000).await,
            Err(StoreError::InvalidAmount)
        ));
    }

    #[tokio::test]
    async fn paid_event_credits_once() {
        let db = test_db().await;
        let user = test_user(&db, 42).await;
        let pkg = package(&db).await;
        let payment = db
            .create_payment(user, &pkg, "MIW-1", now_ms() + 60_000)
            .await
            .unwrap();

        let outcome = db
            .apply_payment_event("MIW-1", "tx-1", "paid", "tx-1", "{}", Some(10_000))
            .await
            .unwrap();
        assert_eq!(
            outcome,
            PaymentApply::Credited {
                tg_user_id: user,
                credits: 10
            }
        );
        assert_eq!(db.balance(user).await.unwrap(), 10);

        let duplicate = db
            .apply_payment_event("MIW-1", "tx-1", "paid", "tx-1", "{}", Some(10_000))
            .await
            .unwrap();
        assert_eq!(duplicate, PaymentApply::Ignored { reason: "status" });
        assert_eq!(db.balance(user).await.unwrap(), 10);

        let stored = db.payment_by_order_id("MIW-1").await.unwrap().unwrap();
        assert_eq!(stored.id, payment);
        assert_eq!(stored.status, "paid");
        assert!(stored.paid_at_ms.is_some());
    }

    #[tokio::test]
    async fn paid_event_with_mismatched_amount_is_rejected() {
        let db = test_db().await;
        let user = test_user(&db, 42).await;
        let pkg = package(&db).await;
        db.create_payment(user, &pkg, "MIW-3", now_ms() + 60_000)
            .await
            .unwrap();

        assert_eq!(
            db.apply_payment_event("MIW-3", "tx-4", "paid", "tx-4", "{}", Some(99_999))
                .await
                .unwrap(),
            PaymentApply::Ignored {
                reason: "amount_mismatch"
            }
        );
        assert_eq!(db.balance(user).await.unwrap(), 0);
        let stored = db.payment_by_order_id("MIW-3").await.unwrap().unwrap();
        assert_eq!(stored.status, "pending");
    }

    #[tokio::test]
    async fn paid_then_refunded_claws_back_credit() {
        let db = test_db().await;
        let user = test_user(&db, 42).await;
        let pkg = package(&db).await;
        let payment = db
            .create_payment(user, &pkg, "MIW-4", now_ms() + 60_000)
            .await
            .unwrap();

        let credited = db
            .apply_payment_event("MIW-4", "tx-5", "paid", "tx-5", "{}", Some(10_000))
            .await
            .unwrap();
        assert_eq!(
            credited,
            PaymentApply::Credited {
                tg_user_id: user,
                credits: 10
            }
        );
        assert_eq!(db.balance(user).await.unwrap(), 10);

        let clawback = db
            .apply_payment_event("MIW-4", "tx-6", "refunded", "tx-6", "{}", None)
            .await
            .unwrap();
        assert_eq!(clawback, PaymentApply::Updated);
        assert_eq!(db.balance(user).await.unwrap(), 0);

        let stored = db.payment_by_order_id("MIW-4").await.unwrap().unwrap();
        assert_eq!(stored.status, "refunded");
        let _ = payment;

        // Replay refund harus idempoten: tidak ada clawback kedua.
        let replay = db
            .apply_payment_event("MIW-4", "tx-6", "refunded", "tx-6", "{}", None)
            .await
            .unwrap();
        assert_eq!(replay, PaymentApply::Ignored { reason: "status" });
        assert_eq!(db.balance(user).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn expired_payment_late_paid_credits_once() {
        let db = test_db().await;
        let user = test_user(&db, 42).await;
        let pkg = package(&db).await;
        db.create_payment(user, &pkg, "MIW-2", now_ms() + 60_000)
            .await
            .unwrap();

        assert_eq!(
            db.apply_payment_event("MIW-2", "tx-2", "expired", "tx-2", "{}", None)
                .await
                .unwrap(),
            PaymentApply::Updated
        );
        assert_eq!(db.balance(user).await.unwrap(), 0);

        // Event `paid` yang datang setelah `expired` tetap dikreditkan.
        assert_eq!(
            db.apply_payment_event("MIW-2", "tx-3", "paid", "tx-3", "{}", Some(10_000))
                .await
                .unwrap(),
            PaymentApply::Credited {
                tg_user_id: user,
                credits: 10
            }
        );
        assert_eq!(db.balance(user).await.unwrap(), 10);
    }

    #[tokio::test]
    async fn unknown_order_is_ignored() {
        let db = test_db().await;
        assert_eq!(
            db.apply_payment_event("NOPE", "tx", "paid", "tx", "{}", None)
                .await
                .unwrap(),
            PaymentApply::Ignored {
                reason: "not_found"
            }
        );
    }

    #[tokio::test]
    async fn pending_lookup_filters_expired() {
        let db = test_db().await;
        let user = test_user(&db, 42).await;
        let pkg = package(&db).await;
        db.create_payment(user, &pkg, "MIW-OLD", now_ms() - 1)
            .await
            .unwrap();
        assert!(db.pending_payment_for_user(user).await.unwrap().is_none());

        db.create_payment(user, &pkg, "MIW-NEW", now_ms() + 60_000)
            .await
            .unwrap();
        assert_eq!(
            db.pending_payment_for_user(user)
                .await
                .unwrap()
                .unwrap()
                .provider_order_id,
            "MIW-NEW"
        );
    }
}
