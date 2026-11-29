use crate::{Project, Result, Role, Store};

const COLS: &str = "p.id, p.slug, p.name, p.description, p.created_by, p.created_at";

impl Store {
    pub async fn create_project(
        &self,
        slug: &str,
        name: &str,
        description: &str,
        owner_id: i64,
    ) -> Result<Project> {
        let mut tx = self.pool.begin().await?;
        let p = sqlx::query_as::<_, Project>(
            "INSERT INTO projects (slug, name, description, created_by) VALUES ($1,$2,$3,$4)
             RETURNING id, slug, name, description, created_by, created_at",
        )
        .bind(slug)
        .bind(name)
        .bind(description)
        .bind(owner_id)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO project_members (project_id, user_id, role) VALUES ($1,$2,'owner')",
        )
        .bind(p.id)
        .bind(owner_id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(p)
    }

    pub async fn project_by_id(&self, id: i64) -> Result<Option<Project>> {
        Ok(
            sqlx::query_as::<_, Project>(&format!("SELECT {COLS} FROM projects p WHERE p.id = $1"))
                .bind(id)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    pub async fn project_by_slug(&self, slug: &str) -> Result<Option<Project>> {
        Ok(sqlx::query_as::<_, Project>(&format!(
            "SELECT {COLS} FROM projects p WHERE p.slug = $1"
        ))
        .bind(slug)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn projects_for_user(&self, user_id: i64, is_admin: bool) -> Result<Vec<Project>> {
        let q = if is_admin {
            format!("SELECT {COLS} FROM projects p WHERE $1::BIGINT IS NOT NULL ORDER BY p.slug")
        } else {
            format!(
                "SELECT {COLS} FROM projects p JOIN project_members m ON m.project_id = p.id
                 WHERE m.user_id = $1 ORDER BY p.slug"
            )
        };
        Ok(sqlx::query_as::<_, Project>(&q)
            .bind(user_id)
            .fetch_all(&self.pool)
            .await?)
    }

    pub async fn member_role(&self, project_id: i64, user_id: i64) -> Result<Option<Role>> {
        let row: Option<(String,)> = sqlx::query_as(
            "SELECT role FROM project_members WHERE project_id = $1 AND user_id = $2",
        )
        .bind(project_id)
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.and_then(|(r,)| r.parse().ok()))
    }

    pub async fn set_member(&self, project_id: i64, user_id: i64, role: Role) -> Result<()> {
        sqlx::query(
            "INSERT INTO project_members (project_id, user_id, role) VALUES ($1,$2,$3)
             ON CONFLICT (project_id, user_id) DO UPDATE SET role = EXCLUDED.role",
        )
        .bind(project_id)
        .bind(user_id)
        .bind(role.as_str())
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::*;
    use sqlx::PgPool;

    #[sqlx::test]
    async fn create_project_makes_creator_owner(pool: PgPool) {
        let store = Store::from_pool(pool);
        let u = testutil::user(&store, "alice").await;
        let p = store
            .create_project("guild", "The Guild", "", u.id)
            .await
            .unwrap();
        assert_eq!(
            store.member_role(p.id, u.id).await.unwrap(),
            Some(Role::Owner)
        );
        assert_eq!(
            store.project_by_slug("guild").await.unwrap().unwrap().id,
            p.id
        );
        assert!(matches!(
            store.create_project("guild", "x", "", u.id).await,
            Err(StoreError::Conflict(_))
        ));
    }

    #[sqlx::test]
    async fn projects_for_user_filters_by_membership(pool: PgPool) {
        let store = Store::from_pool(pool);
        let alice = testutil::user(&store, "alice").await;
        let bob = testutil::user(&store, "bob").await;
        let carol = testutil::user(&store, "carol").await;
        let p1 = store
            .create_project("one", "One", "", alice.id)
            .await
            .unwrap();
        store
            .create_project("two", "Two", "", alice.id)
            .await
            .unwrap();
        store
            .set_member(p1.id, bob.id, Role::Developer)
            .await
            .unwrap();
        assert_eq!(
            store.projects_for_user(bob.id, false).await.unwrap().len(),
            1
        );
        assert_eq!(
            store
                .projects_for_user(carol.id, false)
                .await
                .unwrap()
                .len(),
            0
        );
        assert_eq!(
            store.projects_for_user(carol.id, true).await.unwrap().len(),
            2
        );
        assert!(
            Role::Owner > Role::Maintainer
                && Role::Developer > Role::Reporter
                && Role::Reporter > Role::Guest
        );
    }
}
