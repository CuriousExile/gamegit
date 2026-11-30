use crate::{Repository, Result, Store};

const COLS: &str = "id, project_id, name, default_branch, created_at";

impl Store {
    pub async fn create_repo(&self, project_id: i64, name: &str) -> Result<Repository> {
        Ok(sqlx::query_as::<_, Repository>(&format!(
            "INSERT INTO repositories (project_id, name) VALUES ($1,$2) RETURNING {COLS}"
        ))
        .bind(project_id)
        .bind(name)
        .fetch_one(&self.pool)
        .await?)
    }

    pub async fn delete_repo(&self, id: i64) -> Result<()> {
        sqlx::query("DELETE FROM repositories WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn repo_by_id(&self, id: i64) -> Result<Option<Repository>> {
        Ok(sqlx::query_as("SELECT id, project_id, name, default_branch, created_at FROM repositories WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    pub async fn repo_by_name(&self, project_id: i64, name: &str) -> Result<Option<Repository>> {
        Ok(sqlx::query_as::<_, Repository>(&format!(
            "SELECT {COLS} FROM repositories WHERE project_id = $1 AND name = $2"
        ))
        .bind(project_id)
        .bind(name)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn repos_for_project(&self, project_id: i64) -> Result<Vec<Repository>> {
        Ok(sqlx::query_as::<_, Repository>(&format!(
            "SELECT {COLS} FROM repositories WHERE project_id = $1 ORDER BY name"
        ))
        .bind(project_id)
        .fetch_all(&self.pool)
        .await?)
    }
}

#[cfg(test)]
mod tests {
    use crate::*;
    use sqlx::PgPool;

    #[sqlx::test]
    async fn duplicate_repo_name_in_project_is_conflict(pool: PgPool) {
        let store = Store::from_pool(pool);
        let u = testutil::user(&store, "alice").await;
        let p = store
            .create_project("guild", "Guild", "", u.id)
            .await
            .unwrap();
        let r = store.create_repo(p.id, "castle").await.unwrap();
        assert_eq!(r.default_branch, "main");
        assert!(matches!(
            store.create_repo(p.id, "castle").await,
            Err(StoreError::Conflict(_))
        ));
        assert_eq!(
            store
                .repo_by_name(p.id, "castle")
                .await
                .unwrap()
                .unwrap()
                .id,
            r.id
        );
        assert_eq!(store.repos_for_project(p.id).await.unwrap().len(), 1);
    }
}
