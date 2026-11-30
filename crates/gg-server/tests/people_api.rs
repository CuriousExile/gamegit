mod common;

use common::{game::*, *};
use reqwest::StatusCode;
use sqlx::PgPool;

const BOARD: &str = "/projects/guild/repos/castle/leaderboard";

async fn repo_id(s: &TestServer) -> i64 {
    let p = s.store.project_by_slug("guild").await.unwrap().unwrap();
    s.store.repos_for_project(p.id).await.unwrap()[0].id
}

async fn add_xp(s: &TestServer, user: i64, milli: i64, days_ago: i32) {
    sqlx::query(
        "INSERT INTO xp_entries (user_id, repo_id, kind, amount_milli, earned_at)
         VALUES ($1, $2, 'author', $3, now() - make_interval(days => $4))",
    )
    .bind(user)
    .bind(repo_id(s).await)
    .bind(milli)
    .bind(days_ago)
    .execute(&s.store.pool)
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn purse_is_private(pool: PgPool) {
    let s = TestServer::start(pool).await;
    give_wallet(&s, &s.alice, 250).await;
    give_wallet(&s, &s.bob, 7).await;
    let alice = login(&s, "alice").await;
    let (st, purse) = alice.get("/me/purse").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(purse["wallet"], 250);
    assert_eq!(purse["entries"].as_array().unwrap().len(), 1);
    assert_eq!(purse["entries"][0]["amount"], 250);
    assert_eq!(purse["entries"][0]["account"], "wallet");
    let (st, prof) = alice.get("/users/bob").await;
    assert_eq!(st, StatusCode::OK);
    let text = prof.to_string();
    for f in ["gold", "wallet", "email", "@"] {
        assert!(!text.contains(f), "{f} in {text}");
    }
    assert_eq!(alice.get("/users/nobody").await.0, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn purse_shows_budget_for_managers(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let c = cast(&s).await;
    manages(&s, &s.alice, &c.carol).await;
    manages(&s, &s.alice, &c.dave).await;
    gg_server::game::allowance::run_once(&s.state, chrono::Utc::now())
        .await
        .unwrap();
    let alice = login(&s, "alice").await;
    let (_, purse) = alice.get("/me/purse").await;
    assert_eq!(purse["is_manager"], true);
    assert_eq!(purse["direct_reports"], 2);
    assert_eq!(purse["monthly_income"], 2000);
    assert_eq!(purse["cap"], 6000);
    assert_eq!(purse["budget"], 2000);
    assert_eq!(purse["last_grant"]["amount"], 2000);
    assert_eq!(purse["entries"][0]["account"], "budget");
    let carol = login(&s, "carol").await;
    let (_, p) = carol.get("/me/purse").await;
    assert_eq!(p["is_manager"], false);
    assert!(p["budget"].is_null());
    let (_, prof) = carol.get("/users/alice").await;
    let reports: Vec<_> = prof["reports"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["username"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(reports, ["carol", "dave"]);
    let (_, prof) = carol.get("/users/carol").await;
    assert_eq!(prof["manager"]["username"], "alice");
    assert_eq!(prof["level"]["level"], 1);
    assert_eq!(prof["level"]["rank"], "Apprentice");
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn leaderboard_all_and_30d(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let c = cast(&s).await;
    add_xp(&s, c.carol.id, 50_000, 40).await;
    add_xp(&s, c.dave.id, 30_000, 2).await;
    add_xp(&s, c.carol.id, 10_000, 1).await;
    let alice = login(&s, "alice").await;
    let (st, all) = alice.get(BOARD).await;
    assert_eq!(st, StatusCode::OK, "{all}");
    assert_eq!(all[0]["user"]["username"], "carol");
    assert_eq!(all[0]["xp_milli"], 60_000);
    assert_eq!(all[0]["rank"], 1);
    assert_eq!(all[1]["user"]["username"], "dave");
    let (_, recent) = alice.get(&format!("{BOARD}?window=30d")).await;
    assert_eq!(recent[0]["user"]["username"], "dave");
    assert_eq!(recent[1]["xp_milli"], 10_000);
    assert_eq!(
        alice.get(&format!("{BOARD}?window=week")).await.0,
        StatusCode::BAD_REQUEST
    );
    let (_, prof) = alice.get("/users/carol").await;
    assert_eq!(prof["xp_milli"], 60_000);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn leaderboard_window_drops_reverted(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_c, w, merge_oid) = merged_quest(&s, 0).await;
    let alice = login(&s, "alice").await;
    let (_, before) = alice.get(BOARD).await;
    assert_eq!(before[0]["user"]["username"], "carol");
    revert_branch(&s, &w, "main", &merge_oid).await;
    git_ok(
        &w.path().join("w"),
        &[
            "push",
            "-q",
            &s.url("alice", ALICE_PW, "guild/castle.git"),
            "main",
        ],
    )
    .await;
    for q in ["", "?window=30d"] {
        let (_, b) = alice.get(&format!("{BOARD}{q}")).await;
        assert!(b.as_array().unwrap().is_empty(), "{q}: {b}");
    }
    let (_, prof) = alice.get("/users/carol").await;
    assert_eq!(prof["xp_milli"], 0);
    assert!(
        prof["recent"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["kind"] == "reversal")
    );
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn leaderboard_requires_membership(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let bob = login(&s, "bob").await;
    assert_eq!(bob.get(BOARD).await.0, StatusCode::NOT_FOUND);
}

/// Finding 4: XP is public, where it was earned is not.
#[sqlx::test(migrations = "../gg-store/migrations")]
async fn profile_hides_private_project_details(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_c, _w, _) = merged_quest(&s, 0).await;
    let bob = login(&s, "bob").await;
    let (st, prof) = bob.get("/users/carol").await;
    assert_eq!(st, StatusCode::OK);
    let recent = prof["recent"].as_array().unwrap();
    assert!(!recent.is_empty());
    for x in recent {
        assert!(
            x["project"].is_null()
                && x["repo"].is_null()
                && x["mr_title"].is_null()
                && x["mr_number"].is_null(),
            "{x}"
        );
    }
    let alice = login(&s, "alice").await;
    let (_, prof) = alice.get("/users/carol").await;
    assert_eq!(prof["recent"][0]["project"], "guild");
    assert_eq!(prof["recent"][0]["mr_title"], "Add b");
}
