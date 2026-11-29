#![allow(dead_code)]
pub mod game;
use std::{path::Path, sync::Arc};

use gg_server::{
    auth,
    config::{Config, GitMode},
    state::AppState,
};
use gg_store::{NewUser, Role, Store, User};
use sqlx::PgPool;
use tempfile::TempDir;

tokio::task_local! {
    /// Backend for servers started inside [`with_mode`] (default: git binary).
    pub static MODE: GitMode;
}

/// Runs `fut` with every `TestServer::start` using `mode`.
pub async fn with_mode<F: std::future::Future>(mode: GitMode, fut: F) -> F::Output {
    MODE.scope(mode, fut).await
}

pub fn backend(mode: GitMode) -> Arc<dyn gg_backend::GitBackend> {
    match mode {
        GitMode::GitBinary => Arc::new(gg_gitcli::GitCliBackend::new().unwrap()),
        GitMode::Native => Arc::new(gg_git::NativeBackend),
    }
}

/// Generates one test per backend from one body: `name::git_binary` and `name::native`.
#[macro_export]
macro_rules! both_backends {
    (async fn $name:ident($pool:ident: PgPool) $body:block) => {
        mod $name {
            #[allow(unused_imports)]
            use super::*;
            async fn body($pool: PgPool) $body
            #[sqlx::test(migrations = "../gg-store/migrations")]
            async fn git_binary(pool: PgPool) {
                with_mode(gg_server::config::GitMode::GitBinary, body(pool)).await
            }
            #[sqlx::test(migrations = "../gg-store/migrations")]
            async fn native(pool: PgPool) {
                with_mode(gg_server::config::GitMode::Native, body(pool)).await
            }
        }
    };
}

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
        Self::start_cfg(pool, web_dir, Default::default()).await
    }

    /// [`TestServer::start`] with custom economy constants.
    pub async fn start_with_economy(
        pool: PgPool,
        economy: gg_server::config::EconomyConfig,
    ) -> TestServer {
        Self::start_cfg(pool, None, economy).await
    }

    pub async fn start_cfg(
        pool: PgPool,
        web_dir: Option<std::path::PathBuf>,
        economy: gg_server::config::EconomyConfig,
    ) -> TestServer {
        let data = tempfile::tempdir().unwrap();
        let store = Store::from_pool(pool);
        let cfg = Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            public_url: "http://placeholder".into(),
            data_dir: data.path().to_path_buf(),
            database_url: String::new(),
            git_mode: MODE.try_with(|m| *m).unwrap_or(GitMode::GitBinary),
            session_ttl_hours: 168,
            web_dir,
            economy,
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let mut cfg = cfg;
        cfg.public_url = format!("http://{addr}");
        let mode = cfg.git_mode;
        let state = AppState::new(store.clone(), backend(mode), cfg).unwrap();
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

    /// A second server over the same database and data directory, using `mode`.
    /// Returns its host:port (for [`TestServer::url_at`]).
    pub async fn twin(&self, mode: GitMode) -> String {
        let mut cfg = (*self.state.config).clone();
        cfg.git_mode = mode;
        let state = AppState::new(self.store.clone(), backend(mode), cfg).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = listener.local_addr().unwrap().to_string();
        let app = gg_server::router(state);
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        host
    }

    pub fn url_at(&self, host: &str, user: &str, secret: &str, path: &str) -> String {
        format!("http://{user}:{secret}@{host}/{path}")
    }

    pub fn repo_path(&self) -> std::path::PathBuf {
        let mut entries: Vec<_> = std::fs::read_dir(self.data.path().join("repos"))
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        entries.sort();
        entries.remove(0)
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

pub const CSRF: (&str, &str) = ("X-Gamegit-Csrf", "1");

/// A logged-in JSON API client (`path` is relative to `/api/v1`).
pub struct Api {
    pub c: reqwest::Client,
    pub base: String,
}

impl Api {
    pub async fn login(s: &TestServer, user: &str, pw: &str) -> Api {
        let c = reqwest::Client::builder()
            .cookie_store(true)
            .build()
            .unwrap();
        let r = c
            .post(format!("{}/api/v1/session", s.base))
            .json(&serde_json::json!({"username": user, "password": pw}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200, "login {user}");
        Api {
            c,
            base: format!("{}/api/v1", s.base),
        }
    }

    pub async fn send(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> (reqwest::StatusCode, serde_json::Value) {
        let mut rb = self
            .c
            .request(method, format!("{}{path}", self.base))
            .header(CSRF.0, CSRF.1);
        if let Some(b) = body {
            rb = rb.json(&b);
        }
        let r = rb.send().await.unwrap();
        let status = r.status();
        let text = r.text().await.unwrap();
        (
            status,
            serde_json::from_str(&text).unwrap_or(serde_json::Value::Null),
        )
    }

    pub async fn get(&self, path: &str) -> (reqwest::StatusCode, serde_json::Value) {
        self.send(reqwest::Method::GET, path, None).await
    }
    pub async fn post(
        &self,
        path: &str,
        body: serde_json::Value,
    ) -> (reqwest::StatusCode, serde_json::Value) {
        self.send(reqwest::Method::POST, path, Some(body)).await
    }
    pub async fn patch(
        &self,
        path: &str,
        body: serde_json::Value,
    ) -> (reqwest::StatusCode, serde_json::Value) {
        self.send(reqwest::Method::PATCH, path, Some(body)).await
    }
    pub async fn put(
        &self,
        path: &str,
        body: serde_json::Value,
    ) -> (reqwest::StatusCode, serde_json::Value) {
        self.send(reqwest::Method::PUT, path, Some(body)).await
    }
    pub async fn delete(&self, path: &str) -> (reqwest::StatusCode, serde_json::Value) {
        self.send(reqwest::Method::DELETE, path, None).await
    }
}

/// Writes `files` (path, content) in `dir`, commits them and returns the new HEAD.
pub async fn commit_files(dir: &Path, files: &[(&str, &[u8])], msg: &str) -> String {
    for (p, c) in files {
        let path = dir.join(p);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, c).unwrap();
    }
    git_ok(dir, &["add", "-A"]).await;
    git_ok(dir, &["commit", "-q", "-m", msg]).await;
    git_ok(dir, &["rev-parse", "HEAD"]).await.trim().to_string()
}

/// URL-encodes a query value.
pub fn q(v: &str) -> String {
    let mut out = String::new();
    for b in v.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
