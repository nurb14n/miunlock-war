//! Ledger credit append-only.
//!
//! Saldo adalah agregat `delta`; tidak ada kolom saldo yang bisa ditimpa.
//! Operasi yang memengaruhi credit selalu membawa `idempotency_key` unik.

use super::{Db, StoreError, now_ms};

impl Db {
    pub async fn balance(&self, tg_user_id: i64) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar("SELECT COALESCE(SUM(delta), 0) FROM credit_ledger WHERE tg_user_id = ?")
            .bind(tg_user_id)
            .fetch_one(self.pool())
            .await
    }

    /// Tambah credit (pembelian, hadiah admin, atau refund) secara idempoten.
    pub async fn grant(
        &self,
        tg_user_id: i64,
        credits: i64,
        reason: &str,
        reference: &str,
        idempotency_key: &str,
    ) -> Result<i64, StoreError> {
        if credits <= 0 {
            return Err(StoreError::InvalidAmount);
        }
        sqlx::query(
            "INSERT INTO credit_ledger
                (tg_user_id, delta, reason, ref, idempotency_key, created_at_ms)
             VALUES (?, ?, ?, ?, ?, ?)
             ON CONFLICT(idempotency_key) DO NOTHING",
        )
        .bind(tg_user_id)
        .bind(credits)
        .bind(reason)
        .bind(reference)
        .bind(idempotency_key)
        .bind(now_ms())
        .execute(self.pool())
        .await?;

        let (id, owner, delta) = sqlx::query_as::<_, (i64, i64, i64)>(
            "SELECT id, tg_user_id, delta FROM credit_ledger WHERE idempotency_key = ?",
        )
        .bind(idempotency_key)
        .fetch_one(self.pool())
        .await?;
        if owner != tg_user_id || delta != credits {
            return Err(StoreError::IdempotencyMismatch);
        }
        Ok(id)
    }

    /// Tahan credit untuk satu percobaan war.
    ///
    /// Cek saldo dan insert dilakukan dalam satu transaksi agar dua war
    /// paralel tidak bisa memakai credit yang sama.
    pub async fn reserve(
        &self,
        tg_user_id: i64,
        credits: i64,
        idempotency_key: &str,
    ) -> Result<i64, StoreError> {
        if credits <= 0 {
            return Err(StoreError::InvalidAmount);
        }

        let mut tx = self.begin_immediate().await?;

        if let Some((id, owner, delta)) = sqlx::query_as::<_, (i64, i64, i64)>(
            "SELECT id, tg_user_id, delta FROM credit_ledger WHERE idempotency_key = ?",
        )
        .bind(idempotency_key)
        .fetch_optional(&mut *tx)
        .await?
        {
            tx.commit().await?;
            // Replay kunci yang sama dengan pemilik/nominal berbeda bukan
            // hold yang bisa dipakai ulang; tolak daripada terhitung sukses.
            if owner != tg_user_id || delta != -credits {
                return Err(StoreError::IdempotencyMismatch);
            }
            return Ok(id);
        }

        let balance: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(delta), 0) FROM credit_ledger WHERE tg_user_id = ?",
        )
        .bind(tg_user_id)
        .fetch_one(&mut *tx)
        .await?;
        if balance < credits {
            return Err(StoreError::InsufficientCredits);
        }

        let result = sqlx::query(
            "INSERT INTO credit_ledger
                (tg_user_id, delta, reason, ref, idempotency_key, created_at_ms)
             VALUES (?, ?, 'war_hold', ?, ?, ?)",
        )
        .bind(tg_user_id)
        .bind(-credits)
        .bind(idempotency_key)
        .bind(idempotency_key)
        .bind(now_ms())
        .execute(&mut *tx)
        .await?;
        let id = result.last_insert_rowid();
        tx.commit().await?;
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{test_db, test_user};
    use super::*;

    #[tokio::test]
    async fn grant_is_idempotent() {
        let db = test_db().await;
        let user = test_user(&db, 42).await;

        let first = db.grant(user, 10, "topup", "x", "topup:1").await.unwrap();
        let second = db.grant(user, 10, "topup", "x", "topup:1").await.unwrap();
        assert_eq!(first, second);
        assert_eq!(db.balance(user).await.unwrap(), 10);
    }

    #[tokio::test]
    async fn grant_rejects_non_positive_amount() {
        let db = test_db().await;
        let user = test_user(&db, 42).await;
        assert!(matches!(
            db.grant(user, 0, "topup", "", "topup:0").await,
            Err(StoreError::InvalidAmount)
        ));
    }

    #[tokio::test]
    async fn reserve_checks_balance_and_is_idempotent() {
        let db = test_db().await;
        let user = test_user(&db, 42).await;
        db.grant(user, 2, "topup", "", "topup:1").await.unwrap();

        let hold = db.reserve(user, 1, "war:1:2026-12-16:hold").await.unwrap();
        let again = db.reserve(user, 1, "war:1:2026-12-16:hold").await.unwrap();
        assert_eq!(hold, again);
        assert_eq!(db.balance(user).await.unwrap(), 1);

        assert!(matches!(
            db.reserve(user, 5, "war:2:2026-12-16:hold").await,
            Err(StoreError::InsufficientCredits)
        ));
    }

    #[tokio::test]
    async fn refund_restores_balance_once() {
        let db = test_db().await;
        let user = test_user(&db, 42).await;
        db.grant(user, 1, "topup", "", "topup:1").await.unwrap();
        db.reserve(user, 1, "war:1:2026-12-16:hold").await.unwrap();

        db.grant(user, 1, "war_refund", "war:1", "war:1:2026-12-16:refund")
            .await
            .unwrap();
        db.grant(user, 1, "war_refund", "war:1", "war:1:2026-12-16:refund")
            .await
            .unwrap();
        assert_eq!(db.balance(user).await.unwrap(), 1);
    }
}
