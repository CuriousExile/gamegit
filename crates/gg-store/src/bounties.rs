//! Quest bounties: funding from manager budgets into escrow, and exact refunds.

use serde_json::json;

use crate::{
    Account, IssueState, NewTxn, Result, Store, StoreError, TxnKind,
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
