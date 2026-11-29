//! Exact reversal of a reverted merge request's XP, gold and quests (spec 5.4, R5).

use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::PgConnection;

use crate::{
    NewTxn, Result, Store, TxnKind,
    issues::{event_in, lock_issue},
    ledger::{post_txn_in, txn_legs_in},
};

/// Reverses `original` once: negated XP (same `earned_at`, R9), mirrored payouts (wallets may
/// go negative), negated score history, and its resolved quests reopened with their escrow
/// refilled. `false` if it was already reversed.
pub async fn reverse_mr_in(
    conn: &mut PgConnection,
    original: i64,
    reverting_mr: Option<i64>,
    commit_oid: Option<&str>,
) -> Result<bool> {
    let inserted: Option<i64> = sqlx::query_scalar(
        "INSERT INTO reversals (original_mr_id, reverting_mr_id, commit_oid) VALUES ($1,$2,$3)
         ON CONFLICT (original_mr_id) DO NOTHING RETURNING original_mr_id",
    )
    .bind(original)
    .bind(reverting_mr)
    .bind(commit_oid)
    .fetch_optional(&mut *conn)
    .await?;
    if inserted.is_none() {
        return Ok(false);
    }
    let issues: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM issues WHERE closed_by_mr_id = $1 ORDER BY id")
            .bind(original)
            .fetch_all(&mut *conn)
            .await?;
    for &id in &issues {
        lock_issue(conn, id).await?;
    }
    sqlx::query(
        "INSERT INTO xp_entries (user_id, repo_id, mr_id, kind, amount_milli, earned_at, reverses_id)
         SELECT x.user_id, x.repo_id, x.mr_id, 'reversal', -x.amount_milli, x.earned_at, x.id
         FROM xp_entries x
         WHERE x.mr_id = $1 AND x.kind <> 'reversal'
           AND NOT EXISTS (SELECT 1 FROM xp_entries r WHERE r.reverses_id = x.id)
         ORDER BY x.id",
    )
    .bind(original)
    .execute(&mut *conn)
    .await?;
    let payouts: Vec<(i64, Option<i64>)> = sqlx::query_as(
        "SELECT t.id, t.issue_id FROM ledger_txns t WHERE t.mr_id = $1 AND t.kind = 'payout'
           AND NOT EXISTS (SELECT 1 FROM ledger_txns r WHERE r.reverses_txn_id = t.id)
         ORDER BY t.id",
    )
    .bind(original)
    .fetch_all(&mut *conn)
    .await?;
    for (txn, issue) in payouts {
        let legs = txn_legs_in(conn, txn)
            .await?
            .into_iter()
            .map(|(a, v)| (a, -v))
            .collect();
        post_txn_in(
            conn,
            &NewTxn {
                kind: TxnKind::Reversal,
                issue_id: issue,
                mr_id: Some(original),
                reverses: Some(txn),
                memo: "merge request reverted".into(),
                legs,
                ..Default::default()
            },
        )
        .await?;
    }
    sqlx::query(
        "INSERT INTO score_history (repo_id, author_id, mr_id, group_key, raw_milli, merged_at)
         SELECT repo_id, author_id, mr_id, group_key, -raw_milli, merged_at FROM score_history
         WHERE mr_id = $1 AND raw_milli > 0",
    )
    .bind(original)
    .execute(&mut *conn)
    .await?;
    // The reverted units are gone again: re-adding them within the window is re-adding
    // recently removed code (user decision 2026-11-30), however the revert was made.
    sqlx::query(
        "INSERT INTO shape_events (repo_id, mr_id, shape, kind, at)
         SELECT repo_id, mr_id, shape, 'removed', now() FROM shape_events
         WHERE mr_id = $1 AND kind = 'added'",
    )
    .bind(original)
    .execute(&mut *conn)
    .await?;
    for id in issues {
        sqlx::query(
            "UPDATE issues SET state = 'open', assignee_id = NULL, closed_by_mr_id = NULL,
                closed_at = NULL, updated_at = now() WHERE id = $1",
        )
        .bind(id)
        .execute(&mut *conn)
        .await?;
        event_in(
            conn,
            id,
            None,
            "reversed",
            json!({ "mr": original, "by_mr": reverting_mr, "commit": commit_oid }),
        )
        .await?;
    }
    Ok(true)
}

/// A merged merge request that may be reverted: its id and final report.
#[derive(Debug, Clone)]
pub struct RevertCandidate {
    pub mr_id: i64,
    pub report: serde_json::Value,
}

impl Store {
    pub async fn reverse_mr(
        &self,
        original: i64,
        reverting_mr: Option<i64>,
        commit_oid: Option<&str>,
    ) -> Result<bool> {
        let mut tx = self.pool.begin().await?;
        let done = reverse_mr_in(&mut tx, original, reverting_mr, commit_oid).await?;
        tx.commit().await?;
        Ok(done)
    }

    /// `(reverting MR id, commit)` if `mr_id` was reversed.
    pub async fn reversal_of(&self, mr_id: i64) -> Result<Option<(Option<i64>, Option<String>)>> {
        Ok(sqlx::query_as(
            "SELECT reverting_mr_id, commit_oid FROM reversals WHERE original_mr_id = $1",
        )
        .bind(mr_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Merge requests `mr_id` reversed.
    pub async fn reversed_by(&self, mr_id: i64) -> Result<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT original_mr_id FROM reversals WHERE reverting_mr_id = $1 ORDER BY original_mr_id",
        )
        .bind(mr_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// The merged, scored, not yet reversed merge request of `repo_id` whose merge commit or
    /// head is `oid`, optionally only those that targeted `branch`.
    pub async fn merged_mr_by_oid(
        &self,
        repo_id: i64,
        oid: &str,
        branch: Option<&str>,
    ) -> Result<Option<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT m.id FROM merge_requests m
             WHERE m.repo_id = $1 AND m.state = 'merged' AND (m.merge_commit_oid = $2 OR m.head_oid = $2)
               AND ($3::TEXT IS NULL OR m.target_branch = $3)
               AND EXISTS (SELECT 1 FROM mr_scores s WHERE s.mr_id = m.id AND s.is_final)
             ORDER BY m.merged_at DESC LIMIT 1",
        )
        .bind(repo_id)
        .bind(oid)
        .bind(branch)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Recently merged merge requests with a positive final score that were not reversed,
    /// newest first (R4 b).
    pub async fn revert_candidates(
        &self,
        repo_id: i64,
        since: DateTime<Utc>,
        exclude: i64,
        limit: i64,
    ) -> Result<Vec<RevertCandidate>> {
        let rows: Vec<(i64, serde_json::Value)> = sqlx::query_as(
            "SELECT m.id, s.report FROM merge_requests m
             JOIN mr_scores s ON s.mr_id = m.id AND s.is_final
             WHERE m.repo_id = $1 AND m.state = 'merged' AND m.merged_at >= $2 AND m.id <> $3
               AND s.total_milli > 0 AND s.status = 'ready'
               AND NOT EXISTS (SELECT 1 FROM reversals r WHERE r.original_mr_id = m.id)
             ORDER BY m.merged_at DESC LIMIT $4",
        )
        .bind(repo_id)
        .bind(since)
        .bind(exclude)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(mr_id, report)| RevertCandidate { mr_id, report })
            .collect())
    }
}
