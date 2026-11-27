use axum::{Json, extract::State, http::StatusCode};
use gg_store::NewUser;
use serde::Deserialize;

use super::UserDto;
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
    slug::validate(&req.username.to_lowercase())?;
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
    Ok((StatusCode::CREATED, Json(u.into())))
}
