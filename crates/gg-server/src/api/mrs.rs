//! Merge request endpoints.

use std::collections::HashMap;

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use gg_store::{MergeRequest, MrState, Role, User};
use serde::{Deserialize, Serialize};

use super::code::{CommitDto, MAX_COMPARE_COMMITS};
use crate::{
    auth::CurrentUser,
    code::{RepoCtx, repo_ctx, repo_ctx_read},
    error::ApiError,
    mr::{self, Mergeability, oid},
    state::AppState,
    textdiff::{DiffSet, diff_commits},
};

const PAGE: i64 = 50;

#[derive(Serialize, Clone)]
pub struct UserRef {
    pub id: i64,
    pub username: String,
    pub display_name: String,
}

impl From<&User> for UserRef {
    fn from(u: &User) -> Self {
        UserRef {
            id: u.id,
            username: u.username.clone(),
            display_name: u.display_name.clone(),
        }
    }
}

/// Looks users up once per request.
#[derive(Default)]
pub struct Users(HashMap<i64, Option<UserRef>>);

impl Users {
    pub async fn get(&mut self, st: &AppState, id: i64) -> Result<Option<UserRef>, ApiError> {
        if let std::collections::hash_map::Entry::Vacant(e) = self.0.entry(id) {
            let u = st.store.user_by_id(id).await?;
            e.insert(u.as_ref().map(UserRef::from));
        }
        Ok(self.0[&id].clone())
    }
}

