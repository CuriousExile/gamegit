//! JSON REST API under `/api/v1`.

mod admin;
pub mod code;
pub mod comments;
pub mod issues;
pub mod mrs;
pub mod people;
mod profile;
mod projects;
mod purse;
pub mod repos;
mod session;
mod settings;
pub mod shop;
mod tokens;

use axum::{
    Router,
    routing::{delete, get, patch, post, put},
};
use chrono::{DateTime, Utc};
use gg_store::{Project, Role, User};
use serde::Serialize;

use crate::{error::ApiError, state::AppState};

pub fn routes() -> Router<AppState> {
    let v1 = Router::new()
        .route("/session", post(session::login).delete(session::logout))
        .route("/me", get(session::me).patch(profile::update_me))
        .route(
            "/me/avatar",
            put(profile::put_avatar).delete(profile::delete_avatar),
        )
        .route("/users/{username}/avatar", get(profile::avatar))
        .route("/avatars", get(profile::avatars))
        .route("/search", get(profile::search))
        .route("/tokens", get(tokens::list).post(tokens::create))
        .route("/tokens/{id}", delete(tokens::remove))
        .route("/projects", get(projects::list).post(projects::create))
        .route("/projects/{slug}", get(projects::show))
        .route(
            "/projects/{slug}/members",
            get(projects::members).post(projects::set_member),
        )
        .route(
            "/projects/{slug}/issues",
            get(issues::list).post(issues::create),
        )
        .route(
            "/projects/{slug}/issues/{number}",
            get(issues::show).patch(issues::update),
        )
        .route(
            "/projects/{slug}/issues/{number}/claim",
            post(issues::claim).delete(issues::unclaim),
        )
        .route(
            "/projects/{slug}/issues/{number}/bounty",
            post(issues::fund),
        )
        .route(
            "/projects/{slug}/issues/{number}/comments",
            get(issues::comments).post(issues::add_comment),
        )
        .route(
            "/projects/{slug}/issues/{number}/comments/{id}",
            patch(issues::edit_comment).delete(issues::delete_comment),
        )
        .route(
            "/projects/{slug}/labels",
            get(issues::labels).post(issues::create_label),
        )
        .route(
            "/projects/{slug}/labels/{id}",
            patch(issues::update_label).delete(issues::delete_label),
        )
        .route(
            "/projects/{slug}/milestones",
            get(issues::milestones).post(issues::create_milestone),
        )
        .route(
            "/projects/{slug}/milestones/{id}",
            patch(issues::update_milestone),
        )
        .route(
            "/projects/{slug}/repos",
            get(repos::list).post(repos::create),
        )
        .route(
            "/projects/{slug}/repos/{name}",
            get(repos::show).patch(repos::update),
        )
        .route("/repos", get(repos::all))
        .route("/owners/{name}", get(repos::owner))
        .route(
            "/projects/{slug}/repos/{name}/branches",
            get(code::branches),
        )
        .route("/projects/{slug}/repos/{name}/tree", get(code::tree))
        .route("/projects/{slug}/repos/{name}/blob", get(code::blob))
        .route("/projects/{slug}/repos/{name}/raw", get(code::raw))
        .route("/projects/{slug}/repos/{name}/commits", get(code::commits))
        .route(
            "/projects/{slug}/repos/{name}/commits/{oid}",
            get(code::commit),
        )
        .route("/projects/{slug}/repos/{name}/compare", get(code::compare))
        .route(
            "/projects/{slug}/repos/{name}/mrs",
            get(mrs::list).post(mrs::create),
        )
        .route(
            "/projects/{slug}/repos/{name}/mrs/{number}",
            get(mrs::show).patch(mrs::update),
        )
        .route(
            "/projects/{slug}/repos/{name}/mrs/{number}/diff",
            get(mrs::diff),
        )
        .route(
            "/projects/{slug}/repos/{name}/mrs/{number}/commits",
            get(mrs::commits),
        )
        .route(
            "/projects/{slug}/repos/{name}/mrs/{number}/score",
            get(mrs::score),
        )
        .route(
            "/projects/{slug}/repos/{name}/mrs/{number}/comments",
            get(comments::list).post(comments::create),
        )
        .route(
            "/projects/{slug}/repos/{name}/mrs/{number}/comments/{id}",
            patch(comments::edit).delete(comments::remove),
        )
        .route(
            "/projects/{slug}/repos/{name}/mrs/{number}/comments/{id}/resolve",
            post(comments::resolve),
        )
        .route(
            "/projects/{slug}/repos/{name}/mrs/{number}/comments/{id}/apply",
            post(comments::apply),
        )
        .route(
            "/projects/{slug}/repos/{name}/mrs/{number}/approve",
            post(comments::approve).delete(comments::unapprove),
        )
        .route(
            "/projects/{slug}/repos/{name}/mrs/{number}/merge",
            post(mrs::merge),
        )
        .route(
            "/projects/{slug}/settings",
            get(settings::show).put(settings::update),
        )
        .route(
            "/admin/users",
            get(admin::list_users).post(admin::create_user),
        )
        .route("/admin/users/{id}/manager", put(admin::set_manager))
        .route("/guilds", get(people::guilds))
        .route("/me/purse", get(purse::purse))
        .route("/users/{username}", get(people::profile))
        .route(
            "/users/{username}/contributions",
            get(people::contributions),
        )
        .route(
            "/projects/{slug}/repos/{name}/leaderboard",
            get(people::leaderboard),
        )
        .route("/shop/items", get(shop::items).post(shop::create_item))
        .route("/shop/items/{id}", patch(shop::update_item))
        .route("/shop/items/{id}/buy", post(shop::buy))
        .route("/shop/purchases", get(shop::purchases))
        .route("/shop/purchases/{id}/fulfil", post(shop::fulfil))
        .route("/shop/purchases/{id}/refund", post(shop::refund))
        .fallback(|| async { ApiError::not_found() });
    Router::new().nest("/api/v1", v1)
}

