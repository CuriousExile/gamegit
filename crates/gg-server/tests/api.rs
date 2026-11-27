mod common;

use common::*;
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;

const CSRF: (&str, &str) = ("X-Gamegit-Csrf", "1");

async fn login(s: &TestServer, user: &str, pw: &str) -> Client {
    let c = Client::builder().cookie_store(true).build().unwrap();
    let r = c
        .post(format!("{}/api/v1/session", s.base))
        .json(&json!({"username": user, "password": pw}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200, "login {user}");
    c
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn login_sets_cookie_and_me_works(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let c = Client::builder().cookie_store(true).build().unwrap();
    let r = c
        .post(format!("{}/api/v1/session", s.base))
        .json(&json!({"username": "ALICE", "password": ALICE_PW}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let cookie = r.headers()["set-cookie"].to_str().unwrap().to_string();
    assert!(
        cookie.starts_with("gg_session=")
            && cookie.contains("HttpOnly")
            && cookie.contains("SameSite=Lax"),
        "{cookie}"
    );
    let me: Value = c
        .get(format!("{}/api/v1/me", s.base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(me["username"], "alice");
    assert_eq!(me["is_admin"], false);
    assert!(me.get("password_hash").is_none());
    let out = c
        .delete(format!("{}/api/v1/session", s.base))
        .header(CSRF.0, CSRF.1)
        .send()
        .await
        .unwrap();
    assert_eq!(out.status(), 204);
    assert_eq!(
        c.get(format!("{}/api/v1/me", s.base))
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn bad_password_401(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let r = Client::new()
        .post(format!("{}/api/v1/session", s.base))
        .json(&json!({"username": "alice", "password": "nope"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
    let body: Value = r.json().await.unwrap();
    assert_eq!(body["error"]["code"], "unauthorized");
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn mutation_without_csrf_header_403(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let c = login(&s, "alice", ALICE_PW).await;
    let r = c
        .post(format!("{}/api/v1/projects", s.base))
        .json(&json!({"slug": "x", "name": "X", "description": ""}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn bearer_token_needs_no_csrf(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (tok, hash) = gg_server::auth::new_token();
    s.store.create_token(s.alice.id, "ci", &hash).await.unwrap();
    let r = Client::new()
        .post(format!("{}/api/v1/projects", s.base))
        .bearer_auth(&tok)
        .json(&json!({"slug": "tok", "name": "Tok", "description": ""}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 201);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn create_project_and_repo_flow(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let c = login(&s, "alice", ALICE_PW).await;
    let r = c
        .post(format!("{}/api/v1/projects", s.base))
        .header(CSRF.0, CSRF.1)
        .json(&json!({"slug": "forge", "name": "The Forge", "description": "smithing"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 201);
    let p: Value = r.json().await.unwrap();
    assert_eq!(p["role"], "owner");
    let r = c
        .post(format!("{}/api/v1/projects/forge/repos", s.base))
        .header(CSRF.0, CSRF.1)
        .json(&json!({"name": "anvil"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 201);
    let repo: Value = r.json().await.unwrap();
    assert_eq!(repo["clone_url"], format!("{}/forge/anvil.git", s.base));
    assert_eq!(repo["default_branch"], "main");
    let detail: Value = c
        .get(format!("{}/api/v1/projects/forge/repos/anvil", s.base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(detail["refs"], json!([]));
    let list: Value = c
        .get(format!("{}/api/v1/projects", s.base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let slugs: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["slug"].as_str().unwrap())
        .collect();
    assert_eq!(slugs, vec!["forge", "guild"]);
    let dup = c
        .post(format!("{}/api/v1/projects/forge/repos", s.base))
        .header(CSRF.0, CSRF.1)
        .json(&json!({"name": "anvil"}))
        .send()
        .await
        .unwrap();
    assert_eq!(dup.status(), 409);
    // the repository is usable over git immediately
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path().join("w");
    work_repo(&work).await;
    git_ok(
        &work,
        &[
            "push",
            "-q",
            &s.url("alice", ALICE_PW, "forge/anvil.git"),
            "main",
        ],
    )
    .await;
    let detail: Value = c
        .get(format!("{}/api/v1/projects/forge/repos/anvil", s.base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(detail["refs"][0]["name"], "refs/heads/main");
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn rejects_invalid_slugs(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let c = login(&s, "alice", ALICE_PW).await;
    let before = std::fs::read_dir(s.data.path().join("repos"))
        .unwrap()
        .count();
    let long = "a".repeat(64);
    for bad in ["../x", "Foo", "a.git", "", long.as_str(), "a/b"] {
        let r = c
            .post(format!("{}/api/v1/projects", s.base))
            .header(CSRF.0, CSRF.1)
            .json(&json!({"slug": bad, "name": "x", "description": ""}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 400, "project {bad:?}");
        let r = c
            .post(format!("{}/api/v1/projects/guild/repos", s.base))
            .header(CSRF.0, CSRF.1)
            .json(&json!({"name": bad}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 400, "repo {bad:?}");
    }
    assert_eq!(
        std::fs::read_dir(s.data.path().join("repos"))
            .unwrap()
            .count(),
        before
    );
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn developer_cannot_create_repo_403(pool: PgPool) {
    let s = TestServer::start(pool).await;
    s.add_member(&s.bob, gg_store::Role::Developer).await;
    let c = login(&s, "bob", BOB_PW).await;
    let r = c
        .post(format!("{}/api/v1/projects/guild/repos", s.base))
        .header(CSRF.0, CSRF.1)
        .json(&json!({"name": "tower"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    let r = c
        .get(format!("{}/api/v1/projects/guild/repos", s.base))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn non_member_sees_404_for_project(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let c = login(&s, "bob", BOB_PW).await;
    assert_eq!(
        c.get(format!("{}/api/v1/projects/guild", s.base))
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    assert_eq!(
        c.get(format!("{}/api/v1/projects/guild/repos", s.base))
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn members_can_be_added_by_maintainers(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let c = login(&s, "alice", ALICE_PW).await;
    let r = c
        .post(format!("{}/api/v1/projects/guild/members", s.base))
        .header(CSRF.0, CSRF.1)
        .json(&json!({"username": "bob", "role": "maintainer"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 204);
    let b = login(&s, "bob", BOB_PW).await;
    let r = b
        .post(format!("{}/api/v1/projects/guild/members", s.base))
        .header(CSRF.0, CSRF.1)
        .json(&json!({"username": "alice", "role": "guest"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403, "maintainer cannot demote an owner");
    let r = b
        .post(format!("{}/api/v1/projects/guild/members", s.base))
        .header(CSRF.0, CSRF.1)
        .json(&json!({"username": "bob", "role": "owner"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403, "maintainer cannot grant owner");
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn token_create_list_delete(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let c = login(&s, "alice", ALICE_PW).await;
    let r = c
        .post(format!("{}/api/v1/tokens", s.base))
        .header(CSRF.0, CSRF.1)
        .json(&json!({"name": "laptop"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 201);
    let t: Value = r.json().await.unwrap();
    assert!(t["token"].as_str().unwrap().starts_with("ggp_"));
    let list: Value = c
        .get(format!("{}/api/v1/tokens", s.base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list[0]["name"], "laptop");
    assert!(list[0].get("token").is_none());
    let id = t["id"].as_i64().unwrap();
    assert_eq!(
        c.delete(format!("{}/api/v1/tokens/{id}", s.base))
            .header(CSRF.0, CSRF.1)
            .send()
            .await
            .unwrap()
            .status(),
        204
    );
    assert_eq!(
        c.delete(format!("{}/api/v1/tokens/{id}", s.base))
            .header(CSRF.0, CSRF.1)
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn admin_creates_user(pool: PgPool) {
    let s = TestServer::start(pool).await;
    mk_user(&s.store, "root", "pw-root-123", true).await;
    let c = login(&s, "root", "pw-root-123").await;
    let r = c.post(format!("{}/api/v1/admin/users", s.base)).header(CSRF.0, CSRF.1)
        .json(&json!({"username": "carol", "email": "carol@x.test", "display_name": "Carol", "password": "pw-carol-123", "is_admin": false}))
        .send().await.unwrap();
    assert_eq!(r.status(), 201);
    login(&s, "carol", "pw-carol-123").await;
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn non_admin_cannot_create_user_403(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let c = login(&s, "alice", ALICE_PW).await;
    let r = c.post(format!("{}/api/v1/admin/users", s.base)).header(CSRF.0, CSRF.1)
        .json(&json!({"username": "eve", "email": "e@x.test", "display_name": "Eve", "password": "pw-eve-12345", "is_admin": true}))
        .send().await.unwrap();
    assert_eq!(r.status(), 403);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn unknown_api_route_is_json_404(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let r = Client::new()
        .get(format!("{}/api/v1/nope", s.base))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::NOT_FOUND);
    let v: Value = r.json().await.unwrap();
    assert_eq!(v["error"]["code"], "not_found");
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn repo_create_refuses_existing_directory_and_leaves_no_row(pool: PgPool) {
    let s = TestServer::start(pool.clone()).await;
    let c = login(&s, "alice", ALICE_PW).await;
    let next: i64 = sqlx::query_scalar("SELECT last_value + 1 FROM repositories_id_seq")
        .fetch_one(&pool)
        .await
        .unwrap();
    let stale = s.data.path().join("repos").join(format!("{next}.git"));
    std::fs::create_dir_all(stale.join("objects")).unwrap();
    std::fs::write(stale.join("HEAD"), "ref: refs/heads/old-history\n").unwrap();
    let r = c
        .post(format!("{}/api/v1/projects/guild/repos", s.base))
        .header(CSRF.0, CSRF.1)
        .json(&json!({"name": "tower"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 500);
    let list: Value = c
        .get(format!("{}/api/v1/projects/guild/repos", s.base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        list.as_array()
            .unwrap()
            .iter()
            .all(|r| r["name"] != "tower"),
        "row must be rolled back: {list}"
    );
    assert_eq!(
        std::fs::read_to_string(stale.join("HEAD")).unwrap(),
        "ref: refs/heads/old-history\n",
        "stale dir untouched"
    );
}