#[derive(Serialize)]
pub struct ApprovalDto {
    user: Option<UserRef>,
    head_oid: String,
    stale: bool,
    created_at: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct MrSummary {
    number: i64,
    title: String,
    author: Option<UserRef>,
    source_branch: String,
    target_branch: String,
    state: MrState,
    merge_method: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct MrDto {
    number: i64,
    title: String,
    description: String,
    author: Option<UserRef>,
    source_branch: String,
    target_branch: String,
    head_oid: String,
    base_oid: Option<String>,
    state: MrState,
    merge_method: Option<String>,
    merged_by: Option<UserRef>,
    merged_at: Option<DateTime<Utc>>,
    merge_commit_oid: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    source_missing: bool,
    mergeability: Mergeability,
    approvals: Vec<ApprovalDto>,
    /// Quests this merge request closes (R1) and whether merging resolves them (R2).
    quests: Vec<QuestRef>,
    /// What the merge granted (merged merge requests only).
    rewards: Option<RewardsDto>,
    /// Numbers of the merge requests this one reverted (they earn no XP, R6).
    reverts: Vec<i64>,
    /// What the viewer may do here.
    can: Abilities,
}

#[derive(Serialize, Default)]
pub struct RewardsDto {
    xp: Vec<XpGrant>,
    payouts: Vec<PayoutDto>,
    /// Set when a later revert took these rewards back (R5).
    reverted: Option<RevertedDto>,
}

#[derive(Serialize)]
pub struct RevertedDto {
    by_mr: Option<i64>,
    commit: Option<String>,
}

#[derive(Serialize)]
pub struct XpGrant {
    user: Option<UserRef>,
    xp_milli: i64,
}

#[derive(Serialize)]
pub struct PayoutDto {
    issue_number: i64,
    legs: Vec<GoldLeg>,
}

#[derive(Serialize)]
pub struct GoldLeg {
    user: Option<UserRef>,
    gold: i64,
}

async fn xp_dto(
    st: &AppState,
    xp: &[(i64, i64)],
    users: &mut Users,
) -> Result<Vec<XpGrant>, ApiError> {
    let mut out = Vec::new();
    for &(u, x) in xp {
        out.push(XpGrant {
            user: users.get(st, u).await?,
            xp_milli: x,
        });
    }
    Ok(out)
}

async fn payouts_dto(
    st: &AppState,
    payouts: &[gg_store::Payout],
    users: &mut Users,
) -> Result<Vec<PayoutDto>, ApiError> {
    let mut out = Vec::new();
    for p in payouts {
        let mut legs = Vec::new();
        for &(u, g) in &p.legs {
            legs.push(GoldLeg {
                user: users.get(st, u).await?,
                gold: g,
            });
        }
        out.push(PayoutDto {
            issue_number: p.issue_number,
            legs,
        });
    }
    Ok(out)
}

async fn rewards_dto(
    st: &AppState,
    mr: &MergeRequest,
    users: &mut Users,
) -> Result<RewardsDto, ApiError> {
    let xp = st.store.xp_for_mr(mr.id).await?;
    let mut payouts: Vec<gg_store::Payout> = Vec::new();
    for (n, u, g) in st.store.payouts_for_mr(mr.id).await? {
        match payouts.last_mut() {
            Some(p) if p.issue_number == n => p.legs.push((u, g)),
            _ => payouts.push(gg_store::Payout {
                issue_number: n,
                legs: vec![(u, g)],
            }),
        }
    }
    let reverted = match st.store.reversal_of(mr.id).await? {
        Some((by, commit)) => Some(RevertedDto {
            by_mr: match by {
                Some(id) => st.store.mr_by_id(id).await?.map(|m| m.number),
                None => None,
            },
            commit,
        }),
        None => None,
    };
    Ok(RewardsDto {
        xp: xp_dto(st, &xp, users).await?,
        payouts: payouts_dto(st, &payouts, users).await?,
        reverted,
    })
}

#[derive(Serialize)]
pub struct QuestRef {
    number: i64,
    title: String,
    state: gg_store::IssueState,
    bounty: i64,
    assignee: Option<UserRef>,
    eligible: bool,
    reason: Option<&'static str>,
    /// This merge request resolved the quest.
    resolved_here: bool,
}

#[derive(Serialize)]
pub struct Abilities {
    edit: bool,
    approve: bool,
    merge: bool,
    comment: bool,
}

pub fn parse_number(n: &str) -> Result<i64, ApiError> {
    n.parse::<i64>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| ApiError::bad_request("merge request numbers are positive integers"))
}

/// The merge request `number` of the repository in `ctx` (404 otherwise).
pub async fn load(st: &AppState, ctx: &RepoCtx, number: &str) -> Result<MergeRequest, ApiError> {
    st.store
        .mr_by_number(ctx.repo.id, parse_number(number)?)
        .await?
        .ok_or_else(ApiError::not_found)
}

pub fn may_edit(user: &User, ctx: &RepoCtx, mr: &MergeRequest) -> bool {
    (mr.author_id == user.id && ctx.role >= Role::Developer) || ctx.role >= Role::Maintainer
}

pub async fn dto(
    st: &AppState,
    ctx: &RepoCtx,
    mr: MergeRequest,
    viewer: &User,
) -> Result<MrDto, ApiError> {
    let settings = st.store.project_settings(ctx.project.id).await?;
    let mergeability = mr::mergeability(st, ctx, &mr, &settings, None).await?;
    let source_missing = mergeability.blockers.contains(&mr::Blocker::SourceMissing);
    let mut users = Users::default();
    let mut approvals = Vec::new();
    for a in st.store.approvals(mr.id).await? {
        approvals.push(ApprovalDto {
            user: users.get(st, a.user_id).await?,
            stale: a.head_oid != mr.head_oid,
            head_oid: a.head_oid,
            created_at: a.created_at,
        });
    }
    let mut quests = Vec::new();
    // Quests are member-only (D5): guests on public repositories do not see them.
    let linked = if ctx.role >= Role::Reporter {
        st.store.links_for_mr(mr.id).await?
    } else {
        Vec::new()
    };
    for q in linked {
        let funders: Vec<i64> = st
            .store
            .funders(q.id)
            .await?
            .into_iter()
            .map(|(u, _)| u)
            .collect();
        let reason = crate::game::quest_ineligibility(&q, mr.author_id, &funders);
        quests.push(QuestRef {
            assignee: match q.assignee_id {
                Some(a) => users.get(st, a).await?,
                None => None,
            },
            number: q.number,
            title: q.title,
            state: q.state,
            bounty: q.bounty,
            resolved_here: q.closed_by_mr_id == Some(mr.id),
            eligible: reason.is_none(),
            reason,
        });
    }
    let rewards = if mr.state == MrState::Merged {
        Some(rewards_dto(st, &mr, &mut users).await?)
    } else {
        None
    };
    let mut reverts = Vec::new();
    for id in st.store.reversed_by(mr.id).await? {
        if let Some(m) = st.store.mr_by_id(id).await? {
            reverts.push(m.number);
        }
    }
    let open = mr.state == MrState::Open;
    Ok(MrDto {
        quests,
        rewards,
        reverts,
        can: Abilities {
            edit: may_edit(viewer, ctx, &mr),
            approve: open && ctx.role >= Role::Developer && mr.author_id != viewer.id,
            merge: open && ctx.role >= Role::Developer,
            comment: ctx.role >= Role::Reporter,
        },
        author: users.get(st, mr.author_id).await?,
        merged_by: match mr.merged_by {
            Some(id) => users.get(st, id).await?,
            None => None,
        },
        number: mr.number,
        title: mr.title,
        description: mr.description,
        source_branch: mr.source_branch,
        target_branch: mr.target_branch,
        head_oid: mr.head_oid,
        base_oid: mr.base_oid,
        state: mr.state,
        merge_method: mr.merge_method,
        merged_at: mr.merged_at,
        merge_commit_oid: mr.merge_commit_oid,
        created_at: mr.created_at,
        updated_at: mr.updated_at,
        source_missing,
        mergeability,
        approvals,
    })
}

#[derive(Deserialize)]
pub struct ListQ {
    state: Option<String>,
    #[serde(default)]
    page: i64,
}

pub async fn list(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name)): Path<(String, String)>,
    Query(q): Query<ListQ>,
) -> Result<Json<Vec<MrSummary>>, ApiError> {
    let ctx = repo_ctx_read(&st, &u, &slug, &name).await?;
    // Re-checking branches can queue scoring work: members only.
    if ctx.role >= Role::Reporter {
        mr::reconcile(&st, &ctx).await?;
    }
    let state = match q.state.as_deref().unwrap_or("open") {
        "open" => Some(MrState::Open),
        "closed" => Some(MrState::Closed),
        "merged" => Some(MrState::Merged),
        "all" => None,
        other => return Err(ApiError::bad_request(format!("unknown state {other:?}"))),
    };
    let rows = st
        .store
        .list_mrs(ctx.repo.id, state, PAGE, q.page.max(0).saturating_mul(PAGE))
        .await?;
    let mut users = Users::default();
    let mut out = Vec::with_capacity(rows.len());
    for m in rows {
        out.push(MrSummary {
            author: users.get(&st, m.author_id).await?,
            number: m.number,
            title: m.title,
            source_branch: m.source_branch,
            target_branch: m.target_branch,
            state: m.state,
            merge_method: m.merge_method,
            created_at: m.created_at,
            updated_at: m.updated_at,
        });
    }
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct CreateReq {
    title: String,
    #[serde(default)]
    description: String,
    source_branch: String,
    target_branch: String,
}

pub async fn create(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name)): Path<(String, String)>,
    Json(req): Json<CreateReq>,
) -> Result<(StatusCode, Json<MrDto>), ApiError> {
    let ctx = repo_ctx(&st, &u, &slug, &name, Role::Developer).await?;
    let m = mr::create(
        &st,
        &ctx,
        &u,
        &req.title,
        &req.description,
        &req.source_branch,
        &req.target_branch,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(dto(&st, &ctx, m, &u).await?)))
}

