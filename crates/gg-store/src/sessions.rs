use chrono::{DateTime, Utc};

use crate::{Result, Store, User};

impl Store {
    pub async fn create_session(
        &self,
        user_id: i64,
        token_hash: &[u8],
        expires_at: DateTime<Utc>,
    ) -> Result<()> {
        sqlx::query("INSERT INTO sessions (token_hash, user_id, expires_at) VALUES ($1,$2,$3)")
            .bind(token_hash)
            .bind(user_id)
            .bind(expires_at)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn session_user(&self, token_hash: &[u8]) -> Result<Option<User>> {
        Ok(sqlx::query_as::<_, User>(
            "SELECT u.id, u.username, u.email, u.display_name, u.password_hash, u.is_admin, u.created_at, u.manager_id, u.bio
             FROM sessions s JOIN users u ON u.id = s.user_id
             WHERE s.token_hash = $1 AND s.expires_at > now()",
        )
        .bind(token_hash)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn delete_session(&self, token_hash: &[u8]) -> Result<()> {
        sqlx::query("DELETE FROM sessions WHERE token_hash = $1")
            .bind(token_hash)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::*;
    use chrono::{Duration, Utc};
    use sqlx::PgPool;

    #[sqlx::test]
    async fn expired_session_returns_none(pool: PgPool) {
        let store = Store::from_pool(pool);
        let u = testutil::user(&store, "alice").await;
        store
            .create_session(u.id, b"live", Utc::now() + Duration::hours(1))
            .await
            .unwrap();
        store
            .create_session(u.id, b"dead", Utc::now() - Duration::hours(1))
            .await
            .unwrap();
        assert_eq!(store.session_user(b"live").await.unwrap().unwrap().id, u.id);
        assert!(store.session_user(b"dead").await.unwrap().is_none());
        store.delete_session(b"live").await.unwrap();
        assert!(store.session_user(b"live").await.unwrap().is_none());
    }
}
