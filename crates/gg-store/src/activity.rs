//! Commit activity for contribution calendars (M6).

use chrono::NaiveDate;

use crate::{Project, Repository, Result, Store};

/// One indexed commit: id, author email, and the day on the author's own clock.
pub struct CommitSeen {
    pub oid: String,
    pub email: String,
    pub day: NaiveDate,
}

impl Store {
    /// Records commits of `repo_id`; already known ones are ignored. Returns how many were new.
    pub async fn record_commits(&self, repo_id: i64, commits: &[CommitSeen]) -> Result<u64> {
        if commits.is_empty() {
            return Ok(0);
        }
        let oids: Vec<&str> = commits.iter().map(|c| c.oid.as_str()).collect();
        let emails: Vec<&str> = commits.iter().map(|c| c.email.as_str()).collect();
        let days: Vec<NaiveDate> = commits.iter().map(|c| c.day).collect();
        Ok(sqlx::query(
            "INSERT INTO contributions (repo_id, oid, author_email, day)
             SELECT $1, * FROM unnest($2::TEXT[], $3::TEXT[], $4::DATE[])
             ON CONFLICT DO NOTHING",
        )
        .bind(repo_id)
        .bind(&oids)
        .bind(&emails)
        .bind(&days)
        .execute(&self.pool)
        .await?
        .rows_affected())
    }

    /// Commits per day by `user_id` (matched by email) within `[from, to]`, days without
    /// commits omitted.
    pub async fn contribution_days(
        &self,
        user_id: i64,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Result<Vec<(NaiveDate, i64)>> {
        Ok(sqlx::query_as(
            "SELECT c.day, count(*) FROM contributions c JOIN users u ON lower(u.email) = lower(c.author_email)
             WHERE u.id = $1 AND c.day BETWEEN $2 AND $3
             GROUP BY c.day ORDER BY c.day",
        )
        .bind(user_id)
        .bind(from)
        .bind(to)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Repositories `user_id` committed to that `viewer` may read, most commits first
    /// (joined and filtered by the database).
    pub async fn contributed_repos(
        &self,
        user_id: i64,
        viewer: i64,
        viewer_admin: bool,
    ) -> Result<Vec<(Project, Repository, i64)>> {
        let rows = sqlx::query(&format!(
            "WITH mine AS (
                 SELECT c.repo_id, count(*) AS commits FROM contributions c
                 JOIN users u ON lower(u.email) = lower(c.author_email)
                 WHERE u.id = $2 GROUP BY c.repo_id)
             SELECT {pcols}, {rcols}, mine.commits
             FROM mine JOIN repositories r ON r.id = mine.repo_id JOIN projects p ON p.id = r.project_id
             WHERE $3 OR r.visibility = 'public' OR {member}
             ORDER BY mine.commits DESC, p.slug, r.name",
            pcols = crate::projects::COLS,
            rcols = crate::repos::REPO_COLS_AS,
            member = crate::repos::MEMBER_OF_P,
        ))
        .bind(viewer)
        .bind(user_id)
        .bind(viewer_admin)
        .fetch_all(&self.pool)
        .await?;
        use sqlx::Row;
        rows.iter()
            .map(|row| {
                let (p, r) = crate::repos::project_repo_row(row)?;
                Ok((p, r, row.try_get::<i64, _>("commits")?))
            })
            .collect::<std::result::Result<Vec<_>, sqlx::Error>>()
            .map_err(Into::into)
    }

    /// Repositories whose history has not been indexed yet.
    pub async fn unindexed_repos(&self) -> Result<Vec<Repository>> {
        Ok(sqlx::query_as(
            "SELECT id, project_id, name, default_branch, created_at, visibility, description
             FROM repositories WHERE NOT activity_indexed ORDER BY id",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn mark_indexed(&self, repo_id: i64) -> Result<()> {
        sqlx::query("UPDATE repositories SET activity_indexed = true WHERE id = $1")
            .bind(repo_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::CommitSeen;
    use crate::*;
    use chrono::NaiveDate;
    use sqlx::PgPool;

    fn seen(oid: &str, email: &str, day: &str) -> CommitSeen {
        CommitSeen {
            oid: oid.into(),
            email: email.into(),
            day: day.parse().unwrap(),
        }
    }

    #[sqlx::test]
    async fn counts_by_email_and_hides_unreadable_repos(pool: PgPool) {
        let store = Store::from_pool(pool);
        let a = testutil::user(&store, "alice").await;
        let b = testutil::user(&store, "bob").await;
        let team = store
            .create_project("guild", "Guild", "", a.id)
            .await
            .unwrap();
        let secret = store.create_repo(team.id, "castle").await.unwrap();
        let ap = store.personal_project(a.id).await.unwrap().unwrap();
        let open = store
            .create_repo_with(ap.id, "open", "public", "")
            .await
            .unwrap();
        let email = a.email.to_uppercase();
        let n = store
            .record_commits(
                secret.id,
                &[
                    seen("c1", &email, "2026-11-02"),
                    seen("c2", &a.email, "2026-11-02"),
                    seen("c3", "stranger@x.test", "2026-11-02"),
                ],
            )
            .await
            .unwrap();
        assert_eq!(n, 3);
        // Re-recording is idempotent.
        assert_eq!(
            store
                .record_commits(secret.id, &[seen("c1", &email, "2026-11-02")])
                .await
                .unwrap(),
            0
        );
        store
            .record_commits(open.id, &[seen("o1", &a.email, "2026-11-05")])
            .await
            .unwrap();
        let from: NaiveDate = "2026-01-01".parse().unwrap();
        let to: NaiveDate = "2026-12-31".parse().unwrap();
        let days = store.contribution_days(a.id, from, to).await.unwrap();
        assert_eq!(
            days,
            [
                ("2026-11-02".parse().unwrap(), 2),
                ("2026-11-05".parse().unwrap(), 1)
            ]
        );
        assert!(
            store
                .contribution_days(b.id, from, to)
                .await
                .unwrap()
                .is_empty()
        );
        let names = |v: Vec<(Project, Repository, i64)>| {
            v.into_iter()
                .map(|(p, r, n)| format!("{}/{}:{n}", p.slug, r.name))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(store.contributed_repos(a.id, a.id, false).await.unwrap()),
            ["guild/castle:2", "alice/open:1"]
        );
        assert_eq!(
            names(store.contributed_repos(a.id, b.id, false).await.unwrap()),
            ["alice/open:1"]
        );
        assert_eq!(store.unindexed_repos().await.unwrap().len(), 2);
        store.mark_indexed(open.id).await.unwrap();
        assert_eq!(store.unindexed_repos().await.unwrap()[0].id, secret.id);
    }
}
