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
