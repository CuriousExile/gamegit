mod common;

use common::*;
use gg_store::Role;
use sqlx::PgPool;

async fn ref_update_count(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM ref_updates")
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn push_then_clone_roundtrip(pool: PgPool) {
    let s = TestServer::start(pool.clone()).await;
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path().join("work");
    let head = work_repo(&work).await;
    git_ok(
        &work,
        &[
            "push",
            "-q",
            &s.url("alice", ALICE_PW, "guild/castle.git"),
            "main",
        ],
    )
    .await;

    git_ok(
        tmp.path(),
        &[
            "clone",
            "-q",
            &s.url("alice", ALICE_PW, "guild/castle.git"),
            "copy",
        ],
    )
    .await;
    let cloned = git_ok(&tmp.path().join("copy"), &["rev-parse", "HEAD"]).await;
    assert_eq!(cloned.trim(), head);
    assert_eq!(ref_update_count(&pool).await, 1);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn clone_protocol_v2(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path().join("work");
    let head = work_repo(&work).await;
    git_ok(
        &work,
        &[
            "push",
            "-q",
            &s.url("alice", ALICE_PW, "guild/castle.git"),
            "main",
        ],
    )
    .await;
    git_ok(
        tmp.path(),
        &[
            "-c",
            "protocol.version=2",
            "clone",
            "-q",
            &s.url("alice", ALICE_PW, "guild/castle.git"),
            "v2",
        ],
    )
    .await;
    git_ok(
        tmp.path(),
        &[
            "-c",
            "protocol.version=0",
            "clone",
            "-q",
            &s.url("alice", ALICE_PW, "guild/castle.git"),
            "v0",
        ],
    )
    .await;
    for d in ["v2", "v0"] {
        assert_eq!(
            git_ok(&tmp.path().join(d), &["rev-parse", "HEAD"])
                .await
                .trim(),
            head
        );
    }
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn clone_with_gzip_request_body(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path().join("work");
    work_repo(&work).await;
    // 300 distinct commits on 300 branches => >1 KiB of "want" lines => git gzips the request body.
    let mut script = String::new();
    for i in 0..300 {
        let msg = format!("c{i}");
        script.push_str(&format!(
            "commit refs/heads/b{i}\ncommitter T <t@t> 1700000000 +0000\ndata {}\n{msg}\nfrom refs/heads/main^0\n\n",
            msg.len()
        ));
    }
    let mut child = tokio::process::Command::new("git")
        .current_dir(&work)
        .args(["fast-import", "--quiet"])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use tokio::io::AsyncWriteExt;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(script.as_bytes())
        .await
        .unwrap();
    assert!(child.wait().await.unwrap().success());
    git_ok(
        &work,
        &[
            "push",
            "-q",
            &s.url("alice", ALICE_PW, "guild/castle.git"),
            "--all",
        ],
    )
    .await;
    git_ok(
        tmp.path(),
        &[
            "clone",
            "-q",
            "--mirror",
            &s.url("alice", ALICE_PW, "guild/castle.git"),
            "mirror",
        ],
    )
    .await;
    let refs = git_ok(
        &tmp.path().join("mirror"),
        &["for-each-ref", "--format=%(refname)"],
    )
    .await;
    assert_eq!(refs.lines().count(), 301);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn push_with_token_works(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (token, hash) = gg_server::auth::new_token();
    s.store
        .create_token(s.alice.id, "cli", &hash)
        .await
        .unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path().join("work");
    work_repo(&work).await;
    git_ok(
        &work,
        &[
            "push",
            "-q",
            &s.url("alice", &token, "guild/castle.git"),
            "main",
        ],
    )
    .await;
    let bad = git(
        &work,
        &[
            "push",
            "-q",
            &s.url("alice", "ggp_wrongwrongwrong", "guild/castle.git"),
            "main",
        ],
    )
    .await;
    assert!(!bad.ok);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn missing_credentials_get_401_with_basic_challenge(pool: PgPool) {
    let s = TestServer::start(pool).await;
    for path in [
        "guild/castle.git/info/refs?service=git-upload-pack",
        "nope/nothing.git/info/refs?service=git-upload-pack",
    ] {
        let resp = reqwest::get(format!("{}/{path}", s.base)).await.unwrap();
        assert_eq!(resp.status(), 401, "{path}");
        assert_eq!(
            resp.headers()["www-authenticate"],
            "Basic realm=\"gamegit\""
        );
    }
    let resp = reqwest::Client::new()
        .get(format!(
            "{}/guild/castle.git/info/refs?service=git-upload-pack",
            s.base
        ))
        .basic_auth("alice", Some("wrong-password"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 401);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn non_member_gets_404(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let resp = reqwest::Client::new()
        .get(format!(
            "{}/guild/castle.git/info/refs?service=git-upload-pack",
            s.base
        ))
        .basic_auth("bob", Some(BOB_PW))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 404);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn reporter_cannot_push_403(pool: PgPool) {
    let s = TestServer::start(pool).await;
    s.add_member(&s.bob, Role::Reporter).await;
    let client = reqwest::Client::new();
    let read = client
        .get(format!(
            "{}/guild/castle.git/info/refs?service=git-upload-pack",
            s.base
        ))
        .basic_auth("bob", Some(BOB_PW))
        .send()
        .await
        .unwrap();
    assert_eq!(read.status(), 200);
    assert_eq!(
        read.headers()["content-type"],
        "application/x-git-upload-pack-advertisement"
    );
    let body = read.bytes().await.unwrap();
    assert!(body.starts_with(b"001e# service=git-upload-pack\n0000"));
    let push = client
        .get(format!(
            "{}/guild/castle.git/info/refs?service=git-receive-pack",
            s.base
        ))
        .basic_auth("bob", Some(BOB_PW))
        .send()
        .await
        .unwrap();
    assert_eq!(push.status(), 403);
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn v2_advertisement_has_no_service_preamble(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let resp = reqwest::Client::new()
        .get(format!(
            "{}/guild/castle.git/info/refs?service=git-upload-pack",
            s.base
        ))
        .header("Git-Protocol", "version=2")
        .basic_auth("alice", Some(ALICE_PW))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let body = resp.text().await.unwrap();
    assert!(body.starts_with("000eversion 2\n"), "{body}");
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn serve_streams_large_push(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path().join("work");
    work_repo(&work).await;
    // 50 MB of incompressible data.
    let mut x: u64 = 0x9E3779B97F4A7C15;
    let mut big = vec![0u8; 50 * 1024 * 1024];
    for chunk in big.chunks_mut(8) {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        chunk.copy_from_slice(&x.to_le_bytes()[..chunk.len()]);
    }
    std::fs::write(work.join("big.bin"), &big).unwrap();
    git_ok(&work, &["add", "big.bin"]).await;
    git_ok(&work, &["commit", "-q", "-m", "big"]).await;
    let head = git_ok(&work, &["rev-parse", "HEAD"]).await;
    git_ok(
        &work,
        &[
            "push",
            "-q",
            &s.url("alice", ALICE_PW, "guild/castle.git"),
            "main",
        ],
    )
    .await;
    let repo = s.store.project_by_slug("guild").await.unwrap().unwrap();
    let r = s
        .store
        .repo_by_name(repo.id, "castle")
        .await
        .unwrap()
        .unwrap();
    let refs = s
        .state
        .git
        .list_refs(&s.state.repo_dir(r.id))
        .await
        .unwrap();
    assert_eq!(refs[0].oid.to_string(), head.trim());
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn explicit_gzip_upload_pack_request(pool: PgPool) {
    use tokio::io::AsyncWriteExt;
    let s = TestServer::start(pool).await;
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path().join("work");
    let head = work_repo(&work).await;
    git_ok(
        &work,
        &[
            "push",
            "-q",
            &s.url("alice", ALICE_PW, "guild/castle.git"),
            "main",
        ],
    )
    .await;

    let req = format!(
        "{:04x}want {head}\n00000009done\n",
        "want \n".len() + 40 + 4
    );
    let mut enc = async_compression::tokio::write::GzipEncoder::new(Vec::new());
    enc.write_all(req.as_bytes()).await.unwrap();
    enc.shutdown().await.unwrap();
    let resp = reqwest::Client::new()
        .post(format!("{}/guild/castle.git/git-upload-pack", s.base))
        .basic_auth("alice", Some(ALICE_PW))
        .header("Content-Type", "application/x-git-upload-pack-request")
        .header("Content-Encoding", "gzip")
        .body(enc.into_inner())
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(
        resp.headers()["content-type"],
        "application/x-git-upload-pack-result"
    );
    let body = resp.bytes().await.unwrap();
    assert!(
        body.windows(4).any(|w| w == b"PACK"),
        "no pack in response: {:?}",
        String::from_utf8_lossy(&body[..body.len().min(200)])
    );
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn concurrent_pushes_credit_each_pusher_only_with_own_refs(pool: PgPool) {
    let s = TestServer::start(pool.clone()).await;
    s.add_member(&s.bob, Role::Developer).await;
    let tmp = tempfile::tempdir().unwrap();
    let mut dirs = vec![];
    for who in ["alice", "bob"] {
        let w = tmp.path().join(who);
        work_repo(&w).await;
        let mut x: u64 = if who == "alice" { 7 } else { 11 };
        let mut big = vec![0u8; 8 * 1024 * 1024];
        for c in big.chunks_mut(8) {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            c.copy_from_slice(&x.to_le_bytes()[..c.len()]);
        }
        std::fs::write(w.join("blob.bin"), &big).unwrap();
        git_ok(&w, &["add", "."]).await;
        git_ok(&w, &["commit", "-q", "-m", who]).await;
        dirs.push(w);
    }
    let a = s.url("alice", ALICE_PW, "guild/castle.git");
    let b = s.url("bob", BOB_PW, "guild/castle.git");
    let args_a = ["push", "-q", a.as_str(), "main:refs/heads/alice"];
    let args_b = ["push", "-q", b.as_str(), "main:refs/heads/bob"];
    let (ra, rb) = tokio::join!(git(&dirs[0], &args_a), git(&dirs[1], &args_b));
    assert!(ra.ok && rb.ok, "{} {}", ra.stderr, rb.stderr);
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT u.username, r.ref_name FROM ref_updates r JOIN users u ON u.id = r.user_id ORDER BY r.id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let mut rows = rows;
    rows.sort();
    assert_eq!(
        rows,
        vec![
            ("alice".into(), "refs/heads/alice".into()),
            ("bob".into(), "refs/heads/bob".into())
        ]
    );
}
