mod common;

use common::*;
use sqlx::PgPool;

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn serves_index_for_spa_routes(pool: PgPool) {
    let web = tempfile::tempdir().unwrap();
    std::fs::write(
        web.path().join("index.html"),
        "<!doctype html><title>Gamegit</title>",
    )
    .unwrap();
    std::fs::create_dir(web.path().join("assets")).unwrap();
    std::fs::write(web.path().join("assets/app.js"), "console.log(1)").unwrap();
    let s = TestServer::start_with_web(pool, Some(web.path().to_path_buf())).await;
    for path in ["/", "/projects/guild", "/projects/guild/repos/castle"] {
        let r = reqwest::get(format!("{}{path}", s.base)).await.unwrap();
        assert_eq!(r.status(), 200, "{path}");
        assert!(
            r.headers()["content-type"]
                .to_str()
                .unwrap()
                .starts_with("text/html")
        );
        assert!(r.text().await.unwrap().contains("<title>Gamegit</title>"));
    }
    let js = reqwest::get(format!("{}/assets/app.js", s.base))
        .await
        .unwrap();
    assert_eq!(js.status(), 200);
    assert!(
        js.headers()["content-type"]
            .to_str()
            .unwrap()
            .contains("javascript")
    );
    let missing = reqwest::get(format!("{}/assets/nope.js", s.base))
        .await
        .unwrap();
    assert_eq!(missing.status(), 404);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn api_404_is_json_not_spa(pool: PgPool) {
    let web = tempfile::tempdir().unwrap();
    std::fs::write(web.path().join("index.html"), "<!doctype html>").unwrap();
    let s = TestServer::start_with_web(pool, Some(web.path().to_path_buf())).await;
    let r = reqwest::get(format!("{}/api/v1/does-not-exist", s.base))
        .await
        .unwrap();
    assert_eq!(r.status(), 404);
    assert!(
        r.headers()["content-type"]
            .to_str()
            .unwrap()
            .contains("json")
    );
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn dotted_slugs_are_client_routes(pool: PgPool) {
    let web = tempfile::tempdir().unwrap();
    std::fs::write(
        web.path().join("index.html"),
        "<!doctype html><title>Gamegit</title>",
    )
    .unwrap();
    let s = TestServer::start_with_web(pool, Some(web.path().to_path_buf())).await;
    for path in ["/p/game.engine", "/p/guild/r/castle.v2"] {
        let r = reqwest::get(format!("{}{path}", s.base)).await.unwrap();
        assert_eq!(r.status(), 200, "{path}");
        assert!(r.text().await.unwrap().contains("<title>Gamegit</title>"));
    }
    assert_eq!(
        reqwest::get(format!("{}/favicon.ico", s.base))
            .await
            .unwrap()
            .status(),
        404
    );
}
