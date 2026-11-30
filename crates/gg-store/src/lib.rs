//! PostgreSQL persistence for gamegit.

use std::{fmt, str::FromStr};

use chrono::{DateTime, Utc};
use sqlx::{PgPool, postgres::PgPoolOptions};

pub use chrono;
pub use issues::{Issue, IssueComment, IssueEvent, IssueFilter, IssueState, Label, Milestone};
pub use ledger::{Account, AccountKind, LedgerLine, NewTxn, TxnKind};
pub use sqlx;
pub use sqlx::PgPool as Pool;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("database: {0}")]
    Db(sqlx::Error),
    /// The request violates a rule the database layer enforces (400-class).
    #[error("invalid: {0}")]
    Invalid(String),
    /// A debit would overdraw an account that may not go negative (R10).
    #[error("insufficient gold in {account}")]
    InsufficientFunds { account: String },
    #[error("migration: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
}

impl From<sqlx::Error> for StoreError {
    fn from(e: sqlx::Error) -> Self {
        if let sqlx::Error::Database(db) = &e
            && db.code().as_deref() == Some("23505")
        {
            return StoreError::Conflict(db.constraint().unwrap_or("unique").to_string());
        }
        StoreError::Db(e)
    }
}

pub type Result<T> = std::result::Result<T, StoreError>;

#[derive(Clone)]
pub struct Store {
    pub pool: PgPool,
}

impl Store {
    pub async fn connect(url: &str) -> Result<Store> {
        let pool = PgPoolOptions::new()
            .max_connections(20)
            .connect(url)
            .await?;
        Ok(Store { pool })
    }

    pub fn from_pool(pool: PgPool) -> Store {
        Store { pool }
    }

    pub async fn migrate(&self) -> Result<()> {
        sqlx::migrate!().run(&self.pool).await?;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    Guest,
    Reporter,
    Developer,
    Maintainer,
    Owner,
}

impl Role {
    pub fn as_str(&self) -> &'static str {
        match self {
            Role::Guest => "guest",
            Role::Reporter => "reporter",
            Role::Developer => "developer",
            Role::Maintainer => "maintainer",
            Role::Owner => "owner",
        }
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Role {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        Ok(match s {
            "guest" => Role::Guest,
            "reporter" => Role::Reporter,
            "developer" => Role::Developer,
            "maintainer" => Role::Maintainer,
            "owner" => Role::Owner,
            _ => return Err(format!("unknown role {s:?}")),
        })
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct User {
    pub id: i64,
    pub username: String,
    pub email: String,
    pub display_name: String,
    pub password_hash: Option<String>,
    pub is_admin: bool,
    pub created_at: DateTime<Utc>,
    pub manager_id: Option<i64>,
    pub bio: String,
}

#[derive(Debug, Clone)]
pub struct NewUser {
    pub username: String,
    pub email: String,
    pub display_name: String,
    pub password_hash: Option<String>,
    pub is_admin: bool,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Project {
    pub id: i64,
    pub slug: String,
    pub name: String,
    pub description: String,
    pub created_by: i64,
    pub created_at: DateTime<Utc>,
    /// `team` or `user` (a person's own namespace).
    pub kind: String,
    pub owner_user_id: Option<i64>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Repository {
    pub id: i64,
    pub project_id: i64,
    pub name: String,
    pub default_branch: String,
    pub created_at: DateTime<Utc>,
    /// `private` (members only) or `public` (every signed-in user may read).
    pub visibility: String,
    pub description: String,
}

impl Repository {
    pub fn is_public(&self) -> bool {
        self.visibility == "public"
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct TokenInfo {
    pub id: i64,
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type, serde::Serialize, serde::Deserialize)]
#[sqlx(type_name = "text", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum MrState {
    Open,
    Closed,
    Merged,
}

impl MrState {
    pub fn as_str(&self) -> &'static str {
        match self {
            MrState::Open => "open",
            MrState::Closed => "closed",
            MrState::Merged => "merged",
        }
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct MergeRequest {
    pub id: i64,
    pub repo_id: i64,
    pub number: i64,
    pub title: String,
    pub description: String,
    pub author_id: i64,
    pub source_branch: String,
    pub target_branch: String,
    pub head_oid: String,
    pub base_oid: Option<String>,
    pub state: MrState,
    pub merge_method: Option<String>,
    pub merged_by: Option<i64>,
    pub merged_at: Option<DateTime<Utc>>,
    pub merge_commit_oid: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub closed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Default)]
pub struct NewComment {
    pub mr_id: i64,
    pub author_id: i64,
    pub parent_id: Option<i64>,
    pub body: String,
    pub path: Option<String>,
    pub side: Option<String>,
    pub line: Option<i32>,
    pub line_start: Option<i32>,
    pub commit_oid: Option<String>,
    pub context: Option<String>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Comment {
    pub id: i64,
    pub mr_id: i64,
    pub author_id: i64,
    pub parent_id: Option<i64>,
    pub body: String,
    pub path: Option<String>,
    pub side: Option<String>,
    pub line: Option<i32>,
    pub line_start: Option<i32>,
    pub commit_oid: Option<String>,
    pub context: Option<String>,
    pub resolved: bool,
    pub suggestion_applied_oid: Option<String>,
    pub created_at: DateTime<Utc>,
    pub edited_at: Option<DateTime<Utc>>,
    pub deleted: bool,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Approval {
    pub mr_id: i64,
    pub user_id: i64,
    pub head_oid: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ScoreRow {
    pub id: i64,
    pub mr_id: i64,
    pub base_oid: String,
    pub head_oid: String,
    pub scorer_version: i32,
    /// `pending`, `ready`, `failed` or `too_large`.
    pub status: String,
    pub report: Option<serde_json::Value>,
    pub total_milli: Option<i64>,
    pub is_final: bool,
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// The immutable score written when a merge request merges.
#[derive(Debug, Clone)]
pub struct FinalScore {
    /// `ready`, or `too_large` for changes too big to score (total 0).
    pub status: String,
    pub base_oid: String,
    pub head_oid: String,
    pub scorer_version: i32,
    pub report: serde_json::Value,
    pub total_milli: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeKind {
    Added,
    Removed,
}

impl ShapeKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ShapeKind::Added => "added",
            ShapeKind::Removed => "removed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ProjectSettings {
    pub required_approvals: i32,
    pub merge_methods: Vec<String>,
    /// Reviewers' share of quest bounties, in permille (copied onto each new quest).
    pub reviewer_share_permille: i32,
}

mod approvals;
pub mod audit;
mod bounties;
pub use bounties::MAX_BOUNTY;
mod comments;
pub mod issues;
pub mod ledger;
mod merge_requests;
pub use merge_requests::{MergeRecord, MergeSettlement, Payout, Rewards};
mod activity;
mod profile;
pub use profile::{Avatar, MrHit, QuestHit};
mod org;
mod projects;
mod ref_log;
mod repos;
pub use activity::CommitSeen;
pub mod reversals;
mod scores;
mod sessions;
mod settings;
pub mod shop;
mod tokens;
mod users;
pub mod xp;

#[cfg(test)]
pub(crate) mod testutil {
    use super::*;
    pub async fn user(store: &Store, name: &str) -> User {
        store
            .create_user(NewUser {
                username: name.into(),
                email: format!("{name}@example.test"),
                display_name: name.into(),
                password_hash: None,
                is_admin: false,
            })
            .await
            .unwrap()
    }
}
