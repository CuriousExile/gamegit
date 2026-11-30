use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use gg_store::{Project, Repository, Role};
use serde::{Deserialize, Serialize};

use super::{mrs::UserRef, project_access, repo_read_access, require};
use crate::{auth::CurrentUser, error::ApiError, slug, state::AppState};

#[derive(Serialize)]
pub struct RepoDto {
    /// Owner slug: a username (personal namespace) or a team slug.
    owner: String,
    owner_kind: String,
    name: String,
    visibility: String,
    description: String,
    default_branch: String,
    clone_url: String,
    created_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Serialize)]
pub struct RefDto {
    name: String,
    oid: String,
}

#[derive(Serialize)]
pub struct RepoDetail {
    #[serde(flatten)]
    repo: RepoDto,
    refs: Vec<RefDto>,
}

pub fn dto(st: &AppState, project: &Project, r: Repository) -> RepoDto {
    RepoDto {
        clone_url: format!("{}/{}/{}.git", st.config.public_url, project.slug, r.name),
        owner: project.slug.clone(),
        owner_kind: project.kind.clone(),
        visibility: r.visibility,
        description: r.description,
        name: r.name,
        default_branch: r.default_branch,
        created_at: r.created_at,
    }
}

pub async fn list(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(slug): Path<String>,
) -> Result<Json<Vec<RepoDto>>, ApiError> {
    let (p, _) = project_access(&st, &u, &slug).await?;
    Ok(Json(
        st.store
            .repos_for_project(p.id)
            .await?
            .into_iter()
            .map(|r| dto(&st, &p, r))
            .collect(),
    ))
}

#[derive(Deserialize)]
pub struct CreateReq {
    name: String,
    #[serde(default = "private")]
    visibility: String,
    #[serde(default)]
    description: String,
}

fn private() -> String {
    "private".into()
}

fn check_meta(visibility: &str, description: &str) -> Result<(), ApiError> {
    if !matches!(visibility, "private" | "public") {
        return Err(ApiError::bad_request(
            "visibility must be private or public",
        ));
    }
    if description.chars().count() > 300 {
        return Err(ApiError::bad_request(
            "description must be at most 300 characters",
        ));
    }
    Ok(())
}

pub async fn create(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(slug): Path<String>,
    Json(req): Json<CreateReq>,
) -> Result<(StatusCode, Json<RepoDto>), ApiError> {
    slug::validate(&req.name)?;
    let description = req.description.trim();
    check_meta(&req.visibility, description)?;
    let (p, role) = project_access(&st, &u, &slug).await?;
    require(role, Role::Maintainer)?;
    let r = st
        .store
        .create_repo_with(p.id, &req.name, &req.visibility, description)
        .await?;
    if let Err(e) = st
        .git
        .init_bare(&st.repo_dir(r.id), &r.default_branch)
        .await
    {
        // Never leave a database row without its repository (or adopt a stale directory).
        st.store.delete_repo(r.id).await?;
        return Err(e.into());
    }
    Ok((StatusCode::CREATED, Json(dto(&st, &p, r))))
}

pub async fn show(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name)): Path<(String, String)>,
) -> Result<Json<RepoDetail>, ApiError> {
    let (p, r, _) = repo_read_access(&st, &u, &slug, &name).await?;
    let refs = st.git.list_refs(&st.repo_dir(r.id)).await?;
    Ok(Json(RepoDetail {
        repo: dto(&st, &p, r),
        refs: refs
            .into_iter()
            .map(|r| RefDto {
                name: r.name,
                oid: r.oid.to_string(),
            })
            .collect(),
    }))
}

#[derive(Deserialize)]
pub struct UpdateReq {
    visibility: Option<String>,
    description: Option<String>,
}

/// Changes visibility and description (Maintainer).
pub async fn update(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name)): Path<(String, String)>,
    Json(req): Json<UpdateReq>,
) -> Result<Json<RepoDto>, ApiError> {
    let (p, role) = project_access(&st, &u, &slug).await?;
    let r = st
        .store
        .repo_by_name(p.id, &name)
        .await?
        .ok_or_else(ApiError::not_found)?;
    require(role, Role::Maintainer)?;
    let visibility = req.visibility.unwrap_or_else(|| r.visibility.clone());
    let description = req
        .description
        .map(|d| d.trim().to_string())
        .unwrap_or_else(|| r.description.clone());
    check_meta(&visibility, &description)?;
    st.store
        .set_repo_meta(r.id, &visibility, &description)
        .await?;
    Ok(Json(dto(
        &st,
        &p,
        Repository {
            visibility,
            description,
            ..r
        },
    )))
}

#[derive(Deserialize)]
pub struct AllQuery {
    /// `member`: only repositories of projects I belong to; otherwise everything readable.
    scope: Option<String>,
}

/// Every repository the caller may read, ordered by owner then name.
pub async fn all(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Query(q): Query<AllQuery>,
) -> Result<Json<Vec<RepoDto>>, ApiError> {
    let member_only = q.scope.as_deref() == Some("member");
    let rows = st
        .store
        .readable_repos(u.id, u.is_admin && !member_only, None)
        .await?;
    let mut out = Vec::new();
    for (p, r) in rows {
        if member_only && st.store.member_role(p.id, u.id).await?.is_none() {
            continue;
        }
        out.push(dto(&st, &p, r));
    }
    Ok(Json(out))
}

#[derive(Serialize)]
pub struct OwnerDto {
    kind: String,
    slug: String,
    name: String,
    description: String,
    /// The person, for personal namespaces.
    user: Option<UserRef>,
    /// My role here, if I am a member.
    #[serde(serialize_with = "ser_opt_role")]
    role: Option<Role>,
    repos: Vec<RepoDto>,
}

fn ser_opt_role<S: serde::Serializer>(r: &Option<Role>, s: S) -> Result<S::Ok, S::Error> {
    match r {
        Some(r) => s.serialize_str(r.as_str()),
        None => s.serialize_none(),
    }
}

/// A user's namespace or a team, with the repositories the caller may read.
pub async fn owner(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(name): Path<String>,
) -> Result<Json<OwnerDto>, ApiError> {
    let p = st
        .store
        .project_by_slug(&name.to_lowercase())
        .await?
        .ok_or_else(ApiError::not_found)?;
    let user = match p.owner_user_id {
        Some(id) => st.store.user_by_id(id).await?.map(|x| UserRef::from(&x)),
        None => None,
    };
    let role = if u.is_admin {
        Some(Role::Owner)
    } else {
        st.store.member_role(p.id, u.id).await?
    };
    let repos = st
        .store
        .readable_repos(u.id, u.is_admin, Some(p.id))
        .await?
        .into_iter()
        .map(|(p, r)| dto(&st, &p, r))
        .collect();
    Ok(Json(OwnerDto {
        kind: p.kind.clone(),
        slug: p.slug.clone(),
        name: user
            .as_ref()
            .map_or(p.name.clone(), |x| x.display_name.clone()),
        description: p.description,
        user,
        role,
        repos,
    }))
}