pub async fn show(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name, number)): Path<(String, String, String)>,
) -> Result<Json<MrDto>, ApiError> {
    let ctx = repo_ctx_read(&st, &u, &slug, &name).await?;
    // Re-checking branches can queue scoring work: members only.
    if ctx.role >= Role::Reporter {
        mr::reconcile(&st, &ctx).await?;
    }
    let m = load(&st, &ctx, &number).await?;
    Ok(Json(dto(&st, &ctx, m, &u).await?))
}

#[derive(Deserialize)]
pub struct PatchReq {
    title: Option<String>,
    description: Option<String>,
    state: Option<String>,
}

pub async fn update(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name, number)): Path<(String, String, String)>,
    Json(req): Json<PatchReq>,
) -> Result<Json<MrDto>, ApiError> {
    let ctx = repo_ctx(&st, &u, &slug, &name, Role::Reporter).await?;
    let m = load(&st, &ctx, &number).await?;
    if !may_edit(&u, &ctx, &m) {
        return Err(ApiError::forbidden(
            "only the author or a maintainer can change this merge request",
        ));
    }
    if req.title.is_some() || req.description.is_some() {
        let title = req.title.as_deref().unwrap_or(&m.title);
        let description = req.description.as_deref().unwrap_or(&m.description);
        mr::validate_text(title, description)?;
        st.store
            .update_mr_text(m.id, title.trim(), description)
            .await?;
        if let Some(fresh) = st.store.mr_by_id(m.id).await? {
            crate::game::refresh_mr_links(&st, ctx.project.id, &fresh).await?;
        }
    }
    match req.state.as_deref() {
        None => {}
        Some("closed") => {
            if !st
                .store
                .set_mr_state(m.id, MrState::Open, MrState::Closed)
                .await?
                && m.state != MrState::Closed
            {
                return Err(ApiError::conflict("only open merge requests can be closed"));
            }
        }
        Some("open") if m.state == MrState::Closed => {
            if mr::branch_tip(&st, &ctx, &m.source_branch).await?.is_none()
                || mr::branch_tip(&st, &ctx, &m.target_branch).await?.is_none()
            {
                return Err(ApiError::conflict("both branches must exist to reopen"));
            }
            match st
                .store
                .set_mr_state(m.id, MrState::Closed, MrState::Open)
                .await
            {
                Ok(_) => {}
                Err(gg_store::StoreError::Conflict(_)) => {
                    return Err(ApiError::conflict(
                        "another open merge request exists for these branches",
                    ));
                }
                Err(e) => return Err(e.into()),
            }
            let _guard = st.push_lock(ctx.repo.id).lock_owned().await;
            if let Some(fresh) = st.store.mr_by_id(m.id).await? {
                mr::refresh_one(&st, &ctx, &fresh).await?;
            }
        }
        Some("open") if m.state == MrState::Open => {}
        Some(other) => return Err(ApiError::bad_request(format!("cannot set state {other:?}"))),
    }
    let m = st
        .store
        .mr_by_id(m.id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(dto(&st, &ctx, m, &u).await?))
}

