use crate::{ProjectSettings, Result, Store};

impl Store {
    pub async fn project_settings(&self, project_id: i64) -> Result<ProjectSettings> {
        Ok(sqlx::query_as::<_, ProjectSettings>(
            "SELECT required_approvals, merge_methods FROM projects WHERE id = $1",
        )
        .bind(project_id)
        .fetch_one(&self.pool)
        .await?)
    }

    pub async fn set_project_settings(&self, project_id: i64, s: &ProjectSettings) -> Result<()> {
        sqlx::query(
            "UPDATE projects SET required_approvals = $2, merge_methods = $3 WHERE id = $1",
        )
        .bind(project_id)
        .bind(s.required_approvals)
        .bind(&s.merge_methods)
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
        let new = ProjectSettings {
            required_approvals: 2,
            merge_methods: vec!["squash".into()],
        };
        store.set_project_settings(p.id, &new).await.unwrap();
        assert_eq!(store.project_settings(p.id).await.unwrap(), new);
        for bad in [
            ProjectSettings {
                required_approvals: 11,
                merge_methods: vec!["merge".into()],
            },
            ProjectSettings {
                required_approvals: 1,
                merge_methods: vec![],
            },
            ProjectSettings {
                required_approvals: 1,
                merge_methods: vec!["rebase".into()],
            },
        ] {
            assert!(
                store.set_project_settings(p.id, &bad).await.is_err(),
                "{bad:?}"
            );
        }
    }
}
