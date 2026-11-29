mod common;

use common::{game::*, *};
use reqwest::StatusCode;
use serde_json::json;
use sqlx::PgPool;

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn create_list_show_issue(pool: PgPool) {
    let s = TestServer::start(pool).await;
    cast(&s).await;
    let dave = login(&s, "dave").await;
    let one = new_issue(&dave, "Slay the dragon").await;
    assert_eq!(one["number"], 1);
    assert_eq!(one["state"], "open");
    assert_eq!(one["column"], "open");
    assert_eq!(one["bounty"], 0);
    assert_eq!(one["author"]["username"], "dave");
    assert_eq!(new_issue(&dave, "Second").await["number"], 2);
    let (st, list) = dave.get(ISSUES).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(list.as_array().unwrap().len(), 2);
    let (st, i) = dave.get(&format!("{ISSUES}/1")).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(i["description"], "Slay it.");
    assert_eq!(i["events"][0]["kind"], "opened");
    assert_eq!(i["can"]["claim"], false, "reporters cannot claim");
    assert_eq!(i["can"]["edit"], true);
    let (st, _) = dave.post(ISSUES, json!({"title": "  "})).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _) = dave.get(&format!("{ISSUES}/99")).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    // Comments.
    let (st, c) = dave
        .post(
            &format!("{ISSUES}/1/comments"),
            json!({"body": "I saw it near the cave"}),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{c}");
    let (_, cs) = dave.get(&format!("{ISSUES}/1/comments")).await;
    assert_eq!(cs[0]["body"], "I saw it near the cave");
    let carol = login(&s, "carol").await;
    let (st, _) = carol
        .patch(
            &format!("{ISSUES}/1/comments/{}", c["id"]),
            json!({"body": "x"}),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "only the author edits a comment");
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn claim_is_exclusive(pool: PgPool) {
    let s = TestServer::start(pool).await;
    cast(&s).await;
    let alice = login(&s, "alice").await;
    new_issue(&alice, "Quest").await;
    let carol = login(&s, "carol").await;
    let path = format!("{ISSUES}/1/claim");
    let (a, b) = tokio::join!(alice.post(&path, json!({})), carol.post(&path, json!({})));
    let mut codes = [a.0, b.0];
    codes.sort();
    assert_eq!(codes, [StatusCode::OK, StatusCode::CONFLICT], "{a:?} {b:?}");
    let loser = if a.0 == StatusCode::CONFLICT {
        a.1
    } else {
        b.1
    };
    assert_eq!(loser["error"]["code"], "claimed");
    let (_, i) = alice.get(&format!("{ISSUES}/1")).await;
    assert_eq!(i["column"], "claimed");
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn unclaim_permissions(pool: PgPool) {
    let s = TestServer::start(pool).await;
    cast(&s).await;
    let carol = login(&s, "carol").await;
    new_issue(&carol, "Quest").await;
    let path = format!("{ISSUES}/1/claim");
    assert_eq!(carol.post(&path, json!({})).await.0, StatusCode::OK);
    assert_eq!(
        carol.delete(&path).await.0,
        StatusCode::OK,
        "assignee unclaims"
    );
    assert_eq!(carol.post(&path, json!({})).await.0, StatusCode::OK);
    let alice_dev = mk_user(&s.store, "ed", PW, false).await;
    s.add_member(&alice_dev, gg_store::Role::Developer).await;
    let ed = login(&s, "ed").await;
    assert_eq!(ed.delete(&path).await.0, StatusCode::FORBIDDEN);
    let mia = login(&s, "mia").await;
    assert_eq!(
        mia.delete(&path).await.0,
        StatusCode::OK,
        "maintainer unassigns"
    );
    let audits: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_events WHERE action = 'quest.unassign'")
            .fetch_one(&s.store.pool)
            .await
            .unwrap();
    assert_eq!(audits, 1);
    let (_, i) = mia.get(&format!("{ISSUES}/1")).await;
    assert!(i["assignee"].is_null());
    let kinds: Vec<_> = i["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        kinds,
        ["opened", "claimed", "unclaimed", "claimed", "unclaimed"]
    );
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn labels_and_milestones_filter(pool: PgPool) {
    let s = TestServer::start(pool).await;
    cast(&s).await;
    let mia = login(&s, "mia").await;
    let (st, bug) = mia
        .post(
            "/projects/guild/labels",
            json!({"name": "bug", "color": "ember"}),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{bug}");
    let (st, _) = mia
        .post(
            "/projects/guild/labels",
            json!({"name": "BUG", "color": "moss"}),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    let (st, _) = mia
        .post(
            "/projects/guild/labels",
            json!({"name": "x", "color": "neon"}),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, ms) = mia
        .post(
            "/projects/guild/milestones",
            json!({"title": "Winter", "due_on": "2027-01-31"}),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{ms}");
    new_issue(&mia, "One").await;
    new_issue(&mia, "Two").await;
    let (st, _) = mia
        .patch(
            &format!("{ISSUES}/2"),
            json!({"labels": [bug["id"]], "milestone": ms["id"]}),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let (_, by_label) = mia.get(&format!("{ISSUES}?label=bug")).await;
    assert_eq!(by_label.as_array().unwrap().len(), 1);
    assert_eq!(by_label[0]["number"], 2);
    assert_eq!(by_label[0]["labels"][0]["name"], "bug");
    let (_, by_ms) = mia.get(&format!("{ISSUES}?milestone={}", ms["id"])).await;
    assert_eq!(by_ms[0]["milestone"]["title"], "Winter");
    let (_, q) = mia.get(&format!("{ISSUES}?q=one")).await;
    assert_eq!(q.as_array().unwrap().len(), 1);
    let dave = login(&s, "dave").await;
    let (st, _) = dave
        .post(
            "/projects/guild/labels",
            json!({"name": "dave", "color": "sky"}),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, _) = dave
        .patch(&format!("{ISSUES}/1"), json!({"labels": [bug["id"]]}))
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    // Closed quests are filtered by state.
    assert_eq!(
        mia.patch(&format!("{ISSUES}/1"), json!({"state": "closed"}))
            .await
            .0,
        StatusCode::OK
    );
    let (_, open) = mia.get(ISSUES).await;
    assert_eq!(open.as_array().unwrap().len(), 1);
    let (_, all) = mia.get(&format!("{ISSUES}?state=all")).await;
    assert_eq!(all.as_array().unwrap().len(), 2);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn board_columns_follow_state(pool: PgPool) {
    let s = TestServer::start(pool).await;
    cast(&s).await;
    let _w = push_branch(&s, "feature").await;
    let alice = login(&s, "alice").await;
    new_issue(&alice, "Quest").await;
    let col = |v: serde_json::Value| v["column"].as_str().unwrap().to_string();
    assert_eq!(col(alice.get(&format!("{ISSUES}/1")).await.1), "open");
    alice.post(&format!("{ISSUES}/1/claim"), json!({})).await;
    assert_eq!(col(alice.get(&format!("{ISSUES}/1")).await.1), "claimed");
    let mr = open_mr(&alice, "feature", "Closes #1").await;
    assert_eq!(mr["quests"][0]["number"], 1);
    assert_eq!(mr["quests"][0]["eligible"], true);
    assert_eq!(col(alice.get(&format!("{ISSUES}/1")).await.1), "in_review");
    let (_, i) = alice.get(&format!("{ISSUES}/1")).await;
    assert_eq!(i["linked_mrs"][0]["number"], 1);
    assert_eq!(i["linked_mrs"][0]["repo"], "castle");
    alice
        .patch(&format!("{ISSUES}/1"), json!({"state": "closed"}))
        .await;
    assert_eq!(col(alice.get(&format!("{ISSUES}/1")).await.1), "done");
    let (_, mr) = alice.get(&format!("{MRS}/1")).await;
    assert_eq!(mr["quests"][0]["eligible"], false);
    assert_eq!(mr["quests"][0]["reason"], "closed");
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn mr_links_refresh_on_edit(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let c = cast(&s).await;
    let _w = push_branch(&s, "feature").await;
    let alice = login(&s, "alice").await;
    for t in ["A", "B", "C"] {
        new_issue(&alice, t).await;
    }
    let mr = open_mr(&alice, "feature", "Fixes: #1, #2 and #9").await;
    let nums: Vec<_> = mr["quests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|q| q["number"].clone())
        .collect();
    assert_eq!(nums, [json!(1), json!(2)], "unknown #9 is ignored");
    let (_, mr) = alice
        .patch(&format!("{MRS}/1"), json!({"description": "Resolves #3"}))
        .await;
    let nums: Vec<_> = mr["quests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|q| q["number"].clone())
        .collect();
    assert_eq!(nums, [json!(3)]);
    // A quest claimed by someone else is shown as not eligible.
    let carol = login(&s, "carol").await;
    carol.post(&format!("{ISSUES}/3/claim"), json!({})).await;
    let (_, mr) = alice.get(&format!("{MRS}/1")).await;
    assert_eq!(mr["quests"][0]["eligible"], false);
    assert_eq!(mr["quests"][0]["reason"], "claimed_by_other");
    assert_eq!(mr["quests"][0]["assignee"]["id"], c.carol.id);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn refs_are_project_scoped(pool: PgPool) {
    let s = TestServer::start(pool).await;
    cast(&s).await;
    let _w = push_branch(&s, "feature").await;
    let alice = login(&s, "alice").await;
    let (st, _) = alice
        .post("/projects", json!({"slug": "other", "name": "Other"}))
        .await;
    assert_eq!(st, StatusCode::CREATED);
    let (st, other) = alice
        .post("/projects/other/issues", json!({"title": "Other quest"}))
        .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(other["number"], 1);
    let mr = open_mr(&alice, "feature", "Closes #1").await;
    assert!(mr["quests"].as_array().unwrap().is_empty(), "{mr}");
    let (_, i) = alice.get("/projects/other/issues/1").await;
    assert!(i["linked_mrs"].as_array().unwrap().is_empty());
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn issue_routes_enforce_roles(pool: PgPool) {
    let s = TestServer::start(pool).await;
    cast(&s).await;
    let alice = login(&s, "alice").await;
    new_issue(&alice, "Quest").await;
    let bob = login(&s, "bob").await;
    for p in [
        ISSUES.to_string(),
        format!("{ISSUES}/1"),
        "/projects/guild/labels".into(),
        "/projects/guild/members".into(),
    ] {
        assert_eq!(bob.get(&p).await.0, StatusCode::NOT_FOUND, "{p}");
    }
    assert_eq!(
        bob.post(&format!("{ISSUES}/1/claim"), json!({})).await.0,
        StatusCode::NOT_FOUND
    );
    let gus = login(&s, "gus").await;
    assert_eq!(gus.get(ISSUES).await.0, StatusCode::FORBIDDEN);
    let dave = login(&s, "dave").await;
    assert_eq!(
        dave.post(&format!("{ISSUES}/1/claim"), json!({})).await.0,
        StatusCode::FORBIDDEN
    );
    let (st, members) = dave.get("/projects/guild/members").await;
    assert_eq!(st, StatusCode::OK);
    assert!(
        members
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["user"]["username"] == "carol" && m["role"] == "developer")
    );
    // Assigning needs Maintainer, and the assignee must be a developer.
    let carol = login(&s, "carol").await;
    assert_eq!(
        carol
            .patch(&format!("{ISSUES}/1"), json!({"assignee": "carol"}))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let mia = login(&s, "mia").await;
    assert_eq!(
        mia.patch(&format!("{ISSUES}/1"), json!({"assignee": "dave"}))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    let (st, i) = mia
        .patch(&format!("{ISSUES}/1"), json!({"assignee": "carol"}))
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(i["assignee"]["username"], "carol");
    // Only the author or a maintainer edits or closes.
    assert_eq!(
        carol
            .patch(&format!("{ISSUES}/1"), json!({"title": "Mine"}))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        carol
            .patch(&format!("{ISSUES}/1"), json!({"state": "closed"}))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn reviewer_share_snapshot(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let alice = login(&s, "alice").await;
    let (_, settings) = alice.get("/projects/guild/settings").await;
    assert_eq!(settings["reviewer_share_permille"], 100);
    new_issue(&alice, "Old").await;
    let (st, _) = alice
        .put(
            "/projects/guild/settings",
            json!({"required_approvals": 1, "merge_methods": ["merge"], "reviewer_share_permille": 250}),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = alice
        .put(
            "/projects/guild/settings",
            json!({"required_approvals": 1, "merge_methods": ["merge"], "reviewer_share_permille": 1001}),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    // Omitting the share keeps it.
    let (_, kept) = alice
        .put(
            "/projects/guild/settings",
            json!({"required_approvals": 1, "merge_methods": ["merge"]}),
        )
        .await;
    assert_eq!(kept["reviewer_share_permille"], 250);
    new_issue(&alice, "New").await;
    let (_, old) = alice.get(&format!("{ISSUES}/1")).await;
    let (_, new) = alice.get(&format!("{ISSUES}/2")).await;
    assert_eq!(old["reviewer_share_permille"], 100);
    assert_eq!(new["reviewer_share_permille"], 250);
}
