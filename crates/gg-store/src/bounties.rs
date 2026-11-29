//! Quest bounties: funding from manager budgets into escrow, and exact refunds.

use crate::{Result, Store};

impl Store {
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
