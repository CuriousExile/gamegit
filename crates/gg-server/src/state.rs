//! Shared application state.

use std::{path::PathBuf, sync::Arc};

use gg_backend::GitBackend;
use gg_store::Store;

use crate::config::{Config, GitMode};

#[derive(Clone)]
pub struct AppState {
    pub store: Store,
    pub git: Arc<dyn GitBackend>,
    pub config: Arc<Config>,
    /// One lock per repository: pushes are serialized so ref changes are attributed exactly.
    pub push_locks:
        Arc<std::sync::Mutex<std::collections::HashMap<i64, Arc<tokio::sync::Mutex<()>>>>>,
    pub scoring: Arc<crate::mr::scoring::ScoringWorker>,
    pub mr_caches: Arc<crate::mr::MrCaches>,
}

impl AppState {
    /// Creates `<data_dir>/repos` if needed.
    pub fn new(store: Store, git: Arc<dyn GitBackend>, config: Config) -> anyhow::Result<AppState> {
        std::fs::create_dir_all(config.data_dir.join("repos"))?;
        let st = AppState {
            store,
            git,
            config: Arc::new(config),
            push_locks: Default::default(),
            scoring: Default::default(),
            mr_caches: Default::default(),
        };
        crate::mr::scoring::ScoringWorker::start(&st);
        Ok(st)
    }

    pub fn push_lock(&self, repo_id: i64) -> Arc<tokio::sync::Mutex<()>> {
        self.push_locks
            .lock()
            .expect("push lock map")
            .entry(repo_id)
            .or_default()
            .clone()
    }

    /// On-disk location of a repository. Always id-based, never derived from user input.
    pub fn repo_dir(&self, repo_id: i64) -> PathBuf {
        self.config
            .data_dir
            .join("repos")
            .join(format!("{repo_id}.git"))
    }
}

/// Connects to the database, applies migrations and selects the git backend.
pub async fn build_state(cfg: Config) -> anyhow::Result<AppState> {
    let git: Arc<dyn GitBackend> = match cfg.git_mode {
        GitMode::GitBinary => Arc::new(gg_gitcli::GitCliBackend::new()?),
        GitMode::Native => Arc::new(gg_git::NativeBackend),
    };
    let store = Store::connect(&cfg.database_url).await?;
    store.migrate().await?;
    let st = AppState::new(store, git, cfg)?;
    crate::game::allowance::start(&st);
    crate::game::activity::start(&st);
    Ok(st)
}
