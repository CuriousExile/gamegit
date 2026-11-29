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

// ---------- comments, suggestions, approvals ----------

fn c(n: i64) -> String {
    format!("{MRS}/{n}/comments")
}

both_backends! {
async fn general_and_inline_comments_with_replies(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, _w, _) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    open_mr(&a, "feature").await;
    s.add_member(&s.bob, Role::Reporter).await;
    let bob = Api::login(&s, "bob", BOB_PW).await;
    let (st, general) = bob.post(&c(1), json!({"body": "Looks good"})).await;
    assert_eq!(st, StatusCode::CREATED, "{general}");
    assert_eq!(general["author"]["username"], "bob");
    let (st, inline) = a.post(&c(1), json!({"body": "Why 2?", "path": "src/lib.rs", "side": "new", "line": 6})).await;
    assert_eq!(st, StatusCode::CREATED, "{inline}");
    assert_eq!(inline["context"], "\npub fn b(x: u8) -> u8 {\n    if x > 2 { x } else { 0 }");
    assert_eq!(inline["outdated"], false);
    let (st, reply) = bob.post(&c(1), json!({"body": "Because.", "parent_id": inline["id"]})).await;
    assert_eq!(st, StatusCode::CREATED, "{reply}");
    let (st, bad) = bob.post(&c(1), json!({"body": "x", "parent_id": inline["id"], "path": "src/lib.rs", "side": "new", "line": 6})).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "replies carry no anchor: {bad}");
    assert_eq!(bob.post(&c(1), json!({"body": "  "})).await.0, StatusCode::BAD_REQUEST);
    let (_, all) = a.get(&c(1)).await;
    assert_eq!(all.as_array().unwrap().len(), 3);
    // Edit is author-only; delete by author or maintainer.
    let gid = general["id"].as_i64().unwrap();
    assert_eq!(a.patch(&format!("{}/{gid}", c(1)), json!({"body": "hijack"})).await.0, StatusCode::FORBIDDEN);
    let (st, edited) = bob.patch(&format!("{}/{gid}", c(1)), json!({"body": "Looks great"})).await;
    assert_eq!((st, edited["body"].as_str()), (StatusCode::OK, Some("Looks great")));
    assert!(edited["edited_at"].is_string());
    let rid = reply["id"].as_i64().unwrap();
    assert_eq!(a.delete(&format!("{}/{rid}", c(1))).await.0, StatusCode::NO_CONTENT);
    let (_, all) = a.get(&c(1)).await;
    let gone = all.as_array().unwrap().iter().find(|x| x["id"] == rid).unwrap();
    assert_eq!((gone["deleted"].as_bool(), gone["body"].as_str()), (Some(true), Some("")));
}
}

both_backends! {
async fn inline_anchor_must_exist_in_diff(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, _w, _) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    open_mr(&a, "feature").await;
    for bad in [
        json!({"body": "x", "path": "src/lib.rs", "side": "new", "line": 99}),
        json!({"body": "x", "path": "src/nope.rs", "side": "new", "line": 1}),
        json!({"body": "x", "path": "src/lib.rs", "side": "old", "line": 7}),
        json!({"body": "x", "path": "src/lib.rs", "side": "sideways", "line": 1}),
        json!({"body": "x", "path": "src/lib.rs", "side": "new"}),
        json!({"body": "x", "path": "src/lib.rs", "side": "new", "line": 6, "line_start": 7}),
        json!({"body": "x", "path": "../etc", "side": "new", "line": 1}),
    ] {
        let (st, body) = a.post(&c(1), bad.clone()).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{bad} → {body}");
    }
    // Context lines of the diff count, on both sides.
    assert_eq!(a.post(&c(1), json!({"body": "x", "path": "src/lib.rs", "side": "old", "line": 3})).await.0, StatusCode::CREATED);
    assert_eq!(a.post(&c(1), json!({"body": "x", "path": "src/lib.rs", "side": "new", "line": 7, "line_start": 5})).await.0, StatusCode::CREATED);
}
}

both_backends! {
async fn reply_to_reply_is_400(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, _w, _) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    open_mr(&a, "feature").await;
    let (_, root) = a.post(&c(1), json!({"body": "root"})).await;
    let (_, reply) = a.post(&c(1), json!({"body": "r", "parent_id": root["id"]})).await;
    assert_eq!(a.post(&c(1), json!({"body": "rr", "parent_id": reply["id"]})).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(a.post(&c(1), json!({"body": "rr", "parent_id": 999_999})).await.0, StatusCode::BAD_REQUEST);
}
}

