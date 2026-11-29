use crate::{ProjectSettings, Result, Store};

impl Store {
    pub async fn project_settings(&self, project_id: i64) -> Result<ProjectSettings> {
        Ok(sqlx::query_as::<_, ProjectSettings>(
            "SELECT required_approvals, merge_methods, reviewer_share_permille FROM projects WHERE id = $1",
        )
        .bind(project_id)
        .fetch_one(&self.pool)
        .await?)
    }

    pub async fn set_project_settings(&self, project_id: i64, s: &ProjectSettings) -> Result<()> {
        sqlx::query(
            "UPDATE projects SET required_approvals = $2, merge_methods = $3,
                reviewer_share_permille = $4 WHERE id = $1",
        )
        .bind(project_id)
        .bind(s.required_approvals)
        .bind(&s.merge_methods)
        .bind(s.reviewer_share_permille)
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
    async fn settings_roundtrip_and_check_constraint(pool: PgPool) {
        let store = Store::from_pool(pool);
        let u = testutil::user(&store, "alice").await;
        let p = store
            .create_project("guild", "Guild", "", u.id)
            .await
            .unwrap();
        let s = store.project_settings(p.id).await.unwrap();
        assert_eq!(s.required_approvals, 1);
        assert_eq!(s.merge_methods, ["merge", "squash", "ff"]);
        assert_eq!(s.reviewer_share_permille, 100);
        let new = ProjectSettings {
            required_approvals: 2,
            merge_methods: vec!["squash".into()],
            reviewer_share_permille: 250,
        };
        store.set_project_settings(p.id, &new).await.unwrap();
        assert_eq!(store.project_settings(p.id).await.unwrap(), new);
        for bad in [
            ProjectSettings {
                required_approvals: 11,
                merge_methods: vec!["merge".into()],
                reviewer_share_permille: 100,
            },
            ProjectSettings {
                required_approvals: 1,
                merge_methods: vec![],
                reviewer_share_permille: 100,
            },
            ProjectSettings {
                required_approvals: 1,
                merge_methods: vec!["rebase".into()],
                reviewer_share_permille: 100,
            },
            ProjectSettings {
                required_approvals: 1,
                merge_methods: vec!["merge".into()],
                reviewer_share_permille: 1001,
            },
        ] {
            assert!(
                store.set_project_settings(p.id, &bad).await.is_err(),
                "{bad:?}"
            );
        }
    }
}
