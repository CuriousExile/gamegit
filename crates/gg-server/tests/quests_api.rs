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

mod bounty {
    use super::*;
    use gg_server::config::EconomyConfig;
    use gg_store::Account;

    #[sqlx::test(migrations = "../gg-store/migrations")]
    async fn manager_funds_quest(pool: PgPool) {
        let s = TestServer::start(pool).await;
        let c = cast(&s).await;
        manages(&s, &s.alice, &c.carol).await;
        give_budget(&s, &s.alice, 1000).await;
        let alice = login(&s, "alice").await;
        new_issue(&alice, "Quest").await;
        let (st, i) = fund(&alice, 1, 500).await;
        assert_eq!(st, StatusCode::OK, "{i}");
        assert_eq!(i["bounty"], 500);
        assert_eq!(i["funders"][0]["user"]["username"], "alice");
        assert_eq!(i["funders"][0]["amount"], 500);
        assert_eq!(budget(&s, &s.alice).await, 500);
        assert!(
            i["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["kind"] == "funded" && e["data"]["amount"] == 500)
        );
        let (_, list) = alice.get(ISSUES).await;
        assert_eq!(list[0]["bounty"], 500);
        for bad in [0, -5, 1_000_000_000_001] {
            assert_eq!(
                fund(&alice, 1, bad).await.0,
                StatusCode::BAD_REQUEST,
                "{bad}"
            );
        }
    }

    #[sqlx::test(migrations = "../gg-store/migrations")]
    async fn two_managers_fund_and_cancel_refunds_each(pool: PgPool) {
        let s = TestServer::start(pool).await;
        let c = cast(&s).await;
        manages(&s, &s.alice, &c.carol).await;
        manages(&s, &c.mia, &c.dave).await;
        // alice: 1 report, income 1000, cap 3000.
        give_budget(&s, &s.alice, 3000).await;
        give_budget(&s, &c.mia, 1000).await;
        let alice = login(&s, "alice").await;
        let mia = login(&s, "mia").await;
        new_issue(&alice, "Quest").await;
        assert_eq!(fund(&alice, 1, 300).await.0, StatusCode::OK);
        assert_eq!(fund(&mia, 1, 200).await.0, StatusCode::OK);
        // The allowance tops alice back up to her cap while the bounty is in escrow …
        gg_server::game::allowance::run_once(&s.state, chrono::Utc::now())
            .await
            .unwrap();
        assert_eq!(budget(&s, &s.alice).await, 3000);
        // … and the refund ignores the cap.
        let (st, i) = alice
            .patch(&format!("{ISSUES}/1"), json!({"state": "closed"}))
            .await;
        assert_eq!(st, StatusCode::OK, "{i}");
        assert_eq!(i["state"], "closed");
        assert_eq!(i["bounty"], 0);
        assert_eq!(budget(&s, &s.alice).await, 3300);
        // mia: 1000 − 200, plus her own 1000 allowance from the run above, plus the 200 refund.
        assert_eq!(budget(&s, &c.mia).await, 2000);
        assert!(i["funders"].as_array().unwrap().is_empty());
        let pid = s.store.project_by_slug("guild").await.unwrap().unwrap().id;
        let id = s.store.issue_by_number(pid, 1).await.unwrap().unwrap().id;
        assert_eq!(s.store.balance(&Account::escrow(id)).await.unwrap(), 0);
        let audits: i64 =
            sqlx::query_scalar("SELECT count(*) FROM audit_events WHERE action = 'quest.cancel'")
                .fetch_one(&s.store.pool)
                .await
                .unwrap();
        assert_eq!(audits, 1);
        // Reopening starts from zero; closing again refunds nothing twice.
        let (_, i) = alice
            .patch(&format!("{ISSUES}/1"), json!({"state": "open"}))
            .await;
        assert_eq!(i["bounty"], 0);
        alice
            .patch(&format!("{ISSUES}/1"), json!({"state": "closed"}))
            .await;
        assert_eq!(budget(&s, &s.alice).await, 3300);
    }

    #[sqlx::test(migrations = "../gg-store/migrations")]
    async fn non_manager_cannot_fund(pool: PgPool) {
        let s = TestServer::start(pool).await;
        let c = cast(&s).await;
        give_budget(&s, &c.carol, 1000).await;
        let carol = login(&s, "carol").await;
        new_issue(&carol, "Quest").await;
        let (st, e) = fund(&carol, 1, 10).await;
        assert_eq!(st, StatusCode::FORBIDDEN);
        assert_eq!(e["error"]["code"], "not_a_manager");
        // A manager who is only a guest in the project cannot fund there either.
        manages(&s, &c.gus, &c.dave).await;
        give_budget(&s, &c.gus, 1000).await;
        let gus = login(&s, "gus").await;
        assert_eq!(fund(&gus, 1, 10).await.0, StatusCode::FORBIDDEN);
        // Non-members get 404.
        manages(&s, &s.bob, &c.carol).await;
        let bob = login(&s, "bob").await;
        assert_eq!(fund(&bob, 1, 10).await.0, StatusCode::NOT_FOUND);
    }

    #[sqlx::test(migrations = "../gg-store/migrations")]
    async fn overdraw_is_409(pool: PgPool) {
        let s = TestServer::start(pool).await;
        let c = cast(&s).await;
        manages(&s, &s.alice, &c.carol).await;
        give_budget(&s, &s.alice, 100).await;
        let alice = login(&s, "alice").await;
        new_issue(&alice, "Quest").await;
        let (st, e) = fund(&alice, 1, 101).await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(e["error"]["code"], "insufficient_gold");
        assert_eq!(budget(&s, &s.alice).await, 100);
    }

    #[sqlx::test(migrations = "../gg-store/migrations")]
    async fn closed_quest_cannot_be_funded(pool: PgPool) {
        let s = TestServer::start(pool).await;
        let c = cast(&s).await;
        manages(&s, &s.alice, &c.carol).await;
        give_budget(&s, &s.alice, 100).await;
        let alice = login(&s, "alice").await;
        new_issue(&alice, "Quest").await;
        alice
            .patch(&format!("{ISSUES}/1"), json!({"state": "closed"}))
            .await;
        let (st, e) = fund(&alice, 1, 10).await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(e["error"]["code"], "closed");
    }

    #[sqlx::test(migrations = "../gg-store/migrations")]
    async fn unlimited_gold_funds_from_mint(pool: PgPool) {
        let s = TestServer::start_with_economy(
            pool,
            EconomyConfig {
                unlimited_gold: true,
                ..Default::default()
            },
        )
        .await;
        let c = cast(&s).await;
        manages(&s, &s.alice, &c.carol).await;
        let alice = login(&s, "alice").await;
        new_issue(&alice, "Quest").await;
        assert_eq!(fund(&alice, 1, 5000).await.0, StatusCode::OK);
        assert_eq!(budget(&s, &s.alice).await, 0);
        assert_eq!(s.store.balance(&Account::mint()).await.unwrap(), -5000);
        alice
            .patch(&format!("{ISSUES}/1"), json!({"state": "closed"}))
            .await;
        assert_eq!(s.store.balance(&Account::mint()).await.unwrap(), 0);
        assert_eq!(budget(&s, &s.alice).await, 0);
    }

    #[sqlx::test(migrations = "../gg-store/migrations")]
    async fn concurrent_fund_and_cancel_leave_escrow_zero(pool: PgPool) {
        let s = TestServer::start(pool).await;
        let c = cast(&s).await;
        manages(&s, &s.alice, &c.carol).await;
        give_budget(&s, &s.alice, 1000).await;
        let alice = login(&s, "alice").await;
        let issue = new_issue(&alice, "Quest").await;
        let _ = issue;
        let mut tasks = Vec::new();
        for _ in 0..10 {
            let a = Api {
                c: alice.c.clone(),
                base: alice.base.clone(),
            };
            tasks.push(tokio::spawn(async move { fund(&a, 1, 10).await.0 }));
        }
        let a = Api {
            c: alice.c.clone(),
            base: alice.base.clone(),
        };
        let cancel = tokio::spawn(async move {
            a.patch(&format!("{ISSUES}/1"), json!({"state": "closed"}))
                .await
                .0
        });
        let mut funded = 0;
        for t in tasks {
            match t.await.unwrap() {
                StatusCode::OK => funded += 1,
                StatusCode::CONFLICT => {}
                other => panic!("unexpected {other}"),
            }
        }
        assert_eq!(cancel.await.unwrap(), StatusCode::OK);
        let id = s
            .store
            .issue_by_number(
                s.store.project_by_slug("guild").await.unwrap().unwrap().id,
                1,
            )
            .await
            .unwrap()
            .unwrap()
            .id;
        assert_eq!(s.store.balance(&Account::escrow(id)).await.unwrap(), 0);
        assert_eq!(
            budget(&s, &s.alice).await,
            1000,
            "{funded} fundings all refunded"
        );
        assert_eq!(fund(&alice, 1, 10).await.0, StatusCode::CONFLICT);
    }

    /// One MR closes 20 funded quests; the merge races cancels of all of them. Each quest
    /// ends either paid (and not refunded) or refunded (and not paid).
    #[sqlx::test(migrations = "../gg-store/migrations")]
    async fn cancel_racing_merge_pays_or_refunds_once(pool: PgPool) {
        let s = TestServer::start(pool).await;
        let c = cast(&s).await;
        manages(&s, &s.alice, &c.carol).await;
        give_budget(&s, &s.alice, 20_000).await;
        let alice = login(&s, "alice").await;
        for n in 1..=20 {
            new_issue(&alice, &format!("Quest {n}")).await;
            assert_eq!(fund(&alice, n, 100).await.0, StatusCode::OK);
        }
        let _w = push_branch(&s, "feature").await;
        let carol = login(&s, "carol").await;
        let refs: Vec<String> = (1..=20).map(|n| format!("#{n}")).collect();
        open_mr(&carol, "feature", &format!("Closes {}", refs.join(", "))).await;
        alice
            .put(
                "/projects/guild/settings",
                json!({"required_approvals": 0, "merge_methods": ["merge"]}),
            )
            .await;
        let mut cancels = Vec::new();
        for n in (1..=20).rev() {
            let a = Api {
                c: alice.c.clone(),
                base: alice.base.clone(),
            };
            cancels.push(tokio::spawn(async move {
                a.patch(&format!("{ISSUES}/{n}"), json!({"state": "closed"}))
                    .await
                    .0
            }));
        }
        let (st, res) = merge(&carol, 1).await;
        assert_eq!(st, StatusCode::OK, "{res}");
        for t in cancels {
            assert_eq!(t.await.unwrap(), StatusCode::OK);
        }
        let paid = res["payouts"].as_array().unwrap().len() as i64;
        assert_eq!(wallet(&s, &c.carol).await, paid * 100);
        assert_eq!(budget(&s, &s.alice).await, 20_000 - paid * 2_000 / 20);
        let pid = s.store.project_by_slug("guild").await.unwrap().unwrap().id;
        for n in 1..=20 {
            let i = s.store.issue_by_number(pid, n).await.unwrap().unwrap();
            assert_eq!(i.bounty, 0, "#{n}");
            let kinds: Vec<String> = sqlx::query_scalar(
                "SELECT kind FROM ledger_txns WHERE issue_id = $1 AND kind IN ('payout','refund')",
            )
            .bind(i.id)
            .fetch_all(&s.store.pool)
            .await
            .unwrap();
            assert_eq!(kinds.len(), 1, "#{n}: {kinds:?}");
        }
        assert_ledger_consistent(&s).await;
    }
}