both_backends! {
async fn comment_ids_are_scoped_to_mr(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, w, _) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    open_mr(&a, "feature").await;
    let (_, guild_comment) = a.post(&c(1), json!({"body": "in guild"})).await;
    // A second project with its own MR #1.
    a.post("/projects", json!({"slug": "other", "name": "Other"})).await;
    a.post("/projects/other/repos", json!({"name": "keep"})).await;
    let url = s.url("alice", ALICE_PW, "other/keep.git");
    git_ok(&w, &["push", "-q", &url, "main", "feature"]).await;
    let other = "/projects/other/repos/keep/mrs";
    let (st, _) = a.post(other, json!({"title": "t", "source_branch": "feature", "target_branch": "main"})).await;
    assert_eq!(st, StatusCode::CREATED);
    let id = guild_comment["id"].as_i64().unwrap();
    let foreign = format!("{other}/1/comments/{id}");
    assert_eq!(a.patch(&foreign, json!({"body": "x"})).await.0, StatusCode::NOT_FOUND);
    assert_eq!(a.delete(&foreign).await.0, StatusCode::NOT_FOUND);
    assert_eq!(a.post(&format!("{foreign}/resolve"), json!({"resolved": true})).await.0, StatusCode::NOT_FOUND);
    assert_eq!(a.post(&format!("{foreign}/apply"), json!({})).await.0, StatusCode::NOT_FOUND);
    assert_eq!(a.post(&format!("{other}/1/comments"), json!({"body": "x", "parent_id": id})).await.0, StatusCode::BAD_REQUEST);
    let (_, list) = a.get(&format!("{other}/1/comments")).await;
    assert_eq!(list, json!([]));
}
}

both_backends! {
async fn outdated_after_line_changes(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, w, url) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    open_mr(&a, "feature").await;
    a.post(&c(1), json!({"body": "x", "path": "src/lib.rs", "side": "new", "line": 6})).await;
    // Touching another file keeps it current.
    commit_files(&w, &[("other.rs", b"fn o() {}\n")], "other").await;
    git_ok(&w, &["push", "-q", &url, "feature"]).await;
    assert_eq!(a.get(&c(1)).await.1[0]["outdated"], false);
    commit_files(&w, &[("src/lib.rs", b"pub fn a() -> u8 {\n    1\n}\n\npub fn b(x: u8) -> u8 {\n    x\n}\n")], "change b").await;
    git_ok(&w, &["push", "-q", &url, "feature"]).await;
    assert_eq!(a.get(&c(1)).await.1[0]["outdated"], true);
}
}

both_backends! {
async fn resolve_thread_permissions(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, _w, _) = seeded(&s).await;
    s.add_member(&s.bob, Role::Developer).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    let bob = Api::login(&s, "bob", BOB_PW).await;
    let carol = mk_user(&s.store, "carol", "pw-carol-123", false).await;
    s.add_member(&carol, Role::Developer).await;
    let carol = Api::login(&s, "carol", "pw-carol-123").await;
    // bob opens the MR; carol comments; alice (owner) is a maintainer.
    assert_eq!(open_mr(&bob, "feature").await.0, StatusCode::CREATED);
    let (_, root) = carol.post(&c(1), json!({"body": "fix this"})).await;
    let (_, reply) = bob.post(&c(1), json!({"body": "ok", "parent_id": root["id"]})).await;
    let r = |id: &Value| format!("{}/{}/resolve", c(1), id);
    assert_eq!(bob.post(&r(&reply["id"]), json!({"resolved": true})).await.0, StatusCode::BAD_REQUEST, "replies are not threads");
    let dave = mk_user(&s.store, "dave", "pw-dave-123", false).await;
    s.add_member(&dave, Role::Developer).await;
    let dave = Api::login(&s, "dave", "pw-dave-123").await;
    assert_eq!(dave.post(&r(&root["id"]), json!({"resolved": true})).await.0, StatusCode::FORBIDDEN);
    for who in [&bob, &carol, &a] {
        let (st, body) = who.post(&r(&root["id"]), json!({"resolved": true})).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(body["resolved"], true);
    }
}
}

fn suggestion(lines: &str) -> String {
    format!("Try this:\n```suggestion\n{lines}\n```\n")
}

