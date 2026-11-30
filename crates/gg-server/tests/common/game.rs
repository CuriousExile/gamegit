//! Shared setup for the quest and economy suites.
#![allow(dead_code)]

use gg_store::{Role, User};
use reqwest::StatusCode;
use serde_json::{Value, json};

use super::*;

pub const ISSUES: &str = "/projects/guild/issues";
pub const MRS: &str = "/projects/guild/repos/castle/mrs";
pub const PW: &str = "pw-player-123";

/// Extra players in project `guild`: carol (developer), dave (reporter), gus (guest),
/// mia (maintainer). All use [`PW`].
pub struct Cast {
    pub carol: User,
    pub dave: User,
    pub gus: User,
    pub mia: User,
}

pub async fn cast(s: &TestServer) -> Cast {
    let mut out = Vec::new();
    for (name, role) in [
        ("carol", Role::Developer),
        ("dave", Role::Reporter),
        ("gus", Role::Guest),
        ("mia", Role::Maintainer),
    ] {
        let u = mk_user(&s.store, name, PW, false).await;
        s.add_member(&u, role).await;
        out.push(u);
    }
    let mia = out.pop().unwrap();
    let gus = out.pop().unwrap();
    let dave = out.pop().unwrap();
    let carol = out.pop().unwrap();
    Cast {
        carol,
        dave,
        gus,
        mia,
    }
}

pub async fn login(s: &TestServer, name: &str) -> Api {
    let pw = match name {
        "alice" => ALICE_PW,
        "bob" => BOB_PW,
        _ => PW,
    };
    Api::login(s, name, pw).await
}

pub async fn new_issue(a: &Api, title: &str) -> Value {
    let (st, v) = a
        .post(ISSUES, json!({"title": title, "description": "Slay it."}))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    v
}

/// Pushes `main` and a branch `branch` that adds a function; returns the work dir guard.
pub async fn push_branch(s: &TestServer, branch: &str) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let w = tmp.path().join("w");
    work_repo(&w).await;
    commit_files(
        &w,
        &[("src/lib.rs", b"pub fn a() -> u8 {\n    1\n}\n")],
        "lib",
    )
    .await;
    let url = s.url("alice", ALICE_PW, "guild/castle.git");
    git_ok(&w, &["push", "-q", &url, "main"]).await;
    git_ok(&w, &["checkout", "-q", "-b", branch]).await;
    commit_files(
        &w,
        &[(
            "src/lib.rs",
            b"pub fn a() -> u8 {\n    1\n}\n\npub fn b(x: u8) -> u8 {\n    if x > 2 { return x; }\n    check(x)\n}\n",
        )],
        "add b",
    )
    .await;
    git_ok(&w, &["push", "-q", &url, branch]).await;
    tmp
}

pub async fn open_mr(a: &Api, source: &str, description: &str) -> Value {
    let (st, v) = a
        .post(
            MRS,
            json!({"title": "Add b", "description": description, "source_branch": source, "target_branch": "main"}),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    v
}

/// Puts `amount` gold into `user`'s budget (as an allowance from the mint).
pub async fn give_budget(s: &TestServer, user: &User, amount: i64) {
    s.store
        .post_txn(&gg_store::NewTxn {
            kind: gg_store::TxnKind::Allowance,
            memo: "test budget".into(),
            legs: vec![
                (gg_store::Account::mint(), -amount),
                (gg_store::Account::budget(user.id), amount),
            ],
            ..Default::default()
        })
        .await
        .unwrap();
}

/// Makes `manager` the manager of `report`.
pub async fn manages(s: &TestServer, manager: &User, report: &User) {
    s.store
        .set_manager(report.id, Some(manager.id), None)
        .await
        .unwrap();
}

pub async fn budget(s: &TestServer, u: &User) -> i64 {
    s.store
        .balance(&gg_store::Account::budget(u.id))
        .await
        .unwrap()
}

pub async fn wallet(s: &TestServer, u: &User) -> i64 {
    s.store
        .balance(&gg_store::Account::wallet(u.id))
        .await
        .unwrap()
}

pub async fn fund(a: &Api, n: i64, amount: i64) -> (StatusCode, Value) {
    a.post(&format!("{ISSUES}/{n}/bounty"), json!({ "amount": amount }))
        .await
}

/// The usual quest scenario: alice manages carol and funds quest #1 with `bounty`; alice
/// pushes `main` and `feature` (adds a function); carol opens MR !1 "Closes #1". Returns the
/// work tree guard and the work dir.
pub async fn quest_scenario(s: &TestServer, bounty: i64) -> (Cast, tempfile::TempDir) {
    let c = cast(s).await;
    manages(s, &s.alice, &c.carol).await;
    give_budget(s, &s.alice, 10_000).await;
    let alice = login(s, "alice").await;
    new_issue(&alice, "Slay the dragon").await;
    if bounty > 0 {
        assert_eq!(fund(&alice, 1, bounty).await.0, StatusCode::OK);
    }
    let w = push_branch(s, "feature").await;
    let carol = login(s, "carol").await;
    open_mr(&carol, "feature", "Closes #1").await;
    (c, w)
}

pub async fn approve(a: &Api, n: i64) {
    let (_, mr) = a.get(&format!("{MRS}/{n}")).await;
    let (st, v) = a
        .post(
            &format!("{MRS}/{n}/approve"),
            json!({"head_oid": mr["head_oid"]}),
        )
        .await;
    assert!(st.is_success(), "{v}");
}

pub async fn merge(a: &Api, n: i64) -> (StatusCode, Value) {
    a.post(&format!("{MRS}/{n}/merge"), json!({"method": "merge"}))
        .await
}

/// The final score's total of MR `n` in castle.
pub async fn final_total(s: &TestServer, n: i64) -> i64 {
    sqlx::query_scalar(
        "SELECT sc.total_milli FROM mr_scores sc JOIN merge_requests m ON m.id = sc.mr_id
         WHERE m.number = $1 AND sc.is_final",
    )
    .bind(n)
    .fetch_one(&s.store.pool)
    .await
    .unwrap()
}

/// Net XP (milli) of `u`.
pub async fn xp(s: &TestServer, u: &User) -> i64 {
    sqlx::query_scalar(
        "SELECT COALESCE(sum(amount_milli), 0)::BIGINT FROM xp_entries WHERE user_id = $1",
    )
    .bind(u.id)
    .fetch_one(&s.store.pool)
    .await
    .unwrap()
}

pub async fn issue(a: &Api, n: i64) -> Value {
    a.get(&format!("{ISSUES}/{n}")).await.1
}

/// Every balance equals its entries and all balances sum to zero.
pub async fn assert_ledger_consistent(s: &TestServer) {
    let bad: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM accounts a WHERE a.balance <>
            COALESCE((SELECT sum(amount) FROM ledger_entries e WHERE e.account_id = a.id), 0)",
    )
    .fetch_one(&s.store.pool)
    .await
    .unwrap();
    assert_eq!(bad, 0, "balances match entries");
    let total: i64 = sqlx::query_scalar("SELECT COALESCE(sum(balance), 0)::BIGINT FROM accounts")
        .fetch_one(&s.store.pool)
        .await
        .unwrap();
    assert_eq!(total, 0, "ledger sums to zero");
}

