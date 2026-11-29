//! Org chart: who manages whom, and monthly allowance grants.

use serde_json::json;

use crate::{
    Account, NewTxn, Result, Store, StoreError, TxnKind, User, audit::audit_in,
    ledger::post_txn_in, users::COLS,
};

impl Store {
    /// Sets (or clears) `user_id`'s manager as an admin override (R11). A user can't manage
    /// themselves or anyone above them.
    pub async fn set_manager(
        &self,
        user_id: i64,
        manager_id: Option<i64>,
        actor_id: Option<i64>,
    ) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        // Serializes org-chart edits so two concurrent changes can't form a cycle.
        sqlx::query("LOCK TABLE users IN SHARE ROW EXCLUSIVE MODE")
            .execute(&mut *tx)
            .await?;
        if let Some(m) = manager_id {
            let cycle: bool = sqlx::query_scalar(
                "WITH RECURSIVE up(id) AS (
                     SELECT $1::BIGINT
                     UNION SELECT u.manager_id FROM users u JOIN up ON u.id = up.id
                     WHERE u.manager_id IS NOT NULL)
                 SELECT EXISTS (SELECT 1 FROM up WHERE id = $2)",
            )
            .bind(m)
            .bind(user_id)
            .fetch_one(&mut *tx)
            .await?;
            if cycle {
                return Err(StoreError::Invalid("cycle".into()));
            }
        }
        let n =
            sqlx::query("UPDATE users SET manager_id = $2, manager_manual = true WHERE id = $1")
                .bind(user_id)
                .bind(manager_id)
                .execute(&mut *tx)
                .await?
                .rows_affected();
        if n == 0 {
            return Err(StoreError::Invalid("unknown user".into()));
        }
        audit_in(
            &mut tx,
            actor_id,
            "org.set_manager",
            json!({ "user": user_id, "manager": manager_id }),
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn direct_reports(&self, manager_id: i64) -> Result<Vec<User>> {
        Ok(sqlx::query_as::<_, User>(&format!(
            "SELECT {COLS} FROM users WHERE manager_id = $1 ORDER BY lower(username)"
        ))
        .bind(manager_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// `(manager id, direct report count)` for every user with at least one report.
    pub async fn managers_with_report_counts(&self) -> Result<Vec<(i64, i64)>> {
        Ok(sqlx::query_as(
            "SELECT manager_id, count(*) FROM users WHERE manager_id IS NOT NULL
             GROUP BY manager_id ORDER BY manager_id",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    /// Every user as `(id, username, display name, manager)`, for the guilds view.
    pub async fn org_chart(&self) -> Result<Vec<(i64, String, String, Option<i64>)>> {
        Ok(sqlx::query_as(
            "SELECT id, username, display_name, manager_id FROM users ORDER BY lower(username)",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn all_users(&self) -> Result<Vec<User>> {
        Ok(sqlx::query_as::<_, User>(&format!(
            "SELECT {COLS} FROM users ORDER BY lower(username)"
        ))
        .fetch_all(&self.pool)
        .await?)
    }

    /// Grants the allowance for `period` (`YYYY-MM`) once (R12): `income = per_report ×
    /// reports`, topped up to at most `rollover × income`. `None` if already granted.
    pub async fn grant_allowance(
        &self,
        manager_id: i64,
        period: &str,
        reports: i64,
        per_report: i64,
        rollover: i64,
    ) -> Result<Option<i64>> {
        let mut tx = self.pool.begin().await?;
        let grant: Option<i64> = sqlx::query_scalar(
            "INSERT INTO allowance_grants (user_id, period, reports) VALUES ($1,$2,$3)
             ON CONFLICT (user_id, period) DO NOTHING RETURNING id",
        )
        .bind(manager_id)
        .bind(period)
        .bind(reports as i32)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(grant) = grant else {
            return Ok(None);
        };
        let budget = Account::budget(manager_id);
        sqlx::query("INSERT INTO accounts (kind, owner_id) VALUES ('budget', $1) ON CONFLICT (kind, COALESCE(owner_id, 0)) DO NOTHING")
            .bind(manager_id)
            .execute(&mut *tx)
            .await?;
        let balance: i64 = sqlx::query_scalar(
            "SELECT balance FROM accounts WHERE kind = 'budget' AND owner_id = $1 FOR UPDATE",
        )
        .bind(manager_id)
        .fetch_one(&mut *tx)
        .await?;
        let income = per_report.saturating_mul(reports).max(0);
        let cap = income.saturating_mul(rollover);
        let amount = income.min(cap.saturating_sub(balance)).max(0);
        if amount > 0 {
            let txn = post_txn_in(
                &mut tx,
                &NewTxn {
                    kind: TxnKind::Allowance,
                    memo: format!("allowance {period}: {reports} reports"),
                    legs: vec![(Account::mint(), -amount), (budget, amount)],
                    ..Default::default()
                },
            )
            .await?;
            sqlx::query("UPDATE allowance_grants SET amount = $2, txn_id = $3 WHERE id = $1")
                .bind(grant)
                .bind(amount)
                .bind(txn)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(Some(amount))
    }

    /// The most recent grant: `(period, amount)`.
    pub async fn last_grant(&self, manager_id: i64) -> Result<Option<(String, i64)>> {
        Ok(sqlx::query_as(
            "SELECT period, amount FROM allowance_grants WHERE user_id = $1 ORDER BY period DESC LIMIT 1",
        )
        .bind(manager_id)
        .fetch_optional(&self.pool)
        .await?)
    }
}

#[cfg(test)]
mod tests {
    use crate::*;
    use sqlx::PgPool;

    #[sqlx::test]
    async fn manager_cycles_rejected(pool: PgPool) {
        let store = Store::from_pool(pool);
        let a = testutil::user(&store, "a").await;
        let b = testutil::user(&store, "b").await;
        let c = testutil::user(&store, "c").await;
        let cycle = |r: Result<()>| matches!(r, Err(StoreError::Invalid(m)) if m == "cycle");
        assert!(cycle(store.set_manager(a.id, Some(a.id), None).await));
        store.set_manager(a.id, Some(b.id), None).await.unwrap();
        assert!(cycle(store.set_manager(b.id, Some(a.id), None).await));
        store.set_manager(b.id, Some(c.id), None).await.unwrap();
        assert!(cycle(store.set_manager(c.id, Some(a.id), None).await));
        let reports = store.direct_reports(c.id).await.unwrap();
        assert_eq!(reports.iter().map(|u| u.id).collect::<Vec<_>>(), [b.id]);
        assert_eq!(
            store.user_by_id(a.id).await.unwrap().unwrap().manager_id,
            Some(b.id)
        );
        store.set_manager(a.id, None, None).await.unwrap();
        assert!(store.direct_reports(b.id).await.unwrap().is_empty());
        let counts = store.managers_with_report_counts().await.unwrap();
        assert_eq!(counts, [(c.id, 1)]);
        let audits: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM audit_events WHERE action = 'org.set_manager'",
        )
        .fetch_one(&store.pool)
        .await
        .unwrap();
        assert_eq!(audits, 3);
    }

    #[sqlx::test]
    async fn grant_allowance_once_and_capped(pool: PgPool) {
        let store = Store::from_pool(pool);
        let m = testutil::user(&store, "m").await;
        assert_eq!(
            store
                .grant_allowance(m.id, "2026-11", 2, 1000, 3)
                .await
                .unwrap(),
            Some(2000)
        );
        assert_eq!(
            store
                .grant_allowance(m.id, "2026-11", 2, 1000, 3)
                .await
                .unwrap(),
            None
        );
        store
            .grant_allowance(m.id, "2026-12", 2, 1000, 3)
            .await
            .unwrap();
        // 4000 now; the cap is 6000, so 2000 then 0 (still recorded).
        assert_eq!(
            store
                .grant_allowance(m.id, "2027-01", 2, 1000, 3)
                .await
                .unwrap(),
            Some(2000)
        );
        assert_eq!(
            store
                .grant_allowance(m.id, "2027-02", 2, 1000, 3)
                .await
                .unwrap(),
            Some(0)
        );
        assert_eq!(store.balance(&Account::budget(m.id)).await.unwrap(), 6000);
        let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM allowance_grants")
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert_eq!(rows, 4);
    }
}
