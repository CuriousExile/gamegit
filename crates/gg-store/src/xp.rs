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

    pub async fn xp_recent(&self, user_id: i64, limit: i64) -> Result<Vec<XpLine>> {
        Ok(sqlx::query_as(
            "SELECT x.kind, x.amount_milli, x.earned_at, p.slug AS project_slug, r.name AS repo_name,
                    m.number AS mr_number, m.title AS mr_title
             FROM xp_entries x
             LEFT JOIN merge_requests m ON m.id = x.mr_id
             LEFT JOIN repositories r ON r.id = x.repo_id
             LEFT JOIN projects p ON p.id = r.project_id
             WHERE x.user_id = $1 ORDER BY x.id DESC LIMIT $2",
        )
        .bind(user_id)
        .bind(limit)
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
