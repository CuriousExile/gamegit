mod common;

use common::*;
use gg_store::Role;
use reqwest::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;

const MRS: &str = "/projects/guild/repos/castle/mrs";

/// `main` with `src/lib.rs`, and `feature` adding a function; both pushed by alice.
pub async fn seeded(s: &TestServer) -> (tempfile::TempDir, std::path::PathBuf, String) {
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
    git_ok(&w, &["checkout", "-q", "-b", "feature"]).await;
    commit_files(
        &w,
        &[("src/lib.rs", b"pub fn a() -> u8 {\n    1\n}\n\npub fn b(x: u8) -> u8 {\n    if x > 2 { x } else { 0 }\n}\n")],
        "add b",
    )
    .await;
    git_ok(&w, &["push", "-q", &url, "feature"]).await;
    (tmp, w, url)
}

pub async fn open_mr(a: &Api, source: &str) -> (StatusCode, Value) {
    a.post(
        MRS,
        json!({"title": "Add b", "description": "Adds **b**.", "source_branch": source, "target_branch": "main"}),
    )
    .await
}

fn blocker_kinds(mr: &Value) -> Vec<String> {
    mr["mergeability"]["blockers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["kind"].as_str().unwrap().to_string())
        .collect()
}

both_backends! {
async fn create_mr_and_show(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, w, _) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    let (st, mr) = open_mr(&a, "feature").await;
    assert_eq!(st, StatusCode::CREATED, "{mr}");
    assert_eq!(mr["number"], 1);
    let (st, mr) = a.get(&format!("{MRS}/1")).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(mr["head_oid"], git_ok(&w, &["rev-parse", "feature"]).await.trim());
    assert_eq!(mr["base_oid"], git_ok(&w, &["rev-parse", "main"]).await.trim());
    assert_eq!(mr["state"], "open");
    assert_eq!(mr["author"]["username"], "alice");
    assert_eq!(mr["source_missing"], false);
    assert_eq!(mr["mergeability"]["can_merge"], false);
    let b = &mr["mergeability"]["blockers"][0];
    assert_eq!((b["kind"].as_str(), b["have"].as_i64(), b["need"].as_i64()), (Some("approvals"), Some(0), Some(1)));
    let (st, list) = a.get(MRS).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(list.as_array().unwrap().len(), 1);
    let (_, diff) = a.get(&format!("{MRS}/1/diff")).await;
    assert_eq!(diff["files"][0]["path"], "src/lib.rs");
    assert_eq!(diff["files"][0]["additions"], 4);
    let (_, commits) = a.get(&format!("{MRS}/1/commits")).await;
    assert_eq!(commits.as_array().unwrap().len(), 1);
    assert_eq!(commits[0]["title"], "add b");
}
}

both_backends! {
async fn create_validates_branches(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, w, url) = seeded(&s).await;
    // An unrelated history on its own branch.
    git_ok(&w, &["checkout", "-q", "--orphan", "island"]).await;
    commit_files(&w, &[("other.txt", b"x\n")], "island").await;
    git_ok(&w, &["push", "-q", &url, "island"]).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    let cases = [
        json!({"title": "t", "source_branch": "nope", "target_branch": "main"}),
        json!({"title": "t", "source_branch": "main", "target_branch": "main"}),
        json!({"title": "t", "source_branch": "feature", "target_branch": "nope"}),
        json!({"title": "t", "source_branch": "island", "target_branch": "main"}),
        json!({"title": "   ", "source_branch": "feature", "target_branch": "main"}),
        json!({"title": "x".repeat(201), "source_branch": "feature", "target_branch": "main"}),
        json!({"title": "t", "description": "x".repeat(65 * 1024), "source_branch": "feature", "target_branch": "main"}),
    ];
    for c in cases {
        let (st, body) = a.post(MRS, c.clone()).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{c} → {body}");
    }
    let (_, body) = a.post(MRS, json!({"title": "t", "source_branch": "island", "target_branch": "main"})).await;
    assert_eq!(body["error"]["code"], "no_merge_base");
    // Nothing to merge: main is already contained in feature's target.
    git_ok(&w, &["checkout", "-q", "main"]).await;
    git_ok(&w, &["push", "-q", &url, "main:refs/heads/same"]).await;
    let (st, body) = a.post(MRS, json!({"title": "t", "source_branch": "same", "target_branch": "main"})).await;
    assert_eq!((st, body["error"]["code"].as_str()), (StatusCode::BAD_REQUEST, Some("no_changes")));
}
}

both_backends! {
async fn duplicate_open_mr_is_409(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, _w, _) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    assert_eq!(open_mr(&a, "feature").await.0, StatusCode::CREATED);
    assert_eq!(open_mr(&a, "feature").await.0, StatusCode::CONFLICT);
}
}

