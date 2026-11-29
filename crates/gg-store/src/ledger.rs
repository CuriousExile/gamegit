//! Double-entry gold ledger.
//!
//! Every movement of gold is one transaction whose legs sum to zero. Entries are immutable;
//! accounts cache their balance, updated under row locks taken in ascending id order.
//! Triggers in `0003_ledger.sql` enforce the same invariants a second time.

use std::fmt;

use chrono::{DateTime, Utc};
use sqlx::PgConnection;

use crate::{Result, Store, StoreError};

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    sqlx::Type,
    serde::Serialize,
    serde::Deserialize,
)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum AccountKind {
    Mint,
    Budget,
    Escrow,
    Wallet,
    ShopEscrow,
    ShopSpent,
}

impl AccountKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            AccountKind::Mint => "mint",
            AccountKind::Budget => "budget",
            AccountKind::Escrow => "escrow",
            AccountKind::Wallet => "wallet",
            AccountKind::ShopEscrow => "shop_escrow",
            AccountKind::ShopSpent => "shop_spent",
        }
    }
}

/// An account: a kind plus its owner (a user for budgets and wallets, an issue for escrow).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Account {
    pub kind: AccountKind,
    pub owner: Option<i64>,
}

impl Account {
    pub fn mint() -> Account {
        Account {
            kind: AccountKind::Mint,
            owner: None,
        }
    }
    pub fn budget(user: i64) -> Account {
        Account {
            kind: AccountKind::Budget,
            owner: Some(user),
        }
    }
    pub fn escrow(issue: i64) -> Account {
        Account {
            kind: AccountKind::Escrow,
            owner: Some(issue),
        }
    }
    pub fn wallet(user: i64) -> Account {
        Account {
            kind: AccountKind::Wallet,
            owner: Some(user),
        }
    }
    pub fn shop_escrow() -> Account {
        Account {
            kind: AccountKind::ShopEscrow,
            owner: None,
        }
    }
    pub fn shop_spent() -> Account {
        Account {
            kind: AccountKind::ShopSpent,
            owner: None,
        }
    }
}

impl fmt::Display for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.owner {
            Some(o) => write!(f, "{}:{o}", self.kind.as_str()),
            None => f.write_str(self.kind.as_str()),
        }
    }
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, sqlx::Type, serde::Serialize, serde::Deserialize,
)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum TxnKind {
    #[default]
    Allowance,
    Bounty,
    Refund,
    Payout,
    Reversal,
    Purchase,
    Fulfil,
    ShopRefund,
}

#[derive(Debug, Clone, Default)]
pub struct NewTxn {
    pub kind: TxnKind,
    pub actor_id: Option<i64>,
    pub issue_id: Option<i64>,
    pub mr_id: Option<i64>,
    pub purchase_id: Option<i64>,
    pub reverses: Option<i64>,
    pub memo: String,
    pub legs: Vec<(Account, i64)>,
}

/// One entry of an account's history, with its transaction.
#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize)]
pub struct LedgerLine {
    pub txn_id: i64,
    pub kind: TxnKind,
    pub amount: i64,
    pub balance_after: i64,
    pub memo: String,
    pub issue_id: Option<i64>,
    pub mr_id: Option<i64>,
    pub purchase_id: Option<i64>,
    pub actor_id: Option<i64>,
    pub created_at: DateTime<Utc>,
}

/// R10: only the mint may be negative, plus wallets while a reversal reclaims gold.
fn may_go_negative(kind: AccountKind, txn: TxnKind) -> bool {
    kind == AccountKind::Mint || (kind == AccountKind::Wallet && txn == TxnKind::Reversal)
}

