//! Editing one's own profile, avatars, and the global search (M6).

use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};

use super::{UserDto, mrs::UserRef, repos::RepoDto};
use crate::{auth::CurrentUser, error::ApiError, state::AppState};

/// Largest accepted avatar.
pub const MAX_AVATAR: usize = 512 * 1024;

#[derive(Deserialize)]
pub struct ProfileReq {
    display_name: Option<String>,
    bio: Option<String>,
}

pub async fn update_me(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Json(req): Json<ProfileReq>,
) -> Result<Json<UserDto>, ApiError> {
    let name = req
        .display_name
        .map(|n| n.trim().to_string())
        .unwrap_or_else(|| u.display_name.clone());
    if name.is_empty() || name.chars().count() > 100 {
        return Err(ApiError::bad_request(
            "display name must be 1-100 characters",
        ));
    }
    let bio = req
        .bio
        .map(|b| b.trim().to_string())
        .unwrap_or_else(|| u.bio.clone());
    if bio.chars().count() > 500 {
        return Err(ApiError::bad_request("bio must be at most 500 characters"));
    }
    Ok(Json(
        st.store.update_profile(u.id, &name, &bio).await?.into(),
    ))
}

/// The image type from the file's first bytes (the declared content type is ignored).
pub fn sniff_image(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

pub async fn put_avatar(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    body: Bytes,
) -> Result<StatusCode, ApiError> {
    if body.len() > MAX_AVATAR {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "too_large",
            "the picture must be at most 512 KiB",
        ));
    }
    let Some(ctype) = sniff_image(&body) else {
        return Err(ApiError::bad_request(
            "use a PNG, JPEG, GIF or WebP picture",
        ));
    };
    st.store.set_avatar(u.id, ctype, &body).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn delete_avatar(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
) -> Result<StatusCode, ApiError> {
    st.store.delete_avatar(u.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn avatar(
    State(st): State<AppState>,
    CurrentUser(_): CurrentUser,
    Path(username): Path<String>,
) -> Result<Response, ApiError> {
    let u = st
        .store
        .user_by_username(&username)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let a = st
        .store
        .avatar(u.id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let mut r = a.bytes.into_response();
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&a.content_type).map_err(ApiError::internal)?,
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=86400"),
    );
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'"),
    );
    Ok(r)
}

#[derive(Serialize)]
pub struct AvatarVersion {
    username: String,
    /// Changes whenever the picture changes (use as a cache-busting query value).
    version: i64,
}

pub async fn avatars(
    State(st): State<AppState>,
    CurrentUser(_): CurrentUser,
) -> Result<Json<Vec<AvatarVersion>>, ApiError> {
    Ok(Json(
        st.store
            .avatar_versions()
            .await?
            .into_iter()
            .map(|(username, t)| AvatarVersion {
                username,
                version: t.timestamp_millis(),
            })
            .collect(),
    ))
}

#[derive(Deserialize)]
pub struct SearchQ {
    q: String,
}

#[derive(Serialize)]
pub struct OwnerHit {
    slug: String,
    name: String,
}

#[derive(Serialize)]
pub struct QuestHitDto {
    project: String,
    number: i64,
    title: String,
    state: String,
}

#[derive(Serialize)]
pub struct MrHitDto {
    owner: String,
    repo: String,
    number: i64,
    title: String,
    state: String,
}

#[derive(Serialize)]
pub struct SearchResult {
    users: Vec<UserRef>,
    owners: Vec<OwnerHit>,
    repos: Vec<RepoDto>,
    quests: Vec<QuestHitDto>,
    mrs: Vec<MrHitDto>,
}

/// Results per kind.
const HITS: i64 = 8;

/// Users, teams, readable repositories, quests in my projects and readable merge requests.
pub async fn search(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Query(q): Query<SearchQ>,
) -> Result<Json<SearchResult>, ApiError> {
    let q = q.q.trim();
    if q.is_empty() || q.chars().count() > 100 {
        return Err(ApiError::bad_request("search for 1-100 characters"));
    }
    Ok(Json(SearchResult {
        users: st
            .store
            .search_users(q, HITS)
            .await?
            .iter()
            .map(UserRef::from)
            .collect(),
        owners: st
            .store
            .search_teams(q, HITS)
            .await?
            .into_iter()
            .map(|p| OwnerHit {
                slug: p.slug,
                name: p.name,
            })
            .collect(),
        repos: st
            .store
            .search_repos(u.id, u.is_admin, q, HITS as usize)
            .await?
            .into_iter()
            .map(|(p, r)| super::repos::dto(&st, &p, r))
            .collect(),
        quests: st
            .store
            .search_quests(u.id, u.is_admin, q, HITS)
            .await?
            .into_iter()
            .map(|h| QuestHitDto {
                project: h.project,
                number: h.number,
                title: h.title,
                state: h.state,
            })
            .collect(),
        mrs: st
            .store
            .search_mrs(u.id, u.is_admin, q, HITS)
            .await?
            .into_iter()
            .map(|h| MrHitDto {
                owner: h.owner,
                repo: h.repo,
                number: h.number,
                title: h.title,
                state: h.state,
            })
            .collect(),
    }))
}

#[cfg(test)]
mod tests {
    #[test]
    fn sniffs_images() {
        assert_eq!(
            super::sniff_image(b"\x89PNG\r\n\x1a\nrest"),
            Some("image/png")
        );
        assert_eq!(super::sniff_image(b"GIF89a.."), Some("image/gif"));
        assert_eq!(
            super::sniff_image(b"RIFF\0\0\0\0WEBPVP8 "),
            Some("image/webp")
        );
        assert_eq!(
            super::sniff_image(&[0xFF, 0xD8, 0xFF, 0xE0]),
            Some("image/jpeg")
        );
        assert_eq!(super::sniff_image(b"<svg"), None);
    }
}