#[derive(Serialize)]
pub struct UserDto {
    pub id: i64,
    pub username: String,
    pub display_name: String,
    pub email: String,
    pub is_admin: bool,
    pub bio: String,
    /// Slug of the user's own namespace; only filled in by `GET /me`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
}

impl From<User> for UserDto {
    fn from(u: User) -> Self {
        UserDto {
            id: u.id,
            username: u.username,
            display_name: u.display_name,
            email: u.email,
            is_admin: u.is_admin,
            bio: u.bio,
            namespace: None,
        }
    }
}

#[derive(Serialize)]
pub struct ProjectDto {
    pub slug: String,
    pub name: String,
    pub description: String,
    #[serde(serialize_with = "ser_role")]
    pub role: Role,
    pub created_at: DateTime<Utc>,
    /// `team` or `user`.
    pub kind: String,
}

impl ProjectDto {
    pub fn new(p: Project, role: Role) -> Self {
        ProjectDto {
            slug: p.slug,
            name: p.name,
            description: p.description,
            role,
            created_at: p.created_at,
            kind: p.kind,
        }
    }
}

fn ser_role<S: serde::Serializer>(r: &Role, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(r.as_str())
}

/// Effective role of `user` in project `slug`. Non-members get 404 so existence is not revealed.
pub async fn project_access(
    st: &AppState,
    user: &User,
    slug: &str,
) -> Result<(Project, Role), ApiError> {
    let p = st
        .store
        .project_by_slug(slug)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let role = if user.is_admin {
        Some(Role::Owner)
    } else {
        st.store.member_role(p.id, user.id).await?
    };
    role.map(|r| (p, r)).ok_or_else(ApiError::not_found)
}

/// Effective role of `user` on repository `name` of project `slug` for reading: members
/// (Reporter or above), admins, and everyone on public repositories (as Guest).
/// Unknown or unreadable repositories are 404.
pub async fn repo_read_access(
    st: &AppState,
    user: &User,
    slug: &str,
    name: &str,
) -> Result<(Project, gg_store::Repository, Role), ApiError> {
    let p = st
        .store
        .project_by_slug(slug)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let r = st
        .store
        .repo_by_name(p.id, name)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let member = if user.is_admin {
        Some(Role::Owner)
    } else {
        st.store.member_role(p.id, user.id).await?
    };
    match member {
        Some(role) if role >= Role::Reporter || r.is_public() => Ok((p, r, role)),
        None if r.is_public() => Ok((p, r, Role::Guest)),
        // Members below Reporter (guests) know the project exists.
        Some(_) => Err(ApiError::forbidden("requires reporter role")),
        None => Err(ApiError::not_found()),
    }
}

pub fn require(role: Role, needed: Role) -> Result<(), ApiError> {
    if role >= needed {
        Ok(())
    } else {
        Err(ApiError::forbidden(format!("requires {needed} role")))
    }
}