/// [`quest_scenario`] with !1 approved by mia and merged by carol (merge commit).
/// Returns the cast, the work tree guard and the merge commit.
pub async fn merged_quest(s: &TestServer, bounty: i64) -> (Cast, tempfile::TempDir, String) {
    let (c, w) = quest_scenario(s, bounty).await;
    approve(&login(s, "mia").await, 1).await;
    let (st, res) = merge(&login(s, "carol").await, 1).await;
    assert_eq!(st, StatusCode::OK, "{res}");
    let oid = res["merge_commit_oid"].as_str().unwrap().to_string();
    (c, w, oid)
}

/// In the work tree: a branch `branch` from the server's main with `git revert` of `merge`.
pub async fn revert_branch(s: &TestServer, w: &tempfile::TempDir, branch: &str, merge: &str) {
    let dir = w.path().join("w");
    let url = s.url("alice", ALICE_PW, "guild/castle.git");
    git_ok(&dir, &["fetch", "-q", &url, "main"]).await;
    git_ok(&dir, &["checkout", "-q", "-B", branch, "FETCH_HEAD"]).await;
    git_ok(&dir, &["revert", "--no-edit", "-m", "1", merge]).await;
}

pub async fn count(s: &TestServer, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&s.store.pool)
        .await
        .unwrap()
}

/// Puts `amount` gold straight into `user`'s wallet (test setup only).
pub async fn give_wallet(s: &TestServer, user: &User, amount: i64) {
    s.store
        .post_txn(&gg_store::NewTxn {
            kind: gg_store::TxnKind::Allowance,
            memo: "test wallet".into(),
            legs: vec![
                (gg_store::Account::mint(), -amount),
                (gg_store::Account::wallet(user.id), amount),
            ],
            ..Default::default()
        })
        .await
        .unwrap();
}

/// A valid 12 × 12 shop icon: a frame of colour 1 around transparency.
pub fn icon() -> Value {
    let mut rows = vec!["111111111111".to_string()];
    for _ in 0..10 {
        rows.push("1..........1".to_string());
    }
    rows.push("111111111111".to_string());
    json!(rows)
}

pub async fn admin(s: &TestServer) -> Api {
    if s.store.user_by_username("root").await.unwrap().is_none() {
        mk_user(&s.store, "root", "pw-root-123", true).await;
    }
    Api::login(s, "root", "pw-root-123").await
}

pub async fn new_item(
    a: &Api,
    name: &str,
    price: i64,
    stock: Option<i64>,
    limit: Option<i64>,
) -> Value {
    let (st, v) = a
        .post(
            "/shop/items",
            json!({"name": name, "description": "Shiny.", "icon": icon(), "price": price,
                   "stock": stock, "per_user_limit": limit, "active": true}),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    v
}
