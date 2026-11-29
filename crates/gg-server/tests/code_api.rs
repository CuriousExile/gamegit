mod common;

use common::*;
use reqwest::StatusCode;
use sqlx::PgPool;

const R: &str = "/projects/guild/repos/castle";
const UNI: &str = "dir with space/ünï.rs";

/// Pushes `main` (several files) and `feature/x` (one more commit) as alice.
async fn seeded(s: &TestServer) -> (tempfile::TempDir, std::path::PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let w = tmp.path().join("w");
    work_repo(&w).await;
    let big: String = "line of text\n".repeat(200_000);
    commit_files(
        &w,
        &[
            (UNI, b"fn a() {}\n"),
            ("-dash.rs", b"fn dash() {}\n"),
            ("bin.dat", b"\x00\x01binary\x00"),
            ("index.html", b"<script>alert(1)</script>\n"),
            ("big.txt", big.as_bytes()),
            ("src/lib.rs", b"pub fn lib() -> u8 {\n    1\n}\n"),
        ],
        "files",
    )
    .await;
    let url = s.url("alice", ALICE_PW, "guild/castle.git");
    git_ok(&w, &["push", "-q", &url, "main"]).await;
    git_ok(&w, &["checkout", "-q", "-b", "feature/x"]).await;
    commit_files(
        &w,
        &[
            (
                "src/lib.rs",
                b"pub fn lib() -> u8 {\n    2\n}\n\npub fn more() {}\n",
            ),
            ("bin.dat", b"\x00\x02changed\x00"),
            ("big.txt", format!("{big}more\n").as_bytes()),
        ],
        "feature work",
    )
    .await;
    git_ok(&w, &["push", "-q", &url, "feature/x"]).await;
    (tmp, w)
}

both_backends! {
async fn tree_and_blob_browse(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, w) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    let (st, b) = a.get(&format!("{R}/branches")).await;
    assert_eq!(st, StatusCode::OK);
    let names: Vec<&str> = b.as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["feature/x", "main"]);
    assert_eq!(b[1]["is_default"], true);
    let (st, t) = a.get(&format!("{R}/tree")).await;
    assert_eq!(st, StatusCode::OK, "{t}");
    let entries: Vec<(&str, &str)> = t["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["name"].as_str().unwrap(), e["kind"].as_str().unwrap()))
        .collect();
    assert_eq!(entries[0], ("dir with space", "tree"), "directories first");
    assert_eq!(entries[1], ("src", "tree"));
    assert!(entries.contains(&("README", "blob")));
    let head = git_ok(&w, &["rev-parse", "main"]).await;
    assert_eq!(t["rev_oid"], head.trim());
    let (st, sub) = a.get(&format!("{R}/tree?rev={}&path=src", q("feature/x"))).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(sub["entries"][0]["name"], "lib.rs");
    let (st, blob) = a.get(&format!("{R}/blob?rev={}&path=src/lib.rs", q("feature/x"))).await;
    assert_eq!(st, StatusCode::OK);
    assert!(blob["text"].as_str().unwrap().contains("pub fn more"));
    assert_eq!(blob["binary"], false);
    // A file path is not a tree, a directory is not a blob.
    assert_eq!(a.get(&format!("{R}/tree?path=src/lib.rs")).await.0, StatusCode::NOT_FOUND);
    assert_eq!(a.get(&format!("{R}/blob?path=src")).await.0, StatusCode::NOT_FOUND);
    assert_eq!(a.get(&format!("{R}/blob?path=nope.rs")).await.0, StatusCode::NOT_FOUND);
}
}

both_backends! {
async fn unicode_and_dash_paths_browse(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, _w) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    let (st, blob) = a.get(&format!("{R}/blob?path={}", q(UNI))).await;
    assert_eq!(st, StatusCode::OK, "{blob}");
    assert_eq!(blob["text"], "fn a() {}\n");
    assert_eq!(blob["path"], UNI);
    let (st, dash) = a.get(&format!("{R}/blob?path=-dash.rs")).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(dash["text"], "fn dash() {}\n");
    let (st, dir) = a.get(&format!("{R}/tree?path={}", q("dir with space"))).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(dir["entries"][0]["name"], "ünï.rs");
    let (st, log) = a.get(&format!("{R}/commits?path={}", q(UNI))).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(log["commits"].as_array().unwrap().len(), 1);
}
}

both_backends! {
async fn bad_paths_are_400(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, _w) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    for p in ["../x", "a//b", "a/./b", "/abs", "src/", "a\u{0}b"] {
        for route in ["tree", "blob", "raw", "commits"] {
            let (st, body) = a.get(&format!("{R}/{route}?path={}", q(p))).await;
            assert_eq!(st, StatusCode::BAD_REQUEST, "{route} {p:?}: {body}");
        }
    }
}
}

both_backends! {
async fn unknown_rev_is_404(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, _w) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    for rev in ["nope", "main~1", "0000000000000000000000000000000000000000"] {
        let (st, body) = a.get(&format!("{R}/tree?rev={}", q(rev))).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{rev}");
        assert_eq!(body["error"]["code"], "unknown_revision");
    }
    assert_eq!(
        a.get(&format!("{R}/commits/0123456789abcdef0123456789abcdef01234567")).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(a.get(&format!("{R}/commits/xyz")).await.0, StatusCode::NOT_FOUND);
}
}

