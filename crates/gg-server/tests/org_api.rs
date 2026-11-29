mod common;

use chrono::{DateTime, Utc};
use common::*;
use gg_server::game::allowance;
use gg_store::{Account, NewTxn, TxnKind};
use serde_json::json;
use sqlx::PgPool;

fn at(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

/// A manager `boss` with `n` reports (r0..), set directly in the store.
async fn manager_with(s: &TestServer, n: usize) -> gg_store::User {
    let boss = mk_user(&s.store, "boss", "pw-boss-123", false).await;
    for i in 0..n {
        let r = mk_user(&s.store, &format!("r{i}"), "pw-r-12345", false).await;
        s.store
            .set_manager(r.id, Some(boss.id), None)
            .await
            .unwrap();
    }
    boss
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn allowance_once_per_month(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let boss = manager_with(&s, 3).await;
    let now = at("2026-11-15T10:00:00Z");
    assert_eq!(allowance::run_once(&s.state, now).await.unwrap(), 1);
    assert_eq!(allowance::run_once(&s.state, now).await.unwrap(), 0);
    assert_eq!(
        s.store.balance(&Account::budget(boss.id)).await.unwrap(),
        3000
    );
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn allowance_respects_cap(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let boss = manager_with(&s, 2).await;
    for (i, m) in ["2026-08", "2026-09"].iter().enumerate() {
        allowance::run_once(&s.state, at(&format!("{m}-02T00:00:00Z")))
            .await
            .unwrap();
        assert_eq!(
            s.store.balance(&Account::budget(boss.id)).await.unwrap(),
            2000 * (i as i64 + 1)
        );
    }
    allowance::run_once(&s.state, at("2026-10-02T00:00:00Z"))
        .await
        .unwrap();
    assert_eq!(
        s.store.balance(&Account::budget(boss.id)).await.unwrap(),
        6000
    );
    // Spend 500 so the budget is 5500: the next grant is only 500 (cap 6000) …
    let me = s.store.user_by_username("r0").await.unwrap().unwrap();
    s.store
        .post_txn(&NewTxn {
            kind: TxnKind::Bounty,
            memo: "spend".into(),
            legs: vec![
                (Account::budget(boss.id), -500),
                (Account::wallet(me.id), 500),
            ],
            ..Default::default()
        })
        .await
        .unwrap();
    allowance::run_once(&s.state, at("2026-11-02T00:00:00Z"))
        .await
        .unwrap();
    assert_eq!(
        s.store.balance(&Account::budget(boss.id)).await.unwrap(),
        6000
    );
    // … and at the cap the grant is 0, still recorded.
    assert_eq!(
        allowance::run_once(&s.state, at("2026-12-02T00:00:00Z"))
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        s.store.balance(&Account::budget(boss.id)).await.unwrap(),
        6000
    );
    let amounts: Vec<i64> =
        sqlx::query_scalar("SELECT amount FROM allowance_grants ORDER BY period")
            .fetch_all(&s.store.pool)
            .await
            .unwrap();
    assert_eq!(amounts, [2000, 2000, 2000, 500, 0]);
}
#[sqlx::test(migrations = "../gg-store/migrations")]
async fn allowance_month_boundary_utc(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let boss = manager_with(&s, 1).await;
    allowance::run_once(&s.state, at("2026-11-30T23:59:00Z"))
        .await
        .unwrap();
    // 00:30 at +01:00 is still 23:30 UTC on Nov 30.
    assert_eq!(
        allowance::run_once(&s.state, at("2026-12-01T00:30:00+01:00"))
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        allowance::run_once(&s.state, at("2026-12-01T00:00:00Z"))
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        s.store.balance(&Account::budget(boss.id)).await.unwrap(),
        2000
    );
    let periods: Vec<String> =
        sqlx::query_scalar("SELECT period FROM allowance_grants ORDER BY period")
            .fetch_all(&s.store.pool)
            .await
            .unwrap();
    assert_eq!(periods, ["2026-11", "2026-12"]);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn no_reports_no_grant_row(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let boss = manager_with(&s, 1).await;
    let r0 = s.store.user_by_username("r0").await.unwrap().unwrap();
    s.store.set_manager(r0.id, None, None).await.unwrap();
    assert_eq!(
        allowance::run_once(&s.state, at("2026-11-02T00:00:00Z"))
            .await
            .unwrap(),
        0
    );
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM allowance_grants")
        .fetch_one(&s.store.pool)
        .await
        .unwrap();
    assert_eq!(rows, 0);
    assert_eq!(s.store.balance(&Account::budget(boss.id)).await.unwrap(), 0);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn admin_sets_manager_and_guilds_lists_it(pool: PgPool) {
    let s = TestServer::start(pool).await;
    mk_user(&s.store, "root", "pw-root-123", true).await;
    let admin = Api::login(&s, "root", "pw-root-123").await;
    let (st, _) = admin
        .put(
            &format!("/admin/users/{}/manager", s.bob.id),
            json!({"manager": "alice"}),
        )
        .await;
    assert_eq!(st, 200);
    let (st, users) = admin.get("/admin/users").await;
    assert_eq!(st, 200);
    let bob = users
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["username"] == "bob")
        .unwrap();
    assert_eq!(bob["manager"]["username"], "alice");
    let (st, err) = admin
        .put(
            &format!("/admin/users/{}/manager", s.alice.id),
            json!({"manager": "bob"}),
        )
        .await;
    assert_eq!(st, 400);
    assert_eq!(err["error"]["code"], "cycle");
    let (st, _) = admin
        .put(
            &format!("/admin/users/{}/manager", s.bob.id),
            json!({"manager": "nobody"}),
        )
        .await;
    assert_eq!(st, 400);

    let bob_api = Api::login(&s, "bob", BOB_PW).await;
    let (st, guilds) = bob_api.get("/guilds").await;
    assert_eq!(st, 200);
    let row = guilds
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["username"] == "bob")
        .unwrap();
    assert_eq!(row["manager_id"], s.alice.id);
    // Clearing works too.
    let (st, _) = admin
        .put(
            &format!("/admin/users/{}/manager", s.bob.id),
            json!({"manager": null}),
        )
        .await;
    assert_eq!(st, 200);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn non_admin_cannot_set_manager(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let alice = Api::login(&s, "alice", ALICE_PW).await;
    let (st, _) = alice
        .put(
            &format!("/admin/users/{}/manager", s.bob.id),
            json!({"manager": "alice"}),
        )
        .await;
    assert_eq!(st, 403);
    let (st, _) = alice.get("/admin/users").await;
    assert_eq!(st, 403);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn guilds_hides_email(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let alice = Api::login(&s, "alice", ALICE_PW).await;
    let (st, guilds) = alice.get("/guilds").await;
    assert_eq!(st, 200);
    let text = guilds.to_string();
    assert!(!text.contains("email") && !text.contains('@'), "{text}");
    assert!(text.contains("display_name"));
}