/// `base..head` of the merge request.
pub async fn mr_diff(st: &AppState, ctx: &RepoCtx, m: &MergeRequest) -> Result<DiffSet, ApiError> {
    let head = oid(&m.head_oid)?;
    let base = m.base_oid.as_deref().map(oid).transpose()?;
    Ok(diff_commits(st.git.as_ref(), &ctx.dir, base, head).await?)
}

pub async fn diff(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name, number)): Path<(String, String, String)>,
) -> Result<Json<DiffSet>, ApiError> {
    let ctx = repo_ctx_read(&st, &u, &slug, &name).await?;
    let m = load(&st, &ctx, &number).await?;
    Ok(Json(mr_diff(&st, &ctx, &m).await?))
}

pub async fn commits(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name, number)): Path<(String, String, String)>,
) -> Result<Json<Vec<CommitDto>>, ApiError> {
    let ctx = repo_ctx_read(&st, &u, &slug, &name).await?;
    let m = load(&st, &ctx, &number).await?;
    let base = m.base_oid.as_deref().map(oid).transpose()?;
    let log = st
        .git
        .log(
            &ctx.dir,
            oid(&m.head_oid)?,
            base,
            None,
            0,
            MAX_COMPARE_COMMITS,
        )
        .await?;
    Ok(Json(log.into_iter().map(CommitDto::from).collect()))
}