both_backends! {
async fn empty_repository_has_no_tree(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    let (st, body) = a.get(&format!("{R}/tree")).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "unknown_revision");
    let (st, b) = a.get(&format!("{R}/branches")).await;
    assert_eq!((st, b), (StatusCode::OK, serde_json::json!([])));
}
}

both_backends! {
async fn commit_diff_matches_git_numstat(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, w) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    let head = git_ok(&w, &["rev-parse", "feature/x"]).await.trim().to_string();
    let (st, c) = a.get(&format!("{R}/commits/{head}")).await;
    assert_eq!(st, StatusCode::OK, "{c}");
    assert_eq!(c["commit"]["title"], "feature work");
    assert_eq!(c["commit"]["oid"], head);
    let numstat = git_ok(&w, &["diff", "--numstat", &format!("{head}~1"), &head]).await;
    for line in numstat.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        let file = c["diff"]["files"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["path"] == parts[2])
            .unwrap_or_else(|| panic!("{} missing", parts[2]));
        if parts[0] == "-" {
            assert_eq!(file["binary"], true);
        } else if file["too_large"] == true {
            assert_eq!(file["hunks"].as_array().unwrap().len(), 0);
        } else {
            assert_eq!(file["additions"].to_string(), parts[0], "{}", parts[2]);
            assert_eq!(file["deletions"].to_string(), parts[1], "{}", parts[2]);
        }
    }
    let lib = c["diff"]["files"].as_array().unwrap().iter().find(|f| f["path"] == "src/lib.rs").unwrap();
    assert_eq!(lib["status"], "modified");
    assert_eq!(lib["hunks"][0]["lines"][0]["kind"], "context");
    // Root commit diffs against the empty tree.
    let root = git_ok(&w, &["rev-list", "--max-parents=0", "main"]).await;
    let (st, c) = a.get(&format!("{R}/commits/{}", root.trim())).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(c["diff"]["files"][0]["status"], "added");
}
}

both_backends! {
async fn compare_lists_commits_since_merge_base(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, w) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    let (st, c) = a.get(&format!("{R}/compare?base=main&head={}", q("feature/x"))).await;
    assert_eq!(st, StatusCode::OK, "{c}");
    let main = git_ok(&w, &["rev-parse", "main"]).await;
    assert_eq!(c["merge_base"], main.trim());
    assert_eq!(c["commits"].as_array().unwrap().len(), 1);
    assert_eq!(c["diff"]["files"].as_array().unwrap().len(), 3);
    let (st, log) = a.get(&format!("{R}/commits?rev={}", q("feature/x"))).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(log["commits"].as_array().unwrap().len(), 3);
    assert!(log.get("next_page").is_none_or(|v| v.is_null()));
}
}

both_backends! {
async fn raw_html_is_not_rendered_as_html(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, _w) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    let get = |p: &str| a.c.get(format!("{}{R}/raw?path={}", a.base, q(p))).send();
    let r = get("index.html").await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let h = r.headers().clone();
    assert_eq!(h["content-type"], "text/plain; charset=utf-8");
    assert_eq!(h["x-content-type-options"], "nosniff");
    assert!(h["content-security-policy"].to_str().unwrap().contains("sandbox"));
    assert_eq!(r.text().await.unwrap(), "<script>alert(1)</script>\n");
    let r = get("bin.dat").await.unwrap();
    let h = r.headers().clone();
    assert_eq!(h["content-type"], "application/octet-stream");
    assert!(h["content-disposition"].to_str().unwrap().starts_with("attachment"));
    assert_eq!(r.bytes().await.unwrap().as_ref(), b"\x00\x01binary\x00");
}
}

both_backends! {
async fn large_and_binary_files_are_summarized(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, _w) = seeded(&s).await;
    let a = Api::login(&s, "alice", ALICE_PW).await;
    let (st, big) = a.get(&format!("{R}/blob?path=big.txt")).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(big["too_large"], true);
    assert!(big.get("text").is_none_or(|t| t.is_null()));
    assert_eq!(big["size"], 2_600_000);
    let (_, bin) = a.get(&format!("{R}/blob?path=bin.dat")).await;
    assert_eq!(bin["binary"], true);
    assert!(bin.get("text").is_none_or(|t| t.is_null()));
    let (_, cmp) = a.get(&format!("{R}/compare?base=main&head={}", q("feature/x"))).await;
    for f in cmp["diff"]["files"].as_array().unwrap() {
        match f["path"].as_str().unwrap() {
            "bin.dat" => assert_eq!((f["binary"].clone(), f["hunks"].as_array().unwrap().len()), (true.into(), 0)),
            "big.txt" => assert_eq!((f["too_large"].clone(), f["hunks"].as_array().unwrap().len()), (true.into(), 0)),
            _ => {}
        }
    }
}
}

both_backends! {
async fn non_member_gets_404_on_code_routes(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_t, _w) = seeded(&s).await;
    let bob = Api::login(&s, "bob", BOB_PW).await;
    for route in ["branches", "tree", "blob?path=README", "raw?path=README", "commits", "compare?base=main&head=main"] {
        assert_eq!(bob.get(&format!("{R}/{route}")).await.0, StatusCode::NOT_FOUND, "{route}");
    }
    s.add_member(&s.bob, gg_store::Role::Reporter).await;
    assert_eq!(bob.get(&format!("{R}/tree")).await.0, StatusCode::OK);
}
}
