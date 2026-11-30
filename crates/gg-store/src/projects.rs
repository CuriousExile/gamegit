use crate::{Project, Result, Role, Store};

pub(crate) const COLS: &str =
    "p.id, p.slug, p.name, p.description, p.created_by, p.created_at, p.kind, p.owner_user_id";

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
             RETURNING id, slug, name, description, created_by, created_at, kind, owner_user_id",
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

    /// The personal namespace of `user_id`.
    pub async fn personal_project(&self, user_id: i64) -> Result<Option<Project>> {
        Ok(sqlx::query_as::<_, Project>(&format!(
            "SELECT {COLS} FROM projects p WHERE p.owner_user_id = $1"
        ))
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?)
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
            format!(
                "SELECT {COLS} FROM projects p WHERE $1::BIGINT IS NOT NULL AND p.kind = 'team'
                 ORDER BY p.slug"
            )
        } else {
            format!(
                "SELECT {COLS} FROM projects p JOIN project_members m ON m.project_id = p.id
                 WHERE m.user_id = $1 AND p.kind = 'team' ORDER BY p.slug"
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

#[cfg(test)]
mod people_tests {
    use crate::*;
    use sqlx::PgPool;

    #[sqlx::test]
    async fn new_user_gets_a_personal_namespace(pool: PgPool) {
        let store = Store::from_pool(pool);
        let a = testutil::user(&store, "Alice").await;
        let p = store.personal_project(a.id).await.unwrap().unwrap();
        assert_eq!(p.slug, "alice");
        assert_eq!(p.kind, "user");
        assert_eq!(p.owner_user_id, Some(a.id));
        assert_eq!(
            store.member_role(p.id, a.id).await.unwrap(),
            Some(Role::Owner)
        );
        // Team listings leave personal namespaces out.
        assert!(
            store
                .projects_for_user(a.id, false)
                .await
                .unwrap()
                .is_empty()
        );
        assert!(
            store
                .projects_for_user(a.id, true)
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[sqlx::test]
    async fn personal_slug_yields_to_an_existing_team(pool: PgPool) {
        let store = Store::from_pool(pool);
        let a = testutil::user(&store, "alice").await;
        store
            .create_project("guild", "Guild", "", a.id)
            .await
            .unwrap();
        let g = testutil::user(&store, "guild").await;
        let p = store.personal_project(g.id).await.unwrap().unwrap();
        assert_eq!(p.slug, format!("guild-{}", g.id));
        // A team cannot take a person's name.
        let err = store
            .create_project("alice", "A", "", a.id)
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::Conflict(_)), "{err:?}");
    }

    #[sqlx::test]
    async fn readable_repos_respect_visibility_and_membership(pool: PgPool) {
        let store = Store::from_pool(pool);
        let a = testutil::user(&store, "alice").await;
        let b = testutil::user(&store, "bob").await;
        let c = testutil::user(&store, "carol").await;
        let team = store
            .create_project("guild", "Guild", "", a.id)
            .await
            .unwrap();
        store.create_repo(team.id, "castle").await.unwrap();
        let bp = store.personal_project(b.id).await.unwrap().unwrap();
        store
            .create_repo_with(bp.id, "open", "public", "an open repo")
            .await
            .unwrap();
        store
            .create_repo_with(bp.id, "secret", "private", "")
            .await
            .unwrap();
        let names = |v: Vec<(Project, Repository)>| {
            v.into_iter()
                .map(|(p, r)| format!("{}/{}", p.slug, r.name))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(store.readable_repos(c.id, false, None).await.unwrap()),
            ["bob/open"]
        );
        assert_eq!(
            names(store.readable_repos(b.id, false, None).await.unwrap()),
            ["bob/open", "bob/secret"]
        );
        assert_eq!(
            names(
                store
                    .readable_repos(a.id, false, Some(bp.id))
                    .await
                    .unwrap()
            ),
            ["bob/open"]
        );
        assert_eq!(
            names(store.readable_repos(c.id, true, None).await.unwrap()).len(),
            3
        );
        let r = store.repo_by_name(bp.id, "open").await.unwrap().unwrap();
        assert_eq!(
            (r.visibility.as_str(), r.description.as_str()),
            ("public", "an open repo")
        );
        store
            .set_repo_meta(r.id, "private", "now closed")
            .await
            .unwrap();
        assert!(
            store
                .readable_repos(c.id, false, None)
                .await
                .unwrap()
                .is_empty()
        );
    }
}

#[cfg(test)]
mod review_tests {
    use crate::*;
    use sqlx::PgPool;

    #[sqlx::test]
    async fn reserved_usernames_get_a_suffixed_namespace(pool: PgPool) {
        let store = Store::from_pool(pool);
        let a = testutil::user(&store, "Admin").await;
        let p = store.personal_project(a.id).await.unwrap().unwrap();
        assert_eq!(p.slug, format!("admin-{}", a.id));
    }

    #[sqlx::test]
    async fn personal_namespaces_need_no_approvals(pool: PgPool) {
        let store = Store::from_pool(pool);
        let a = testutil::user(&store, "alice").await;
        let p = store.personal_project(a.id).await.unwrap().unwrap();
        assert_eq!(
            store
                .project_settings(p.id)
                .await
                .unwrap()
                .required_approvals,
            0
        );
    }

    #[sqlx::test]
    async fn guest_members_do_not_list_private_things(pool: PgPool) {
        let store = Store::from_pool(pool);
        let a = testutil::user(&store, "alice").await;
        let g = testutil::user(&store, "gus").await;
        let team = store
            .create_project("guild", "Guild", "", a.id)
            .await
            .unwrap();
        store.create_repo(team.id, "castle").await.unwrap();
        store.set_member(team.id, g.id, Role::Guest).await.unwrap();
        assert!(
            store
                .readable_repos(g.id, false, None)
                .await
                .unwrap()
                .is_empty()
        );
        sqlx::query(
            "INSERT INTO issues (project_id, number, title, author_id, reviewer_share_permille)
             VALUES ($1, 1, 'Castle quest', $2, 100)",
        )
        .bind(team.id)
        .bind(a.id)
        .execute(&store.pool)
        .await
        .unwrap();
        assert!(
            store
                .search_quests(g.id, false, "castle", 8)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            store
                .search_quests(a.id, false, "castle", 8)
                .await
                .unwrap()
                .len(),
            1
        );
    }
}
