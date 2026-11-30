//! Review threads, inline comments, suggestions and approvals of a merge request.

use std::collections::{BTreeSet, HashMap};

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use gg_backend::{ObjectId, RefUpdate, Signature};
use gg_store::{Comment, MergeRequest, MrState, NewComment, Role, User};
use serde::{Deserialize, Serialize};

use super::mrs::{MrDto, UserRef, Users, dto, load, mr_diff};
use crate::{
    auth::CurrentUser,
    code::{RepoCtx, repo_ctx, repo_ctx_read, validate_path},
    error::ApiError,
    mr::{self, apply_lines, branch_ref, oid, parse_suggestion},
    state::AppState,
};

pub const MAX_BODY: usize = 64 * 1024;
/// Most source lines kept as the context of an inline comment.
const MAX_CONTEXT: usize = 10;

#[derive(Serialize)]
pub struct SuggestionDto {
    lines: Vec<String>,
    applied_oid: Option<String>,
}

#[derive(Serialize)]
pub struct CommentDto {
    id: i64,
    author: Option<UserRef>,
    body: String,
    parent_id: Option<i64>,
    path: Option<String>,
    side: Option<String>,
    line: Option<i32>,
    line_start: Option<i32>,
    commit_oid: Option<String>,
    context: Option<String>,
    outdated: bool,
    resolved: bool,
    suggestion: Option<SuggestionDto>,
    created_at: DateTime<Utc>,
    edited_at: Option<DateTime<Utc>>,
    deleted: bool,
}

fn coded(status: StatusCode, code: &'static str, msg: impl Into<String>) -> ApiError {
    ApiError::new(status, code, msg)
}

/// Blob ids at paths of commits, looked up once per request.
#[derive(Default)]
struct Blobs(HashMap<(ObjectId, String), Option<ObjectId>>);

impl Blobs {
    async fn at(
        &mut self,
        st: &AppState,
        ctx: &RepoCtx,
        commit: ObjectId,
        path: &str,
    ) -> Result<Option<ObjectId>, ApiError> {
        let key = (commit, path.to_string());
        if let Some(v) = self.0.get(&key) {
            return Ok(*v);
        }
        let v = st
            .git
            .lookup_path(&ctx.dir, commit, path)
            .await?
            .map(|i| i.oid);
        self.0.insert(key, v);
        Ok(v)
    }
}

/// The comment's file differs on its side between when it was written and now.
async fn is_outdated(
    st: &AppState,
    ctx: &RepoCtx,
    mr: &MergeRequest,
    c: &Comment,
    blobs: &mut Blobs,
) -> Result<bool, ApiError> {
    let (Some(path), Some(side), Some(at)) = (&c.path, &c.side, &c.commit_oid) else {
        return Ok(false);
    };
    let now = match side.as_str() {
        "old" => match &mr.base_oid {
            Some(b) => oid(b)?,
            None => return Ok(false),
        },
        _ => oid(&mr.head_oid)?,
    };
    let then = oid(at)?;
    if then == now {
        return Ok(false);
    }
    Ok(blobs.at(st, ctx, then, path).await? != blobs.at(st, ctx, now, path).await?)
}

async fn comment_dto(
    st: &AppState,
    ctx: &RepoCtx,
    mr: &MergeRequest,
    c: Comment,
    users: &mut Users,
    blobs: &mut Blobs,
) -> Result<CommentDto, ApiError> {
    let outdated = is_outdated(st, ctx, mr, &c, blobs).await?;
    let suggestion = if c.deleted || c.path.is_none() {
        None
    } else {
        parse_suggestion(&c.body).map(|lines| SuggestionDto {
            lines,
            applied_oid: c.suggestion_applied_oid.clone(),
        })
    };
    Ok(CommentDto {
        author: users.get(st, c.author_id).await?,
        id: c.id,
        body: if c.deleted { String::new() } else { c.body },
        parent_id: c.parent_id,
        path: c.path,
        side: c.side,
        line: c.line,
        line_start: c.line_start,
        commit_oid: c.commit_oid,
        context: c.context,
        outdated,
        resolved: c.resolved,
        suggestion,
        created_at: c.created_at,
        edited_at: c.edited_at,
        deleted: c.deleted,
    })
}

async fn one_dto(
    st: &AppState,
    ctx: &RepoCtx,
    mr: &MergeRequest,
    c: Comment,
) -> Result<CommentDto, ApiError> {
    comment_dto(st, ctx, mr, c, &mut Users::default(), &mut Blobs::default()).await
}

