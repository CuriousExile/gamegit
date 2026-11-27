#![allow(dead_code)]
use std::{path::Path, sync::Arc};

use gg_server::{
    auth,
    config::{Config, GitMode},
    state::AppState,
};
use gg_store::{NewUser, Role, Store, User};
use sqlx::PgPool;
use tempfile::TempDir;

pub const ALICE_PW: &str = "pw-alice-123";
pub const BOB_PW: &str = "pw-bob-123";

pub struct TestServer {
    pub base: String,
    pub host: String,
    pub store: Store,
    pub state: AppState,
    pub data: TempDir,
    pub alice: User,
    pub bob: User,
}

impl TestServer {
    /// alice owns project `guild` with repo `castle`; bob exists but is not a member.
    pub async fn start(pool: PgPool) -> TestServer {
        Self::start_with_web(pool, None).await
    }

    pub async fn start_with_web(pool: PgPool, web_dir: Option<std::path::PathBuf>) -> TestServer {
        let data = tempfile::tempdir().unwrap();
        let store = Store::from_pool(pool);
        let cfg = Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            public_url: "http://placeholder".into(),
            data_dir: data.path().to_path_buf(),
            database_url: String::new(),
            git_mode: GitMode::GitBinary,
            session_ttl_hours: 168,
            web_dir,
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let mut cfg = cfg;
        cfg.public_url = format!("http://{addr}");
        let state = AppState::new(
            store.clone(),
            Arc::new(gg_gitcli::GitCliBackend::new().unwrap()),
            cfg,
        )
        .unwrap();
        let app = gg_server::router(state.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let alice = mk_user(&store, "alice", ALICE_PW, false).await;
        let bob = mk_user(&store, "bob", BOB_PW, false).await;
        let p = store
            .create_project("guild", "Guild", "", alice.id)
            .await
            .unwrap();
        let r = store.create_repo(p.id, "castle").await.unwrap();
        state
            .git
            .init_bare(&state.repo_dir(r.id), "main")
            .await
            .unwrap();
        TestServer {
            base: format!("http://{addr}"),
            host: addr.to_string(),
            store,
            state,
            data,
            alice,
            bob,
        }
    }

    pub async fn add_member(&self, user: &User, role: Role) {
        let p = self.store.project_by_slug("guild").await.unwrap().unwrap();
        self.store.set_member(p.id, user.id, role).await.unwrap();
    }

    pub fn url(&self, user: &str, secret: &str, path: &str) -> String {
        format!("http://{user}:{secret}@{}/{path}", self.host)
    }
}

pub async fn mk_user(store: &Store, name: &str, pw: &str, admin: bool) -> User {
    store
        .create_user(NewUser {
            username: name.into(),
            email: format!("{name}@example.test"),
            display_name: name.into(),
            password_hash: Some(auth::hash_password(pw)),
            is_admin: admin,
        })
        .await
        .unwrap()
}

pub struct GitOut {
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Runs the real git client asynchronously (never blocks the server's runtime).
pub async fn git(dir: &Path, args: &[&str]) -> GitOut {
    let out = tokio::process::Command::new("git")
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_DIR")
        .args([
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@t",
            "-c",
            "init.defaultBranch=main",
            "-c",
            "credential.helper=",
        ])
        .args(args)
        .output()
        .await
        .unwrap();
    GitOut {
        ok: out.status.success(),
        stdout: String::from_utf8_lossy(&out.stdout).into(),
        stderr: String::from_utf8_lossy(&out.stderr).into(),
    }
}

pub async fn git_ok(dir: &Path, args: &[&str]) -> String {
    let o = git(dir, args).await;
    assert!(o.ok, "git {args:?} failed: {}", o.stderr);
    o.stdout
}

/// Working copy with one commit; returns its HEAD id.
pub async fn work_repo(dir: &Path) -> String {
    std::fs::create_dir_all(dir).unwrap();
    git_ok(dir, &["init", "-q"]).await;
    std::fs::write(dir.join("README"), "quest log").unwrap();
    git_ok(dir, &["add", "."]).await;
    git_ok(dir, &["commit", "-q", "-m", "first"]).await;
    git_ok(dir, &["rev-parse", "HEAD"]).await.trim().to_string()
}
