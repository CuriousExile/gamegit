use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use gg_store::TokenInfo;
use serde::{Deserialize, Serialize};

use crate::{
    auth::{self, CurrentUser},
    error::ApiError,
    state::AppState,
};

#[derive(Serialize)]
pub struct TokenDto {
    id: i64,
    name: String,
    created_at: chrono::DateTime<chrono::Utc>,
    last_used_at: Option<chrono::DateTime<chrono::Utc>>,
}

impl From<TokenInfo> for TokenDto {
    fn from(t: TokenInfo) -> Self {
        TokenDto {
            id: t.id,
            name: t.name,
            created_at: t.created_at,
            last_used_at: t.last_used_at,
        }
    }
}

#[derive(Deserialize)]
pub struct CreateReq {
    name: String,
}

#[derive(Serialize)]
pub struct Created {
    id: i64,
    name: String,
    token: String,
}

pub async fn list(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
) -> Result<Json<Vec<TokenDto>>, ApiError> {
    Ok(Json(
        st.store
            .list_tokens(u.id)
            .await?
            .into_iter()
            .map(Into::into)
            .collect(),
    ))
}

pub async fn create(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Json(req): Json<CreateReq>,
) -> Result<(StatusCode, Json<Created>), ApiError> {
    let name = req.name.trim();
    if name.is_empty() || name.len() > 100 {
        return Err(ApiError::bad_request("token name must be 1-100 characters"));
    }
    let (token, hash) = auth::new_token();
    let id = st.store.create_token(u.id, name, &hash).await?;
    Ok((
        StatusCode::CREATED,
        Json(Created {
            id,
            name: name.to_string(),
            token,
        }),
    ))
}

pub async fn remove(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    if st.store.delete_token(u.id, id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found())
    }
}