pub async fn list(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name, number)): Path<(String, String, String)>,
) -> Result<Json<Vec<CommentDto>>, ApiError> {
    let ctx = repo_ctx_read(&st, &u, &slug, &name).await?;
    let m = load(&st, &ctx, &number).await?;
    let (mut users, mut blobs) = (Users::default(), Blobs::default());
    let mut out = Vec::new();
    for c in st.store.comments_for_mr(m.id).await? {
        out.push(comment_dto(&st, &ctx, &m, c, &mut users, &mut blobs).await?);
    }
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct NewReq {
    body: String,
    parent_id: Option<i64>,
    path: Option<String>,
    side: Option<String>,
    line: Option<i32>,
    line_start: Option<i32>,
}

fn validate_body(body: &str) -> Result<(), ApiError> {
    if body.trim().is_empty() {
        return Err(ApiError::bad_request("comment is empty"));
    }
    if body.len() > MAX_BODY {
        return Err(ApiError::bad_request("comment is longer than 64 KiB"));
    }
    Ok(())
}

/// Line numbers of `path` shown on `side` of the merge request's diff.
async fn diff_lines(
    st: &AppState,
    ctx: &RepoCtx,
    m: &MergeRequest,
    path: &str,
    side: &str,
) -> Result<BTreeSet<u32>, ApiError> {
    let diff = mr_diff(st, ctx, m).await?;
    let mut out = BTreeSet::new();
    for f in diff.files {
        let name = if side == "old" {
            f.old_path.as_deref().unwrap_or(&f.path)
        } else {
            &f.path
        };
        if name != path {
            continue;
        }
        for h in f.hunks {
            for l in h.lines {
                let n = if side == "old" { l.old } else { l.new };
                out.extend(n);
            }
        }
    }
    Ok(out)
}

pub async fn create(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name, number)): Path<(String, String, String)>,
    Json(req): Json<NewReq>,
) -> Result<(StatusCode, Json<CommentDto>), ApiError> {
    let ctx = repo_ctx(&st, &u, &slug, &name, Role::Reporter).await?;
    let m = load(&st, &ctx, &number).await?;
    validate_body(&req.body)?;
    let mut new = NewComment {
        mr_id: m.id,
        author_id: u.id,
        parent_id: req.parent_id,
        body: req.body,
        ..Default::default()
    };
    let anchored =
        req.path.is_some() || req.side.is_some() || req.line.is_some() || req.line_start.is_some();
    if req.parent_id.is_some() && anchored {
        return Err(ApiError::bad_request(
            "replies belong to their thread and carry no anchor",
        ));
    }
    if anchored {
        let (Some(path), Some(side), Some(line)) =
            (req.path.as_deref(), req.side.as_deref(), req.line)
        else {
            return Err(ApiError::bad_request(
                "an inline comment needs path, side and line",
            ));
        };
        let path = validate_path(path)?;
        if path.is_empty() || !matches!(side, "old" | "new") {
            return Err(ApiError::bad_request("side must be \"old\" or \"new\""));
        }
        let start = req.line_start.unwrap_or(line);
        if start < 1 || start > line {
            return Err(ApiError::bad_request(
                "line_start must be between 1 and line",
            ));
        }
        let shown = diff_lines(&st, &ctx, &m, path, side).await?;
        if !shown.contains(&(line as u32)) || !shown.contains(&(start as u32)) {
            return Err(ApiError::bad_request(format!(
                "{path} has no line {line} on the {side} side of this diff"
            )));
        }
        let commit = match side {
            "old" => m
                .base_oid
                .clone()
                .ok_or_else(|| ApiError::bad_request("no merge base"))?,
            _ => m.head_oid.clone(),
        };
        let context = match st.git.lookup_path(&ctx.dir, oid(&commit)?, path).await? {
            Some(item) => match crate::code::read_capped(
                st.git.as_ref(),
                &ctx.dir,
                item.oid,
                crate::textdiff::MAX_SIDE_BYTES as u64,
            )
            .await?
            {
                crate::code::Capped::TooLarge(_) => None,
                crate::code::Capped::Data(data) => {
                    let text = String::from_utf8_lossy(&data);
                    let lines: Vec<&str> = text.lines().collect();
                    let end = (line as usize).min(lines.len());
                    // The commented range (capped), or the line and the two above it.
                    let from = match req.line_start {
                        Some(s) => (s as usize).max(end.saturating_sub(MAX_CONTEXT - 1)),
                        None => end.saturating_sub(2),
                    }
                    .max(1);
                    (from <= end).then(|| lines[from - 1..end].join("\n"))
                }
            },
            None => None,
        };
        new.path = Some(path.to_string());
        new.side = Some(side.to_string());
        new.line = Some(line);
        new.line_start = req.line_start;
        new.commit_oid = Some(commit);
        new.context = context;
    }
    let c = st.store.add_comment(new).await?;
    Ok((StatusCode::CREATED, Json(one_dto(&st, &ctx, &m, c).await?)))
}

