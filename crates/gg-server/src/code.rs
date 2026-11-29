//! Helpers shared by the code and merge-request APIs: repository access, paths, revisions.

use std::path::PathBuf;

use axum::http::StatusCode;
use gg_backend::ObjectId;
use gg_store::{Project, Repository, Role, User};

use crate::{api::project_access, error::ApiError, state::AppState};

/// Longest accepted repository path.
pub const MAX_PATH: usize = 4096;

/// A repository the current user may read.
pub struct RepoCtx {
    pub project: Project,
    pub role: Role,
    pub repo: Repository,
    pub dir: PathBuf,
}

/// Resolves `slug/name` for `user`: 404 for non-members and unknown repositories,
/// 403 below `needed`.
pub async fn repo_ctx(
    st: &AppState,
    user: &User,
    slug: &str,
    name: &str,
    needed: Role,
) -> Result<RepoCtx, ApiError> {
    let (project, role) = project_access(st, user, slug).await?;
    let repo = st
        .store
        .repo_by_name(project.id, name)
        .await?
        .ok_or_else(ApiError::not_found)?;
    crate::api::require(role, needed)?;
    let dir = st.repo_dir(repo.id);
    Ok(RepoCtx {
        project,
        role,
        repo,
        dir,
    })
}

/// Accepts `""` (the root) or `a/b/c` without empty, `.` or `..` components or NUL bytes.
pub fn validate_path(p: &str) -> Result<&str, ApiError> {
    if p.len() > MAX_PATH || gg_backend::path_components(p).is_none() {
        return Err(ApiError::bad_request(format!("invalid path {p:?}")));
    }
    Ok(p)
}

pub fn unknown_revision(rev: &str) -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        "unknown_revision",
        format!("unknown revision {rev:?}"),
    )
}

/// The commit `rev` names (default branch when `None` or empty).
pub async fn resolve_rev(
    st: &AppState,
    ctx: &RepoCtx,
    rev: Option<&str>,
) -> Result<ObjectId, ApiError> {
    let rev = rev
        .filter(|r| !r.is_empty())
        .unwrap_or(&ctx.repo.default_branch);
    if rev.len() > MAX_PATH {
        return Err(unknown_revision(rev));
    }
    st.git
        .resolve(&ctx.dir, rev)
        .await?
        .ok_or_else(|| unknown_revision(rev))
}

/// Parses a full commit id from a URL segment (404 otherwise).
pub fn parse_oid(s: &str) -> Result<ObjectId, ApiError> {
    gg_backend::parse_full_oid(s).ok_or_else(ApiError::not_found)
}
