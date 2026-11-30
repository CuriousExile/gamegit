//! Quest bounties: funding from manager budgets into escrow, and exact refunds.

use serde_json::json;
use sqlx::PgConnection;

use crate::{
    Account, IssueState, NewTxn, Payout, Result, Store, StoreError, TxnKind,
    audit::audit_in,
    issues::{event_in, lock_issue},
    ledger::{post_txn_in, txn_legs_in},
};

/// Largest single bounty contribution.
pub const MAX_BOUNTY: i64 = 1_000_000_000_000;

impl Store {
    /// Moves `amount` from the manager's budget (or the mint, R18) into the quest's escrow.
    pub async fn fund_issue(
        &self,
        issue_id: i64,
        manager_id: i64,
        amount: i64,
        from_mint: bool,
    ) -> Result<i64> {
        if !(1..=MAX_BOUNTY).contains(&amount) {
            return Err(StoreError::Invalid("bounty out of range".into()));
        }
        let mut tx = self.pool.begin().await?;
        let issue = lock_issue(&mut tx, issue_id).await?;
        if issue.state != IssueState::Open {
            return Err(StoreError::Conflict("closed".into()));
        }
        let source = if from_mint {
            Account::mint()
        } else {
            Account::budget(manager_id)
        };
        let txn = post_txn_in(
            &mut tx,
            &NewTxn {
                kind: TxnKind::Bounty,
                actor_id: Some(manager_id),
                issue_id: Some(issue_id),
                memo: format!("bounty for #{}", issue.number),
                legs: vec![(source, -amount), (Account::escrow(issue_id), amount)],
                ..Default::default()
            },
        )
        .await?;
        event_in(
            &mut tx,
            issue_id,
            Some(manager_id),
            "funded",
            json!({ "amount": amount }),
        )
        .await?;
        tx.commit().await?;
        Ok(txn)
    }

    /// Gold currently held for the quest.
    pub async fn bounty(&self, issue_id: i64) -> Result<i64> {
        self.balance(&Account::escrow(issue_id)).await
    }

