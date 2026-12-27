//! Riwayat percobaan war per akun per tanggal GMT+8.

use miunlock_war_core::credit::{WarStatus, can_transition};

use super::{Db, StoreError, now_ms};

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct WarRun {
    pub id: i64,
    pub account_id: i64,
    pub war_date: String,
    pub status: String,
    pub offset_ms: i64,
    pub credits: i64,
    pub sent_at_ms: Option<i64>,
    pub est_arrival_ms: Option<i64>,
    pub server_ts: Option<i64>,
    pub result_code: Option<i64>,
    pub credit_ledger_id: Option<i64>,
    pub message: String,
}

/// Run yang belum selesai, dipakai rekonsiliasi startup.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct OpenWarRun {
    pub id: i64,
    pub account_id: i64,
    pub label: String,
    pub tg_user_id: i64,
    pub proxy_url: String,
    pub war_date: String,
    pub status: String,
    pub credits: i64,
}

impl Db {
    /// Buat atau perbarui baris jadwal untuk akun+tanggal, kembalikan ID.
    pub async fn upsert_war_run(
        &self,
        account_id: i64,
        war_date: &str,
        offset_ms: i64,
        credits: i64,
    ) -> Result<i64, sqlx::Error> {
        let now = now_ms();
        sqlx::query_scalar(
            "INSERT INTO war_runs
                (account_id, war_date, offset_ms, credits, created_at_ms, updated_at_ms)
             VALUES (?, ?, ?, ?, ?, ?)
             ON CONFLICT(account_id, war_date) DO UPDATE SET
                 offset_ms = excluded.offset_ms,
                 credits = CASE WHEN war_runs.status IN ('scheduled', 'failed')
                                THEN excluded.credits ELSE war_runs.credits END,
                 updated_at_ms = excluded.updated_at_ms
                 WHERE war_runs.status IN ('scheduled', 'reserved', 'failed')
             RETURNING id",
        )
        .bind(account_id)
        .bind(war_date)
        .bind(offset_ms)
        .bind(credits)
        .bind(now)
        .bind(now)
        .fetch_one(self.pool())
        .await
    }

    /// Semua run yang belum terminal (untuk rekonsiliasi setelah restart).
    pub async fn open_war_runs(&self) -> Result<Vec<OpenWarRun>, sqlx::Error> {
        sqlx::query_as::<_, OpenWarRun>(
            "SELECT r.id, r.account_id, r.war_date, r.status, r.credits,
                    a.label, a.tg_user_id, a.proxy_url
             FROM war_runs r
             JOIN mi_accounts a ON a.id = r.account_id
             WHERE r.status IN ('reserved', 'sent', 'unknown')
             ORDER BY r.id",
        )
        .fetch_all(self.pool())
        .await
    }

