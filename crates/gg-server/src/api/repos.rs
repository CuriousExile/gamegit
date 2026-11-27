use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use gg_store::{Repository, Role};
use serde::{Deserialize, Serialize};

use super::{project_access, require};
use crate::{auth::CurrentUser, error::ApiError, slug, state::AppState};

#[derive(Serialize)]
pub struct RepoDto {
    name: String,
    default_branch: String,
    clone_url: String,
    created_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Serialize)]
pub struct RefDto {
    name: String,
    oid: String,
}

#[derive(Serialize)]
pub struct RepoDetail {
    #[serde(flatten)]
    repo: RepoDto,
    refs: Vec<RefDto>,
}

fn dto(st: &AppState, project: &str, r: Repository) -> RepoDto {
    RepoDto {
        clone_url: format!("{}/{project}/{}.git", st.config.public_url, r.name),
        name: r.name,
        default_branch: r.default_branch,
        created_at: r.created_at,
    }
}

pub async fn list(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(slug): Path<String>,
) -> Result<Json<Vec<RepoDto>>, ApiError> {
    let (p, _) = project_access(&st, &u, &slug).await?;
    Ok(Json(
        st.store
            .repos_for_project(p.id)
            .await?
            .into_iter()
            .map(|r| dto(&st, &p.slug, r))
            .collect(),
    ))
}

#[derive(Deserialize)]
pub struct CreateReq {
    name: String,
}

pub async fn create(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(slug): Path<String>,
    Json(req): Json<CreateReq>,
) -> Result<(StatusCode, Json<RepoDto>), ApiError> {
    slug::validate(&req.name)?;
    let (p, role) = project_access(&st, &u, &slug).await?;
    require(role, Role::Maintainer)?;
    let r = st.store.create_repo(p.id, &req.name).await?;
    if let Err(e) = st
        .git
        .init_bare(&st.repo_dir(r.id), &r.default_branch)
        .await
    {
        // Never leave a database row without its repository (or adopt a stale directory).
        st.store.delete_repo(r.id).await?;
        return Err(e.into());
    }
    Ok((StatusCode::CREATED, Json(dto(&st, &p.slug, r))))
}

pub async fn show(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name)): Path<(String, String)>,
) -> Result<Json<RepoDetail>, ApiError> {
    let (p, _) = project_access(&st, &u, &slug).await?;
    let r = st
        .store
        .repo_by_name(p.id, &name)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let refs = st.git.list_refs(&st.repo_dir(r.id)).await?;
    Ok(Json(RepoDetail {
        repo: dto(&st, &p.slug, r),
        refs: refs
            .into_iter()
            .map(|r| RefDto {
                name: r.name,
                oid: r.oid.to_string(),
            })
            .collect(),
    }))
}