    /// Closes an open quest without resolving it: every unrefunded bounty goes back exactly
    /// where it came from (ignoring the cap, R13). `false` if it was not open.
    pub async fn cancel_issue(&self, issue_id: i64, actor_id: i64) -> Result<bool> {
        let mut tx = self.pool.begin().await?;
        let issue = lock_issue(&mut tx, issue_id).await?;
        if issue.state != IssueState::Open {
            return Ok(false);
        }
        let fundings: Vec<i64> = sqlx::query_scalar(
            "SELECT t.id FROM ledger_txns t WHERE t.issue_id = $1 AND t.kind = 'bounty'
               AND NOT EXISTS (SELECT 1 FROM ledger_txns r WHERE r.reverses_txn_id = t.id)
             ORDER BY t.id",
        )
        .bind(issue_id)
        .fetch_all(&mut *tx)
        .await?;
        let mut refunded = 0;
        for f in fundings {
            let legs: Vec<(Account, i64)> = txn_legs_in(&mut tx, f)
                .await?
                .into_iter()
                .map(|(a, amount)| (a, -amount))
                .collect();
            refunded += legs
                .iter()
                .filter(|(a, _)| *a == Account::escrow(issue_id))
                .map(|(_, v)| -v)
                .sum::<i64>();
            post_txn_in(
                &mut tx,
                &NewTxn {
                    kind: TxnKind::Refund,
                    actor_id: Some(actor_id),
                    issue_id: Some(issue_id),
                    reverses: Some(f),
                    memo: format!("refund: #{} cancelled", issue.number),
                    legs,
                    ..Default::default()
                },
            )
            .await?;
        }
        sqlx::query(
            "UPDATE issues SET state = 'closed', assignee_id = NULL, closed_at = now(),
                updated_at = now() WHERE id = $1",
        )
        .bind(issue_id)
        .execute(&mut *tx)
        .await?;
        if refunded > 0 {
            event_in(
                &mut tx,
                issue_id,
                Some(actor_id),
                "refunded",
                json!({ "amount": refunded }),
            )
            .await?;
        }
        event_in(&mut tx, issue_id, Some(actor_id), "closed", json!({})).await?;
        audit_in(
            &mut tx,
            Some(actor_id),
            "quest.cancel",
            json!({ "issue": issue_id, "refunded": refunded }),
        )
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Payouts made for a merge request: `(issue number, user, gold)` in payout order.
    pub async fn payouts_for_mr(&self, mr_id: i64) -> Result<Vec<(i64, i64, i64)>> {
        Ok(sqlx::query_as(
            "SELECT i.number, a.owner_id, e.amount FROM ledger_txns t
             JOIN issues i ON i.id = t.issue_id
             JOIN ledger_entries e ON e.txn_id = t.id
             JOIN accounts a ON a.id = e.account_id AND a.kind = 'wallet'
             WHERE t.mr_id = $1 AND t.kind = 'payout' ORDER BY t.id, e.id",
        )
        .bind(mr_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// `(manager, amount)` per funder with a bounty that has not been refunded, by first funding.
    pub async fn funders(&self, issue_id: i64) -> Result<Vec<(i64, i64)>> {
        Ok(sqlx::query_as(
            "SELECT t.actor_id, sum(e.amount)::BIGINT FROM ledger_txns t
             JOIN ledger_entries e ON e.txn_id = t.id
             JOIN accounts a ON a.id = e.account_id AND a.kind = 'escrow'
             WHERE t.issue_id = $1 AND t.kind = 'bounty' AND t.actor_id IS NOT NULL
               AND NOT EXISTS (SELECT 1 FROM ledger_txns r WHERE r.reverses_txn_id = t.id)
             GROUP BY t.actor_id ORDER BY min(t.id)",
        )
        .bind(issue_id)
        .fetch_all(&self.pool)
        .await?)
    }
}

/// Users whose bounty contributions to the issue are still in place.
pub async fn funders_in(conn: &mut PgConnection, issue_id: i64) -> Result<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT DISTINCT t.actor_id FROM ledger_txns t WHERE t.issue_id = $1 AND t.kind = 'bounty'
           AND t.actor_id IS NOT NULL
           AND NOT EXISTS (SELECT 1 FROM ledger_txns r WHERE r.reverses_txn_id = t.id)",
    )
    .bind(issue_id)
    .fetch_all(&mut *conn)
    .await?)
}

/// R2's split of `bounty`: `(developer share, per-reviewer share)`.
pub fn split(bounty: i64, share_permille: i32, reviewers: usize) -> (i64, i64) {
    if reviewers == 0 {
        return (bounty, 0);
    }
    let pool = (bounty as i128 * share_permille as i128 / 1000) as i64;
    let each = pool / reviewers as i64;
    (bounty - each * reviewers as i64, each)
}

/// Resolves and pays every quest the merge request links that it may resolve (R2): open
/// and unassigned or assigned to the author. Runs inside the merge transaction.
pub async fn pay_quests_in(
    conn: &mut PgConnection,
    mr_id: i64,
    author_id: i64,
    reviewers: &[i64],
) -> Result<Vec<Payout>> {
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT issue_id FROM mr_issue_links WHERE mr_id = $1 ORDER BY issue_id",
    )
    .bind(mr_id)
    .fetch_all(&mut *conn)
    .await?;
    let mut out = Vec::new();
    for id in ids {
        let issue = lock_issue(conn, id).await?;
        if issue.state != IssueState::Open || issue.assignee_id.is_some_and(|a| a != author_id) {
            continue;
        }
        // Funders can't pay their own gold to themselves (finding 3).
        let funders = funders_in(conn, id).await?;
        if funders.contains(&author_id) {
            continue;
        }
        let reviewers: Vec<i64> = reviewers
            .iter()
            .copied()
            .filter(|r| !funders.contains(r))
            .collect();
        let bounty: i64 = sqlx::query_scalar(
            "SELECT balance FROM accounts WHERE kind = 'escrow' AND owner_id = $1 FOR UPDATE",
        )
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?
        .unwrap_or(0);
        let (dev, each) = split(bounty, issue.reviewer_share_permille, reviewers.len());
        let mut legs: Vec<(i64, i64)> = vec![(author_id, dev)];
        legs.extend(reviewers.iter().map(|r| (*r, each)));
        legs.retain(|(_, g)| *g > 0);
        sqlx::query(
            "UPDATE issues SET state = 'closed', closed_by_mr_id = $2, closed_at = now(),
                updated_at = now() WHERE id = $1",
        )
        .bind(id)
        .bind(mr_id)
        .execute(&mut *conn)
        .await?;
        event_in(
            conn,
            id,
            Some(author_id),
            "resolved",
            json!({ "mr": mr_id }),
        )
        .await?;
        if bounty > 0 {
            let mut txn_legs = vec![(Account::escrow(id), -bounty)];
            txn_legs.extend(legs.iter().map(|(u, g)| (Account::wallet(*u), *g)));
            post_txn_in(
                conn,
                &NewTxn {
                    kind: TxnKind::Payout,
                    actor_id: Some(author_id),
                    issue_id: Some(id),
                    mr_id: Some(mr_id),
                    memo: format!("bounty for #{}", issue.number),
                    legs: txn_legs,
                    ..Default::default()
                },
            )
            .await?;
            event_in(
                conn,
                id,
                Some(author_id),
                "paid",
                json!({ "legs": legs.iter().map(|(u, g)| json!({"user": u, "gold": g})).collect::<Vec<_>>() }),
            )
            .await?;
        }
        out.push(Payout {
            issue_number: issue.number,
            legs,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::split;

    #[test]
    fn split_follows_r2() {
        assert_eq!(split(1000, 100, 1), (900, 100));
        assert_eq!(split(1001, 100, 3), (902, 33));
        assert_eq!(split(1000, 100, 0), (1000, 0));
        assert_eq!(split(5, 100, 2), (5, 0));
        assert_eq!(split(1000, 1000, 3), (1, 333));
    }
}
