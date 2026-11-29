//! The whole review loop over real git: push, open, comment, apply, approve, score, merge.

mod common;

use common::*;
use gg_store::Role;
use reqwest::StatusCode;
use serde_json::json;
use sqlx::PgPool;

const MRS: &str = "/projects/guild/repos/castle/mrs";

both_backends! {
async fn review_flow(pool: PgPool) {
    let s = TestServer::start(pool.clone()).await;
    s.add_member(&s.bob, Role::Developer).await;
    let alice = Api::login(&s, "alice", ALICE_PW).await;
    let bob = Api::login(&s, "bob", BOB_PW).await;

    // alice pushes main.
    let tmp = tempfile::tempdir().unwrap();
    let w = tmp.path().join("alice");
    work_repo(&w).await;
    commit_files(&w, &[("src/auth.rs", b"pub fn check(user: &str) -> bool {\n    !user.is_empty()\n}\n")], "auth").await;
    git_ok(&w, &["push", "-q", &s.url("alice", ALICE_PW, "guild/castle.git"), "main"]).await;

    // bob clones, works on feature/login and pushes.
    let b = tmp.path().join("bob");
    let bob_url = s.url("bob", BOB_PW, "guild/castle.git");
    git_ok(tmp.path(), &["clone", "-q", &bob_url, "bob"]).await;
    git_ok(&b, &["checkout", "-q", "-b", "feature/login"]).await;
    let login = "pub fn check(user: &str) -> bool {\n    !user.is_empty()\n}\n\npub fn login(user: &str, pw: &str) -> Result<u32, String> {\n    if !check(user) {\n        return Err(\"no user\".into());\n    }\n    if pw.len() < 8 {\n        return Err(\"weak\".into());\n    }\n    Ok(lookup(user))\n}\n";
    commit_files(&b, &[("src/auth.rs", login.as_bytes())], "login").await;
    git_ok(&b, &["push", "-q", &bob_url, "feature/login"]).await;

    // bob opens the merge request.
    let (st, mr) = bob
        .post(MRS, json!({"title": "Login", "description": "Adds `login`.", "source_branch": "feature/login", "target_branch": "main"}))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{mr}");

    // alice suggests a stricter length on line 9 (`if pw.len() < 8 {`).
    let (st, com) = alice
        .post(
            &format!("{MRS}/1/comments"),
            json!({"body": "Make it 12:\n```suggestion\n    if pw.len() < 12 {\n```", "path": "src/auth.rs", "side": "new", "line": 9}),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{com}");

    // bob applies it.
    let (_, mr) = bob.get(&format!("{MRS}/1")).await;
    let (st, applied) = bob
        .post(&format!("{MRS}/1/comments/{}/apply", com["id"]), json!({"head_oid": mr["head_oid"]}))
        .await;
    assert_eq!(st, StatusCode::OK, "{applied}");
    let (_, mr) = bob.get(&format!("{MRS}/1")).await;
    let head = mr["head_oid"].as_str().unwrap().to_string();
    assert_eq!(applied["suggestion"]["applied_oid"], head);

    // alice approves the new head.
    let (st, approved) = alice.post(&format!("{MRS}/1/approve"), json!({})).await;
    assert_eq!(st, StatusCode::OK, "{approved}");
    assert_eq!(approved["mergeability"]["can_merge"], true, "{approved}");

    // The preview score for that head becomes ready.
    let mut preview = serde_json::Value::Null;
    for _ in 0..100 {
        let (_, sc) = alice.get(&format!("{MRS}/1/score")).await;
        if sc["status"] == "ready" && sc["head_oid"] == head.as_str() {
            preview = sc;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(preview["status"], "ready", "preview never became ready");
    assert!(preview["points"].as_i64().unwrap() > 0, "{preview}");

    // alice squash-merges.
    let (st, merged) = alice.post(&format!("{MRS}/1/merge"), json!({"method": "squash"})).await;
    assert_eq!(st, StatusCode::OK, "{merged}");
    assert_eq!(merged["final_points"], preview["points"], "final = preview of the same head");
    let (_, fin) = alice.get(&format!("{MRS}/1/score")).await;
    assert_eq!((fin["is_final"].as_bool(), fin["total_milli"].clone()), (Some(true), preview["total_milli"].clone()));
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM mr_scores WHERE is_final").fetch_one(&pool).await.unwrap();
    assert_eq!(n, 1);

    // main has bob's squash commit with the suggestion in it.
    let c = tmp.path().join("check");
    git_ok(tmp.path(), &["clone", "-q", &s.url("alice", ALICE_PW, "guild/castle.git"), "check"]).await;
    let log = git_ok(&c, &["log", "-1", "--format=%an|%cn|%P|%s"]).await;
    let parts: Vec<&str> = log.trim().split('|').collect();
    assert_eq!((parts[0], parts[1], parts[3]), ("bob", "alice", "Login"));
    assert_eq!(parts[2].split(' ').count(), 1, "squash has one parent");
    let file = std::fs::read_to_string(c.join("src/auth.rs")).unwrap();
    assert!(file.contains("if pw.len() < 12 {"), "{file}");
    git_ok(&s.repo_path(), &["fsck", "--strict"]).await;
}
}
