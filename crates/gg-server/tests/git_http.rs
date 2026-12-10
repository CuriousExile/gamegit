mod common;

use common::*;
use gg_server::config::GitMode;
use gg_store::Role;
use sqlx::PgPool;

async fn ref_update_count(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM ref_updates")
        .fetch_one(pool)
        .await
        .unwrap()
}

both_backends! {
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
}

both_backends! {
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
}

both_backends! {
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
}

both_backends! {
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
}

both_backends! {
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
}

both_backends! {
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
}

both_backends! {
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
}

both_backends! {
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
}

both_backends! {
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
}

both_backends! {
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
}

both_backends! {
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
}

// ---- Conformance scenarios (docs/design.md, Git), each run against both backends ----

/// Pushes `main` of a fresh work repo; returns (tmp, work dir, url).
async fn pushed(s: &TestServer) -> (tempfile::TempDir, std::path::PathBuf, String) {
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path().join("work");
    work_repo(&work).await;
    let url = s.url("alice", ALICE_PW, "guild/castle.git");
    git_ok(&work, &["push", "-q", &url, "main"]).await;
    (tmp, work, url)
}

async fn commit_file(dir: &std::path::Path, name: &str, content: &str) -> String {
    std::fs::write(dir.join(name), content).unwrap();
    git_ok(dir, &["add", "-A"]).await;
    git_ok(dir, &["commit", "-q", "-m", name]).await;
    git_ok(dir, &["rev-parse", "HEAD"]).await.trim().to_string()
}

both_backends! {
async fn fetch_incremental(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (tmp, work, url) = pushed(&s).await;
    git_ok(tmp.path(), &["clone", "-q", &url, "copy"]).await;
    let next = commit_file(&work, "more.txt", "more\n").await;
    git_ok(&work, &["push", "-q", &url, "main"]).await;
    let copy = tmp.path().join("copy");
    git_ok(&copy, &["fetch", "-q", "origin"]).await;
    assert_eq!(git_ok(&copy, &["rev-parse", "origin/main"]).await.trim(), next);
    git_ok(&copy, &["fsck", "--strict"]).await;
}
}

both_backends! {
async fn force_push_rewrites_branch(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_tmp, work, url) = pushed(&s).await;
    commit_file(&work, "a.txt", "a\n").await;
    git_ok(&work, &["push", "-q", &url, "main"]).await;
    git_ok(&work, &["reset", "-q", "--hard", "HEAD~1"]).await;
    let rewritten = commit_file(&work, "b.txt", "b\n").await;
    assert!(!git(&work, &["push", "-q", &url, "main"]).await.ok, "non-fast-forward must be refused without --force");
    git_ok(&work, &["push", "-q", "--force", &url, "main"]).await;
    let remote = git_ok(&work, &["ls-remote", &url, "refs/heads/main"]).await;
    assert!(remote.starts_with(&rewritten), "{remote}");
}
}

both_backends! {
async fn delete_branch_by_push(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_tmp, work, url) = pushed(&s).await;
    git_ok(&work, &["push", "-q", &url, "main:refs/heads/topic"]).await;
    assert!(git_ok(&work, &["ls-remote", &url]).await.contains("refs/heads/topic"));
    git_ok(&work, &["push", "-q", &url, "--delete", "topic"]).await;
    assert!(!git_ok(&work, &["ls-remote", &url]).await.contains("refs/heads/topic"));
}
}

both_backends! {
async fn annotated_tags_clone_and_peel(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (tmp, work, url) = pushed(&s).await;
    git_ok(&work, &["tag", "-a", "v1.0", "-m", "first release"]).await;
    git_ok(&work, &["tag", "light"]).await;
    git_ok(&work, &["push", "-q", &url, "--tags"]).await;
    let ls = git_ok(&work, &["ls-remote", &url]).await;
    assert!(ls.contains("refs/tags/v1.0^{}"), "{ls}");
    git_ok(tmp.path(), &["clone", "-q", &url, "copy"]).await;
    let copy = tmp.path().join("copy");
    assert_eq!(git_ok(&copy, &["cat-file", "-t", "v1.0"]).await.trim(), "tag");
    assert_eq!(git_ok(&copy, &["tag"]).await.trim(), "light\nv1.0");
}
}