/// Posts `t` inside the caller's transaction and returns its id.
pub async fn post_txn_in(conn: &mut PgConnection, t: &NewTxn) -> Result<i64> {
    if t.legs.len() < 2 {
        return Err(StoreError::Invalid("a transaction needs two legs".into()));
    }
    if t.legs.iter().any(|(_, a)| *a == 0) {
        return Err(StoreError::Invalid("zero-amount leg".into()));
    }
    let mut sum: i128 = 0;
    for (_, a) in &t.legs {
        sum += *a as i128;
    }
    if sum != 0 {
        return Err(StoreError::Invalid(
            "transaction legs do not balance".into(),
        ));
    }
    let mut accts: Vec<Account> = t.legs.iter().map(|(a, _)| *a).collect();
    accts.sort();
    if accts.windows(2).any(|w| w[0] == w[1]) {
        return Err(StoreError::Invalid("account appears twice".into()));
    }
    let kinds: Vec<&str> = accts.iter().map(|a| a.kind.as_str()).collect();
    let owners: Vec<i64> = accts.iter().map(|a| a.owner.unwrap_or(0)).collect();
    let nulls: Vec<bool> = accts.iter().map(|a| a.owner.is_none()).collect();
    sqlx::query(
        "INSERT INTO accounts (kind, owner_id)
         SELECT k, CASE WHEN n THEN NULL ELSE o END FROM unnest($1::TEXT[], $2::BIGINT[], $3::BOOL[]) AS l(k, o, n)
         ON CONFLICT (kind, COALESCE(owner_id, 0)) DO NOTHING",
    )
    .bind(&kinds)
    .bind(&owners)
    .bind(&nulls)
    .execute(&mut *conn)
    .await?;
    let rows: Vec<(i64, AccountKind, Option<i64>, i64)> = sqlx::query_as(
        "SELECT a.id, a.kind, a.owner_id, a.balance FROM accounts a
         JOIN unnest($1::TEXT[], $2::BIGINT[]) AS l(k, o) ON a.kind = l.k AND COALESCE(a.owner_id, 0) = l.o
         ORDER BY a.id FOR UPDATE OF a",
    )
    .bind(&kinds)
    .bind(&owners)
    .fetch_all(&mut *conn)
    .await?;
    let mut legs = Vec::with_capacity(t.legs.len());
    for (id, kind, owner, balance) in rows {
        let acct = Account { kind, owner };
        let amount = t
            .legs
            .iter()
            .find(|(a, _)| *a == acct)
            .map(|(_, a)| *a)
            .ok_or_else(|| StoreError::Invalid(format!("account {acct} not found")))?;
        let after = balance
            .checked_add(amount)
            .ok_or_else(|| StoreError::Invalid("amount overflow".into()))?;
        if after < 0 && amount < 0 && !may_go_negative(kind, t.kind) {
            return Err(StoreError::InsufficientFunds {
                account: acct.to_string(),
            });
        }
        legs.push((id, amount, after));
    }
    let reversal = if t.kind == TxnKind::Reversal {
        "on"
    } else {
        "off"
    };
    sqlx::query("SELECT set_config('gamegit.reversal', $1, true)")
        .bind(reversal)
        .execute(&mut *conn)
        .await?;
    let txn_id: i64 = sqlx::query_scalar(
        "INSERT INTO ledger_txns (kind, actor_id, issue_id, mr_id, purchase_id, reverses_txn_id, memo)
         VALUES ($1,$2,$3,$4,$5,$6,$7) RETURNING id",
    )
    .bind(t.kind)
    .bind(t.actor_id)
    .bind(t.issue_id)
    .bind(t.mr_id)
    .bind(t.purchase_id)
    .bind(t.reverses)
    .bind(&t.memo)
    .fetch_one(&mut *conn)
    .await?;
    for (id, amount, after) in legs {
        sqlx::query(
            "INSERT INTO ledger_entries (txn_id, account_id, amount, balance_after) VALUES ($1,$2,$3,$4)",
        )
        .bind(txn_id)
        .bind(id)
        .bind(amount)
        .bind(after)
        .execute(&mut *conn)
        .await?;
        sqlx::query("UPDATE accounts SET balance = $2 WHERE id = $1")
            .bind(id)
            .bind(after)
            .execute(&mut *conn)
            .await?;
    }
    Ok(txn_id)
}

