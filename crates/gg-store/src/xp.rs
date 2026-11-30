//! Experience points: immutable entries per user, repository and merge request.

use chrono::{DateTime, Utc};
use sqlx::PgConnection;

use crate::{Result, Store};

#[allow(clippy::too_many_arguments)]
pub async fn grant_xp_in(
    conn: &mut PgConnection,
    user_id: i64,
    repo_id: i64,
    mr_id: i64,
    kind: &str,
    amount_milli: i64,
    earned_at: DateTime<Utc>,
) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO xp_entries (user_id, repo_id, mr_id, kind, amount_milli, earned_at)
         VALUES ($1,$2,$3,$4,$5,$6) RETURNING id",
    )
    .bind(user_id)
    .bind(repo_id)
    .bind(mr_id)
    .bind(kind)
    .bind(amount_milli)
    .bind(earned_at)
    .fetch_one(&mut *conn)
    .await?)
}

impl Store {
    /// Net XP per user granted for a merge request (reversals included), by first grant.
    pub async fn xp_for_mr(&self, mr_id: i64) -> Result<Vec<(i64, i64)>> {
        Ok(sqlx::query_as(
            "SELECT user_id, sum(amount_milli)::BIGINT FROM xp_entries
             WHERE mr_id = $1 AND kind <> 'reversal' GROUP BY user_id ORDER BY min(id)",
        )
        .bind(mr_id)
        .fetch_all(&self.pool)
        .await?)
    }
}

/// One XP entry with its merge request, for profiles.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct XpLine {
    pub kind: String,
    pub amount_milli: i64,
    pub earned_at: DateTime<Utc>,
    pub project_slug: Option<String>,
    pub repo_name: Option<String>,
    pub mr_number: Option<i64>,
    pub mr_title: Option<String>,
}

impl Store {
    pub async fn xp_total(&self, user_id: i64) -> Result<i64> {
        Ok(sqlx::query_scalar(
            "SELECT COALESCE(sum(amount_milli), 0)::BIGINT FROM xp_entries WHERE user_id = $1",
        )
        .bind(user_id)
        .fetch_one(&self.pool)
        .await?)
    }

    /// Recent XP of `user_id`. Where it was earned is shown only if `viewer` may see that
    /// project (a member, or an admin); otherwise those fields are empty.
    pub async fn xp_recent(
        &self,
        user_id: i64,
        viewer: i64,
        viewer_admin: bool,
        limit: i64,
    ) -> Result<Vec<XpLine>> {
        Ok(sqlx::query_as(
            "WITH v AS (
                SELECT x.*, r.project_id,
                       ($3 OR EXISTS (SELECT 1 FROM project_members pm
                                      WHERE pm.project_id = r.project_id AND pm.user_id = $4)) AS visible
                FROM xp_entries x LEFT JOIN repositories r ON r.id = x.repo_id
                WHERE x.user_id = $1)
             SELECT v.kind, v.amount_milli, v.earned_at,
                    CASE WHEN v.visible THEN p.slug END AS project_slug,
                    CASE WHEN v.visible THEN r.name END AS repo_name,
                    CASE WHEN v.visible THEN m.number END AS mr_number,
                    CASE WHEN v.visible THEN m.title END AS mr_title
             FROM v
             LEFT JOIN merge_requests m ON m.id = v.mr_id
             LEFT JOIN repositories r ON r.id = v.repo_id
             LEFT JOIN projects p ON p.id = v.project_id
             ORDER BY v.id DESC LIMIT $2",
        )
        .bind(user_id)
        .bind(limit)
        .bind(viewer_admin)
        .bind(viewer)
        .fetch_all(&self.pool)
        .await?)
    }

    /// `(user, xp milli)` with positive totals in the repository, earned since `since`;
    /// highest first, ties by user id.
    pub async fn leaderboard(
        &self,
        repo_id: i64,
        since: Option<DateTime<Utc>>,
        limit: i64,
    ) -> Result<Vec<(i64, i64)>> {
        Ok(sqlx::query_as(
            "SELECT user_id, sum(amount_milli)::BIGINT AS xp FROM xp_entries
             WHERE repo_id = $1 AND ($2::TIMESTAMPTZ IS NULL OR earned_at >= $2)
             GROUP BY user_id HAVING sum(amount_milli) > 0
             ORDER BY xp DESC, user_id LIMIT $3",
        )
        .bind(repo_id)
        .bind(since)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }
}
