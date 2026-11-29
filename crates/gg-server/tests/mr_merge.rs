mod common;

use common::*;
use gg_store::Role;
use reqwest::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;

const MRS: &str = "/projects/guild/repos/castle/mrs";
const LIB0: &[u8] = b"pub fn a() -> u8 {\n    1\n}\n";

/// `main` with `src/lib.rs`, `feature` adding a function (pushed by bob, a developer).
async fn seeded(s: &TestServer) -> (tempfile::TempDir, std::path::PathBuf, String) {
    s.add_member(&s.bob, Role::Developer).await;
    let tmp = tempfile::tempdir().unwrap();
    let w = tmp.path().join("w");
    work_repo(&w).await;
    commit_files(&w, &[("src/lib.rs", LIB0)], "lib").await;
    let url = s.url("bob", BOB_PW, "guild/castle.git");
    git_ok(&w, &["push", "-q", &url, "main"]).await;
    git_ok(&w, &["checkout", "-q", "-b", "feature"]).await;
    commit_files(
        &w,
        &[("src/lib.rs", b"pub fn a() -> u8 {\n    1\n}\n\npub fn b(x: u8) -> u8 {\n    if x > 2 { return x; }\n    check(x)\n}\n")],
        "add b",
    )
    .await;
    git_ok(&w, &["push", "-q", &url, "feature"]).await;
    (tmp, w, url)
}

/// bob opens MR `source` → main and alice approves it.
async fn approved_mr(s: &TestServer, source: &str) -> (Api, Api) {
    let alice = Api::login(s, "alice", ALICE_PW).await;
    let bob = Api::login(s, "bob", BOB_PW).await;
    let (st, mr) = bob
        .post(MRS, json!({"title": "Add b", "description": "Adds b.", "source_branch": source, "target_branch": "main"}))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{mr}");
    let n = mr["number"].as_i64().unwrap();
    let (st, body) = alice.post(&format!("{MRS}/{n}/approve"), json!({})).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    (alice, bob)
}

async fn merge(a: &Api, n: i64, method: &str) -> (StatusCode, Value) {
    a.post(&format!("{MRS}/{n}/merge"), json!({"method": method}))
        .await
}

async fn rev(s: &TestServer, r: &str) -> String {
    git_ok(&s.repo_path(), &["rev-parse", r])
        .await
        .trim()
        .to_string()
}

async fn final_rows(pool: &PgPool) -> i64 {
    sqlx::query_as::<_, (i64,)>("SELECT count(*) FROM mr_scores WHERE is_final")
        .fetch_one(pool)
        .await
        .unwrap()
        .0
}