both_backends! {
async fn apply_suggestion_commits_to_source(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, w, url) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    let (_, mr) = open_mr(&a, "feature").await;
    let (st, com) = a
        .post(&c(1), json!({"body": suggestion("    if x > 3 { x * 2 } else { 0 }"), "path": "src/lib.rs", "side": "new", "line": 6}))
        .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(com["suggestion"]["lines"], json!(["    if x > 3 { x * 2 } else { 0 }"]));
    let (st, applied) = a.post(&format!("{}/{}/apply", c(1), com["id"]), json!({"head_oid": mr["head_oid"]})).await;
    assert_eq!(st, StatusCode::OK, "{applied}");
    let new_head = applied["suggestion"]["applied_oid"].as_str().unwrap().to_string();
    let (_, mr2) = a.get(&format!("{MRS}/1")).await;
    assert_eq!(mr2["head_oid"], new_head);
    git_ok(&w, &["pull", "-q", &url, "feature"]).await;
    assert_eq!(git_ok(&w, &["rev-parse", "HEAD"]).await.trim(), new_head);
    assert_eq!(
        std::fs::read_to_string(w.join("src/lib.rs")).unwrap(),
        "pub fn a() -> u8 {\n    1\n}\n\npub fn b(x: u8) -> u8 {\n    if x > 3 { x * 2 } else { 0 }\n}\n"
    );
    let msg = git_ok(&w, &["log", "-1", "--format=%an <%ae>%n%B"]).await;
    assert!(msg.starts_with("alice <alice@example.test>\nApply suggestion to src/lib.rs"), "{msg}");
    assert!(msg.contains("guild/castle!1"));
    git_ok(&s.repo_path(), &["fsck", "--strict"]).await;
    // Applying twice is refused (the comment is now outdated and applied).
    assert_eq!(a.post(&format!("{}/{}/apply", c(1), com["id"]), json!({})).await.0, StatusCode::CONFLICT);
}
}

both_backends! {
async fn apply_suggestion_keeps_crlf_and_ranges(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, w, url) = seeded(&s).await;
    git_ok(&w, &["config", "core.autocrlf", "false"]).await;
    commit_files(&w, &[("win.txt", b"one\r\ntwo\r\nthree\r\nfour")], "crlf").await;
    git_ok(&w, &["push", "-q", &url, "feature"]).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    open_mr(&a, "feature").await;
    let (_, com) = a
        .post(&c(1), json!({"body": suggestion("TWO\nTHREE\nextra"), "path": "win.txt", "side": "new", "line": 3, "line_start": 2}))
        .await;
    let (st, body) = a.post(&format!("{}/{}/apply", c(1), com["id"]), json!({})).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    git_ok(&w, &["pull", "-q", &url, "feature"]).await;
    assert_eq!(std::fs::read(w.join("win.txt")).unwrap(), b"one\r\nTWO\r\nTHREE\r\nextra\r\nfour");
}
}

both_backends! {
async fn apply_suggestion_on_stale_head_is_409(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, w, url) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    let (_, mr) = open_mr(&a, "feature").await;
    let (_, com) = a
        .post(&c(1), json!({"body": suggestion("    0"), "path": "src/lib.rs", "side": "new", "line": 6}))
        .await;
    commit_files(&w, &[("other.rs", b"fn o() {}\n")], "other").await;
    git_ok(&w, &["push", "-q", &url, "feature"]).await;
    let (st, body) = a.post(&format!("{}/{}/apply", c(1), com["id"]), json!({"head_oid": mr["head_oid"]})).await;
    assert_eq!((st, body["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("head_moved")));
    // Without a suggestion block there is nothing to apply.
    let (_, plain) = a.post(&c(1), json!({"body": "no block", "path": "src/lib.rs", "side": "new", "line": 6})).await;
    assert_eq!(a.post(&format!("{}/{}/apply", c(1), plain["id"]), json!({})).await.0, StatusCode::BAD_REQUEST);
    // Reporters cannot apply.
    s.add_member(&s.bob, Role::Reporter).await;
    let bob = Api::login(&s, "bob", BOB_PW).await;
    assert_eq!(bob.post(&format!("{}/{}/apply", c(1), com["id"]), json!({})).await.0, StatusCode::FORBIDDEN);
}
}

both_backends! {
async fn author_cannot_approve_own_mr(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, _w, _) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    open_mr(&a, "feature").await;
    let (st, body) = a.post(&format!("{MRS}/1/approve"), json!({})).await;
    assert_eq!((st, body["error"]["code"].as_str()), (StatusCode::FORBIDDEN, Some("own_mr")));
    s.add_member(&s.bob, Role::Developer).await;
    let bob = Api::login(&s, "bob", BOB_PW).await;
    let (st, mr) = bob.post(&format!("{MRS}/1/approve"), json!({})).await;
    assert_eq!(st, StatusCode::OK, "{mr}");
    assert!(mr["mergeability"]["can_merge"].as_bool().unwrap(), "{mr}");
    assert_eq!(mr["approvals"][0]["user"]["username"], "bob");
    let (st, mr) = bob.delete(&format!("{MRS}/1/approve")).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(mr["approvals"], json!([]));
}
}

both_backends! {
async fn new_head_makes_approvals_stale(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, w, url) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    open_mr(&a, "feature").await;
    s.add_member(&s.bob, Role::Developer).await;
    let bob = Api::login(&s, "bob", BOB_PW).await;
    bob.post(&format!("{MRS}/1/approve"), json!({})).await;
    commit_files(&w, &[("sneaky.rs", b"fn s() {}\n")], "sneaky").await;
    git_ok(&w, &["push", "-q", &url, "feature"]).await;
    let (_, mr) = a.get(&format!("{MRS}/1")).await;
    assert_eq!(mr["approvals"][0]["stale"], true);
    let b = &mr["mergeability"]["blockers"][0];
    assert_eq!((b["kind"].as_str(), b["have"].as_i64()), (Some("approvals"), Some(0)));
}
}