both_backends! {
async fn force_push_updates_head_and_base(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, w, url) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    open_mr(&a, "feature").await;
    // Target moves on.
    git_ok(&w, &["checkout", "-q", "main"]).await;
    let main2 = commit_files(&w, &[("README", b"quest log v2")], "readme").await;
    git_ok(&w, &["push", "-q", &url, "main"]).await;
    // Source is rewritten on top of the new target.
    git_ok(&w, &["checkout", "-q", "feature"]).await;
    git_ok(&w, &["rebase", "-q", "main"]).await;
    let head2 = git_ok(&w, &["rev-parse", "HEAD"]).await.trim().to_string();
    git_ok(&w, &["push", "-q", "--force", &url, "feature"]).await;
    let (_, mr) = a.get(&format!("{MRS}/1")).await;
    assert_eq!(mr["head_oid"], head2);
    assert_eq!(mr["base_oid"], main2);
    assert_eq!(mr["state"], "open");
}
}

both_backends! {
async fn deleted_source_branch_blocks_merge(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, _w, url) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    let (_, before) = open_mr(&a, "feature").await;
    let tmp = tempfile::tempdir().unwrap();
    git_ok(tmp.path(), &["init", "-q"]).await;
    git_ok(tmp.path(), &["push", "-q", &url, ":refs/heads/feature"]).await;
    let (st, mr) = a.get(&format!("{MRS}/1")).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(mr["source_missing"], true);
    assert_eq!(mr["head_oid"], before["head_oid"]);
    assert!(blocker_kinds(&mr).contains(&"source_missing".to_string()));
    assert_eq!(a.get(&format!("{MRS}/1/diff")).await.0, StatusCode::OK);
}
}

both_backends! {
async fn merge_by_push_marks_merged_without_score(pool: PgPool) {
    let s = TestServer::start(pool.clone()).await;
    let (_t, w, url) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    open_mr(&a, "feature").await;
    git_ok(&w, &["checkout", "-q", "main"]).await;
    git_ok(&w, &["merge", "-q", "--no-ff", "-m", "merge", "feature"]).await;
    git_ok(&w, &["push", "-q", &url, "main"]).await;
    let (_, mr) = a.get(&format!("{MRS}/1")).await;
    assert_eq!(mr["state"], "merged");
    assert_eq!(mr["merge_method"], "push");
    assert_eq!(mr["merged_by"]["username"], "alice");
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM mr_scores WHERE is_final").fetch_one(&pool).await.unwrap();
    assert_eq!(n, 0);
}
}

both_backends! {
async fn conflicting_branches_report_paths(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, w, url) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    open_mr(&a, "feature").await;
    git_ok(&w, &["checkout", "-q", "main"]).await;
    commit_files(&w, &[("src/lib.rs", b"pub fn a() -> u8 {\n    1\n}\n\npub fn c() {}\n")], "c").await;
    git_ok(&w, &["push", "-q", &url, "main"]).await;
    let (_, mr) = a.get(&format!("{MRS}/1")).await;
    assert!(blocker_kinds(&mr).contains(&"conflicts".to_string()), "{mr}");
    assert_eq!(mr["mergeability"]["conflicts"], json!(["src/lib.rs"]));
}
}

both_backends! {
async fn mr_endpoints_enforce_roles(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, _w, _) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    open_mr(&a, "feature").await;
    let bob = Api::login(&s, "bob", BOB_PW).await;
    for path in [MRS.to_string(), format!("{MRS}/1"), format!("{MRS}/1/diff"), format!("{MRS}/1/commits")] {
        assert_eq!(bob.get(&path).await.0, StatusCode::NOT_FOUND, "{path}");
    }
    assert_eq!(bob.patch(&format!("{MRS}/1"), json!({"state": "closed"})).await.0, StatusCode::NOT_FOUND);
    s.add_member(&s.bob, Role::Guest).await;
    assert_eq!(bob.get(MRS).await.0, StatusCode::FORBIDDEN);
    s.add_member(&s.bob, Role::Reporter).await;
    assert_eq!(bob.get(&format!("{MRS}/1")).await.0, StatusCode::OK);
    assert_eq!(open_mr(&bob, "feature").await.0, StatusCode::FORBIDDEN);
    // Reporters can't edit or close someone else's MR.
    assert_eq!(bob.patch(&format!("{MRS}/1"), json!({"state": "closed"})).await.0, StatusCode::FORBIDDEN);
    assert_eq!(bob.patch(&format!("{MRS}/1"), json!({"title": "mine"})).await.0, StatusCode::FORBIDDEN);
    assert_eq!(a.get(&format!("{MRS}/99")).await.0, StatusCode::NOT_FOUND);
    assert_eq!(a.get(&format!("{MRS}/abc")).await.0, StatusCode::BAD_REQUEST);
}
}

