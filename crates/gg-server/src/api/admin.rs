use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use gg_store::NewUser;
use serde::{Deserialize, Serialize};

use super::{UserDto, mrs::UserRef};
use crate::{
    auth::{self, CurrentUser},
    error::ApiError,
    slug,
    state::AppState,
};

#[derive(Deserialize)]
pub struct CreateUserReq {
    username: String,
    email: String,
    display_name: String,
    password: String,
    #[serde(default)]
    is_admin: bool,
}

pub async fn create_user(
    State(st): State<AppState>,
    CurrentUser(me): CurrentUser,
    Json(req): Json<CreateUserReq>,
) -> Result<(StatusCode, Json<UserDto>), ApiError> {
    if !me.is_admin {
        return Err(ApiError::forbidden("administrators only"));
    }
    slug::validate_owner(&req.username.to_lowercase())?;
    if st
        .store
        .project_by_slug(&req.username.to_lowercase())
        .await?
        .is_some()
    {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "taken",
            "a user or team already uses that name",
        ));
    }
    if req.password.chars().count() < 8 {
        return Err(ApiError::bad_request(
            "password must be at least 8 characters",
        ));
    }
    if !req.email.contains('@') {
        return Err(ApiError::bad_request("invalid email"));
    }
    let u = st
        .store
        .create_user(NewUser {
            username: req.username,
            email: req.email,
            display_name: req.display_name,
            password_hash: Some(auth::hash_password(&req.password)),
            is_admin: req.is_admin,
        })
        .await?;
    if let Some(p) = st.store.personal_project(u.id).await? {
        let mut settings = st.store.project_settings(p.id).await?;
        settings.reviewer_share_permille = st.config.economy.default_reviewer_share_permille;
        st.store.set_project_settings(p.id, &settings).await?;
    }
    Ok((StatusCode::CREATED, Json(u.into())))
}

#[derive(Serialize)]
pub struct AdminUserDto {
    id: i64,
    username: String,
    display_name: String,
    email: String,
    is_admin: bool,
    manager: Option<UserRef>,
}

fn require_admin(me: &gg_store::User) -> Result<(), ApiError> {
    if me.is_admin {
        Ok(())
    } else {
        Err(ApiError::forbidden("administrators only"))
    }
}

pub async fn list_users(
    State(st): State<AppState>,
    CurrentUser(me): CurrentUser,
) -> Result<Json<Vec<AdminUserDto>>, ApiError> {
    require_admin(&me)?;
    let users = st.store.all_users().await?;
    let by_id: std::collections::HashMap<i64, UserRef> =
        users.iter().map(|u| (u.id, UserRef::from(u))).collect();
    Ok(Json(
        users
            .iter()
            .map(|u| AdminUserDto {
                id: u.id,
                username: u.username.clone(),
                display_name: u.display_name.clone(),
                email: u.email.clone(),
                is_admin: u.is_admin,
                manager: u.manager_id.and_then(|m| by_id.get(&m).cloned()),
            })
            .collect(),
    ))
}

#[derive(Deserialize)]
pub struct SetManagerReq {
    manager: Option<String>,
}

pub async fn set_manager(
    State(st): State<AppState>,
    CurrentUser(me): CurrentUser,
    Path(id): Path<i64>,
    Json(req): Json<SetManagerReq>,
) -> Result<Json<serde_json::Value>, ApiError> {
    require_admin(&me)?;
    if st.store.user_by_id(id).await?.is_none() {
        return Err(ApiError::not_found());
    }
    let manager = match req.manager.as_deref() {
        None => None,
        Some(name) => Some(
            st.store
                .user_by_username(name)
                .await?
                .ok_or_else(|| ApiError::bad_request(format!("unknown user {name:?}")))?
                .id,
        ),
    };
    match st.store.set_manager(id, manager, Some(me.id)).await {
        Ok(()) => Ok(Json(serde_json::json!({ "ok": true }))),
        Err(gg_store::StoreError::Invalid(m)) if m == "cycle" => Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "cycle",
            "that would make someone their own manager",
        )),
        Err(e) => Err(e.into()),
    }
}
