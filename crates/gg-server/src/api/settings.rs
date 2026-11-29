//! Per-project review settings.

use axum::{
    Json,
    extract::{Path, State},
};
use gg_store::{ProjectSettings, Role};
use serde::{Deserialize, Serialize};

use super::{project_access, require};
use crate::{auth::CurrentUser, error::ApiError, state::AppState};

pub const METHODS: [&str; 3] = ["merge", "squash", "ff"];

#[derive(Serialize, Deserialize)]
pub struct SettingsDto {
    required_approvals: i32,
    merge_methods: Vec<String>,
    /// Omitted in a request: keep the current value.
    #[serde(default)]
    reviewer_share_permille: Option<i32>,
}

impl From<ProjectSettings> for SettingsDto {
    fn from(s: ProjectSettings) -> Self {
        SettingsDto {
            required_approvals: s.required_approvals,
            merge_methods: s.merge_methods,
            reviewer_share_permille: Some(s.reviewer_share_permille),
        }
    }
}

pub async fn show(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(slug): Path<String>,
) -> Result<Json<SettingsDto>, ApiError> {
    let (p, role) = project_access(&st, &u, &slug).await?;
    require(role, Role::Reporter)?;
    Ok(Json(st.store.project_settings(p.id).await?.into()))
}

pub async fn update(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(slug): Path<String>,
    Json(req): Json<SettingsDto>,
) -> Result<Json<SettingsDto>, ApiError> {
    let (p, role) = project_access(&st, &u, &slug).await?;
    require(role, Role::Maintainer)?;
    if !(0..=10).contains(&req.required_approvals) {
        return Err(ApiError::bad_request("required approvals must be 0-10"));
    }
    let mut seen = Vec::new();
    for m in &req.merge_methods {
        if !METHODS.contains(&m.as_str()) || seen.contains(m) {
            return Err(ApiError::bad_request(format!(
                "unknown or repeated merge method {m:?}"
            )));
        }
        seen.push(m.clone());
    }
    if seen.is_empty() {
        return Err(ApiError::bad_request("allow at least one merge method"));
    }
    // Stored in canonical order.
    let merge_methods: Vec<String> = METHODS
        .iter()
        .filter(|m| seen.iter().any(|s| s == *m))
        .map(|m| m.to_string())
        .collect();
    let share = match req.reviewer_share_permille {
        Some(v) if !(0..=1000).contains(&v) => {
            return Err(ApiError::bad_request(
                "reviewer share must be 0-1000 permille",
            ));
        }
        Some(v) => v,
        None => {
            st.store
                .project_settings(p.id)
                .await?
                .reviewer_share_permille
        }
    };
    let s = ProjectSettings {
        required_approvals: req.required_approvals,
        merge_methods,
        reviewer_share_permille: share,
    };
    st.store.set_project_settings(p.id, &s).await?;
    Ok(Json(s.into()))
}
