//! The whole quest economy loop through the HTTP API and the real git client.
mod common;

use common::{game::*, *};
use reqwest::StatusCode;
use serde_json::json;
use sqlx::PgPool;

both_backends! {
async fn quest_economy_end_to_end(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let c = cast(&s).await;
    let root = admin(&s).await;
    // 1. The org chart: alice manages carol and mia; the allowance runs.
    for u in [&c.carol, &c.mia] {
        let (st, _) = root.put(&format!("/admin/users/{}/manager", u.id), json!({"manager": "alice"})).await;
        assert_eq!(st, StatusCode::OK);
    }
    assert_eq!(gg_server::game::allowance::run_once(&s.state, chrono::Utc::now()).await.unwrap(), 1);
    let alice = login(&s, "alice").await;
    let (_, purse) = alice.get("/me/purse").await;
    assert_eq!(purse["budget"], 2000);
    assert_ledger_consistent(&s).await;

    // 2. The manager posts and funds a quest.
    new_issue(&alice, "Slay the dragon").await;
    assert_eq!(fund(&alice, 1, 1000).await.0, StatusCode::OK);

    // 3. carol claims it and opens a merge request that closes it.
    let carol = login(&s, "carol").await;
    assert_eq!(carol.post(&format!("{ISSUES}/1/claim"), json!({})).await.0, StatusCode::OK);
    let w = push_branch(&s, "feature").await;
    let mr = open_mr(&carol, "feature", "Closes #1").await;
    assert_eq!(mr["quests"][0]["eligible"], true);
    assert_eq!(issue(&alice, 1).await["column"], "in_review");

    // 4. mia reviews; carol merges.
    let mia = login(&s, "mia").await;
    approve(&mia, 1).await;
    let (st, res) = merge(&carol, 1).await;
    assert_eq!(st, StatusCode::OK, "{res}");
    let merge_oid = res["merge_commit_oid"].as_str().unwrap().to_string();

    // 5. Everything adds up.
    let total = final_total(&s, 1).await;
    assert!(total > 0);
    assert_eq!(xp(&s, &c.carol).await, total);
    assert_eq!(xp(&s, &c.mia).await, total / 10);
    assert_eq!(wallet(&s, &c.carol).await, 900);
    assert_eq!(wallet(&s, &c.mia).await, 100);
    let q = issue(&alice, 1).await;
    assert_eq!((q["state"].as_str(), q["column"].as_str()), (Some("closed"), Some("done")));
    let (_, board) = alice.get("/projects/guild/repos/castle/leaderboard").await;
    assert_eq!(board[0]["user"]["username"], "carol");
    let (_, purse) = carol.get("/me/purse").await;
    assert_eq!(purse["wallet"], 900);
    assert_eq!(purse["entries"][0]["kind"], "payout");
    assert_ledger_consistent(&s).await;

    // 6. carol spends gold; the admin hands the item over.
    let item = new_item(&root, "Vacation day", 500, Some(3), None).await;
    let (st, p) = carol.post(&format!("/shop/items/{}/buy", item["id"]), json!({})).await;
    assert_eq!(st, StatusCode::CREATED, "{p}");
    assert_eq!(root.post(&format!("/shop/purchases/{}/fulfil", p["id"]), json!({})).await.0, StatusCode::OK);
    assert_eq!(wallet(&s, &c.carol).await, 400);

    // 7. The work is reverted through a reviewed merge request.
    revert_branch(&s, &w, "revert-1", &merge_oid).await;
    git_ok(&w.path().join("w"), &["push", "-q", &s.url("alice", ALICE_PW, "guild/castle.git"), "revert-1"]).await;
    let (st, r) = carol
        .post(MRS, json!({"title": "Revert the dragon", "source_branch": "revert-1", "target_branch": "main"}))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{r}");
    approve(&mia, 2).await;
    let (st, res) = merge(&carol, 2).await;
    assert_eq!(st, StatusCode::OK, "{res}");
    assert_eq!(res["reverts"], json!([1]));
    assert_eq!(xp(&s, &c.carol).await, 0);
    assert_eq!(xp(&s, &c.mia).await, 0);
    assert_eq!(wallet(&s, &c.carol).await, -500);
    assert_eq!(wallet(&s, &c.mia).await, 0);
    let q = issue(&alice, 1).await;
    assert_eq!(q["state"], "open");
    assert_eq!(q["bounty"], 1000);
    let (st, e) = carol.post(&format!("/shop/items/{}/buy", item["id"]), json!({})).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(e["error"]["code"], "insufficient_gold");
    let (_, board) = alice.get("/projects/guild/repos/castle/leaderboard").await;
    assert!(board.as_array().unwrap().is_empty(), "{board}");
    assert_ledger_consistent(&s).await;
}
}
