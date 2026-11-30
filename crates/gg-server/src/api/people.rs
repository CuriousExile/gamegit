//! Players: the org chart ("guilds"), profiles and leaderboards.

use axum::{
    Json,
    extract::{Path, Query, State},
};
use chrono::{DateTime, Duration, Utc};
use gg_store::Role;
use serde::{Deserialize, Serialize};

use super::mrs::{UserRef, Users};
use crate::{
    auth::CurrentUser,
    code::repo_ctx,
    error::ApiError,
    game::{self, Level},
    state::AppState,
};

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

#[derive(Serialize)]
pub struct XpLineDto {
    kind: String,
    xp_milli: i64,
    earned_at: DateTime<Utc>,
    project: Option<String>,
    repo: Option<String>,
    mr_number: Option<i64>,
    mr_title: Option<String>,
}

#[derive(Serialize)]
pub struct ProfileDto {
    user: UserRef,
    level: Level,
    xp_milli: i64,
    recent: Vec<XpLineDto>,
    manager: Option<UserRef>,
    reports: Vec<UserRef>,
}

/// A player's public profile: level and XP, never gold or email (R17).
pub async fn profile(
    State(st): State<AppState>,
    CurrentUser(me): CurrentUser,
    Path(username): Path<String>,
) -> Result<Json<ProfileDto>, ApiError> {
    let u = st
        .store
        .user_by_username(&username)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let xp = st.store.xp_total(u.id).await?;
    let manager = match u.manager_id {
        Some(m) => st.store.user_by_id(m).await?.as_ref().map(UserRef::from),
        None => None,
    };
    Ok(Json(ProfileDto {
        level: game::level(game::points(xp)),
        xp_milli: xp,
        recent: st
            .store
            .xp_recent(u.id, me.id, me.is_admin, 20)
            .await?
            .into_iter()
            .map(|x| XpLineDto {
                kind: x.kind,
                xp_milli: x.amount_milli,
                earned_at: x.earned_at,
                project: x.project_slug,
                repo: x.repo_name,
                mr_number: x.mr_number,
                mr_title: x.mr_title,
            })
            .collect(),
        manager,
        reports: st
            .store
            .direct_reports(u.id)
            .await?
            .iter()
            .map(UserRef::from)
            .collect(),
        user: UserRef::from(&u),
    }))
}

#[derive(Deserialize)]
pub struct BoardQ {
    window: Option<String>,
}

#[derive(Serialize)]
pub struct BoardRow {
    rank: usize,
    user: Option<UserRef>,
    xp_milli: i64,
    level: Level,
}

/// Per-repository leaderboard, all time or the last 30 days (spec 6.1).
pub async fn leaderboard(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name)): Path<(String, String)>,
    Query(q): Query<BoardQ>,
) -> Result<Json<Vec<BoardRow>>, ApiError> {
    let ctx = repo_ctx(&st, &u, &slug, &name, Role::Reporter).await?;
    let since = match q.window.as_deref().unwrap_or("all") {
        "all" => None,
        "30d" => Some(Utc::now() - Duration::days(30)),
        other => return Err(ApiError::bad_request(format!("unknown window {other:?}"))),
    };
    let mut users = Users::default();
    let mut out = Vec::new();
    for (i, (uid, xp)) in st
        .store
        .leaderboard(ctx.repo.id, since, 50)
        .await?
        .into_iter()
        .enumerate()
    {
        out.push(BoardRow {
            rank: i + 1,
            user: users.get(&st, uid).await?,
            xp_milli: xp,
            level: game::level(game::points(xp)),
        });
    }
    Ok(Json(out))
}
