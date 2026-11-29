//! Code browsing: branches, trees, files, history, single commits and comparisons.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, FixedOffset, TimeZone};
use gg_backend::{CommitInfo, EntryKind, Signature};
use gg_store::Role;
use serde::{Deserialize, Serialize};

use crate::{
    auth::CurrentUser,
    code::{Capped, RepoCtx, parse_oid, read_capped, repo_ctx, resolve_rev, validate_path},
    error::ApiError,
    state::AppState,
    textdiff::{DiffSet, diff_commits, is_binary},
};

/// Larger files are not returned as text by `blob`.
pub const MAX_BLOB_TEXT: usize = 1 << 20;
/// Larger files are not served by `raw` (clone instead).
pub const MAX_RAW: u64 = 64 << 20;
const PAGE: usize = 50;
pub const MAX_COMPARE_COMMITS: usize = 250;

#[derive(Deserialize)]
pub struct RevPath {
    rev: Option<String>,
    #[serde(default)]
    path: String,
    #[serde(default)]
    page: usize,
}

#[derive(Serialize)]
pub struct BranchDto {
    name: String,
    oid: String,
    is_default: bool,
}

#[derive(Serialize)]
pub struct EntryDto {
    name: String,
    kind: &'static str,
    mode: String,
    oid: String,
}

#[derive(Serialize)]
pub struct TreeDto {
    rev_oid: String,
    path: String,
    entries: Vec<EntryDto>,
}

#[derive(Serialize)]
pub struct BlobDto {
    path: String,
    oid: String,
    size: usize,
    binary: bool,
    too_large: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
}

#[derive(Serialize, Clone)]
pub struct CommitDto {
    pub oid: String,
    pub short: String,
    pub title: String,
    pub message: String,
    pub author_name: String,
    pub author_email: String,
    pub authored_at: String,
    pub committer_name: String,
    pub committed_at: String,
    pub parents: Vec<String>,
}

fn when(s: &Signature) -> String {
    let tz = FixedOffset::east_opt(s.offset_minutes * 60)
        .unwrap_or_else(|| FixedOffset::east_opt(0).expect("utc"));
    let t: Option<DateTime<FixedOffset>> = tz.timestamp_opt(s.time, 0).single();
    t.map(|t| t.to_rfc3339()).unwrap_or_default()
}

impl From<CommitInfo> for CommitDto {
    fn from(c: CommitInfo) -> Self {
        let oid = c.id.to_string();
        CommitDto {
            short: oid[..10].to_string(),
            title: c.message.lines().next().unwrap_or("").to_string(),
            authored_at: when(&c.author),
            committed_at: when(&c.committer),
            author_name: c.author.name,
            author_email: c.author.email,
            committer_name: c.committer.name,
            parents: c.parents.iter().map(|p| p.to_string()).collect(),
            message: c.message,
            oid,
        }
    }
}

fn kind_name(k: EntryKind) -> &'static str {
    match k {
        EntryKind::Blob => "blob",
        EntryKind::Tree => "tree",
        EntryKind::Submodule => "submodule",
    }
}

pub async fn branches(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name)): Path<(String, String)>,
) -> Result<Json<Vec<BranchDto>>, ApiError> {
    let ctx = repo_ctx(&st, &u, &slug, &name, Role::Reporter).await?;
    let refs = st.git.list_refs(&ctx.dir).await?;
    Ok(Json(
        refs.into_iter()
            .filter_map(|r| {
                let n = r.name.strip_prefix("refs/heads/")?.to_string();
                Some(BranchDto {
                    is_default: n == ctx.repo.default_branch,
                    name: n,
                    oid: r.oid.to_string(),
                })
            })
            .collect(),
    ))
}

/// The object at `q.path` in revision `q.rev`, with the resolved commit.
async fn locate(
    st: &AppState,
    ctx: &RepoCtx,
    q: &RevPath,
    want: EntryKind,
) -> Result<(gg_backend::ObjectId, gg_backend::TreeItem), ApiError> {
    let path = validate_path(&q.path)?;
    let commit = resolve_rev(st, ctx, q.rev.as_deref()).await?;
    let item = st
        .git
        .lookup_path(&ctx.dir, commit, path)
        .await?
        .filter(|i| i.kind == want)
        .ok_or_else(ApiError::not_found)?;
    Ok((commit, item))
}

