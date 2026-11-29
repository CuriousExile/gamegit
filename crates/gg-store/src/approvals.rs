use crate::{Approval, Result, Store};

impl Store {
    /// Approves (or re-approves) the merge request at `head_oid`.
    pub async fn approve(&self, mr_id: i64, user_id: i64, head_oid: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO mr_approvals (mr_id, user_id, head_oid) VALUES ($1,$2,$3)
             ON CONFLICT (mr_id, user_id) DO UPDATE SET head_oid = EXCLUDED.head_oid, created_at = now()",
        )
        .bind(mr_id)
        .bind(user_id)
        .bind(head_oid)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn unapprove(&self, mr_id: i64, user_id: i64) -> Result<()> {
        sqlx::query("DELETE FROM mr_approvals WHERE mr_id = $1 AND user_id = $2")
            .bind(mr_id)
            .bind(user_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn approvals(&self, mr_id: i64) -> Result<Vec<Approval>> {
        Ok(sqlx::query_as::<_, Approval>(
            "SELECT mr_id, user_id, head_oid, created_at FROM mr_approvals WHERE mr_id = $1 ORDER BY created_at",
        )
        .bind(mr_id)
        .fetch_all(&self.pool)
        .await?)
    }
}

#[cfg(test)]
mod tests {
    use crate::merge_requests::tests::{mr, setup};
    use crate::*;
    use sqlx::PgPool;

    #[sqlx::test]
    async fn approve_upserts_head(pool: PgPool) {
        let store = Store::from_pool(pool);
        let (u, r) = setup(&store).await;
        let bob = testutil::user(&store, "bob").await;
        let m = mr(&store, &r, &u, "f").await;
        store.approve(m.id, bob.id, "aa").await.unwrap();
        store.approve(m.id, bob.id, "cc").await.unwrap();
        let a = store.approvals(m.id).await.unwrap();
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].head_oid, "cc");
        store.unapprove(m.id, bob.id).await.unwrap();
        assert!(store.approvals(m.id).await.unwrap().is_empty());
    }
}