both_backends! {
async fn reporter_cannot_approve(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, _w, _) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    open_mr(&a, "feature").await;
    s.add_member(&s.bob, Role::Reporter).await;
    let bob = Api::login(&s, "bob", BOB_PW).await;
    assert_eq!(bob.post(&format!("{MRS}/1/approve"), json!({})).await.0, StatusCode::FORBIDDEN);
    a.patch(&format!("{MRS}/1"), json!({"state": "closed"})).await;
    s.add_member(&s.bob, Role::Developer).await;
    assert_eq!(bob.post(&format!("{MRS}/1/approve"), json!({})).await.0, StatusCode::CONFLICT, "closed MRs can't be approved");
}
}

both_backends! {
async fn target_rewritten_to_unrelated_history_is_a_blocker(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, w, url) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    open_mr(&a, "feature").await;
    git_ok(&w, &["checkout", "-q", "--orphan", "fresh"]).await;
    commit_files(&w, &[("new.txt", b"fresh start\n")], "fresh").await;
    git_ok(&w, &["push", "-q", "--force", &url, "fresh:main"]).await;
    let (st, mr) = a.get(&format!("{MRS}/1")).await;
    assert_eq!(st, StatusCode::OK, "{mr}");
    assert!(blocker_kinds(&mr).contains(&"no_merge_base".to_string()), "{mr}");
    let (st, body) = a.post(&format!("{MRS}/1/merge"), json!({"method": "merge"})).await;
    assert_eq!(st, StatusCode::CONFLICT, "{body}");
    assert_eq!(a.get(&format!("{MRS}/1/diff")).await.0, StatusCode::OK);
}
}

both_backends! {
async fn approval_of_a_head_that_moved_is_409(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, w, url) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    let (_, mr) = open_mr(&a, "feature").await;
    s.add_member(&s.bob, Role::Developer).await;
    let bob = Api::login(&s, "bob", BOB_PW).await;
    commit_files(&w, &[("sneaky.rs", b"fn s() {}\n")], "sneaky").await;
    git_ok(&w, &["push", "-q", &url, "feature"]).await;
    let (st, body) = bob.post(&format!("{MRS}/1/approve"), json!({"head_oid": mr["head_oid"]})).await;
    assert_eq!((st, body["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("head_moved")), "{body}");
    let (_, now) = a.get(&format!("{MRS}/1")).await;
    assert_eq!(now["approvals"], json!([]));
    let (st, _) = bob.post(&format!("{MRS}/1/approve"), json!({"head_oid": now["head_oid"]})).await;
    assert_eq!(st, StatusCode::OK);
}
}

both_backends! {
async fn interrupted_pending_score_is_retried(pool: PgPool) {
    let s = TestServer::start(pool.clone()).await;
    let (_t, _w, _) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    let (_, mr) = open_mr(&a, "feature").await;
    let head = mr["head_oid"].as_str().unwrap().to_string();
    ready_score(&a, 1, &head).await;
    // Simulate a job that died after creating its row (e.g. a restart).
    sqlx::query("UPDATE mr_scores SET status = 'pending', report = NULL, total_milli = NULL, created_at = now() - interval '10 minutes'")
        .execute(&pool)
        .await
        .unwrap();
    let s2 = ready_score(&a, 1, &head).await;
    assert_eq!(s2["status"], "ready", "{s2}");
}
}
