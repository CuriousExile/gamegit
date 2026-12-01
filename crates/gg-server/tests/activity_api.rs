mod common;

use common::{game::*, *};
use reqwest::StatusCode;
use sqlx::PgPool;

/// Pushes two commits authored by alice (2026-11-02 and 2026-11-05) to guild/castle.
async fn push_alice_commits(s: &TestServer) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let w = tmp.path().join("w");
    work_repo(&w).await; // authored by t@t: nobody
    for (day, file) in [
        ("2026-11-02T10:00:00Z", "a.txt"),
        ("2026-11-05T23:30:00Z", "b.txt"),
    ] {
        std::fs::write(w.join(file), day).unwrap();
        git_ok(&w, &["add", "."]).await;
        git_ok(
            &w,
            &[
                "-c",
                "user.email=Alice@Example.Test",
                "commit",
                "-q",
                "-m",
                file,
                "--date",
                day,
            ],
        )
        .await;
    }
    let url = s.url("alice", ALICE_PW, "guild/castle.git");
    git_ok(&w, &["push", "-q", &url, "main"]).await;
    tmp
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn pushes_feed_the_contribution_calendar(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let _w = push_alice_commits(&s).await;
    let alice = login(&s, "alice").await;
    let (st, c) = alice.get("/users/alice/contributions?to=2026-11-30").await;
    assert_eq!(st, StatusCode::OK, "{c}");
    assert_eq!(c["to"], "2026-11-30");
    // 53 weeks, starting on a Sunday.
    assert_eq!(c["from"], "2025-11-30");
    assert_eq!(c["total"], 2);
    assert_eq!(
        c["days"],
        serde_json::json!([{"day": "2026-11-02", "count": 1}, {"day": "2026-11-05", "count": 1}])
    );
    assert_eq!(c["repos"][0]["owner"], "guild");
    assert_eq!(c["repos"][0]["name"], "castle");
    assert_eq!(c["repos"][0]["commits"], 2);
    // Bob sees the counts but not the private repository.
    let bob = login(&s, "bob").await;
    let (_, c) = bob.get("/users/alice/contributions?to=2026-11-30").await;
    assert_eq!(c["total"], 2);
    assert_eq!(c["repos"], serde_json::json!([]));
    assert_eq!(
        bob.get("/users/nobody/contributions").await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        bob.get("/users/alice/contributions?to=bad").await.0,
        StatusCode::BAD_REQUEST
    );
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn backfill_indexes_existing_history_once(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let _w = push_alice_commits(&s).await;
    sqlx::query("DELETE FROM contributions")
        .execute(&s.store.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE repositories SET activity_indexed = false")
        .execute(&s.store.pool)
        .await
        .unwrap();
    assert_eq!(gg_server::game::activity::backfill(&s.state).await, 1);
    assert_eq!(gg_server::game::activity::backfill(&s.state).await, 0);
    let alice = login(&s, "alice").await;
    let (_, c) = alice.get("/users/alice/contributions?to=2026-11-30").await;
    assert_eq!(c["total"], 2);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn commits_count_on_the_authors_own_day(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let tmp = tempfile::tempdir().unwrap();
    let w = tmp.path().join("w");
    work_repo(&w).await;
    // 00:30 in Berlin on the 6th is still the 5th in UTC; 23:30 in New York on the 6th is the 7th in UTC.
    for (date, file) in [
        ("2026-11-06T00:30:00+02:00", "a"),
        ("2026-11-06T23:30:00-05:00", "b"),
    ] {
        std::fs::write(w.join(file), date).unwrap();
        git_ok(&w, &["add", "."]).await;
        git_ok(
            &w,
            &[
                "-c",
                "user.email=alice@example.test",
                "commit",
                "-q",
                "-m",
                file,
                "--date",
                date,
            ],
        )
        .await;
    }
    git_ok(
        &w,
        &[
            "push",
            "-q",
            &s.url("alice", ALICE_PW, "guild/castle.git"),
            "main",
        ],
    )
    .await;
    let (_, c) = login(&s, "alice")
        .await
        .get("/users/alice/contributions?to=2026-11-30")
        .await;
    assert_eq!(
        c["days"],
        serde_json::json!([{"day": "2026-11-06", "count": 2}])
    );
}