both_backends! {
async fn merge_commit_method(pool: PgPool) {
    let s = TestServer::start(pool.clone()).await;
    let (_t, _w, _) = seeded(&s).await;
    let (alice, _) = approved_mr(&s, "feature").await;
    let main_before = rev(&s, "main").await;
    let head = rev(&s, "feature").await;
    let (st, mr) = merge(&alice, 1, "merge").await;
    assert_eq!(st, StatusCode::OK, "{mr}");
    assert_eq!((mr["state"].as_str(), mr["merge_method"].as_str()), (Some("merged"), Some("merge")));
    assert!(mr["final_points"].as_i64().unwrap() > 0, "{mr}");
    let main = rev(&s, "main").await;
    assert_eq!(mr["merge_commit_oid"], main);
    let parents = git_ok(&s.repo_path(), &["log", "-1", "--format=%P%n%an%n%s", "main"]).await;
    assert_eq!(parents.lines().next().unwrap(), format!("{main_before} {head}"));
    assert_eq!(parents.lines().nth(1).unwrap(), "alice");
    assert_eq!(parents.lines().nth(2).unwrap(), "Merge branch 'feature' into 'main'");
    assert_eq!(final_rows(&pool).await, 1);
    let (_, score) = alice.get(&format!("{MRS}/1/score")).await;
    assert_eq!((score["is_final"].as_bool(), score["status"].as_str()), (Some(true), Some("ready")));
    assert_eq!(score["points"], mr["final_points"]);
    git_ok(&s.repo_path(), &["fsck", "--strict"]).await;
    // Merging again is refused.
    let (st, body) = merge(&alice, 1, "merge").await;
    assert_eq!((st, body["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("not_open")));
}
}

both_backends! {
async fn squash_method_single_parent_author_is_mr_author(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, _w, _) = seeded(&s).await;
    let (alice, _) = approved_mr(&s, "feature").await;
    let main_before = rev(&s, "main").await;
    let (st, mr) = merge(&alice, 1, "squash").await;
    assert_eq!(st, StatusCode::OK, "{mr}");
    let log = git_ok(&s.repo_path(), &["log", "-1", "--format=%P%n%an <%ae>%n%cn%n%B", "main"]).await;
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(lines[0], main_before, "one parent");
    assert_eq!(lines[1], "bob <bob@example.test>");
    assert_eq!(lines[2], "alice");
    assert_eq!(lines[3], "Add b");
    assert!(log.contains("Adds b."));
    assert_eq!(
        git_ok(&s.repo_path(), &["show", "main:src/lib.rs"]).await,
        git_ok(&s.repo_path(), &["show", "feature:src/lib.rs"]).await
    );
}
}

both_backends! {
async fn ff_method_moves_target_to_head(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, _w, _) = seeded(&s).await;
    let (alice, _) = approved_mr(&s, "feature").await;
    let head = rev(&s, "feature").await;
    let (st, mr) = merge(&alice, 1, "ff").await;
    assert_eq!(st, StatusCode::OK, "{mr}");
    assert_eq!(rev(&s, "main").await, head);
    assert_eq!(mr["merge_commit_oid"], head);
}
}

both_backends! {
async fn ff_impossible_when_target_advanced(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, w, url) = seeded(&s).await;
    let (alice, _) = approved_mr(&s, "feature").await;
    git_ok(&w, &["checkout", "-q", "main"]).await;
    commit_files(&w, &[("README", b"news")], "news").await;
    git_ok(&w, &["push", "-q", &url, "main"]).await;
    let before = rev(&s, "main").await;
    let (st, body) = merge(&alice, 1, "ff").await;
    assert_eq!((st, body["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("ff_impossible")), "{body}");
    assert_eq!(rev(&s, "main").await, before);
    // A merge commit still works.
    assert_eq!(merge(&alice, 1, "merge").await.0, StatusCode::OK);
}
}

both_backends! {
async fn merge_blocked_without_approvals(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, _w, _) = seeded(&s).await;
    let bob = Api::login(&s, "bob", BOB_PW).await;
    bob.post(MRS, json!({"title": "t", "source_branch": "feature", "target_branch": "main"})).await;
    let (st, body) = merge(&bob, 1, "merge").await;
    assert_eq!(st, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "blocked");
    assert_eq!(body["error"]["details"]["blockers"][0]["kind"], "approvals");
    // Reporters cannot merge at all.
    let carol = mk_user(&s.store, "carol", "pw-carol-123", false).await;
    s.add_member(&carol, Role::Reporter).await;
    let carol = Api::login(&s, "carol", "pw-carol-123").await;
    assert_eq!(merge(&carol, 1, "merge").await.0, StatusCode::FORBIDDEN);
    assert_eq!(merge(&bob, 1, "rebase").await.0, StatusCode::BAD_REQUEST);
}
}

both_backends! {
async fn merge_with_stale_target_is_conflict(pool: PgPool) {
    let s = TestServer::start(pool.clone()).await;
    let (_t, w, url) = seeded(&s).await;
    approved_mr(&s, "feature").await;
    let stale: gg_backend::ObjectId = rev(&s, "main").await.parse().unwrap();
    git_ok(&w, &["checkout", "-q", "main"]).await;
    commit_files(&w, &[("README", b"news")], "news").await;
    git_ok(&w, &["push", "-q", &url, "main"]).await;
    let moved = rev(&s, "main").await;
    let project = s.store.project_by_slug("guild").await.unwrap().unwrap();
    let repo = s.store.repo_by_name(project.id, "castle").await.unwrap().unwrap();
    let ctx = gg_server::code::RepoCtx {
        dir: s.state.repo_dir(repo.id),
        project,
        role: Role::Owner,
        repo: repo.clone(),
    };
    let mr = s.store.mr_by_number(repo.id, 1).await.unwrap().unwrap();
    let err = gg_server::mr::merge::execute(&s.state, &ctx, &mr, gg_server::mr::merge::Method::Merge, None, &s.alice, stale)
        .await
        .err()
        .expect("stale target must fail");
    assert_eq!((err.status, err.code), (StatusCode::CONFLICT, "target_moved"));
    assert_eq!(rev(&s, "main").await, moved);
    assert_eq!(s.store.mr_by_number(repo.id, 1).await.unwrap().unwrap().state, gg_store::MrState::Open);
    assert_eq!(final_rows(&pool).await, 0);
}
}

both_backends! {
async fn concurrent_merges_merge_once(pool: PgPool) {
    let s = TestServer::start(pool.clone()).await;
    let (_t, _w, _) = seeded(&s).await;
    let (alice, bob) = approved_mr(&s, "feature").await;
    let main_before = rev(&s, "main").await;
    let (r1, r2) = tokio::join!(merge(&alice, 1, "merge"), merge(&bob, 1, "squash"));
    let mut codes = [r1.0, r2.0];
    codes.sort();
    assert_eq!(codes, [StatusCode::OK, StatusCode::CONFLICT], "{} {}", r1.1, r2.1);
    assert_eq!(final_rows(&pool).await, 1);
    let first_parent = git_ok(&s.repo_path(), &["rev-parse", "main~1"]).await;
    assert_eq!(first_parent.trim(), main_before, "the target moved exactly once");
}
}

both_backends! {
async fn final_score_written_with_history(pool: PgPool) {
    let s = TestServer::start(pool.clone()).await;
    let (_t, _w, _) = seeded(&s).await;
    let (alice, _) = approved_mr(&s, "feature").await;
    assert_eq!(merge(&alice, 1, "merge").await.0, StatusCode::OK);
    let (_, score) = alice.get(&format!("{MRS}/1/score")).await;
    let groups = score["report"]["groups"].as_object().unwrap();
    assert!(!groups.is_empty());
    let rows: Vec<(String, i64, i64)> = sqlx::query_as("SELECT group_key, raw_milli, author_id FROM score_history ORDER BY group_key")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(rows.len(), groups.len());
    for (k, raw, author) in rows {
        assert_eq!(groups[&k].as_i64(), Some(raw), "{k}");
        assert_eq!(author, s.bob.id, "history belongs to the MR author");
    }
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM shape_events WHERE kind = 'added'").fetch_one(&pool).await.unwrap();
    assert!(n > 0);
}
}

both_backends! {
async fn second_mr_by_same_author_gets_diminishing_returns(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let alice = Api::login(&s, "alice", ALICE_PW).await;
    alice.put("/projects/guild/settings", json!({"required_approvals": 0, "merge_methods": ["merge", "squash", "ff"]})).await;
    s.add_member(&s.bob, Role::Developer).await;
    let bob = Api::login(&s, "bob", BOB_PW).await;
    let tmp = tempfile::tempdir().unwrap();
    let w = tmp.path().join("w");
    work_repo(&w).await;
    let url = s.url("bob", BOB_PW, "guild/castle.git");
    let f = |n: usize| -> String {
        (0..n)
            .map(|i| format!("pub fn f{i}(x: u32) -> u32 {{ if x > {i} {{ return g{i}(x); }} match x {{ 0 => h{i}(x), _ => x }} }}\n"))
            .collect()
    };
    commit_files(&w, &[("src/lib.rs", f(1).as_bytes())], "base").await;
    git_ok(&w, &["push", "-q", &url, "main"]).await;
    let base_src = f(1);
    let mut totals = Vec::new();
    for (i, n) in [(1, 6), (2, 12)] {
        git_ok(&w, &["checkout", "-q", "-B", &format!("part{i}"), "main"]).await;
        git_ok(&w, &["pull", "-q", &url, "main"]).await;
        commit_files(&w, &[("src/lib.rs", f(n).as_bytes())], &format!("part {i}")).await;
        git_ok(&w, &["push", "-q", &url, &format!("part{i}")]).await;
        let (st, mr) = bob.post(MRS, json!({"title": "part", "source_branch": format!("part{i}"), "target_branch": "main"})).await;
        assert_eq!(st, StatusCode::CREATED, "{mr}");
        let (st, merged) = merge(&bob, i, "merge").await;
        assert_eq!(st, StatusCode::OK, "{merged}");
        let (_, score) = bob.get(&format!("{MRS}/{i}/score")).await;
        totals.push(score["total_milli"].as_u64().unwrap());
    }
    let whole = gg_score::score(&gg_score::ScoreInput {
        changes: vec![gg_score::FileChange {
            path: "src/lib.rs".into(),
            old_path: None,
            old: Some(base_src.clone().into_bytes()),
            new: Some(f(12).into_bytes()),
        }],
        known: gg_score::known_shapes(&[("src/lib.rs".into(), base_src.into_bytes())], &Default::default(), &gg_score::ScoringProfile::default()),
        ..Default::default()
    })
    .total_milli;
    assert!(totals[0] > 0 && totals[1] > 0, "{totals:?}");
    assert!(totals[0] + totals[1] <= whole, "split {totals:?} must not beat one MR ({whole})");
}
}

both_backends! {
async fn merge_method_disabled_by_settings_is_blocked(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, _w, _) = seeded(&s).await;
    let (alice, _) = approved_mr(&s, "feature").await;
    let (st, set) = alice.put("/projects/guild/settings", json!({"required_approvals": 1, "merge_methods": ["squash"]})).await;
    assert_eq!(st, StatusCode::OK, "{set}");
    let (st, body) = merge(&alice, 1, "merge").await;
    assert_eq!(st, StatusCode::CONFLICT);
    let blockers = body["error"]["details"]["blockers"].as_array().unwrap();
    assert!(blockers.iter().any(|b| b["kind"] == "method_unavailable" && b["method"] == "merge"), "{body}");
    assert_eq!(merge(&alice, 1, "squash").await.0, StatusCode::OK);
}
}

both_backends! {
async fn settings_permissions_and_validation(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let alice = Api::login(&s, "alice", ALICE_PW).await;
    let (st, set) = alice.get("/projects/guild/settings").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(set, json!({"required_approvals": 1, "merge_methods": ["merge", "squash", "ff"], "reviewer_share_permille": 100}));
    for bad in [
        json!({"required_approvals": 11, "merge_methods": ["merge"]}),
        json!({"required_approvals": -1, "merge_methods": ["merge"]}),
        json!({"required_approvals": 1, "merge_methods": []}),
        json!({"required_approvals": 1, "merge_methods": ["rebase"]}),
        json!({"required_approvals": 1, "merge_methods": ["merge", "merge"]}),
    ] {
        assert_eq!(alice.put("/projects/guild/settings", bad.clone()).await.0, StatusCode::BAD_REQUEST, "{bad}");
    }
    let bob = Api::login(&s, "bob", BOB_PW).await;
    assert_eq!(bob.get("/projects/guild/settings").await.0, StatusCode::NOT_FOUND);
    s.add_member(&s.bob, Role::Developer).await;
    assert_eq!(bob.get("/projects/guild/settings").await.0, StatusCode::OK);
    let ok = json!({"required_approvals": 2, "merge_methods": ["ff"]});
    assert_eq!(bob.put("/projects/guild/settings", ok.clone()).await.0, StatusCode::FORBIDDEN);
    s.add_member(&s.bob, Role::Maintainer).await;
    let (st, body) = bob.put("/projects/guild/settings", ok.clone()).await;
    let mut want = ok;
    want["reviewer_share_permille"] = json!(100);
    assert_eq!((st, body), (StatusCode::OK, want));
}
}