impl Store {
    /// Posts `t` in its own database transaction.
    pub async fn post_txn(&self, t: &NewTxn) -> Result<i64> {
        let mut tx = self.pool.begin().await?;
        let id = post_txn_in(&mut tx, t).await?;
        tx.commit().await?;
        Ok(id)
    }

    /// Current balance; 0 for an account that never moved.
    pub async fn balance(&self, a: &Account) -> Result<i64> {
        balance_in(&mut *self.pool.acquire().await?, a).await
    }

    /// The account's entries, newest first, older than `before_txn` when given.
    pub async fn ledger(
        &self,
        a: &Account,
        before_txn: Option<i64>,
        limit: i64,
    ) -> Result<Vec<LedgerLine>> {
        Ok(sqlx::query_as(
            "SELECT t.id AS txn_id, t.kind, e.amount, e.balance_after, t.memo, t.issue_id, t.mr_id,
                    t.purchase_id, t.actor_id, t.created_at
             FROM ledger_entries e JOIN ledger_txns t ON t.id = e.txn_id
             JOIN accounts a ON a.id = e.account_id
             WHERE a.kind = $1 AND COALESCE(a.owner_id, 0) = $2 AND ($3::BIGINT IS NULL OR t.id < $3)
             ORDER BY t.id DESC LIMIT $4",
        )
        .bind(a.kind.as_str())
        .bind(a.owner.unwrap_or(0))
        .bind(before_txn)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }
}

/// The legs of a posted transaction.
pub async fn txn_legs_in(conn: &mut PgConnection, txn_id: i64) -> Result<Vec<(Account, i64)>> {
    let rows: Vec<(AccountKind, Option<i64>, i64)> = sqlx::query_as(
        "SELECT a.kind, a.owner_id, e.amount FROM ledger_entries e
         JOIN accounts a ON a.id = e.account_id WHERE e.txn_id = $1 ORDER BY e.id",
    )
    .bind(txn_id)
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(kind, owner, amount)| (Account { kind, owner }, amount))
        .collect())
}