pub async fn tree(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name)): Path<(String, String)>,
    Query(q): Query<RevPath>,
) -> Result<Json<TreeDto>, ApiError> {
    let ctx = repo_ctx(&st, &u, &slug, &name, Role::Reporter).await?;
    let (commit, item) = locate(&st, &ctx, &q, EntryKind::Tree).await?;
    let mut entries = st.git.read_tree(&ctx.dir, item.oid).await?;
    entries.sort_by(|a, b| {
        (a.kind != EntryKind::Tree)
            .cmp(&(b.kind != EntryKind::Tree))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(Json(TreeDto {
        rev_oid: commit.to_string(),
        path: q.path,
        entries: entries
            .into_iter()
            .map(|e| EntryDto {
                name: e.name,
                kind: kind_name(e.kind),
                mode: format!("{:06o}", e.mode),
                oid: e.oid.to_string(),
            })
            .collect(),
    }))
}

pub async fn blob(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name)): Path<(String, String)>,
    Query(q): Query<RevPath>,
) -> Result<Json<BlobDto>, ApiError> {
    let ctx = repo_ctx(&st, &u, &slug, &name, Role::Reporter).await?;
    let (_, item) = locate(&st, &ctx, &q, EntryKind::Blob).await?;
    let dto = match read_capped(st.git.as_ref(), &ctx.dir, item.oid, MAX_BLOB_TEXT as u64).await? {
        Capped::TooLarge(size) => BlobDto {
            path: q.path,
            oid: item.oid.to_string(),
            size: size as usize,
            binary: false,
            too_large: true,
            text: None,
        },
        Capped::Data(data) => {
            let binary = is_binary(&data);
            BlobDto {
                path: q.path,
                oid: item.oid.to_string(),
                size: data.len(),
                binary,
                too_large: false,
                text: (!binary).then(|| String::from_utf8_lossy(&data).into_owned()),
            }
        }
    };
    Ok(Json(dto))
}

/// The file's bytes. Never rendered by the browser as a document on this origin.
pub async fn raw(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name)): Path<(String, String)>,
    Query(q): Query<RevPath>,
) -> Result<Response, ApiError> {
    let ctx = repo_ctx(&st, &u, &slug, &name, Role::Reporter).await?;
    let (_, item) = locate(&st, &ctx, &q, EntryKind::Blob).await?;
    let data = match read_capped(st.git.as_ref(), &ctx.dir, item.oid, MAX_RAW).await? {
        Capped::Data(d) => d,
        Capped::TooLarge(_) => {
            return Err(ApiError::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                "too_large",
                "this file is too large to download here; clone the repository instead",
            ));
        }
    };
    let binary = is_binary(&data);
    let file = q.path.rsplit('/').next().unwrap_or("file");
    let safe: String = file
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut res = data.into_response();
    let h = res.headers_mut();
    if binary {
        h.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/octet-stream"),
        );
        if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{safe}\"")) {
            h.insert(header::CONTENT_DISPOSITION, v);
        }
    } else {
        h.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/plain; charset=utf-8"),
        );
    }
    h.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("sandbox; default-src 'none'"),
    );
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-cache"),
    );
    Ok(res)
}

#[derive(Serialize)]
pub struct LogDto {
    commits: Vec<CommitDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_page: Option<usize>,
}

pub async fn commits(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name)): Path<(String, String)>,
    Query(q): Query<RevPath>,
) -> Result<Json<LogDto>, ApiError> {
    let ctx = repo_ctx(&st, &u, &slug, &name, Role::Reporter).await?;
    let path = validate_path(&q.path)?;
    let commit = resolve_rev(&st, &ctx, q.rev.as_deref()).await?;
    let skip = q.page.saturating_mul(PAGE);
    let mut log = st
        .git
        .log(
            &ctx.dir,
            commit,
            None,
            Some(path).filter(|p| !p.is_empty()),
            skip,
            PAGE + 1,
        )
        .await?;
    let more = log.len() > PAGE;
    log.truncate(PAGE);
    Ok(Json(LogDto {
        commits: log.into_iter().map(CommitDto::from).collect(),
        next_page: more.then_some(q.page + 1),
    }))
}

#[derive(Serialize)]
pub struct CommitDetail {
    commit: CommitDto,
    diff: DiffSet,
}

pub async fn commit(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name, oid)): Path<(String, String, String)>,
) -> Result<Json<CommitDetail>, ApiError> {
    let ctx = repo_ctx(&st, &u, &slug, &name, Role::Reporter).await?;
    let id = parse_oid(&oid)?;
    let c = st.git.read_commit(&ctx.dir, id).await?;
    let diff = diff_commits(st.git.as_ref(), &ctx.dir, c.parents.first().copied(), id).await?;
    Ok(Json(CommitDetail {
        commit: c.into(),
        diff,
    }))
}

#[derive(Deserialize)]
pub struct CompareQ {
    base: String,
    head: String,
}

#[derive(Serialize)]
pub struct CompareDto {
    base_oid: String,
    head_oid: String,
    merge_base: Option<String>,
    commits: Vec<CommitDto>,
    diff: DiffSet,
}

pub async fn compare(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name)): Path<(String, String)>,
    Query(q): Query<CompareQ>,
) -> Result<Json<CompareDto>, ApiError> {
    let ctx = repo_ctx(&st, &u, &slug, &name, Role::Reporter).await?;
    let base = resolve_rev(&st, &ctx, Some(&q.base)).await?;
    let head = resolve_rev(&st, &ctx, Some(&q.head)).await?;
    let mb = st.git.merge_base(&ctx.dir, base, head).await?;
    let commits = st
        .git
        .log(&ctx.dir, head, mb, None, 0, MAX_COMPARE_COMMITS)
        .await?;
    let diff = diff_commits(st.git.as_ref(), &ctx.dir, Some(mb.unwrap_or(base)), head).await?;
    Ok(Json(CompareDto {
        base_oid: base.to_string(),
        head_oid: head.to_string(),
        merge_base: mb.map(|m| m.to_string()),
        commits: commits.into_iter().map(CommitDto::from).collect(),
        diff,
    }))
}