/// The comment `id` of merge request `number`, 404 if it belongs elsewhere.
async fn load_comment(
    st: &AppState,
    ctx: &RepoCtx,
    number: &str,
    id: i64,
) -> Result<(MergeRequest, Comment), ApiError> {
    let m = load(st, ctx, number).await?;
    let c = st
        .store
        .comment_in_mr(m.id, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok((m, c))
}

#[derive(Deserialize)]
pub struct EditReq {
    body: String,
}

pub async fn edit(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name, number, id)): Path<(String, String, String, i64)>,
    Json(req): Json<EditReq>,
) -> Result<Json<CommentDto>, ApiError> {
    let ctx = repo_ctx(&st, &u, &slug, &name, Role::Reporter).await?;
    let (m, c) = load_comment(&st, &ctx, &number, id).await?;
    if c.author_id != u.id {
        return Err(ApiError::forbidden("only the author can edit a comment"));
    }
    if c.deleted {
        return Err(ApiError::conflict("the comment was deleted"));
    }
    validate_body(&req.body)?;
    st.store.edit_comment(c.id, &req.body).await?;
    let c = st
        .store
        .comment_in_mr(m.id, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(one_dto(&st, &ctx, &m, c).await?))
}

pub async fn remove(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name, number, id)): Path<(String, String, String, i64)>,
) -> Result<StatusCode, ApiError> {
    let ctx = repo_ctx(&st, &u, &slug, &name, Role::Reporter).await?;
    let (_, c) = load_comment(&st, &ctx, &number, id).await?;
    if c.author_id != u.id && ctx.role < Role::Maintainer {
        return Err(ApiError::forbidden(
            "only the author or a maintainer can delete a comment",
        ));
    }
    st.store.delete_comment(c.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct ResolveReq {
    resolved: bool,
}

pub async fn resolve(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name, number, id)): Path<(String, String, String, i64)>,
    Json(req): Json<ResolveReq>,
) -> Result<Json<CommentDto>, ApiError> {
    let ctx = repo_ctx(&st, &u, &slug, &name, Role::Reporter).await?;
    let (m, c) = load_comment(&st, &ctx, &number, id).await?;
    if c.parent_id.is_some() {
        return Err(ApiError::bad_request(
            "only a thread's first comment can be resolved",
        ));
    }
    if c.author_id != u.id && m.author_id != u.id && ctx.role < Role::Maintainer {
        return Err(ApiError::forbidden(
            "only the thread starter, the MR author or a maintainer can resolve",
        ));
    }
    st.store.set_resolved(c.id, req.resolved).await?;
    let c = st
        .store
        .comment_in_mr(m.id, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(one_dto(&st, &ctx, &m, c).await?))
}

#[derive(Deserialize, Default)]
pub struct ApplyReq {
    /// The head the client saw; a different current head is a conflict.
    head_oid: Option<String>,
}

pub fn signature(u: &User) -> Signature {
    Signature {
        name: u.display_name.clone(),
        email: u.email.clone(),
        time: Utc::now().timestamp(),
        offset_minutes: 0,
    }
}

fn head_moved() -> ApiError {
    coded(
        StatusCode::CONFLICT,
        "head_moved",
        "the source branch changed; reload and try again",
    )
}