pub async fn balance_in(conn: &mut PgConnection, a: &Account) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT balance FROM accounts WHERE kind = $1 AND COALESCE(owner_id, 0) = $2",
    )
    .bind(a.kind.as_str())
    .bind(a.owner.unwrap_or(0))
    .fetch_optional(&mut *conn)
    .await?
    .unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use crate::*;
    use sqlx::PgPool;

    fn txn(kind: TxnKind, legs: Vec<(Account, i64)>) -> NewTxn {
        NewTxn {
            kind,
            memo: "test".into(),
            legs,
            ..Default::default()
        }
    }

    async fn fund_budget(store: &Store, user: i64, amount: i64) {
        store
            .post_txn(&txn(
                TxnKind::Allowance,
                vec![(Account::mint(), -amount), (Account::budget(user), amount)],
            ))
            .await
            .unwrap();
    }

    #[sqlx::test]
    async fn transfer_moves_balance_and_records_entries(pool: PgPool) {
        let store = Store::from_pool(pool);
        let a = testutil::user(&store, "alice").await;
        let b = testutil::user(&store, "bob").await;
        fund_budget(&store, a.id, 100).await;
        let id = store
            .post_txn(&txn(
                TxnKind::Payout,
                vec![(Account::budget(a.id), -40), (Account::wallet(b.id), 40)],
            ))
            .await
            .unwrap();
        assert_eq!(store.balance(&Account::budget(a.id)).await.unwrap(), 60);
        assert_eq!(store.balance(&Account::wallet(b.id)).await.unwrap(), 40);
        assert_eq!(store.balance(&Account::mint()).await.unwrap(), -100);
        let lines = store
            .ledger(&Account::wallet(b.id), None, 10)
            .await
            .unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].txn_id, id);
        assert_eq!(lines[0].amount, 40);
        assert_eq!(lines[0].balance_after, 40);
        assert_eq!(lines[0].kind, TxnKind::Payout);
    }

    #[sqlx::test]
    async fn unbalanced_txn_rejected(pool: PgPool) {
        let store = Store::from_pool(pool);
        let a = testutil::user(&store, "alice").await;
        let err = store
            .post_txn(&txn(
                TxnKind::Allowance,
                vec![(Account::mint(), -4), (Account::budget(a.id), 5)],
            ))
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::Invalid(_)), "{err:?}");
        for bad in [
            vec![(Account::mint(), 0), (Account::budget(a.id), 0)],
            vec![(Account::mint(), 0)],
            vec![(Account::mint(), -1), (Account::mint(), 1)],
        ] {
            let err = store
                .post_txn(&txn(TxnKind::Allowance, bad))
                .await
                .unwrap_err();
            assert!(matches!(err, StoreError::Invalid(_)), "{err:?}");
        }
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM ledger_txns")
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert_eq!(n, 0);
    }

    #[sqlx::test]
    async fn overdraw_rejected_except_mint(pool: PgPool) {
        let store = Store::from_pool(pool);
        let a = testutil::user(&store, "alice").await;
        let b = testutil::user(&store, "bob").await;
        fund_budget(&store, a.id, 10).await;
        let err = store
            .post_txn(&txn(
                TxnKind::Bounty,
                vec![(Account::budget(a.id), -11), (Account::wallet(b.id), 11)],
            ))
            .await
            .unwrap_err();
        assert!(
            matches!(err, StoreError::InsufficientFunds { .. }),
            "{err:?}"
        );
        assert_eq!(store.balance(&Account::budget(a.id)).await.unwrap(), 10);
        store
            .post_txn(&txn(
                TxnKind::Allowance,
                vec![(Account::mint(), -1000), (Account::wallet(b.id), 1000)],
            ))
            .await
            .unwrap();
        assert_eq!(store.balance(&Account::mint()).await.unwrap(), -1010);
    }

    #[sqlx::test]
    async fn wallet_may_go_negative_only_in_reversal(pool: PgPool) {
        let store = Store::from_pool(pool);
        let a = testutil::user(&store, "alice").await;
        let err = store
            .post_txn(&txn(
                TxnKind::Purchase,
                vec![(Account::wallet(a.id), -5), (Account::shop_escrow(), 5)],
            ))
            .await
            .unwrap_err();
        assert!(
            matches!(err, StoreError::InsufficientFunds { .. }),
            "{err:?}"
        );
        store
            .post_txn(&txn(
                TxnKind::Reversal,
                vec![(Account::wallet(a.id), -5), (Account::escrow(1), 5)],
            ))
            .await
            .unwrap();
        assert_eq!(store.balance(&Account::wallet(a.id)).await.unwrap(), -5);
        // A reversal may not overdraw anything but wallets.
        let err = store
            .post_txn(&txn(
                TxnKind::Reversal,
                vec![(Account::budget(a.id), -5), (Account::wallet(a.id), 5)],
            ))
            .await
            .unwrap_err();
        assert!(
            matches!(err, StoreError::InsufficientFunds { .. }),
            "{err:?}"
        );
    }

    #[sqlx::test]
    async fn entries_are_immutable(pool: PgPool) {
        let store = Store::from_pool(pool);
        let a = testutil::user(&store, "alice").await;
        fund_budget(&store, a.id, 10).await;
        for sql in [
            "UPDATE ledger_entries SET amount = amount * 2",
            "DELETE FROM ledger_entries",
            "UPDATE ledger_txns SET memo = 'x'",
            "DELETE FROM ledger_txns",
        ] {
            assert!(
                sqlx::query(sql).execute(&store.pool).await.is_err(),
                "{sql} must fail"
            );
        }
    }

    #[sqlx::test]
    async fn raw_sql_cannot_unbalance(pool: PgPool) {
        let store = Store::from_pool(pool);
        let a = testutil::user(&store, "alice").await;
        fund_budget(&store, a.id, 10).await;
        let mut tx = store.pool.begin().await.unwrap();
        let txn: i64 = sqlx::query_scalar(
            "INSERT INTO ledger_txns (kind, memo) VALUES ('allowance', 'x') RETURNING id",
        )
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        let acct: i64 = sqlx::query_scalar("SELECT id FROM accounts WHERE kind = 'mint'")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO ledger_entries (txn_id, account_id, amount, balance_after) VALUES ($1,$2,7,0)",
        )
        .bind(txn)
        .bind(acct)
        .execute(&mut *tx)
        .await
        .unwrap();
        assert!(tx.commit().await.is_err());
        // A negative non-mint balance is refused even through raw SQL.
        assert!(
            sqlx::query("UPDATE accounts SET balance = -1 WHERE kind = 'budget'")
                .execute(&store.pool)
                .await
                .is_err()
        );
    }

    #[sqlx::test]
    async fn concurrent_debits_never_overdraw(pool: PgPool) {
        let store = Store::from_pool(pool);
        let a = testutil::user(&store, "alice").await;
        let b = testutil::user(&store, "bob").await;
        fund_budget(&store, a.id, 100).await;
        let mut tasks = Vec::new();
        for _ in 0..20 {
            let store = store.clone();
            let (a, b) = (a.id, b.id);
            tasks.push(tokio::spawn(async move {
                store
                    .post_txn(&txn(
                        TxnKind::Bounty,
                        vec![(Account::budget(a), -10), (Account::wallet(b), 10)],
                    ))
                    .await
            }));
        }
        let mut ok = 0;
        for t in tasks {
            match t.await.unwrap() {
                Ok(_) => ok += 1,
                Err(StoreError::InsufficientFunds { .. }) => {}
                Err(e) => panic!("unexpected {e:?}"),
            }
        }
        assert_eq!(ok, 10);
        assert_eq!(store.balance(&Account::budget(a.id)).await.unwrap(), 0);
        assert_eq!(store.balance(&Account::wallet(b.id)).await.unwrap(), 100);
    }

    #[sqlx::test]
    async fn balances_match_entries(pool: PgPool) {
        let store = Store::from_pool(pool);
        let mut users = Vec::new();
        for n in ["a", "b", "c", "d"] {
            users.push(testutil::user(&store, n).await.id);
        }
        for &u in &users {
            fund_budget(&store, u, 500).await;
        }
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..200 {
            let from = users[(next() % 4) as usize];
            let to = users[(next() % 4) as usize];
            let amount = (next() % 120) as i64 + 1;
            let legs = if next() % 2 == 0 {
                vec![
                    (Account::budget(from), -amount),
                    (Account::wallet(to), amount),
                ]
            } else {
                vec![
                    (Account::budget(from), -amount),
                    (Account::budget(to), amount),
                ]
            };
            let _ = store.post_txn(&txn(TxnKind::Bounty, legs)).await;
        }
        let bad: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM accounts a WHERE a.balance <>
                COALESCE((SELECT sum(amount) FROM ledger_entries e WHERE e.account_id = a.id), 0)",
        )
        .fetch_one(&store.pool)
        .await
        .unwrap();
        assert_eq!(bad, 0);
        let total: i64 =
            sqlx::query_scalar("SELECT COALESCE(sum(balance), 0)::BIGINT FROM accounts")
                .fetch_one(&store.pool)
                .await
                .unwrap();
        assert_eq!(total, 0);
    }

    #[sqlx::test]
    async fn ledger_pages_newest_first(pool: PgPool) {
        let store = Store::from_pool(pool);
        let a = testutil::user(&store, "alice").await;
        for i in 1..=5 {
            fund_budget(&store, a.id, i).await;
        }
        let acct = Account::budget(a.id);
        let first = store.ledger(&acct, None, 3).await.unwrap();
        assert_eq!(
            first.iter().map(|l| l.amount).collect::<Vec<_>>(),
            [5, 4, 3]
        );
        assert_eq!(first[0].balance_after, 15);
        let rest = store.ledger(&acct, Some(first[2].txn_id), 3).await.unwrap();
        assert_eq!(rest.iter().map(|l| l.amount).collect::<Vec<_>>(), [2, 1]);
    }
}
