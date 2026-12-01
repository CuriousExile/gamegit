mod common;

use common::{game::*, *};
use reqwest::StatusCode;
use serde_json::json;
use sqlx::PgPool;

const PNG: &[u8] =
    b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89";

async fn put_avatar(s: &TestServer, a: &Api, body: Vec<u8>, ctype: &str) -> StatusCode {
    a.c.put(format!("{}/api/v1/me/avatar", s.base))
        .header(CSRF.0, CSRF.1)
        .header("content-type", ctype)
        .body(body)
        .send()
        .await
        .unwrap()
        .status()
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn people_edit_their_profile(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let alice = login(&s, "alice").await;
    let (st, me) = alice
        .patch(
            "/me",
            json!({"display_name": "  Alice Ironhand ", "bio": "Smith of the guild."}),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{me}");
    assert_eq!(me["display_name"], "Alice Ironhand");
    let (st, _) = alice.patch("/me", json!({"display_name": "   "})).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _) = alice.patch("/me", json!({"bio": "x".repeat(501)})).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let bob = login(&s, "bob").await;
    let (_, p) = bob.get("/users/alice").await;
    assert_eq!(p["user"]["display_name"], "Alice Ironhand");
    assert_eq!(p["bio"], "Smith of the guild.");
    assert_eq!(p["avatar_version"], serde_json::Value::Null);
    assert!(p["repos"].as_array().unwrap().is_empty());
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn avatars_round_trip_and_are_checked(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let alice = login(&s, "alice").await;
    assert_eq!(
        put_avatar(&s, &alice, b"hello".to_vec(), "image/png").await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        put_avatar(&s, &alice, vec![0x89; 600 * 1024], "image/png").await,
        StatusCode::PAYLOAD_TOO_LARGE
    );
    assert_eq!(
        put_avatar(&s, &alice, PNG.to_vec(), "text/plain").await,
        StatusCode::NO_CONTENT
    );
    let r = alice
        .c
        .get(format!("{}/api/v1/users/alice/avatar", s.base))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(r.headers()["content-type"], "image/png");
    assert_eq!(r.headers()["x-content-type-options"], "nosniff");
    assert_eq!(r.bytes().await.unwrap().as_ref(), PNG);
    let (_, list) = alice.get("/avatars").await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["username"], "alice");
    let (_, p) = alice.get("/users/alice").await;
    assert!(p["avatar_version"].is_i64());
    assert_eq!(alice.delete("/me/avatar").await.0, StatusCode::NO_CONTENT);
    let r = alice
        .c
        .get(format!("{}/api/v1/users/alice/avatar", s.base))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn search_finds_only_what_you_may_see(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let alice = login(&s, "alice").await;
    let bob = login(&s, "bob").await;
    alice
        .post(
            "/projects/alice/repos",
            json!({"name": "dragon-lair", "visibility": "public"}),
        )
        .await;
    alice
        .post(
            "/projects/alice/repos",
            json!({"name": "dragon-hoard", "visibility": "private"}),
        )
        .await;
    let (st, q) = alice
        .post(
            "/projects/guild/issues",
            json!({"title": "Slay the dragon"}),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{q}");

    let (st, r) = bob.get("/search?q=DRAGON").await;
    assert_eq!(st, StatusCode::OK, "{r}");
    let repos: Vec<&str> = r["repos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["name"].as_str().unwrap())
        .collect();
    assert_eq!(repos, ["dragon-lair"]);
    assert_eq!(r["quests"], json!([]));
    let (_, r) = alice.get("/search?q=dragon").await;
    assert_eq!(r["repos"].as_array().unwrap().len(), 2);
    assert_eq!(r["quests"][0]["title"], "Slay the dragon");
    assert_eq!(r["quests"][0]["project"], "guild");

    let (_, r) = bob.get("/search?q=ali").await;
    assert_eq!(r["users"][0]["username"], "alice");
    assert!(!r.to_string().contains("example.test"), "no emails: {r}");
    let (_, r) = bob.get("/search?q=gui").await;
    assert_eq!(r["owners"][0]["slug"], "guild");
    // LIKE wildcards are literal.
    let (_, r) = bob.get("/search?q=%25").await;
    assert_eq!(r["users"], json!([]));
    assert_eq!(bob.get("/search?q=").await.0, StatusCode::BAD_REQUEST);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn repository_search_runs_in_the_database_and_ranks_prefixes_first(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let alice = login(&s, "alice").await;
    for (name, desc) in [
        ("a-dragon", ""),
        ("dragon-lair", ""),
        ("keep", "where the Dragon sleeps"),
        ("moat", ""),
    ] {
        alice
            .post(
                "/projects/alice/repos",
                json!({"name": name, "visibility": "public", "description": desc}),
            )
            .await;
    }
    let bob = login(&s, "bob").await;
    let (_, r) = bob.get("/search?q=dragon").await;
    let names: Vec<&str> = r["repos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["dragon-lair", "a-dragon", "keep"]);
    let (_, r) = bob.get("/search?q=alice/mo").await;
    assert_eq!(r["repos"][0]["name"], "moat");
    // Wildcards stay literal for repositories too.
    let (_, r) = bob.get("/search?q=_").await;
    assert_eq!(r["repos"].as_array().unwrap().len(), 0, "{r}");
}
