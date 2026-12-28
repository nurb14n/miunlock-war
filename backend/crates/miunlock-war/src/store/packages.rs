//! Paket credit (dikelola admin) untuk alur pembayaran.

use super::{Db, StoreError, now_ms};

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct CreditPackage {
    pub id: i64,
    pub name: String,
    pub credits: i64,
    pub price_idr: i64,
    pub active: bool,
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

    /// Ubah harga paket (dipakai admin lewat bot, mis. untuk testing).
    pub async fn set_package_price(&self, id: i64, price_idr: i64) -> Result<bool, StoreError> {
        if price_idr <= 0 {
            return Err(StoreError::InvalidAmount);
        }
        let result =
            sqlx::query("UPDATE credit_packages SET price_idr = ?, updated_at_ms = ? WHERE id = ?")
                .bind(price_idr)
                .bind(now_ms())
                .bind(id)
                .execute(self.pool())
                .await?;
        Ok(result.rows_affected() > 0)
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
}

#[cfg(test)]
mod tests {
    use super::super::test_db;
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
    async fn set_package_price_updates_and_validates() {
        let db = test_db().await;
        let pkg = package(&db).await;
        assert!(db.set_package_price(pkg.id, 100).await.unwrap());
        assert_eq!(
            db.package_by_id(pkg.id).await.unwrap().unwrap().price_idr,
            100
        );
        assert!(!db.set_package_price(999_999, 100).await.unwrap());
        assert!(matches!(
            db.set_package_price(pkg.id, 0).await,
            Err(StoreError::InvalidAmount)
        ));
    }
}
