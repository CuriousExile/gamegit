//! Players: the org chart ("guilds"), profiles and leaderboards.

use axum::{
    Json,
    extract::{Path, Query, State},
};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use super::mrs::{UserRef, Users};
use crate::{
    auth::CurrentUser,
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
    bio: String,
    /// Milliseconds timestamp of the avatar, or null when the user has none.
    avatar_version: Option<i64>,
    /// Repositories in the user's own namespace that the viewer may read.
    repos: Vec<super::repos::RepoDto>,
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
        bio: u.bio.clone(),
        avatar_version: st
            .store
            .avatar(u.id)
            .await?
            .map(|a| a.updated_at.timestamp_millis()),
        repos: match st.store.personal_project(u.id).await? {
            Some(p) => st
                .store
                .readable_repos(me.id, me.is_admin, Some(p.id))
                .await?
                .into_iter()
                .map(|(p, r)| super::repos::dto(&st, &p, r))
                .collect(),
            None => Vec::new(),
        },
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
    let ctx = crate::code::repo_ctx_read(&st, &u, &slug, &name).await?;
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

#[derive(Deserialize)]
pub struct ContribQ {
    /// Last day shown (YYYY-MM-DD); the web app sends the viewer's local day. Default: today in UTC.
    to: Option<String>,
}

#[derive(Serialize)]
pub struct DayCount {
    day: chrono::NaiveDate,
    count: i64,
}

#[derive(Serialize)]
pub struct ContribRepo {
    owner: String,
    name: String,
    visibility: String,
    commits: i64,
}

#[derive(Serialize)]
pub struct Contributions {
    from: chrono::NaiveDate,
    to: chrono::NaiveDate,
    total: i64,
    days: Vec<DayCount>,
    /// Repositories committed to that the viewer may read.
    repos: Vec<ContribRepo>,
}

/// 53 weeks of commit counts ending at `to`; the first day is a Sunday (calendar columns).
pub async fn contributions(
    State(st): State<AppState>,
    CurrentUser(me): CurrentUser,
    Path(username): Path<String>,
    Query(q): Query<ContribQ>,
) -> Result<Json<Contributions>, ApiError> {
    use chrono::Datelike;
    let u = st
        .store
        .user_by_username(&username)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let to = match q.to.as_deref() {
        Some(s) => s
            .parse::<chrono::NaiveDate>()
            .map_err(|_| ApiError::bad_request("to must be YYYY-MM-DD"))?,
        None => Utc::now().date_naive(),
    };
    let start = to - Duration::days(364);
    let from = start - Duration::days(start.weekday().num_days_from_sunday() as i64);
    let days: Vec<DayCount> = st
        .store
        .contribution_days(u.id, from, to)
        .await?
        .into_iter()
        .map(|(day, count)| DayCount { day, count })
        .collect();
    let repos = st
        .store
        .contributed_repos(u.id, me.id, me.is_admin)
        .await?
        .into_iter()
        .map(|(p, r, commits)| ContribRepo {
            owner: p.slug,
            name: r.name,
            visibility: r.visibility,
            commits,
        })
        .collect();
    Ok(Json(Contributions {
        from,
        to,
        total: days.iter().map(|d| d.count).sum(),
        days,
        repos,
    }))
}
