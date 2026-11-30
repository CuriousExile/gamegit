//! Merge requests: creation, tracking of pushed heads and bases, mergeability.

pub mod merge;
pub mod scoring;

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use gg_backend::{MergeOutcome, ObjectId, RefUpdate};
use gg_store::{MergeRequest, MrState, ProjectSettings, User};
use serde::Serialize;

use crate::{code::RepoCtx, error::ApiError, state::AppState};

pub const MAX_TITLE: usize = 200;
pub const MAX_DESCRIPTION: usize = 64 * 1024;
const RECONCILE_EVERY: Duration = Duration::from_secs(60);
const MAX_CACHED_MERGES: usize = 512;

/// In-memory caches of the merge-request service.
#[derive(Default)]
pub struct MrCaches {
    reconciled: Mutex<HashMap<i64, Instant>>,
    conflicts: Mutex<HashMap<(ObjectId, ObjectId), Vec<String>>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Blocker {
    NotOpen,
    SourceMissing,
    TargetMissing,
    Approvals {
        have: usize,
        need: usize,
    },
    Conflicts,
    /// The branches share no history (e.g. the target was rewritten).
    NoMergeBase,
    MethodUnavailable {
        method: String,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct Mergeability {
    pub can_merge: bool,
    pub blockers: Vec<Blocker>,
    pub conflicts: Vec<String>,
}

fn coded(code: &'static str, msg: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, code, msg)
}

pub fn branch_ref(b: &str) -> String {
    format!("refs/heads/{b}")
}

/// Current tips of all branches.
async fn branch_tips(st: &AppState, ctx: &RepoCtx) -> Result<BTreeMap<String, ObjectId>, ApiError> {
    Ok(st
        .git
        .list_refs(&ctx.dir)
        .await?
        .into_iter()
        .filter_map(|r| Some((r.name.strip_prefix("refs/heads/")?.to_string(), r.oid)))
        .collect())
}

pub async fn branch_tip(
    st: &AppState,
    ctx: &RepoCtx,
    branch: &str,
) -> Result<Option<ObjectId>, ApiError> {
    if !gg_backend::check_ref_name(&branch_ref(branch)) {
        return Ok(None);
    }
    Ok(branch_tips(st, ctx).await?.get(branch).copied())
}

pub fn validate_text(title: &str, description: &str) -> Result<(), ApiError> {
    let t = title.trim();
    if t.is_empty() || t.chars().count() > MAX_TITLE {
        return Err(ApiError::bad_request(format!(
            "title must be 1-{MAX_TITLE} characters"
        )));
    }
    if description.len() > MAX_DESCRIPTION {
        return Err(ApiError::bad_request("description is longer than 64 KiB"));
    }
    Ok(())
}

pub fn oid(s: &str) -> Result<ObjectId, ApiError> {
    s.parse()
        .map_err(|_| ApiError::internal(format!("stored object id {s:?} is invalid")))
}

/// Opens a merge request from `source` into `target`.
pub async fn create(
    st: &AppState,
    ctx: &RepoCtx,
    author: &User,
    title: &str,
    description: &str,
    source: &str,
    target: &str,
) -> Result<MergeRequest, ApiError> {
    validate_text(title, description)?;
    if source == target {
        return Err(coded("same_branch", "source and target must differ"));
    }
    let head = branch_tip(st, ctx, source)
        .await?
        .ok_or_else(|| coded("unknown_branch", format!("no branch {source:?}")))?;
    let target_tip = branch_tip(st, ctx, target)
        .await?
        .ok_or_else(|| coded("unknown_branch", format!("no branch {target:?}")))?;
    let base = st
        .git
        .merge_base(&ctx.dir, target_tip, head)
        .await?
        .ok_or_else(|| coded("no_merge_base", "the branches share no history"))?;
    if base == head {
        return Err(coded(
            "no_changes",
            format!("{target} already contains {source}"),
        ));
    }
    let mr = st
        .store
        .create_mr(
            ctx.repo.id,
            author.id,
            title.trim(),
            description,
            source,
            target,
            &head.to_string(),
            Some(&base.to_string()),
        )
        .await
        .map_err(|e| match e {
            gg_store::StoreError::Conflict(_) => ApiError::conflict(format!(
                "an open merge request from {source} into {target} exists"
            )),
            other => other.into(),
        })?;
    crate::game::refresh_mr_links(st, ctx.project.id, &mr).await?;
    st.scoring.enqueue(mr.id);
    Ok(mr)
}

/// Brings one open merge request up to date with the branch tips: new head, new base,
/// or merged by push (R4: no score) when the target already contains its head.
async fn refresh(
    st: &AppState,
    ctx: &RepoCtx,
    tips: &BTreeMap<String, ObjectId>,
    mr: &MergeRequest,
    actor: Option<i64>,
) -> Result<(), ApiError> {
    if mr.state != MrState::Open {
        return Ok(());
    }
    let head = match tips.get(&mr.source_branch) {
        Some(h) => *h,
        None => oid(&mr.head_oid)?,
    };
    let Some(&target) = tips.get(&mr.target_branch) else {
        if head.to_string() != mr.head_oid {
            st.store
                .set_mr_refs(mr.id, &head.to_string(), mr.base_oid.as_deref())
                .await?;
        }
        return Ok(());
    };
    let base = st.git.merge_base(&ctx.dir, head, target).await?;
    if base == Some(head) {
        let merged = st
            .store
            .merge_mr_tx(gg_store::MergeRecord {
                mr_id: mr.id,
                merged_by: actor,
                method: "push",
                merge_commit_oid: Some(&target.to_string()),
                score: None,
                history: &[],
                shapes: &[],
                rewards: None,
            })
            .await?;
        if merged.merged {
            tracing::info!(mr = mr.id, "merge request merged outside gamegit: no score");
        }
        return Ok(());
    }
    let (head_s, base_s) = (head.to_string(), base.map(|b| b.to_string()));
    if head_s != mr.head_oid || base_s != mr.base_oid {
        st.store
            .set_mr_refs(mr.id, &head_s, base_s.as_deref())
            .await?;
        st.scoring.enqueue(mr.id);
    }
    Ok(())
}

/// [`refresh`] for one merge request against the current branch tips.
pub async fn refresh_one(st: &AppState, ctx: &RepoCtx, mr: &MergeRequest) -> Result<(), ApiError> {
    let tips = branch_tips(st, ctx).await?;
    refresh(st, ctx, &tips, mr, None).await
}

/// Called after a push (under the repository's push lock) with the ref changes it made.
pub async fn on_push(st: &AppState, ctx: &RepoCtx, updates: &[RefUpdate], pusher: &User) {
    refresh_after_push(st, ctx, updates, pusher).await;
    crate::game::revert::on_push(st, ctx, updates).await;
    crate::game::activity::on_push(st, ctx, updates).await;
}

async fn refresh_after_push(st: &AppState, ctx: &RepoCtx, updates: &[RefUpdate], pusher: &User) {
    let mut mrs: BTreeMap<i64, MergeRequest> = BTreeMap::new();
    for u in updates {
        let Some(branch) = u.name.strip_prefix("refs/heads/") else {
            continue;
        };
        match st.store.open_mrs_for_branch(ctx.repo.id, branch).await {
            Ok(list) => mrs.extend(list.into_iter().map(|m| (m.id, m))),
            Err(e) => tracing::error!("loading merge requests after push: {e}"),
        }
    }
    if mrs.is_empty() {
        return;
    }
    let tips = match branch_tips(st, ctx).await {
        Ok(t) => t,
        Err(e) => return tracing::error!("listing branches after push: {}", e.message),
    };
    for mr in mrs.values() {
        if let Err(e) = refresh(st, ctx, &tips, mr, Some(pusher.id)).await {
            tracing::error!(
                mr = mr.id,
                "updating merge request after push: {}",
                e.message
            );
        }
    }
    st.mr_caches
        .reconciled
        .lock()
        .expect("reconcile map")
        .insert(ctx.repo.id, Instant::now());
}

/// [`on_push`] for the git transport, which knows the repository but not the project context.
pub async fn on_push_repo(
    st: &AppState,
    repo: &gg_store::Repository,
    updates: &[RefUpdate],
    pusher: &User,
) {
    let project = match st.store.project_by_id(repo.project_id).await {
        Ok(Some(p)) => p,
        Ok(None) => return,
        Err(e) => return tracing::error!("loading project after push: {e}"),
    };
    let ctx = RepoCtx {
        project,
        role: gg_store::Role::Owner,
        dir: st.repo_dir(repo.id),
        repo: repo.clone(),
    };
    on_push(st, &ctx, updates, pusher).await;
}

/// Re-checks every open merge request of the repository at most once a minute
/// (catches pushes that bypassed the server's push hook).
pub async fn reconcile(st: &AppState, ctx: &RepoCtx) -> Result<(), ApiError> {
    {
        let mut map = st.mr_caches.reconciled.lock().expect("reconcile map");
        if map
            .get(&ctx.repo.id)
            .is_some_and(|t| t.elapsed() < RECONCILE_EVERY)
        {
            return Ok(());
        }
        map.insert(ctx.repo.id, Instant::now());
    }
    let _guard = st.push_lock(ctx.repo.id).lock_owned().await;
    let tips = branch_tips(st, ctx).await?;
    for mr in st.store.open_mrs(ctx.repo.id).await? {
        refresh(st, ctx, &tips, &mr, None).await?;
    }
    Ok(())
}

/// Paths that conflict when merging `head` into `target` (cached per pair).
pub async fn conflicts(
    st: &AppState,
    ctx: &RepoCtx,
    target: ObjectId,
    head: ObjectId,
) -> Result<Vec<String>, ApiError> {
    if let Some(c) = st
        .mr_caches
        .conflicts
        .lock()
        .expect("conflict cache")
        .get(&(target, head))
    {
        return Ok(c.clone());
    }
    let paths = match st.git.merge_commits(&ctx.dir, target, head).await? {
        MergeOutcome::Clean(_) => Vec::new(),
        MergeOutcome::Conflicts(p) => p,
    };
    let mut cache = st.mr_caches.conflicts.lock().expect("conflict cache");
    if cache.len() >= MAX_CACHED_MERGES {
        cache.clear();
    }
    cache.insert((target, head), paths.clone());
    Ok(paths)
}

/// Users whose approvals count: given at the current head (R5), not by the author; sorted.
pub fn valid_approvers(mr: &MergeRequest, approvals: &[gg_store::Approval]) -> Vec<i64> {
    let mut out: Vec<i64> = approvals
        .iter()
        .filter(|a| a.head_oid == mr.head_oid && a.user_id != mr.author_id)
        .map(|a| a.user_id)
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

pub fn valid_approvals(mr: &MergeRequest, approvals: &[gg_store::Approval]) -> usize {
    valid_approvers(mr, approvals).len()
}

/// Everything that stands between this merge request and a merge with `method`.
pub async fn mergeability(
    st: &AppState,
    ctx: &RepoCtx,
    mr: &MergeRequest,
    settings: &ProjectSettings,
    method: Option<&str>,
) -> Result<Mergeability, ApiError> {
    let mut blockers = Vec::new();
    let mut conflict_paths = Vec::new();
    if mr.state != MrState::Open {
        blockers.push(Blocker::NotOpen);
    }
    let tips = branch_tips(st, ctx).await?;
    let source = tips.get(&mr.source_branch).copied();
    let target = tips.get(&mr.target_branch).copied();
    if source.is_none() {
        blockers.push(Blocker::SourceMissing);
    }
    if target.is_none() {
        blockers.push(Blocker::TargetMissing);
    }
    let have = valid_approvals(mr, &st.store.approvals(mr.id).await?);
    let need = settings.required_approvals.max(0) as usize;
    if have < need {
        blockers.push(Blocker::Approvals { have, need });
    }
    if let Some(m) = method
        && !settings.merge_methods.iter().any(|x| x == m)
    {
        blockers.push(Blocker::MethodUnavailable {
            method: m.to_string(),
        });
    }
    if mr.state == MrState::Open
        && let (Some(_), Some(t)) = (source, target)
    {
        let head = oid(&mr.head_oid)?;
        if st.git.merge_base(&ctx.dir, t, head).await?.is_none() {
            blockers.push(Blocker::NoMergeBase);
        } else {
            conflict_paths = conflicts(st, ctx, t, head).await?;
            if !conflict_paths.is_empty() {
                blockers.push(Blocker::Conflicts);
            }
        }
    }
    Ok(Mergeability {
        can_merge: blockers.is_empty(),
        blockers,
        conflicts: conflict_paths,
    })
}

/// The lines of the single ```` ```suggestion ```` block in `body` (`None` for zero or several).
pub fn parse_suggestion(body: &str) -> Option<Vec<String>> {
    let mut blocks: Vec<Vec<String>> = Vec::new();
    let mut current: Option<Vec<String>> = None;
    for line in body.split('\n') {
        let l = line.trim_end_matches('\r');
        match &mut current {
            None if l.trim() == "```suggestion" => current = Some(Vec::new()),
            Some(lines) if l.trim() == "```" => {
                blocks.push(std::mem::take(lines));
                current = None;
            }
            Some(lines) => lines.push(l.to_string()),
            None => {}
        }
    }
    if blocks.len() == 1 && current.is_none() {
        blocks.pop()
    } else {
        None
    }
}

/// Replaces lines `start..=end` (1-based) of `content` with `replacement`, keeping the file's
/// line endings (`\r\n` if it uses them) and whether it ends with a newline.
pub fn apply_lines(
    content: &[u8],
    start: usize,
    end: usize,
    replacement: &[String],
) -> Option<Vec<u8>> {
    let final_newline = content.ends_with(b"\n");
    let body = if final_newline {
        &content[..content.len() - 1]
    } else {
        content
    };
    let mut lines: Vec<Vec<u8>> = if content.is_empty() {
        Vec::new()
    } else {
        body.split(|&b| b == b'\n').map(<[u8]>::to_vec).collect()
    };
    if start == 0 || start > end || end > lines.len() {
        return None;
    }
    let crlf = lines.iter().any(|l| l.ends_with(b"\r"));
    let last_has_cr = lines.last().is_some_and(|l| l.ends_with(b"\r"));
    let touches_last = end == lines.len();
    let n = replacement.len();
    let new: Vec<Vec<u8>> = replacement
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let mut v = r.as_bytes().to_vec();
            let is_last_of_file = touches_last && i + 1 == n;
            if crlf && (!is_last_of_file || last_has_cr || final_newline) {
                v.push(b'\r');
            }
            v
        })
        .collect();
    lines.splice(start - 1..end, new);
    let mut out = lines.join(&b'\n');
    if final_newline && !lines.is_empty() {
        out.push(b'\n');
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestion_needs_exactly_one_block() {
        assert_eq!(
            parse_suggestion("a\n```suggestion\nx\r\ny\n```\n"),
            Some(vec!["x".into(), "y".into()])
        );
        assert_eq!(parse_suggestion("```suggestion\n```"), Some(vec![]));
        assert_eq!(parse_suggestion("no block"), None);
        assert_eq!(
            parse_suggestion("```suggestion\nx\n```\n```suggestion\ny\n```"),
            None
        );
        assert_eq!(parse_suggestion("```suggestion\nunterminated"), None);
        assert_eq!(parse_suggestion("```rust\nx\n```"), None);
    }

    #[test]
    fn apply_lines_keeps_endings() {
        let r = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            apply_lines(b"a\nb\nc\n", 2, 2, &r(&["B"])).unwrap(),
            b"a\nB\nc\n"
        );
        assert_eq!(
            apply_lines(b"a\nb\nc", 3, 3, &r(&["C", "D"])).unwrap(),
            b"a\nb\nC\nD"
        );
        assert_eq!(
            apply_lines(b"a\r\nb\r\n", 1, 2, &r(&["x"])).unwrap(),
            b"x\r\n"
        );
        assert_eq!(apply_lines(b"a\r\nb", 2, 2, &r(&["y"])).unwrap(), b"a\r\ny");
        assert_eq!(apply_lines(b"a\nb\n", 1, 1, &r(&[])).unwrap(), b"b\n");
        assert!(apply_lines(b"a\n", 2, 2, &r(&["x"])).is_none());
        assert!(apply_lines(b"a\n", 0, 1, &r(&["x"])).is_none());
    }
}
