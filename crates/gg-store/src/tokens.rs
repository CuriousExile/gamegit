use crate::{Result, Store, TokenInfo, User};

impl Store {
    pub async fn create_token(&self, user_id: i64, name: &str, token_hash: &[u8]) -> Result<i64> {
        let (id,): (i64,) = sqlx::query_as(
            "INSERT INTO access_tokens (user_id, name, token_hash) VALUES ($1,$2,$3) RETURNING id",
        )
        .bind(user_id)
        .bind(name)
        .bind(token_hash)
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }

    pub async fn token_user(&self, token_hash: &[u8]) -> Result<Option<User>> {
        Ok(sqlx::query_as::<_, User>(
            "WITH t AS (UPDATE access_tokens SET last_used_at = now() WHERE token_hash = $1 RETURNING user_id)
             SELECT u.id, u.username, u.email, u.display_name, u.password_hash, u.is_admin, u.created_at, u.manager_id, u.bio
             FROM t JOIN users u ON u.id = t.user_id",
        )
        .bind(token_hash)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn list_tokens(&self, user_id: i64) -> Result<Vec<TokenInfo>> {
        Ok(sqlx::query_as::<_, TokenInfo>(
            "SELECT id, name, created_at, last_used_at FROM access_tokens WHERE user_id = $1 ORDER BY id",
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn delete_token(&self, user_id: i64, id: i64) -> Result<bool> {
        let r = sqlx::query("DELETE FROM access_tokens WHERE user_id = $1 AND id = $2")
            .bind(user_id)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(r.rows_affected() > 0)
    }
}

#[cfg(test)]
mod tests {
    use crate::*;
    use sqlx::PgPool;

    #[sqlx::test]
    async fn token_lookup_updates_last_used(pool: PgPool) {
        let store = Store::from_pool(pool);
        let u = testutil::user(&store, "alice").await;
        let id = store.create_token(u.id, "laptop", b"hash1").await.unwrap();
        assert!(
            store.list_tokens(u.id).await.unwrap()[0]
                .last_used_at
                .is_none()
        );
        assert_eq!(store.token_user(b"hash1").await.unwrap().unwrap().id, u.id);
        let list = store.list_tokens(u.id).await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, id);
        assert_eq!(list[0].name, "laptop");
        assert!(list[0].last_used_at.is_some());
        assert!(store.token_user(b"nope").await.unwrap().is_none());
        assert!(store.delete_token(u.id, id).await.unwrap());
        assert!(!store.delete_token(u.id, id).await.unwrap());
    }
}
