use axum::{
    Json,
    extract::State,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;

use super::UserDto;
use crate::{
    auth::{self, CurrentUser, MaybeUser, SESSION_COOKIE},
    error::ApiError,
    state::AppState,
};

#[derive(Deserialize)]
pub struct LoginReq {
    username: String,
    password: String,
}

pub async fn login(
    State(st): State<AppState>,
    Json(req): Json<LoginReq>,
) -> Result<Response, ApiError> {
    if req.password.starts_with(auth::TOKEN_PREFIX) {
        return Err(ApiError::unauthorized());
    }
    let user = auth::check_basic(&st, &req.username, &req.password)
        .await?
        .ok_or_else(ApiError::unauthorized)?;
    let (token, hash) = auth::new_session_token();
    let ttl = chrono::Duration::hours(st.config.session_ttl_hours as i64);
    st.store
        .create_session(user.id, &hash, chrono::Utc::now() + ttl)
        .await?;
    let secure = if st.config.public_url.starts_with("https://") {
        "; Secure"
    } else {
        ""
    };
    let cookie = format!(
        "{SESSION_COOKIE}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={}{secure}",
        ttl.num_seconds()
    );
    Ok(([(header::SET_COOKIE, cookie)], Json(UserDto::from(user))).into_response())
}

pub async fn logout(
    State(st): State<AppState>,
    MaybeUser(_): MaybeUser,
    headers: axum::http::HeaderMap,
) -> Result<Response, ApiError> {
    if let Some(tok) = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|s| s.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == SESSION_COOKIE)
        .map(|(_, v)| v.to_string())
    {
        st.store
            .delete_session(&auth::sha256(tok.as_bytes()))
            .await?;
    }
    let clear = format!("{SESSION_COOKIE}=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0");
    Ok((StatusCode::NO_CONTENT, [(header::SET_COOKIE, clear)]).into_response())
}

pub async fn me(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
) -> Result<Json<UserDto>, ApiError> {
    let namespace = st.store.personal_project(u.id).await?.map(|p| p.slug);
    let mut dto = UserDto::from(u);
    dto.namespace = namespace;
    Ok(Json(dto))
}
