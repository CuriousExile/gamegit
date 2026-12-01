use crate::{Repository, Result, Store};

const COLS: &str = "id, project_id, name, default_branch, created_at, visibility, description";

/// Repository columns aliased so they can sit next to project columns (see [`project_repo_row`]).
pub(crate) const REPO_COLS_AS: &str =
    "r.id AS r_id, r.project_id, r.name AS r_name, r.default_branch,
     r.created_at AS r_created_at, r.visibility, r.description AS r_description";

/// `$1` is a member of project `p` with a role that may read private repositories.
pub(crate) const MEMBER_OF_P: &str = "EXISTS (SELECT 1 FROM project_members m
     WHERE m.project_id = p.id AND m.user_id = $1 AND m.role <> 'guest')";

/// A project and repository from one row selected with projects::COLS and [`REPO_COLS_AS`].
pub(crate) fn project_repo_row(
    row: &sqlx::postgres::PgRow,
) -> std::result::Result<(crate::Project, Repository), sqlx::Error> {
    use sqlx::Row;
    let p = <crate::Project as sqlx::FromRow<_>>::from_row(row)?;
    let r = Repository {
        id: row.try_get("r_id")?,
        project_id: row.try_get("project_id")?,
        name: row.try_get("r_name")?,
        default_branch: row.try_get("default_branch")?,
        created_at: row.try_get("r_created_at")?,
        visibility: row.try_get("visibility")?,
        description: row.try_get("r_description")?,
    };
    Ok((p, r))
}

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

    /// [`Store::create_repo`] with a visibility (`private` | `public`) and description.
    pub async fn create_repo_with(
        &self,
        project_id: i64,
        name: &str,
        visibility: &str,
        description: &str,
    ) -> Result<Repository> {
        Ok(sqlx::query_as::<_, Repository>(&format!(
            "INSERT INTO repositories (project_id, name, visibility, description) VALUES ($1,$2,$3,$4)
             RETURNING {COLS}"
        ))
        .bind(project_id)
        .bind(name)
        .bind(visibility)
        .bind(description)
        .fetch_one(&self.pool)
        .await?)
    }

    pub async fn set_repo_meta(
        &self,
        repo_id: i64,
        visibility: &str,
        description: &str,
    ) -> Result<()> {
        sqlx::query("UPDATE repositories SET visibility = $2, description = $3 WHERE id = $1")
            .bind(repo_id)
            .bind(visibility)
            .bind(description)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Repositories `viewer` may read (member of the project, public, or admin), optionally
    /// only those of one project; ordered by owner slug then name.
    pub async fn readable_repos(
        &self,
        viewer: i64,
        is_admin: bool,
        project: Option<i64>,
    ) -> Result<Vec<(crate::Project, Repository)>> {
        self.repos_where(viewer, is_admin, project, false).await
    }

    /// Repositories of the projects `viewer` belongs to (any role above guest).
    pub async fn member_repos(&self, viewer: i64) -> Result<Vec<(crate::Project, Repository)>> {
        self.repos_where(viewer, false, None, true).await
    }

    /// Readable repositories whose name, description or `owner/name` contains `q`
    /// (case-insensitive, wildcards literal): names starting with `q` first. Filtered and
    /// limited by the database.
    pub async fn search_repos(
        &self,
        viewer: i64,
        is_admin: bool,
        q: &str,
        limit: i64,
    ) -> Result<Vec<(crate::Project, Repository)>> {
        self.repos_query(viewer, is_admin, None, false, Some(q), Some(limit))
            .await
    }

    async fn repos_where(
        &self,
        viewer: i64,
        is_admin: bool,
        project: Option<i64>,
        member_only: bool,
    ) -> Result<Vec<(crate::Project, Repository)>> {
        self.repos_query(viewer, is_admin, project, member_only, None, None)
            .await
    }

    async fn repos_query(
        &self,
        viewer: i64,
        is_admin: bool,
        project: Option<i64>,
        member_only: bool,
        search: Option<&str>,
        limit: Option<i64>,
    ) -> Result<Vec<(crate::Project, Repository)>> {
        let rows = sqlx::query(&format!(
            "SELECT {pcols}, {rcols}
             FROM repositories r JOIN projects p ON p.id = r.project_id
             WHERE ($3::BIGINT IS NULL OR p.id = $3)
               AND ($2 OR (NOT $4 AND r.visibility = 'public') OR {member})
               AND ($5::TEXT IS NULL OR r.name ILIKE $5 OR r.description ILIKE $5
                    OR (p.slug || '/' || r.name) ILIKE $5)
             ORDER BY (r.name ILIKE $6) DESC NULLS LAST, (r.name ILIKE $5) DESC NULLS LAST, p.slug, r.name
             LIMIT $7",
            pcols = crate::projects::COLS,
            rcols = REPO_COLS_AS,
            member = MEMBER_OF_P,
        ))
        .bind(viewer)
        .bind(is_admin)
        .bind(project)
        .bind(member_only)
        .bind(search.map(crate::profile::like))
        .bind(search.map(crate::profile::like_prefix))
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(project_repo_row)
            .collect::<std::result::Result<Vec<_>, sqlx::Error>>()
            .map_err(Into::into)
    }

    pub async fn delete_repo(&self, id: i64) -> Result<()> {
        sqlx::query("DELETE FROM repositories WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn repo_by_id(&self, id: i64) -> Result<Option<Repository>> {
        Ok(
            sqlx::query_as(&format!("SELECT {COLS} FROM repositories WHERE id = $1"))
                .bind(id)
                .fetch_optional(&self.pool)
                .await?,
        )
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
