use crate::{NewUser, Result, Store, User};

pub(crate) const COLS: &str =
    "id, username, email, display_name, password_hash, is_admin, created_at, manager_id, bio";

impl Store {
    /// Creates the user and their personal namespace (slug `lower(username)`, or
    /// `<username>-<id>` when the name is reserved or a team already holds it). The namespace
    /// needs no approvals: its only member cannot approve their own merge requests.
    pub async fn create_user(&self, u: NewUser) -> Result<User> {
        let mut tx = self.pool.begin().await?;
        let user = sqlx::query_as::<_, User>(&format!(
            "INSERT INTO users (username, email, display_name, password_hash, is_admin) VALUES ($1,$2,$3,$4,$5) RETURNING {COLS}"
        ))
        .bind(u.username)
        .bind(u.email)
        .bind(u.display_name)
        .bind(u.password_hash)
        .bind(u.is_admin)
        .fetch_one(&mut *tx)
        .await?;
        let project: (i64,) = sqlx::query_as(
            "INSERT INTO projects (slug, name, description, created_by, kind, owner_user_id, required_approvals)
             VALUES (gamegit_personal_slug($1, $3), $2, '', $3, 'user', $3, 0)
             RETURNING id",
        )
        .bind(&user.username)
        .bind(&user.display_name)
        .bind(user.id)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO project_members (project_id, user_id, role) VALUES ($1, $2, 'owner')",
        )
        .bind(project.0)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(user)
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
