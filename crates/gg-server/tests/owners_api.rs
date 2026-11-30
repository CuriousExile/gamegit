mod common;

use common::{game::*, *};
use reqwest::StatusCode;
use serde_json::json;
use sqlx::PgPool;

async fn info_refs(s: &TestServer, user: &str, pw: &str, path: &str) -> StatusCode {
    reqwest::Client::new()
        .get(format!(
            "{}/{path}/info/refs?service=git-upload-pack",
            s.base
        ))
        .basic_auth(user, Some(pw))
        .send()
        .await
        .unwrap()
        .status()
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn every_user_owns_a_namespace(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let bob = login(&s, "bob").await;
    let (st, o) = bob.get("/owners/alice").await;
    assert_eq!(st, StatusCode::OK, "{o}");
    assert_eq!(o["kind"], "user");
    assert_eq!(o["slug"], "alice");
    assert_eq!(o["user"]["username"], "alice");
    assert_eq!(o["repos"], json!([]));
    let (st, team) = bob.get("/owners/guild").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(team["kind"], "team");
    // castle is private and bob is no member: not listed.
    assert_eq!(team["repos"], json!([]));
    assert_eq!(bob.get("/owners/nobody").await.0, StatusCode::NOT_FOUND);
    // Personal namespaces are not teams.
    let (_, projects) = bob.get("/projects").await;
    assert_eq!(projects, json!([]));
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn owner_names_are_shared_and_reserved(pool: PgPool) {
    let s = TestServer::start(pool).await;
    mk_user(&s.store, "root", "pw-root-1234", true).await;
    let root = Api::login(&s, "root", "pw-root-1234").await;
    let user = |name: &str| json!({"username": name, "display_name": name, "email": format!("{name}@x.test"), "password": "long-enough-pw", "is_admin": false});
    let (st, e) = root.post("/admin/users", user("guild")).await;
    assert_eq!(st, StatusCode::CONFLICT, "{e}");
    assert_eq!(e["error"]["code"], "taken");
    let (st, _) = root.post("/admin/users", user("shop")).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let alice = login(&s, "alice").await;
    let (st, e) = alice
        .post("/projects", json!({"slug": "bob", "name": "Bob's"}))
        .await;
    assert_eq!(st, StatusCode::CONFLICT, "{e}");
    let (st, _) = alice
        .post("/projects", json!({"slug": "admin", "name": "Admin"}))
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn public_repos_are_readable_by_everyone(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let alice = login(&s, "alice").await;
    let bob = login(&s, "bob").await;
    let (st, r) = alice
        .post(
            "/projects/alice/repos",
            json!({"name": "open", "visibility": "public", "description": "for all"}),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{r}");
    assert_eq!(r["visibility"], "public");
    assert_eq!(r["owner"], "alice");
    let (st, r) = alice
        .post(
            "/projects/alice/repos",
            json!({"name": "secret", "visibility": "private"}),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{r}");
    let (st, _) = alice
        .post(
            "/projects/alice/repos",
            json!({"name": "x", "visibility": "hidden"}),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Bob reads the public repo but not the private one, and cannot write to it.
    assert_eq!(
        bob.get("/projects/alice/repos/open/branches").await.0,
        StatusCode::OK
    );
    assert_eq!(
        bob.get("/projects/alice/repos/open/mrs").await.0,
        StatusCode::OK
    );
    let (st, d) = bob.get("/projects/alice/repos/open").await;
    assert_eq!(st, StatusCode::OK, "{d}");
    assert_eq!(
        bob.get("/projects/alice/repos/secret/branches").await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        bob.get("/projects/alice/repos/secret").await.0,
        StatusCode::NOT_FOUND
    );
    let (st, _) = bob
        .post(
            "/projects/alice/repos/open/mrs",
            json!({"source_branch": "a", "target_branch": "main", "title": "t"}),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert_eq!(
        bob.get("/projects/alice/issues").await.0,
        StatusCode::NOT_FOUND
    );
    let (_, o) = bob.get("/owners/alice").await;
    let names: Vec<&str> = o["repos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["open"]);
    let (_, o) = alice.get("/owners/alice").await;
    assert_eq!(o["repos"].as_array().unwrap().len(), 2);

    // Git follows the same rule; pushing stays members-only.
    assert_eq!(
        info_refs(&s, "bob", BOB_PW, "alice/open.git").await,
        StatusCode::OK
    );
    assert_eq!(
        info_refs(&s, "bob", BOB_PW, "alice/secret.git").await,
        StatusCode::NOT_FOUND
    );
    let push = reqwest::Client::new()
        .get(format!(
            "{}/alice/open.git/info/refs?service=git-receive-pack",
            s.base
        ))
        .basic_auth("bob", Some(BOB_PW))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(push, StatusCode::FORBIDDEN);

    // The repository list: everything readable, or only where I am a member.
    let (_, all) = bob.get("/repos").await;
    let full: Vec<String> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            format!(
                "{}/{}",
                r["owner"].as_str().unwrap(),
                r["name"].as_str().unwrap()
            )
        })
        .collect();
    assert_eq!(full, ["alice/open"]);
    let (_, mine) = bob.get("/repos?scope=member").await;
    assert_eq!(mine, json!([]));
    let (_, mine) = alice.get("/repos?scope=member").await;
    assert_eq!(mine.as_array().unwrap().len(), 3);

    // Maintainers change visibility and description.
    let (st, r) = alice
        .patch(
            "/projects/alice/repos/open",
            json!({"visibility": "private", "description": "closed now"}),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["description"], "closed now");
    assert_eq!(
        bob.get("/projects/alice/repos/open/branches").await.0,
        StatusCode::NOT_FOUND
    );
    let (st, _) = bob
        .patch(
            "/projects/alice/repos/open",
            json!({"visibility": "public"}),
        )
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}