both_backends! {
async fn close_and_reopen(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, _w, _) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    open_mr(&a, "feature").await;
    let (st, mr) = a.patch(&format!("{MRS}/1"), json!({"state": "closed", "title": "Renamed"})).await;
    assert_eq!(st, StatusCode::OK, "{mr}");
    assert_eq!((mr["state"].as_str(), mr["title"].as_str()), (Some("closed"), Some("Renamed")));
    assert!(blocker_kinds(&mr).contains(&"not_open".to_string()));
    assert_eq!(a.get(&format!("{MRS}?state=closed")).await.1.as_array().unwrap().len(), 1);
    assert_eq!(a.get(MRS).await.1.as_array().unwrap().len(), 0, "default lists open only");
    // A new MR for the pair blocks reopening the old one.
    assert_eq!(open_mr(&a, "feature").await.0, StatusCode::CREATED);
    assert_eq!(a.patch(&format!("{MRS}/1"), json!({"state": "open"})).await.0, StatusCode::CONFLICT);
    a.patch(&format!("{MRS}/2"), json!({"state": "closed"})).await;
    let (st, mr) = a.patch(&format!("{MRS}/1"), json!({"state": "open"})).await;
    assert_eq!((st, mr["state"].as_str()), (StatusCode::OK, Some("open")));
    assert_eq!(a.patch(&format!("{MRS}/1"), json!({"state": "merged"})).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(a.patch(&format!("{MRS}/1"), json!({"title": ""})).await.0, StatusCode::BAD_REQUEST);
}
}

/// Polls the score endpoint until the score for `head` is no longer pending.
pub async fn ready_score(a: &Api, number: i64, head: &str) -> Value {
    for _ in 0..100 {
        let (st, s) = a.get(&format!("{MRS}/{number}/score")).await;
        assert_eq!(st, StatusCode::OK, "{s}");
        if s["status"] != "pending" && s["head_oid"] == head {
            return s;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("score for {head} never became ready");
}

both_backends! {
async fn preview_score_appears_after_push(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, w, _) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    let (_, mr) = open_mr(&a, "feature").await;
    let score = ready_score(&a, 1, mr["head_oid"].as_str().unwrap()).await;
    assert_eq!(score["status"], "ready", "{score}");
    assert_eq!(score["is_final"], false);
    assert_eq!(score["scorer_version"], gg_score::SCORER_VERSION);
    let old = git_ok(&w, &["show", "main:src/lib.rs"]).await;
    let new = git_ok(&w, &["show", "feature:src/lib.rs"]).await;
    let input = gg_score::ScoreInput {
        changes: vec![gg_score::FileChange {
            path: "src/lib.rs".into(),
            old_path: None,
            old: Some(old.clone().into_bytes()),
            new: Some(new.into_bytes()),
        }],
        known: gg_score::known_shapes(
            &[("src/lib.rs".into(), old.into_bytes())],
            &Default::default(),
            &gg_score::ScoringProfile::default(),
        ),
        ..Default::default()
    };
    let want = gg_score::score(&input);
    assert!(want.total_milli > 0);
    assert_eq!(score["total_milli"], want.total_milli);
    assert_eq!(score["points"], want.points());
    assert_eq!(score["report"]["items"].as_array().unwrap().len(), want.items.len());
}
}

both_backends! {
async fn reformat_only_mr_scores_zero(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, w, url) = seeded(&s).await;
    git_ok(&w, &["checkout", "-q", "main"]).await;
    git_ok(&w, &["checkout", "-q", "-b", "fmt"]).await;
    let head = commit_files(&w, &[("src/lib.rs", b"pub fn a() -> u8 { 1 }\n")], "reformat").await;
    git_ok(&w, &["push", "-q", &url, "fmt"]).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    assert_eq!(open_mr(&a, "fmt").await.0, StatusCode::CREATED);
    let score = ready_score(&a, 1, &head).await;
    assert_eq!((score["status"].as_str(), score["total_milli"].as_i64()), (Some("ready"), Some(0)), "{score}");
}
}

both_backends! {
async fn new_push_rescores(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, w, url) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    let (_, mr) = open_mr(&a, "feature").await;
    let first = ready_score(&a, 1, mr["head_oid"].as_str().unwrap()).await;
    let head2 = commit_files(
        &w,
        &[("src/more.rs", b"pub fn c(v: &[u8]) -> usize { if v.is_empty() { return 0; } match v[0] { 0 => 1, _ => count(v) } }\n")],
        "more",
    )
    .await;
    git_ok(&w, &["push", "-q", &url, "feature"]).await;
    let second = ready_score(&a, 1, &head2).await;
    assert_eq!(second["status"], "ready");
    assert!(second["total_milli"].as_i64() > first["total_milli"].as_i64(), "{first} {second}");
}
}

both_backends! {
async fn score_endpoint_never_accepts_writes(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, _w, _) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    open_mr(&a, "feature").await;
    let path = format!("{MRS}/1/score");
    let body = json!({"total_milli": 999_999});
    assert_eq!(a.post(&path, body.clone()).await.0, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(a.put(&path, body.clone()).await.0, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(a.patch(&path, body).await.0, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(a.delete(&path).await.0, StatusCode::METHOD_NOT_ALLOWED);
    let bob = Api::login(&s, "bob", BOB_PW).await;
    assert_eq!(bob.get(&path).await.0, StatusCode::NOT_FOUND);
}
}
