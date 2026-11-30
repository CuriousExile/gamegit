mod common;

use common::{game::*, *};
use reqwest::StatusCode;
use serde_json::json;
use sqlx::PgPool;

const URL_PATH: &str = "guild/castle.git";

async fn push(s: &TestServer, w: &tempfile::TempDir, refspec: &str) {
    let dir = w.path().join("w");
    git_ok(
        &dir,
        &["push", "-q", &s.url("alice", ALICE_PW, URL_PATH), refspec],
    )
    .await;
}

/// Opens !2 from `branch`, approved by mia, merged by carol.
async fn merge_second(s: &TestServer, branch: &str, title: &str) -> serde_json::Value {
    let carol = login(s, "carol").await;
    let (st, mr) = carol
        .post(
            MRS,
            json!({"title": title, "source_branch": branch, "target_branch": "main"}),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{mr}");
    let n = mr["number"].as_i64().unwrap();
    approve(&login(s, "mia").await, n).await;
    let (st, res) = merge(&carol, n).await;
    assert_eq!(st, StatusCode::OK, "{res}");
    res
}

both_backends! {
async fn git_revert_via_mr_reverses_xp_and_gold(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (c, w, merge_oid) = merged_quest(&s, 1000).await;
    assert!(xp(&s, &c.carol).await > 0);
    assert_eq!(wallet(&s, &c.carol).await, 900);
    revert_branch(&s, &w, "revert-1", &merge_oid).await;
    push(&s, &w, "revert-1").await;
    let res = merge_second(&s, "revert-1", "Revert the dragon").await;
    assert_eq!(xp(&s, &c.carol).await, 0);
    assert_eq!(xp(&s, &c.mia).await, 0);
    assert_eq!(wallet(&s, &c.carol).await, 0);
    assert_eq!(wallet(&s, &c.mia).await, 0);
    assert!(res["xp"].as_array().unwrap().is_empty(), "reverts earn no XP: {res}");
    assert_eq!(res["reverts"], json!([1]));
    let alice = login(&s, "alice").await;
    let i = issue(&alice, 1).await;
    assert_eq!(i["state"], "open");
    assert!(i["assignee"].is_null());
    assert_eq!(i["bounty"], 1000);
    assert!(i["events"].as_array().unwrap().iter().any(|e| e["kind"] == "reversed"));
    let (_, one) = alice.get(&format!("{MRS}/1")).await;
    assert_eq!(one["rewards"]["reverted"]["by_mr"], 2);
    assert_ledger_consistent(&s).await;
}
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn revert_detected_at_merge_and_push_reverses_once(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_c, w, merge_oid) = merged_quest(&s, 1000).await;
    revert_branch(&s, &w, "revert-1", &merge_oid).await;
    push(&s, &w, "revert-1").await;
    merge_second(&s, "revert-1", "Revert").await;
    // The merge's own push hook saw the trailer on main again.
    assert_eq!(count(&s, "SELECT count(*) FROM reversals").await, 1);
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM xp_entries WHERE kind = 'reversal'"
        )
        .await,
        2
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM ledger_txns WHERE kind = 'reversal'"
        )
        .await,
        1
    );
    let r: Option<i64> = sqlx::query_scalar("SELECT reverting_mr_id FROM reversals")
        .fetch_one(&s.store.pool)
        .await
        .unwrap();
    assert!(r.is_some(), "attributed to the reverting MR, not the push");
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn revert_pushed_directly_reverses(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (c, w, merge_oid) = merged_quest(&s, 1000).await;
    revert_branch(&s, &w, "main", &merge_oid).await;
    push(&s, &w, "main").await;
    assert_eq!(xp(&s, &c.carol).await, 0);
    assert_eq!(wallet(&s, &c.carol).await, 0);
    let alice = login(&s, "alice").await;
    let (_, one) = alice.get(&format!("{MRS}/1")).await;
    let commit = one["rewards"]["reverted"]["commit"]
        .as_str()
        .unwrap()
        .to_string();
    let head = git_ok(&w.path().join("w"), &["rev-parse", "HEAD"]).await;
    assert_eq!(commit, head.trim());
    assert!(one["rewards"]["reverted"]["by_mr"].is_null());
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn revert_on_other_branch_does_nothing(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (c, w, merge_oid) = merged_quest(&s, 1000).await;
    revert_branch(&s, &w, "topic", &merge_oid).await;
    push(&s, &w, "topic").await;
    // A second push to the branch (new ^old) must not trigger either.
    commit_files(&w.path().join("w"), &[("notes.txt", b"x\n")], "notes").await;
    push(&s, &w, "topic").await;
    assert_eq!(count(&s, "SELECT count(*) FROM reversals").await, 0);
    assert_eq!(wallet(&s, &c.carol).await, 900);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn restored_state_without_trailer_is_detected(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (c, w, _) = merged_quest(&s, 1000).await;
    let dir = w.path().join("w");
    git_ok(
        &dir,
        &["fetch", "-q", &s.url("alice", ALICE_PW, URL_PATH), "main"],
    )
    .await;
    git_ok(&dir, &["checkout", "-q", "-B", "undo", "FETCH_HEAD"]).await;
    commit_files(
        &dir,
        &[("src/lib.rs", b"pub fn a() -> u8 {\n    1\n}\n")],
        "Drop b again",
    )
    .await;
    push(&s, &w, "undo").await;
    let res = merge_second(&s, "undo", "Drop b").await;
    assert_eq!(res["reverts"], json!([1]));
    assert_eq!(xp(&s, &c.carol).await, 0);
    assert_eq!(wallet(&s, &c.carol).await, 0);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn second_revert_is_noop(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (c, w, merge_oid) = merged_quest(&s, 1000).await;
    revert_branch(&s, &w, "main", &merge_oid).await;
    push(&s, &w, "main").await;
    let one = s
        .store
        .mr_by_number(
            s.store
                .repos_for_project(s.store.project_by_slug("guild").await.unwrap().unwrap().id)
                .await
                .unwrap()[0]
                .id,
            1,
        )
        .await
        .unwrap()
        .unwrap();
    assert!(!s.store.reverse_mr(one.id, None, None).await.unwrap());
    assert_eq!(xp(&s, &c.carol).await, 0);
    assert_eq!(wallet(&s, &c.carol).await, 0);
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM ledger_txns WHERE kind = 'reversal'"
        )
        .await,
        1
    );
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn reverted_work_redone_scores_low(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_c, w, merge_oid) = merged_quest(&s, 0).await;
    let first = final_total(&s, 1).await;
    revert_branch(&s, &w, "main", &merge_oid).await;
    push(&s, &w, "main").await;
    // Redo b within 14 days: it is re-added recently removed code (user decision: ≤ 25 %).
    let dir = w.path().join("w");
    git_ok(&dir, &["checkout", "-q", "-b", "redo"]).await;
    commit_files(
        &dir,
        &[("src/lib.rs", b"pub fn a() -> u8 {\n    1\n}\n\npub fn b(x: u8) -> u8 {\n    if x > 2 { return x; }\n    check(x)\n}\n")],
        "redo b",
    )
    .await;
    push(&s, &w, "redo").await;
    merge_second(&s, "redo", "Redo b").await;
    let redo = final_total(&s, 2).await;
    assert!(redo * 4 <= first, "redo {redo} vs first {first}");
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn leaderboard_window_drops_reverted(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (c, w, merge_oid) = merged_quest(&s, 0).await;
    revert_branch(&s, &w, "main", &merge_oid).await;
    push(&s, &w, "main").await;
    let recent: i64 = sqlx::query_scalar(
        "SELECT COALESCE(sum(amount_milli), 0)::BIGINT FROM xp_entries
         WHERE user_id = $1 AND earned_at >= now() - interval '30 days'",
    )
    .bind(c.carol.id)
    .fetch_one(&s.store.pool)
    .await
    .unwrap();
    assert_eq!(recent, 0);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn reverted_by_mr_redone_scores_low(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_c, w, merge_oid) = merged_quest(&s, 0).await;
    let first = final_total(&s, 1).await;
    revert_branch(&s, &w, "revert-1", &merge_oid).await;
    push(&s, &w, "revert-1").await;
    merge_second(&s, "revert-1", "Revert").await;
    let dir = w.path().join("w");
    git_ok(
        &dir,
        &["fetch", "-q", &s.url("alice", ALICE_PW, URL_PATH), "main"],
    )
    .await;
    git_ok(&dir, &["checkout", "-q", "-B", "redo", "FETCH_HEAD"]).await;
    commit_files(
        &dir,
        &[("src/lib.rs", b"pub fn a() -> u8 {\n    1\n}\n\npub fn b(x: u8) -> u8 {\n    if x > 2 { return x; }\n    check(x)\n}\n")],
        "redo b",
    )
    .await;
    push(&s, &w, "redo").await;
    merge_second(&s, "redo", "Redo b").await;
    let redo = final_total(&s, 3).await;
    assert!(redo * 4 <= first, "redo {redo} vs first {first}");
}

/// Finding 1: a trailer alone proves nothing; the commit must undo the original's code.
#[sqlx::test(migrations = "../gg-store/migrations")]
async fn empty_trailer_commit_pushed_does_not_reverse(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (c, w, merge_oid) = merged_quest(&s, 1000).await;
    let dir = w.path().join("w");
    git_ok(
        &dir,
        &["fetch", "-q", &s.url("alice", ALICE_PW, URL_PATH), "main"],
    )
    .await;
    git_ok(&dir, &["checkout", "-q", "-B", "main", "FETCH_HEAD"]).await;
    git_ok(
        &dir,
        &[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            &format!("x\n\nThis reverts commit {merge_oid}."),
        ],
    )
    .await;
    push(&s, &w, "main").await;
    assert_eq!(count(&s, "SELECT count(*) FROM reversals").await, 0);
    assert_eq!(wallet(&s, &c.carol).await, 900);
    assert!(xp(&s, &c.carol).await > 0);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn empty_trailer_commit_in_mr_does_not_reverse(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (c, w, merge_oid) = merged_quest(&s, 1000).await;
    let dir = w.path().join("w");
    git_ok(
        &dir,
        &["fetch", "-q", &s.url("alice", ALICE_PW, URL_PATH), "main"],
    )
    .await;
    git_ok(&dir, &["checkout", "-q", "-B", "fake", "FETCH_HEAD"]).await;
    commit_files(
        &dir,
        &[("notes.txt", b"hello\n")],
        &format!("notes\n\nThis reverts commit {merge_oid}."),
    )
    .await;
    push(&s, &w, "fake").await;
    let res = merge_second(&s, "fake", "Notes").await;
    assert_eq!(res["reverts"], json!([]));
    assert_eq!(count(&s, "SELECT count(*) FROM reversals").await, 0);
    assert_eq!(wallet(&s, &c.carol).await, 900);
}