    /// Jumlah war yang masih berjalan (credit ditahan) untuk satu user.
    pub async fn count_active_war_runs(&self, tg_user_id: i64) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM war_runs r
             JOIN mi_accounts a ON a.id = r.account_id
             WHERE a.tg_user_id = ? AND r.status IN ('reserved', 'sent', 'unknown')",
        )
        .bind(tg_user_id)
        .fetch_one(self.pool())
        .await
    }

    /// Jumlah war yang masih berjalan untuk satu akun.
    pub async fn count_active_war_runs_for_account(
        &self,
        account_id: i64,
    ) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM war_runs
             WHERE account_id = ? AND status IN ('reserved', 'sent', 'unknown')",
        )
        .bind(account_id)
        .fetch_one(self.pool())
        .await
    }

    pub async fn war_run(
        &self,
        account_id: i64,
        war_date: &str,
    ) -> Result<Option<WarRun>, sqlx::Error> {
        sqlx::query_as::<_, WarRun>(
            "SELECT id, account_id, war_date, status, offset_ms, credits, sent_at_ms,
                    est_arrival_ms, server_ts, result_code, credit_ledger_id, message
             FROM war_runs WHERE account_id = ? AND war_date = ?",
        )
        .bind(account_id)
        .bind(war_date)
        .fetch_optional(self.pool())
        .await
    }

    /// Run terakhir untuk satu akun (untuk dashboard klien).
    pub async fn latest_war_run(&self, account_id: i64) -> Result<Option<WarRun>, sqlx::Error> {
        sqlx::query_as::<_, WarRun>(
            "SELECT id, account_id, war_date, status, offset_ms, credits, sent_at_ms,
                    est_arrival_ms, server_ts, result_code, credit_ledger_id, message
             FROM war_runs WHERE account_id = ? ORDER BY id DESC LIMIT 1",
        )
        .bind(account_id)
        .fetch_optional(self.pool())
        .await
    }

    pub async fn set_war_message(&self, run_id: i64, message: &str) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE war_runs SET message = ?, updated_at_ms = ? WHERE id = ?")
            .bind(message)
            .bind(now_ms())
            .bind(run_id)
            .execute(self.pool())
            .await?;
        Ok(())
    }

    /// Hapus run yang gagal sebelum dikirim agar bisa dijadwalkan ulang.
    pub async fn delete_war_run(&self, run_id: i64) -> Result<bool, sqlx::Error> {
        let result = sqlx::query(
            "DELETE FROM war_runs WHERE id = ? AND status = 'failed' AND sent_at_ms IS NULL",
        )
        .bind(run_id)
        .execute(self.pool())
        .await?;
        Ok(result.rows_affected() == 1)
    }

    /// Pindahkan status dengan validasi domain dan guard status lama.
    pub async fn transition_war_run(
        &self,
        run_id: i64,
        from: WarStatus,
        to: WarStatus,
    ) -> Result<(), StoreError> {
        if !can_transition(from, to) {
            return Err(invalid_transition(from, to));
        }
        let result = sqlx::query(
            "UPDATE war_runs SET status = ?, updated_at_ms = ? WHERE id = ? AND status = ?",
        )
        .bind(to.as_str())
        .bind(now_ms())
        .bind(run_id)
        .bind(from.as_str())
        .execute(self.pool())
        .await?;

        if result.rows_affected() != 1 {
            return Err(invalid_transition(from, to));
        }
        Ok(())
    }

    /// Catat waktu kirim dan perkiraan tiba saat status `reserved` -> `sent`.
    pub async fn mark_war_sent(
        &self,
        run_id: i64,
        sent_at_ms: i64,
        est_arrival_ms: i64,
    ) -> Result<(), StoreError> {
        let result = sqlx::query(
            "UPDATE war_runs SET status = 'sent', sent_at_ms = ?, est_arrival_ms = ?,
                    updated_at_ms = ?
             WHERE id = ? AND status = 'reserved'",
        )
        .bind(sent_at_ms)
        .bind(est_arrival_ms)
        .bind(now_ms())
        .bind(run_id)
        .execute(self.pool())
        .await?;

        if result.rows_affected() != 1 {
            return Err(invalid_transition(WarStatus::Reserved, WarStatus::Sent));
        }
        Ok(())
    }

    /// Simpan hasil server dan status akhir (`success`/`failed`/`unknown`).
    pub async fn record_war_result(
        &self,
        run_id: i64,
        from: WarStatus,
        to: WarStatus,
        server_ts: Option<i64>,
        result_code: Option<i64>,
    ) -> Result<(), StoreError> {
        if !can_transition(from, to) {
            return Err(invalid_transition(from, to));
        }
        let result = sqlx::query(
            "UPDATE war_runs SET
                 status = ?,
                 server_ts = COALESCE(?, server_ts),
                 result_code = COALESCE(?, result_code),
                 updated_at_ms = ?
             WHERE id = ? AND status = ?",
        )
        .bind(to.as_str())
        .bind(server_ts)
        .bind(result_code)
        .bind(now_ms())
        .bind(run_id)
        .bind(from.as_str())
        .execute(self.pool())
        .await?;

        if result.rows_affected() != 1 {
            return Err(invalid_transition(from, to));
        }
        Ok(())
    }

    /// Selesaikan run dan refund/hold dalam satu transaksi `BEGIN IMMEDIATE`.
    ///
    /// Untuk transisi ke `Failed` dari status yang memegang credit
    /// (`Reserved`/`Sent`/`Unknown`), tulis baris ledger refund dengan kunci
    /// deterministik `war:{run}:refund` di transaksi yang sama dengan update
    /// status; sukses dari `Sent`/`Unknown` berarti consume (tidak ada
    /// baris ledger baru, hold dibiarkan terkonversi). Kegagalan di tengah
    /// tidak bisa meninggalkan status terminal tanpa refund.
    pub async fn settle_war_run(
        &self,
        run_id: i64,
        from: WarStatus,
        to: WarStatus,
        server_ts: Option<i64>,
        result_code: Option<i64>,
    ) -> Result<(), StoreError> {
        if !can_transition(from, to) {
            return Err(invalid_transition(from, to));
        }
        let mut tx = self.begin_immediate().await?;
        let run = sqlx::query_as::<_, (i64, String, i64)>(
            "SELECT tg_user_id, war_date, credits FROM war_runs r
             JOIN mi_accounts a ON a.id = r.account_id WHERE r.id = ?",
        )
        .bind(run_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| invalid_transition(from, to))?;
        let (tg_user_id, war_date, credits) = run;

        let result = sqlx::query(
            "UPDATE war_runs SET
                 status = ?,
                 server_ts = COALESCE(?, server_ts),
                 result_code = COALESCE(?, result_code),
                 updated_at_ms = ?
             WHERE id = ? AND status = ?",
        )
        .bind(to.as_str())
        .bind(server_ts)
        .bind(result_code)
        .bind(now_ms())
        .bind(run_id)
        .bind(from.as_str())
        .execute(&mut *tx)
        .await?;
        if result.rows_affected() != 1 {
            return Err(invalid_transition(from, to));
        }

        if to == WarStatus::Failed {
            sqlx::query(
                "INSERT INTO credit_ledger
                    (tg_user_id, delta, reason, ref, idempotency_key, created_at_ms)
                 VALUES (?, ?, 'war_refund', ?, ?, ?)
                 ON CONFLICT(idempotency_key) DO NOTHING",
            )
            .bind(tg_user_id)
            .bind(credits)
            .bind(format!("war:{run_id}:{war_date}"))
            .bind(format!("war:{run_id}:refund"))
            .bind(now_ms())
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Tahan credit dan transisikan `Scheduled -> Reserved` secara atomik.
    ///
    /// Mencegah hold yatim: bila transisi gagal, transaksi rollback dan
    /// tidak ada ledger hold yang tertinggal. Simpan `credit_ledger_id`.
    pub async fn reserve_and_transition(
        &self,
        run_id: i64,
        tg_user_id: i64,
        credits: i64,
    ) -> Result<(), StoreError> {
        if credits <= 0 {
            return Err(StoreError::InvalidAmount);
        }
        let mut tx = self.begin_immediate().await?;
        let hold_key = format!("war:{run_id}:hold");

        let existing = sqlx::query_as::<_, (i64, i64, i64)>(
            "SELECT id, tg_user_id, delta FROM credit_ledger WHERE idempotency_key = ?",
        )
        .bind(&hold_key)
        .fetch_optional(&mut *tx)
        .await?;

        let ledger_id = match existing {
            Some((id, owner, delta)) => {
                if owner != tg_user_id || delta != -credits {
                    return Err(StoreError::IdempotencyMismatch);
                }
                id
            }
            None => {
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
                .bind(&hold_key)
                .bind(&hold_key)
                .bind(now_ms())
                .execute(&mut *tx)
                .await?;
                result.last_insert_rowid()
            }
        };

        let result = sqlx::query(
            "UPDATE war_runs SET status = 'reserved', credit_ledger_id = ?, updated_at_ms = ?
             WHERE id = ? AND status = 'scheduled'",
        )
        .bind(ledger_id)
        .bind(now_ms())
        .bind(run_id)
        .execute(&mut *tx)
        .await?;
        if result.rows_affected() != 1 {
            return Err(invalid_transition(
                WarStatus::Scheduled,
                WarStatus::Reserved,
            ));
        }
        tx.commit().await?;
        Ok(())
    }
}

fn invalid_transition(from: WarStatus, to: WarStatus) -> StoreError {
    StoreError::InvalidTransition {
        from: from.as_str().to_string(),
        to: to.as_str().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use miunlock_war_core::credit::WarStatus;

    use super::super::{test_db, test_user};

    #[tokio::test]
    async fn upsert_is_unique_per_account_and_date() {
        let db = test_db().await;
        let user = test_user(&db, 42).await;
        let account = db.add_account(user, "utama").await.unwrap();

        let first = db
            .upsert_war_run(account, "2026-12-16", -50, 1)
            .await
            .unwrap();
        let second = db
            .upsert_war_run(account, "2026-12-16", -75, 1)
            .await
            .unwrap();
        assert_eq!(first, second);

        let run = db.war_run(account, "2026-12-16").await.unwrap().unwrap();
        assert_eq!(run.offset_ms, -75);
        assert_eq!(run.status, "scheduled");
        assert!(db.war_run(account, "2026-12-17").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn transitions_are_guarded() {
        let db = test_db().await;
        let user = test_user(&db, 42).await;
        let account = db.add_account(user, "utama").await.unwrap();
        let run = db
            .upsert_war_run(account, "2026-12-16", 0, 1)
            .await
            .unwrap();

        db.transition_war_run(run, WarStatus::Scheduled, WarStatus::Reserved)
            .await
            .unwrap();
        assert!(
            db.transition_war_run(run, WarStatus::Scheduled, WarStatus::Reserved)
                .await
                .is_err()
        );
        assert!(
            db.transition_war_run(run, WarStatus::Reserved, WarStatus::Success)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn marks_sent_and_records_result() {
        let db = test_db().await;
        let user = test_user(&db, 42).await;
        let account = db.add_account(user, "utama").await.unwrap();
        let run = db
            .upsert_war_run(account, "2026-12-16", -25, 1)
            .await
            .unwrap();

        db.transition_war_run(run, WarStatus::Scheduled, WarStatus::Reserved)
            .await
            .unwrap();
        db.mark_war_sent(run, 1_000, 1_080).await.unwrap();
        db.record_war_result(
            run,
            WarStatus::Sent,
            WarStatus::Failed,
            Some(2_000),
            Some(3),
        )
        .await
        .unwrap();

        let stored = db.war_run(account, "2026-12-16").await.unwrap().unwrap();
        assert_eq!(stored.status, "failed");
        assert_eq!(stored.sent_at_ms, Some(1_000));
        assert_eq!(stored.est_arrival_ms, Some(1_080));
        assert_eq!(stored.server_ts, Some(2_000));
        assert_eq!(stored.result_code, Some(3));
    }

    #[tokio::test]
    async fn deletes_only_unsent_failed_runs() {
        let db = test_db().await;
        let user = test_user(&db, 42).await;
        let account = db.add_account(user, "utama").await.unwrap();
        let run = db
            .upsert_war_run(account, "2026-12-16", 0, 1)
            .await
            .unwrap();

        db.transition_war_run(run, WarStatus::Scheduled, WarStatus::Reserved)
            .await
            .unwrap();
        assert!(!db.delete_war_run(run).await.unwrap());

        db.record_war_result(run, WarStatus::Reserved, WarStatus::Failed, None, None)
            .await
            .unwrap();
        assert!(db.delete_war_run(run).await.unwrap());
        assert!(db.war_run(account, "2026-12-16").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn counts_only_active_runs() {
        let db = test_db().await;
        let user = test_user(&db, 42).await;
        let account = db.add_account(user, "utama").await.unwrap();
        let run = db
            .upsert_war_run(account, "2026-12-16", 0, 1)
            .await
            .unwrap();

        assert_eq!(db.count_active_war_runs(user).await.unwrap(), 0);
        db.transition_war_run(run, WarStatus::Scheduled, WarStatus::Reserved)
            .await
            .unwrap();
        assert_eq!(db.count_active_war_runs(user).await.unwrap(), 1);
        db.record_war_result(run, WarStatus::Reserved, WarStatus::Failed, None, None)
            .await
            .unwrap();
        assert_eq!(db.count_active_war_runs(user).await.unwrap(), 0);
    }
}