#[derive(Serialize)]
pub struct ScoreDto {
    /// `pending`, `ready`, `failed`, `too_large`, or `none` (merged outside Gamegit).
    status: String,
    scorer_version: Option<i32>,
    base_oid: Option<String>,
    head_oid: Option<String>,
    is_final: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    total_milli: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    points: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    report: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

impl From<gg_store::ScoreRow> for ScoreDto {
    fn from(r: gg_store::ScoreRow) -> Self {
        ScoreDto {
            points: r.total_milli.map(|t| t.saturating_add(500) / 1000),
            status: r.status,
            scorer_version: Some(r.scorer_version),
            base_oid: Some(r.base_oid),
            head_oid: Some(r.head_oid),
            is_final: r.is_final,
            total_milli: r.total_milli,
            report: r.report,
            error: r.error,
        }
    }
}

/// The merge request's score: final once merged, otherwise the preview for the current head.
/// The merge request's current score. Only `may_start` callers (members) queue a scoring job
/// when none is stored or a pending one died; guests on public repositories just read.
pub async fn current_score(
    st: &AppState,
    m: &MergeRequest,
    may_start: bool,
) -> Result<ScoreDto, ApiError> {
    let none = |status: &str| ScoreDto {
        status: status.into(),
        scorer_version: Some(gg_score::SCORER_VERSION as i32),
        base_oid: m.base_oid.clone(),
        head_oid: Some(m.head_oid.clone()),
        is_final: m.state == MrState::Merged,
        total_milli: None,
        points: None,
        report: None,
        error: None,
    };
    match m.state {
        MrState::Merged => Ok(match st.store.final_score(m.id).await? {
            Some(r) => r.into(),
            None => none("none"),
        }),
        MrState::Closed => Ok(st
            .store
            .latest_score(m.id)
            .await?
            .map(Into::into)
            .unwrap_or_else(|| none("none"))),
        MrState::Open => {
            let Some(base) = m.base_oid.as_deref() else {
                return Ok(none("none"));
            };
            match st
                .store
                .score_for(m.id, base, &m.head_oid, gg_score::SCORER_VERSION as i32)
                .await?
            {
                Some(r) => {
                    // A job that died (restart, error) leaves its row pending: retry it.
                    if may_start
                        && r.status == "pending"
                        && chrono::Utc::now() - r.created_at > chrono::Duration::minutes(2)
                    {
                        st.scoring.enqueue(m.id);
                    }
                    Ok(r.into())
                }
                None if may_start => {
                    st.scoring.enqueue(m.id);
                    Ok(none("pending"))
                }
                None => Ok(none("none")),
            }
        }
    }
}

pub async fn score(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name, number)): Path<(String, String, String)>,
) -> Result<Json<ScoreDto>, ApiError> {
    let ctx = repo_ctx_read(&st, &u, &slug, &name).await?;
    let m = load(&st, &ctx, &number).await?;
    Ok(Json(
        current_score(&st, &m, ctx.role >= Role::Reporter).await?,
    ))
}

#[derive(Deserialize)]
pub struct MergeReq {
    method: String,
    message: Option<String>,
}

#[derive(Serialize)]
pub struct MergeResp {
    #[serde(flatten)]
    mr: MrDto,
    final_points: i64,
    /// What this merge granted, as settled.
    xp: Vec<XpGrant>,
    payouts: Vec<PayoutDto>,
}

pub async fn merge(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, name, number)): Path<(String, String, String)>,
    Json(req): Json<MergeReq>,
) -> Result<Json<MergeResp>, ApiError> {
    let ctx = repo_ctx(&st, &u, &slug, &name, Role::Developer).await?;
    let method = mr::merge::Method::parse(&req.method)
        .ok_or_else(|| ApiError::bad_request(format!("unknown merge method {:?}", req.method)))?;
    let (m, res) = mr::merge::merge_now(
        &st,
        &ctx,
        parse_number(&number)?,
        method,
        req.message.as_deref(),
        &u,
    )
    .await?;
    let mut users = Users::default();
    Ok(Json(MergeResp {
        xp: xp_dto(&st, &res.settlement.xp, &mut users).await?,
        payouts: payouts_dto(&st, &res.settlement.payouts, &mut users).await?,
        mr: dto(&st, &ctx, m, &u).await?,
        final_points: res.total_milli.saturating_add(500) / 1000,
    }))
}
