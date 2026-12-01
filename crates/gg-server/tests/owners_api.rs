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

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn sql_and_rust_reserve_the_same_words(pool: PgPool) {
    let s = TestServer::start(pool).await;
    for w in gg_server::slug::RESERVED {
        let (r,): (bool,) = sqlx::query_as("SELECT gamegit_reserved($1)")
            .bind(w)
            .fetch_one(&s.store.pool)
            .await
            .unwrap();
        assert!(r, "{w} is reserved in Rust but not in SQL");
    }
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn me_names_my_namespace_and_new_ones_get_the_configured_share(pool: PgPool) {
    let economy = gg_server::config::EconomyConfig {
        default_reviewer_share_permille: 250,
        ..Default::default()
    };
    let s = TestServer::start_with_economy(pool, economy).await;
    // "guild" is a team: the person called guild gets guild-<id>.
    let g = mk_user(&s.store, "guild", "pw-guild-1234", false).await;
    let a = Api::login(&s, "guild", "pw-guild-1234").await;
    let (_, me) = a.get("/me").await;
    assert_eq!(me["namespace"], format!("guild-{}", g.id));
    let (_, me) = login(&s, "alice").await.get("/me").await;
    assert_eq!(me["namespace"], "alice");

    mk_user(&s.store, "root", "pw-root-1234", true).await;
    let root = Api::login(&s, "root", "pw-root-1234").await;
    let (st, _) = root
        .post("/admin/users", json!({"username": "nia", "display_name": "Nia", "email": "nia@x.test", "password": "long-enough-pw", "is_admin": false}))
        .await;
    assert_eq!(st, StatusCode::CREATED);
    let nia = Api::login(&s, "nia", "long-enough-pw").await;
    let (st, set) = nia.get("/projects/nia/settings").await;
    assert_eq!(st, StatusCode::OK, "{set}");
    assert_eq!(set["reviewer_share_permille"], 250);
    assert_eq!(set["required_approvals"], 0);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn outsiders_do_not_see_member_only_quests_on_public_merge_requests(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let p = s.store.project_by_slug("guild").await.unwrap().unwrap();
    let r = s.store.repo_by_name(p.id, "castle").await.unwrap().unwrap();
    s.store.set_repo_meta(r.id, "public", "").await.unwrap();
    let alice = login(&s, "alice").await;
    new_issue(&alice, "Fix the drawbridge").await;
    let _w = push_branch(&s, "feature").await;
    let mr = open_mr(&alice, "feature", "Closes #1").await;
    let n = mr["number"].as_i64().unwrap();
    let path = format!("/projects/guild/repos/castle/mrs/{n}");
    let (_, mine) = alice.get(&path).await;
    assert_eq!(mine["quests"].as_array().unwrap().len(), 1, "{mine}");
    let (st, theirs) = login(&s, "bob").await.get(&path).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(theirs["quests"], json!([]));
    assert!(!theirs.to_string().contains("drawbridge"));
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn outsiders_never_start_scoring_jobs(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let p = s.store.project_by_slug("guild").await.unwrap().unwrap();
    let r = s.store.repo_by_name(p.id, "castle").await.unwrap().unwrap();
    s.store.set_repo_meta(r.id, "public", "").await.unwrap();
    let alice = login(&s, "alice").await;
    let _w = push_branch(&s, "feature").await;
    let mr = open_mr(&alice, "feature", "").await;
    let n = mr["number"].as_i64().unwrap();
    let rows = || async {
        let (c,): (i64,) = sqlx::query_as("SELECT count(*) FROM mr_scores")
            .fetch_one(&s.store.pool)
            .await
            .unwrap();
        c
    };
    // Let the scoring job from opening finish, then forget its result.
    for _ in 0..50 {
        let (_, sc) = alice
            .get(&format!("/projects/guild/repos/castle/mrs/{n}/score"))
            .await;
        if sc["status"] != "pending" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    sqlx::query("DELETE FROM mr_scores")
        .execute(&s.store.pool)
        .await
        .unwrap();

    let bob = login(&s, "bob").await;
    let path = format!("/projects/guild/repos/castle/mrs/{n}/score");
    let (st, sc) = bob.get(&path).await;
    assert_eq!(st, StatusCode::OK, "{sc}");
    assert_eq!(sc["status"], "none");
    bob.get(&format!("/projects/guild/repos/castle/mrs/{n}"))
        .await;
    bob.get("/projects/guild/repos/castle/mrs").await;
    tokio::time::sleep(std::time::Duration::from_millis(800)).await;
    assert_eq!(rows().await, 0, "a guest's request started a scoring job");

    // A member's request still scores it.
    let (_, sc) = alice.get(&path).await;
    assert_eq!(sc["status"], "pending");
}
