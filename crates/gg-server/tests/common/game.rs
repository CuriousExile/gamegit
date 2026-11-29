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
