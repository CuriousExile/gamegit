mod common;

use common::{game::*, *};
use gg_store::Role;
use reqwest::StatusCode;
use serde_json::json;
use sqlx::PgPool;

both_backends! {
async fn merge_grants_author_and_reviewer_xp(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (c, _w) = quest_scenario(&s, 0).await;
    let mia = login(&s, "mia").await;
    approve(&mia, 1).await;
    let carol = login(&s, "carol").await;
    let (st, res) = merge(&carol, 1).await;
    assert_eq!(st, StatusCode::OK, "{res}");
    let total = final_total(&s, 1).await;
    assert!(total > 0);
    assert_eq!(xp(&s, &c.carol).await, total);
    assert_eq!(xp(&s, &c.mia).await, total / 10);
    let xs = res["xp"].as_array().unwrap();
    assert!(xs.iter().any(|x| x["user"]["username"] == "carol" && x["xp_milli"] == total));
    assert!(xs.iter().any(|x| x["user"]["username"] == "mia" && x["xp_milli"] == total / 10));
    assert_eq!(res["rewards"]["xp"].as_array().unwrap().len(), 2);
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM xp_entries").fetch_one(&s.store.pool).await.unwrap();
    assert_eq!(n, 2, "settled exactly once");
}
}

both_backends! {
async fn merge_pays_quest_with_reviewer_share(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (c, _w) = quest_scenario(&s, 1000).await;
    approve(&login(&s, "mia").await, 1).await;
    let (st, res) = merge(&login(&s, "carol").await, 1).await;
    assert_eq!(st, StatusCode::OK, "{res}");
    assert_eq!(wallet(&s, &c.carol).await, 900);
    assert_eq!(wallet(&s, &c.mia).await, 100);
    let p = &res["payouts"][0];
    assert_eq!(p["issue_number"], 1);
    assert_eq!(res["quests"][0]["resolved_here"], true);
    assert_eq!(p["legs"].as_array().unwrap().len(), 2);
    let alice = login(&s, "alice").await;
    let i = issue(&alice, 1).await;
    assert_eq!(i["state"], "closed");
    assert_eq!(i["bounty"], 0);
    assert_eq!(i["closed_by_mr"]["number"], 1);
    let kinds: Vec<_> = i["events"].as_array().unwrap().iter().map(|e| e["kind"].as_str().unwrap().to_string()).collect();
    assert!(kinds.ends_with(&["resolved".to_string(), "paid".to_string()]), "{kinds:?}");
    assert_ledger_consistent(&s).await;
}
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn three_reviewers_split_with_remainder(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (c, _w) = quest_scenario(&s, 1001).await;
    let mut reviewers = vec![c.mia.clone()];
    for n in ["ed", "fay"] {
        let u = mk_user(&s.store, n, PW, false).await;
        s.add_member(&u, Role::Developer).await;
        reviewers.push(u);
    }
    for r in &reviewers {
        approve(&login(&s, &r.username).await, 1).await;
    }
    let (st, res) = merge(&login(&s, "carol").await, 1).await;
    assert_eq!(st, StatusCode::OK, "{res}");
    // pool = floor(1001 × 100 / 1000) = 100 → 33 each; developer gets 1001 − 99 = 902.
    for r in &reviewers {
        assert_eq!(wallet(&s, r).await, 33, "{}", r.username);
    }
    assert_eq!(wallet(&s, &c.carol).await, 902);
    assert_ledger_consistent(&s).await;
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn no_reviewers_developer_gets_all(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (c, _w) = quest_scenario(&s, 1000).await;
    let alice = login(&s, "alice").await;
    alice
        .put(
            "/projects/guild/settings",
            json!({"required_approvals": 0, "merge_methods": ["merge"]}),
        )
        .await;
    let (st, res) = merge(&login(&s, "carol").await, 1).await;
    assert_eq!(st, StatusCode::OK, "{res}");
    assert_eq!(wallet(&s, &c.carol).await, 1000);
    assert_eq!(xp(&s, &c.carol).await, final_total(&s, 1).await);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn claimed_by_other_is_not_paid(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (c, _w) = quest_scenario(&s, 1000).await;
    let alice = login(&s, "alice").await;
    assert_eq!(
        alice.post(&format!("{ISSUES}/1/claim"), json!({})).await.0,
        StatusCode::OK
    );
    let carol = login(&s, "carol").await;
    let (_, mr) = carol.get(&format!("{MRS}/1")).await;
    assert_eq!(mr["quests"][0]["eligible"], false);
    assert_eq!(mr["quests"][0]["reason"], "claimed_by_other");
    approve(&login(&s, "mia").await, 1).await;
    let (st, res) = merge(&carol, 1).await;
    assert_eq!(st, StatusCode::OK, "{res}");
    assert!(res["payouts"].as_array().unwrap().is_empty());
    assert_eq!(wallet(&s, &c.carol).await, 0);
    let i = issue(&alice, 1).await;
    assert_eq!(i["state"], "open");
    assert_eq!(i["bounty"], 1000);
    assert!(xp(&s, &c.carol).await > 0, "XP does not depend on quests");
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn closed_quest_not_paid(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (c, _w) = quest_scenario(&s, 1000).await;
    let alice = login(&s, "alice").await;
    alice
        .patch(&format!("{ISSUES}/1"), json!({"state": "closed"}))
        .await;
    approve(&login(&s, "mia").await, 1).await;
    let (st, res) = merge(&login(&s, "carol").await, 1).await;
    assert_eq!(st, StatusCode::OK, "{res}");
    assert_eq!(wallet(&s, &c.carol).await, 0);
    assert_eq!(budget(&s, &s.alice).await, 10_000);
    assert!(issue(&alice, 1).await["closed_by_mr"].is_null());
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn push_merge_grants_nothing(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (c, w) = quest_scenario(&s, 1000).await;
    let dir = w.path().join("w");
    git_ok(&dir, &["checkout", "-q", "main"]).await;
    git_ok(&dir, &["merge", "-q", "--no-ff", "-m", "merge", "feature"]).await;
    git_ok(
        &dir,
        &[
            "push",
            "-q",
            &s.url("alice", ALICE_PW, "guild/castle.git"),
            "main",
        ],
    )
    .await;
    let alice = login(&s, "alice").await;
    let (_, mr) = alice.get(&format!("{MRS}/1")).await;
    assert_eq!(mr["state"], "merged");
    assert_eq!(mr["merge_method"], "push");
    assert_eq!(xp(&s, &c.carol).await, 0);
    assert_eq!(wallet(&s, &c.carol).await, 0);
    let i = issue(&alice, 1).await;
    assert_eq!(i["state"], "open");
    assert_eq!(i["bounty"], 1000);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn too_large_merge_pays_gold_no_xp(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let c = cast(&s).await;
    manages(&s, &s.alice, &c.carol).await;
    give_budget(&s, &s.alice, 1000).await;
    let alice = login(&s, "alice").await;
    new_issue(&alice, "Huge").await;
    fund(&alice, 1, 1000).await;
    // More files than the scorer accepts (2000).
    let tmp = tempfile::tempdir().unwrap();
    let w = tmp.path().join("w");
    work_repo(&w).await;
    commit_files(&w, &[("README", b"hi\n")], "init").await;
    let url = s.url("alice", ALICE_PW, "guild/castle.git");
    git_ok(&w, &["push", "-q", &url, "main"]).await;
    git_ok(&w, &["checkout", "-q", "-b", "huge"]).await;
    let files: Vec<(String, Vec<u8>)> = (0..2001)
        .map(|i| (format!("gen/f{i}.txt"), format!("{i}\n").into_bytes()))
        .collect();
    let refs: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(p, c)| (p.as_str(), c.as_slice()))
        .collect();
    commit_files(&w, &refs, "huge").await;
    git_ok(&w, &["push", "-q", &url, "huge"]).await;
    let carol = login(&s, "carol").await;
    open_mr(&carol, "huge", "Closes #1").await;
    approve(&login(&s, "mia").await, 1).await;
    let (st, res) = merge(&carol, 1).await;
    assert_eq!(st, StatusCode::OK, "{res}");
    assert_eq!(final_total(&s, 1).await, 0);
    assert_eq!(xp(&s, &c.carol).await, 0);
    assert_eq!(wallet(&s, &c.carol).await, 900);
    assert_eq!(wallet(&s, &c.mia).await, 100);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn stale_approval_gets_no_review_xp(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (c, w) = quest_scenario(&s, 1000).await;
    let alice = login(&s, "alice").await;
    alice
        .put(
            "/projects/guild/settings",
            json!({"required_approvals": 0, "merge_methods": ["merge"]}),
        )
        .await;
    approve(&login(&s, "mia").await, 1).await;
    let dir = w.path().join("w");
    commit_files(
        &dir,
        &[("src/more.rs", b"pub fn c() -> u8 { 3 }\n")],
        "more",
    )
    .await;
    git_ok(
        &dir,
        &[
            "push",
            "-q",
            &s.url("alice", ALICE_PW, "guild/castle.git"),
            "feature",
        ],
    )
    .await;
    let (st, res) = merge(&login(&s, "carol").await, 1).await;
    assert_eq!(st, StatusCode::OK, "{res}");
    assert_eq!(xp(&s, &c.mia).await, 0);
    assert_eq!(wallet(&s, &c.mia).await, 0);
    assert_eq!(wallet(&s, &c.carol).await, 1000);
}

/// Finding 2: a quest resolved by a merge reopens only through a revert.
#[sqlx::test(migrations = "../gg-store/migrations")]
async fn reopen_resolved_quest_is_409(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_c, _w) = quest_scenario(&s, 1000).await;
    approve(&login(&s, "mia").await, 1).await;
    assert_eq!(merge(&login(&s, "carol").await, 1).await.0, StatusCode::OK);
    let alice = login(&s, "alice").await;
    let i = issue(&alice, 1).await;
    assert_eq!(i["can"]["reopen"], false);
    let (st, e) = alice
        .patch(&format!("{ISSUES}/1"), json!({"state": "open"}))
        .await;
    assert_eq!(st, StatusCode::CONFLICT, "{e}");
    assert_eq!(e["error"]["code"], "resolved");
    assert_eq!(issue(&alice, 1).await["state"], "closed");
}

/// Finding 3: a manager can't move their budget into their own wallet through a quest.
#[sqlx::test(migrations = "../gg-store/migrations")]
async fn funder_cannot_pay_themself(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let c = cast(&s).await;
    manages(&s, &s.alice, &c.carol).await;
    give_budget(&s, &s.alice, 5000).await;
    let alice = login(&s, "alice").await;
    new_issue(&alice, "My own quest").await;
    assert_eq!(fund(&alice, 1, 5000).await.0, StatusCode::OK);
    let _w = push_branch(&s, "feature").await;
    let mr = open_mr(&alice, "feature", "Closes #1").await;
    assert_eq!(mr["quests"][0]["eligible"], false);
    assert_eq!(mr["quests"][0]["reason"], "funded_by_author");
    approve(&login(&s, "mia").await, 1).await;
    let (st, res) = merge(&alice, 1).await;
    assert_eq!(st, StatusCode::OK, "{res}");
    assert_eq!(wallet(&s, &s.alice).await, 0);
    assert_eq!(issue(&alice, 1).await["state"], "open");
    assert_eq!(issue(&alice, 1).await["bounty"], 5000);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn funder_reviewer_gets_no_share(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (c, _w) = quest_scenario(&s, 0).await;
    // mia manages dave and funds the quest herself, then reviews it.
    manages(&s, &c.mia, &c.dave).await;
    give_budget(&s, &c.mia, 1000).await;
    assert_eq!(
        fund(&login(&s, "mia").await, 1, 1000).await.0,
        StatusCode::OK
    );
    approve(&login(&s, "mia").await, 1).await;
    let (st, res) = merge(&login(&s, "carol").await, 1).await;
    assert_eq!(st, StatusCode::OK, "{res}");
    assert_eq!(wallet(&s, &c.mia).await, 0, "no share of her own gold");
    assert_eq!(wallet(&s, &c.carol).await, 1000);
    assert!(xp(&s, &c.mia).await > 0, "review XP still counts");
}
