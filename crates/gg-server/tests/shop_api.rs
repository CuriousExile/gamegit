mod common;

use common::{game::*, *};
use gg_store::Account;
use reqwest::StatusCode;
use serde_json::json;
use sqlx::PgPool;

async fn buy(a: &Api, id: &serde_json::Value) -> (StatusCode, serde_json::Value) {
    a.post(&format!("/shop/items/{id}/buy"), json!({})).await
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn admin_creates_item_user_buys(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let root = admin(&s).await;
    let item = new_item(&root, "Vacation day", 300, Some(2), None).await;
    give_wallet(&s, &s.alice, 500).await;
    let alice = login(&s, "alice").await;
    let (st, list) = alice.get("/shop/items").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(list[0]["name"], "Vacation day");
    assert_eq!(list[0]["icon"], icon());
    let (st, p) = buy(&alice, &item["id"]).await;
    assert_eq!(st, StatusCode::CREATED, "{p}");
    assert_eq!(p["state"], "pending");
    assert_eq!(p["price"], 300);
    assert_eq!(p["item"]["name"], "Vacation day");
    assert_eq!(wallet(&s, &s.alice).await, 200);
    assert_eq!(s.store.balance(&Account::shop_escrow()).await.unwrap(), 300);
    let (_, list) = alice.get("/shop/items").await;
    assert_eq!(list[0]["stock"], 1);
    let (_, mine) = alice.get("/shop/purchases").await;
    assert_eq!(mine.as_array().unwrap().len(), 1);
    let (st, e) = buy(&alice, &item["id"]).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(e["error"]["code"], "insufficient_gold");
    assert_eq!(buy(&alice, &json!(9999)).await.0, StatusCode::NOT_FOUND);
    assert_ledger_consistent(&s).await;
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn fulfil_and_refund(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let root = admin(&s).await;
    let item = new_item(&root, "Mug", 100, Some(5), None).await;
    give_wallet(&s, &s.alice, 300).await;
    let alice = login(&s, "alice").await;
    let (_, p1) = buy(&alice, &item["id"]).await;
    let (_, p2) = buy(&alice, &item["id"]).await;
    let (st, all) = root.get("/shop/purchases?all=1&state=pending").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(all.as_array().unwrap().len(), 2);
    assert_eq!(all[0]["user"]["username"], "alice");
    let (st, f) = root
        .post(&format!("/shop/purchases/{}/fulfil", p1["id"]), json!({}))
        .await;
    assert_eq!(st, StatusCode::OK, "{f}");
    assert_eq!(f["state"], "fulfilled");
    assert_eq!(s.store.balance(&Account::shop_spent()).await.unwrap(), 100);
    let (st, r) = root
        .post(&format!("/shop/purchases/{}/refund", p2["id"]), json!({}))
        .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["state"], "refunded");
    assert_eq!(wallet(&s, &s.alice).await, 200);
    let (_, items) = alice.get("/shop/items").await;
    assert_eq!(items[0]["stock"], 4, "refund restocks");
    for p in [&p1, &p2] {
        for action in ["fulfil", "refund"] {
            let (st, e) = root
                .post(&format!("/shop/purchases/{}/{action}", p["id"]), json!({}))
                .await;
            assert_eq!(st, StatusCode::CONFLICT, "{e}");
            assert_eq!(e["error"]["code"], "decided");
        }
    }
    assert_eq!(s.store.balance(&Account::shop_escrow()).await.unwrap(), 0);
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM audit_events WHERE action LIKE 'shop.%'"
        )
        .await,
        3
    );
    assert_ledger_consistent(&s).await;
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn last_item_sold_once(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let root = admin(&s).await;
    let item = new_item(&root, "Golden cape", 50, Some(1), None).await;
    let mut buyers = Vec::new();
    for i in 0..10 {
        let u = mk_user(&s.store, &format!("buyer{i}"), PW, false).await;
        give_wallet(&s, &u, 100).await;
        buyers.push(login(&s, &u.username).await);
    }
    let mut tasks = Vec::new();
    for b in buyers {
        let id = item["id"].clone();
        tasks.push(tokio::spawn(async move { buy(&b, &id).await }));
    }
    let mut codes = Vec::new();
    for t in tasks {
        let (st, v) = t.await.unwrap();
        if st == StatusCode::CONFLICT {
            assert_eq!(v["error"]["code"], "sold_out");
        }
        codes.push(st);
    }
    assert_eq!(
        codes.iter().filter(|c| **c == StatusCode::CREATED).count(),
        1
    );
    assert_eq!(
        codes.iter().filter(|c| **c == StatusCode::CONFLICT).count(),
        9
    );
    assert_eq!(s.store.balance(&Account::shop_escrow()).await.unwrap(), 50);
    assert_ledger_consistent(&s).await;
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn per_user_limit_counts_unrefunded(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let root = admin(&s).await;
    let item = new_item(&root, "Sticker", 10, None, Some(1)).await;
    give_wallet(&s, &s.alice, 100).await;
    let alice = login(&s, "alice").await;
    let (_, p) = buy(&alice, &item["id"]).await;
    let (st, e) = buy(&alice, &item["id"]).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(e["error"]["code"], "limit");
    root.post(&format!("/shop/purchases/{}/refund", p["id"]), json!({}))
        .await;
    assert_eq!(buy(&alice, &item["id"]).await.0, StatusCode::CREATED);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn negative_wallet_blocks_purchase_until_positive(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (c, w, merge_oid) = merged_quest(&s, 1000).await;
    let root = admin(&s).await;
    let big = new_item(&root, "Throne", 800, None, None).await;
    let small = new_item(&root, "Mug", 100, None, None).await;
    let carol = login(&s, "carol").await;
    assert_eq!(buy(&carol, &big["id"]).await.0, StatusCode::CREATED);
    assert_eq!(wallet(&s, &c.carol).await, 100);
    // The merge is reverted after the gold was spent: the wallet goes negative.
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
    assert_eq!(wallet(&s, &c.carol).await, -800);
    let (st, e) = buy(&carol, &small["id"]).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(e["error"]["code"], "insufficient_gold");
    give_wallet(&s, &c.carol, 500).await;
    assert_eq!(
        buy(&carol, &small["id"]).await.0,
        StatusCode::CONFLICT,
        "still negative"
    );
    give_wallet(&s, &c.carol, 500).await;
    assert_eq!(buy(&carol, &small["id"]).await.0, StatusCode::CREATED);
    assert_eq!(wallet(&s, &c.carol).await, 100);
    assert_ledger_consistent(&s).await;
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn icon_validation(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let root = admin(&s).await;
    let mut short = icon();
    short.as_array_mut().unwrap().pop();
    let mut long_row = icon();
    long_row[3] = json!("1..........11");
    let mut bad_char = icon();
    bad_char[5] = json!("1....z.....1");
    for bad in [short, long_row, bad_char] {
        let (st, _) = root
            .post(
                "/shop/items",
                json!({"name": "X", "description": "", "icon": bad, "price": 1}),
            )
            .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
    }
    for (price, stock, limit) in [(0, None, None), (5, Some(-1), None), (5, None, Some(0))] {
        let (st, _) = root
            .post("/shop/items", json!({"name": "X", "description": "", "icon": icon(), "price": price, "stock": stock, "per_user_limit": limit}))
            .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{price} {stock:?} {limit:?}");
    }
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn non_admin_cannot_manage_shop(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let root = admin(&s).await;
    let item = new_item(&root, "Mug", 100, None, None).await;
    let alice = login(&s, "alice").await;
    let (st, _) = alice
        .post(
            "/shop/items",
            json!({"name": "X", "description": "", "icon": icon(), "price": 1}),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert_eq!(
        alice
            .patch(&format!("/shop/items/{}", item["id"]), json!({"price": 1}))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    give_wallet(&s, &s.alice, 100).await;
    let (_, p) = buy(&alice, &item["id"]).await;
    assert_eq!(
        alice
            .post(&format!("/shop/purchases/{}/fulfil", p["id"]), json!({}))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        alice.get("/shop/purchases?all=1").await.0,
        StatusCode::FORBIDDEN
    );
    // Inactive items are hidden from players and cannot be bought.
    let (st, _) = root
        .patch(
            &format!("/shop/items/{}", item["id"]),
            json!({"active": false}),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let (_, list) = alice.get("/shop/items").await;
    assert!(list.as_array().unwrap().is_empty());
    let (st, e) = buy(&alice, &item["id"]).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{e}");
    assert_eq!(e["error"]["code"], "inactive");
    let (_, all) = root.get("/shop/items").await;
    assert_eq!(all.as_array().unwrap().len(), 1);
}