both_backends! {
async fn shallow_clone_then_deepen(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (tmp, work, url) = pushed(&s).await;
    for i in 0..4 {
        commit_file(&work, &format!("f{i}.txt"), &format!("{i}\n")).await;
    }
    git_ok(&work, &["push", "-q", &url, "main"]).await;
    git_ok(tmp.path(), &["clone", "-q", "--depth", "1", &url, "copy"]).await;
    let copy = tmp.path().join("copy");
    assert_eq!(git_ok(&copy, &["rev-list", "--count", "HEAD"]).await.trim(), "1");
    git_ok(&copy, &["fetch", "-q", "--depth", "3", "origin"]).await;
    assert_eq!(git_ok(&copy, &["rev-list", "--count", "origin/main"]).await.trim(), "3");
    git_ok(&copy, &["fetch", "-q", "--unshallow", "origin"]).await;
    assert_eq!(git_ok(&copy, &["rev-list", "--count", "origin/main"]).await.trim(), "5");
}
}

both_backends! {
async fn atomic_push(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (_tmp, work, url) = pushed(&s).await;
    git_ok(&work, &["branch", "a"]).await;
    git_ok(&work, &["branch", "b"]).await;
    git_ok(&work, &["push", "-q", "--atomic", &url, "a", "b"]).await;
    let ls = git_ok(&work, &["ls-remote", &url]).await;
    assert!(ls.contains("refs/heads/a") && ls.contains("refs/heads/b"), "{ls}");
}
}

both_backends! {
async fn concurrent_pushes_same_ref_one_wins(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (tmp, _work, url) = pushed(&s).await;
    git_ok(tmp.path(), &["clone", "-q", &url, "x"]).await;
    git_ok(tmp.path(), &["clone", "-q", &url, "y"]).await;
    let (x, y) = (tmp.path().join("x"), tmp.path().join("y"));
    let cx = commit_file(&x, "x.txt", "x\n").await;
    let cy = commit_file(&y, "y.txt", "y\n").await;
    let (ax, ay) = (["push", "-q", url.as_str(), "main"], ["push", "-q", url.as_str(), "main"]);
    let (rx, ry) = tokio::join!(git(&x, &ax), git(&y, &ay));
    assert!(rx.ok ^ ry.ok, "exactly one push wins: {} / {}", rx.stderr, ry.stderr);
    let remote = git_ok(&x, &["ls-remote", &url, "refs/heads/main"]).await;
    let winner = if rx.ok { &cx } else { &cy };
    assert!(remote.starts_with(winner.as_str()), "{remote}");
}
}

// ---- Both modes serve the same data directory ----

async fn switch_backends(pool: PgPool, first: GitMode, second: GitMode) {
    let s = with_mode(first, TestServer::start(pool)).await;
    let (tmp, work, url) = pushed(&s).await;
    git_ok(&work, &["tag", "-a", "v1", "-m", "t"]).await;
    git_ok(&work, &["push", "-q", &url, "--tags"]).await;
    let other = s.twin(second).await;
    let url2 = s.url_at(&other, "alice", ALICE_PW, "guild/castle.git");
    git_ok(tmp.path(), &["clone", "-q", &url2, "copy"]).await;
    let copy = tmp.path().join("copy");
    let next = commit_file(&copy, "z.txt", "z\n").await;
    git_ok(&copy, &["push", "-q", &url2, "main"]).await;
    git_ok(&work, &["pull", "-q", &url, "main"]).await;
    assert_eq!(git_ok(&work, &["rev-parse", "HEAD"]).await.trim(), next);
    git_ok(&s.repo_path(), &["fsck", "--strict"]).await;
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn native_serves_repo_written_by_git_binary(pool: PgPool) {
    switch_backends(pool, GitMode::GitBinary, GitMode::Native).await;
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn git_binary_serves_repo_written_natively(pool: PgPool) {
    switch_backends(pool, GitMode::Native, GitMode::GitBinary).await;
}

both_backends! {
async fn maintain_keeps_repo_servable(pool: PgPool) {
    let s = TestServer::start(pool).await;
    let (tmp, work, url) = pushed(&s).await;
    for i in 0..5 {
        commit_file(&work, "grow.txt", &"line\n".repeat(100 + i)).await;
        git_ok(&work, &["push", "-q", &url, "main"]).await;
    }
    let repo = s.repo_path();
    s.state.git.maintain(&repo).await.unwrap();
    let packs = std::fs::read_dir(repo.join("objects/pack")).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "pack")).count();
    assert_eq!(packs, 1);
    git_ok(&repo, &["fsck", "--strict"]).await;
    git_ok(tmp.path(), &["clone", "-q", &url, "after"]).await;
}
}
