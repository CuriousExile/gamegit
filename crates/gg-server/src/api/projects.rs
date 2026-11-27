use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use gg_store::Role;
use serde::Deserialize;

use super::{ProjectDto, project_access, require};
use crate::{auth::CurrentUser, error::ApiError, slug, state::AppState};

#[derive(Deserialize)]
pub struct CreateReq {
    slug: String,
    name: String,
    #[serde(default)]
    description: String,
}

pub async fn list(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
) -> Result<Json<Vec<ProjectDto>>, ApiError> {
    let mut out = Vec::new();
    for p in st.store.projects_for_user(u.id, u.is_admin).await? {
        let role = if u.is_admin {
            Role::Owner
        } else {
            st.store
                .member_role(p.id, u.id)
                .await?
                .unwrap_or(Role::Guest)
        };
        out.push(ProjectDto::new(p, role));
    }
    Ok(Json(out))
}

pub async fn create(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Json(req): Json<CreateReq>,
) -> Result<(StatusCode, Json<ProjectDto>), ApiError> {
    slug::validate(&req.slug)?;
    let name = req.name.trim();
    if name.is_empty() || name.len() > 100 {
        return Err(ApiError::bad_request("name must be 1-100 characters"));
    }
    let p = st
        .store
        .create_project(&req.slug, name, req.description.trim(), u.id)
        .await?;
    Ok((StatusCode::CREATED, Json(ProjectDto::new(p, Role::Owner))))
}

pub async fn show(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(slug): Path<String>,
) -> Result<Json<ProjectDto>, ApiError> {
    let (p, role) = project_access(&st, &u, &slug).await?;
    Ok(Json(ProjectDto::new(p, role)))
}

#[derive(Deserialize)]
pub struct MemberReq {
    username: String,
    role: String,
}

pub async fn set_member(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(slug): Path<String>,
    Json(req): Json<MemberReq>,
) -> Result<StatusCode, ApiError> {
    let (p, my_role) = project_access(&st, &u, &slug).await?;
    require(my_role, Role::Maintainer)?;
    let role: Role = req.role.parse().map_err(ApiError::bad_request)?;
    let target = st
        .store
        .user_by_username(&req.username)
        .await?
        .ok_or_else(|| ApiError::bad_request("unknown user"))?;
    let current = st.store.member_role(p.id, target.id).await?;
    if my_role < Role::Owner && (role == Role::Owner || current == Some(Role::Owner)) {
        return Err(ApiError::forbidden(
            "only owners can grant or change the owner role",
        ));
    }
    st.store.set_member(p.id, target.id, role).await?;
    Ok(StatusCode::NO_CONTENT)
}
