use crate::{NewUser, Result, Store, User};

pub(crate) const COLS: &str =
    "id, username, email, display_name, password_hash, is_admin, created_at, manager_id";

impl Store {
    pub async fn create_user(&self, u: NewUser) -> Result<User> {
        Ok(sqlx::query_as::<_, User>(&format!(
            "INSERT INTO users (username, email, display_name, password_hash, is_admin) VALUES ($1,$2,$3,$4,$5) RETURNING {COLS}"
        ))
        .bind(u.username)
        .bind(u.email)
        .bind(u.display_name)
        .bind(u.password_hash)
        .bind(u.is_admin)
        .fetch_one(&self.pool)
        .await?)
    }

    pub async fn user_by_username(&self, username: &str) -> Result<Option<User>> {
        Ok(sqlx::query_as::<_, User>(&format!(
            "SELECT {COLS} FROM users WHERE lower(username) = lower($1)"
        ))
        .bind(username)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn user_by_id(&self, id: i64) -> Result<Option<User>> {
        Ok(
            sqlx::query_as::<_, User>(&format!("SELECT {COLS} FROM users WHERE id = $1"))
                .bind(id)
                .fetch_optional(&self.pool)
                .await?,
        )
    }
}

#[cfg(test)]
mod tests {
    use crate::*;
    use sqlx::PgPool;

    #[sqlx::test]
    async fn create_and_find_user_case_insensitive(pool: PgPool) {
        let store = Store::from_pool(pool);
        let u = testutil::user(&store, "Alice").await;
        let found = store.user_by_username("alice").await.unwrap().unwrap();
        assert_eq!(found.id, u.id);
        assert_eq!(found.username, "Alice");
        assert!(store.user_by_id(u.id).await.unwrap().is_some());
        assert!(store.user_by_username("bob").await.unwrap().is_none());
    }

    #[sqlx::test]
    async fn duplicate_username_is_conflict(pool: PgPool) {
        let store = Store::from_pool(pool);
        testutil::user(&store, "alice").await;
        let err = store
            .create_user(NewUser {
                username: "ALICE".into(),
                email: "other@example.test".into(),
                display_name: "x".into(),
                password_hash: None,
                is_admin: false,
            })
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::Conflict(_)), "{err:?}");
    }
}
