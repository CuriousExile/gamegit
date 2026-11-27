mod common;

use common::*;
use gg_server::config::GitMode;
use sqlx::PgPool;

/// A config file for the CLI pointing at this test's database and data directory.
fn config_for(s: &TestServer, pool: &PgPool, dir: &std::path::Path) -> std::path::PathBuf {
    let db = pool.connect_options().get_database().unwrap().to_string();
    let base = std::env::var("DATABASE_URL").unwrap();
    let base = &base[..base.rfind('/').unwrap()];
    let path = dir.join("gamegit.toml");
    std::fs::write(
        &path,
        format!(
            "listen = \"127.0.0.1:0\"\npublic_url = \"http://x\"\ndata_dir = {:?}\ndatabase_url = \"{base}/{db}\"\n",
            s.data.path().display().to_string()
        ),
    )
    .unwrap();
    path
}

#[sqlx::test(migrations = "../gg-store/migrations")]
async fn admin_repack_runs(pool: PgPool) {
    let s = with_mode(GitMode::Native, TestServer::start(pool.clone())).await;
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path().join("work");
    work_repo(&work).await;
    let url = s.url("alice", ALICE_PW, "guild/castle.git");
    for i in 0..3 {
        std::fs::write(work.join("f.txt"), format!("{i}\n")).unwrap();
        git_ok(&work, &["add", "-A"]).await;
        git_ok(&work, &["commit", "-qm", &format!("{i}")]).await;
        git_ok(&work, &["push", "-q", &url, "main"]).await;
    }
    let repo = s.repo_path();
    let packs = |r: &std::path::Path| {
        std::fs::read_dir(r.join("objects/pack"))
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "pack"))
            .count()
    };
    assert!(packs(&repo) > 1);
    let cfg = config_for(&s, &pool, tmp.path());
    let out = tokio::process::Command::new(env!("CARGO_BIN_EXE_gamegit"))
        .args(["admin", "repack", "--config"])
        .arg(&cfg)
        .args(["--repo", "guild/castle"])
        .output()
        .await
        .unwrap();
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{text}");
    assert!(text.contains("guild/castle"), "{text}");
    assert_eq!(packs(&repo), 1);
    git_ok(&repo, &["fsck", "--strict"]).await;
    git_ok(tmp.path(), &["clone", "-q", &url, "after"]).await;
}
