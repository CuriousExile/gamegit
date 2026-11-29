//! Players: the org chart ("guilds"), profiles and leaderboards.

use axum::{Json, extract::State};
use serde::Serialize;

use crate::{auth::CurrentUser, error::ApiError, state::AppState};

#[derive(Serialize)]
pub struct GuildMember {
    id: i64,
    username: String,
    display_name: String,
    manager_id: Option<i64>,
}

/// The whole org chart, without emails (R17).
pub async fn guilds(
    State(st): State<AppState>,
    CurrentUser(_me): CurrentUser,
) -> Result<Json<Vec<GuildMember>>, ApiError> {
    Ok(Json(
        st.store
            .org_chart()
            .await?
            .into_iter()
            .map(|(id, username, display_name, manager_id)| GuildMember {
                id,
                username,
                display_name,
                manager_id,
            })
            .collect(),
    ))
}
