use gg_backend::RefUpdate;

use crate::{Result, Store};

impl Store {
    pub async fn log_ref_updates(
        &self,
        repo_id: i64,
        user_id: i64,
        updates: &[RefUpdate],
    ) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        for u in updates {
            sqlx::query("INSERT INTO ref_updates (repo_id, user_id, ref_name, old_oid, new_oid) VALUES ($1,$2,$3,$4,$5)")
                .bind(repo_id)
                .bind(user_id)
                .bind(&u.name)
                .bind(u.old.map(|o| o.to_string()))
                .bind(u.new.map(|o| o.to_string()))
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::*;
    use gg_backend::RefUpdate;
    use sqlx::PgPool;

    #[sqlx::test]
    async fn logs_ref_updates(pool: PgPool) {
        let store = Store::from_pool(pool.clone());
        let u = testutil::user(&store, "alice").await;
        let p = store
            .create_project("guild", "Guild", "", u.id)
            .await
            .unwrap();
        let r = store.create_repo(p.id, "castle").await.unwrap();
        let oid = "0123456789abcdef0123456789abcdef01234567".parse().unwrap();
        store
            .log_ref_updates(
                r.id,
                u.id,
                &[RefUpdate {
                    name: "refs/heads/main".into(),
                    old: None,
                    new: Some(oid),
                }],
            )
            .await
            .unwrap();
        let (n, new): (i64, Option<String>) =
            sqlx::query_as("SELECT count(*) OVER (), new_oid FROM ref_updates")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(n, 1);
        assert_eq!(
            new.as_deref(),
            Some("0123456789abcdef0123456789abcdef01234567")
        );
    }
}