pub async fn apply(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name, number, id)): Path<(String, String, String, i64)>,
    body: Option<Json<ApplyReq>>,
) -> Result<Json<CommentDto>, ApiError> {
    let req = body.map(|b| b.0).unwrap_or_default();
    let ctx = repo_ctx(&st, &u, &slug, &name, Role::Reporter).await?;
    let (_, c) = load_comment(&st, &ctx, &number, id).await?;
    crate::api::require(ctx.role, Role::Developer)?;
    let _guard = st.push_lock(ctx.repo.id).lock_owned().await;
    // Re-read under the lock: nothing can move the source branch now except outside writers.
    let m = load(&st, &ctx, &number).await?;
    if m.state != MrState::Open {
        return Err(ApiError::conflict("the merge request is not open"));
    }
    let (Some(path), Some("new"), Some(line)) = (c.path.as_deref(), c.side.as_deref(), c.line)
    else {
        return Err(ApiError::bad_request(
            "only inline comments on the new side carry applicable suggestions",
        ));
    };
    let Some(lines) = (!c.deleted).then(|| parse_suggestion(&c.body)).flatten() else {
        return Err(coded(
            StatusCode::BAD_REQUEST,
            "no_suggestion",
            "the comment has no single suggestion block",
        ));
    };
    if c.suggestion_applied_oid.is_some() {
        return Err(coded(
            StatusCode::CONFLICT,
            "already_applied",
            "the suggestion was already applied",
        ));
    }
    if req.head_oid.as_deref().is_some_and(|h| h != m.head_oid) {
        return Err(head_moved());
    }
    let head = oid(&m.head_oid)?;
    if mr::branch_tip(&st, &ctx, &m.source_branch).await? != Some(head) {
        return Err(head_moved());
    }
    if is_outdated(&st, &ctx, &m, &c, &mut Blobs::default()).await? {
        return Err(coded(
            StatusCode::CONFLICT,
            "outdated",
            "the lines changed since the suggestion was made",
        ));
    }
    let item = st
        .git
        .lookup_path(&ctx.dir, head, path)
        .await?
        .ok_or_else(|| ApiError::conflict("the file no longer exists"))?;
    let crate::code::Capped::Data(content) = crate::code::read_capped(
        st.git.as_ref(),
        &ctx.dir,
        item.oid,
        crate::textdiff::MAX_SIDE_BYTES as u64,
    )
    .await?
    else {
        return Err(ApiError::conflict("the file is too large to edit here"));
    };
    let start = c.line_start.unwrap_or(line) as usize;
    let new_content = apply_lines(&content, start, line as usize, &lines).ok_or_else(|| {
        coded(
            StatusCode::CONFLICT,
            "outdated",
            "the suggested lines no longer exist",
        )
    })?;
    let base_tree = st.git.read_commit(&ctx.dir, head).await?.tree;
    let tree = st
        .git
        .write_file(&ctx.dir, base_tree, path, &new_content)
        .await?;
    let sig = signature(&u);
    let message = format!(
        "Apply suggestion to {path}\n\nSee merge request {}/{}!{}\n",
        ctx.project.slug, ctx.repo.name, m.number
    );
    let commit = st
        .git
        .commit_tree(&ctx.dir, tree, &[head], &sig, &sig, &message)
        .await?;
    let source = branch_ref(&m.source_branch);
    st.git
        .update_ref(&ctx.dir, &source, Some(head), commit)
        .await
        .map_err(|_| head_moved())?;
    let updates = [RefUpdate {
        name: source,
        old: Some(head),
        new: Some(commit),
    }];
    if let Err(e) = st.store.log_ref_updates(ctx.repo.id, u.id, &updates).await {
        tracing::error!("logging suggestion commit: {e}");
    }
    st.store
        .mark_suggestion_applied(c.id, &commit.to_string())
        .await?;
    mr::on_push(&st, &ctx, &updates, &u).await;
    let m = load(&st, &ctx, &number).await?;
    let c = st
        .store
        .comment_in_mr(m.id, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(one_dto(&st, &ctx, &m, c).await?))
}

#[derive(Deserialize, Default)]
pub struct ApproveReq {
    /// The head the reviewer looked at; approving fails if the MR moved since (R5).
    head_oid: Option<String>,
}

pub async fn approve(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name, number)): Path<(String, String, String)>,
    body: Option<Json<ApproveReq>>,
) -> Result<Json<MrDto>, ApiError> {
    let req = body.map(|b| b.0).unwrap_or_default();
    let ctx = repo_ctx(&st, &u, &slug, &name, Role::Developer).await?;
    let m = load(&st, &ctx, &number).await?;
    if m.author_id == u.id {
        return Err(coded(
            StatusCode::FORBIDDEN,
            "own_mr",
            "authors cannot approve their own merge request",
        ));
    }
    if m.state != MrState::Open {
        return Err(ApiError::conflict(
            "only open merge requests can be approved",
        ));
    }
    if req.head_oid.as_deref().is_some_and(|h| h != m.head_oid) {
        return Err(head_moved());
    }
    st.store.approve(m.id, u.id, &m.head_oid).await?;
    Ok(Json(dto(&st, &ctx, m, &u).await?))
}

pub async fn unapprove(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name, number)): Path<(String, String, String)>,
) -> Result<Json<MrDto>, ApiError> {
    let ctx = repo_ctx(&st, &u, &slug, &name, Role::Developer).await?;
    let m = load(&st, &ctx, &number).await?;
    st.store.unapprove(m.id, u.id).await?;
    Ok(Json(dto(&st, &ctx, m, &u).await?))
}
