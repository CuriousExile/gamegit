//! Quests: project issues, labels, milestones and comments.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use chrono::{DateTime, NaiveDate, Utc};
use gg_store::{Issue, IssueFilter, IssueState, Label, Milestone, Project, Role, StoreError, User};
use serde::{Deserialize, Deserializer, Serialize};

use super::{
    mrs::{UserRef, Users},
    project_access, require,
};
use crate::{auth::CurrentUser, error::ApiError, state::AppState};

const PAGE: i64 = 50;
const MAX_TEXT: usize = 64 * 1024;
pub const LABEL_COLORS: [&str; 8] = [
    "ember", "moss", "sky", "gold", "rose", "violet", "slate", "sand",
];

/// Board column (R14).
#[derive(Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Column {
    Open,
    Claimed,
    InReview,
    Done,
}

pub fn column(i: &Issue) -> Column {
    if i.state == IssueState::Closed {
        Column::Done
    } else if i.in_review {
        Column::InReview
    } else if i.assignee_id.is_some() {
        Column::Claimed
    } else {
        Column::Open
    }
}

#[derive(Serialize)]
pub struct IssueSummary {
    number: i64,
    title: String,
    state: IssueState,
    author: Option<UserRef>,
    assignee: Option<UserRef>,
    labels: Vec<Label>,
    milestone: Option<Milestone>,
    bounty: i64,
    column: Column,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct Funder {
    pub user: Option<UserRef>,
    pub amount: i64,
}

#[derive(Serialize)]
pub struct LinkedMrDto {
    repo: String,
    number: i64,
    title: String,
    state: String,
}

#[derive(Serialize)]
pub struct EventDto {
    kind: String,
    actor: Option<UserRef>,
    data: serde_json::Value,
    at: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct IssueAbilities {
    claim: bool,
    unclaim: bool,
    assign: bool,
    fund: bool,
    close: bool,
    reopen: bool,
    edit: bool,
    comment: bool,
}

#[derive(Serialize)]
pub struct IssueDto {
    #[serde(flatten)]
    summary: IssueSummary,
    description: String,
    reviewer_share_permille: i32,
    closed_by_mr: Option<LinkedMrDto>,
    funders: Vec<Funder>,
    linked_mrs: Vec<LinkedMrDto>,
    events: Vec<EventDto>,
    can: IssueAbilities,
}

pub struct IssueCtx {
    pub project: Project,
    pub role: Role,
}

async fn ctx(st: &AppState, u: &User, slug: &str) -> Result<IssueCtx, ApiError> {
    let (project, role) = project_access(st, u, slug).await?;
    require(role, Role::Reporter)?;
    Ok(IssueCtx { project, role })
}

pub fn parse_number(n: &str) -> Result<i64, ApiError> {
    n.parse::<i64>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| ApiError::bad_request("issue numbers are positive integers"))
}

pub async fn load(st: &AppState, c: &IssueCtx, number: &str) -> Result<Issue, ApiError> {
    st.store
        .issue_by_number(c.project.id, parse_number(number)?)
        .await?
        .ok_or_else(ApiError::not_found)
}

fn coded(status: StatusCode, code: &'static str, msg: &str) -> ApiError {
    ApiError::new(status, code, msg)
}

/// Maps the store's quest conflicts to stable error codes.
pub fn quest_error(e: StoreError) -> ApiError {
    match e {
        StoreError::Conflict(c) if c == "claimed" => coded(
            StatusCode::CONFLICT,
            "claimed",
            "someone else already claimed this quest",
        ),
        StoreError::Conflict(c) if c == "resolved" => coded(
            StatusCode::CONFLICT,
            "resolved",
            "a merge resolved this quest; it reopens only if that merge is reverted",
        ),
        StoreError::Conflict(c) if c == "closed" => {
            coded(StatusCode::CONFLICT, "closed", "the quest is closed")
        }
        other => other.into(),
    }
}

fn validate_text(title: &str, description: &str) -> Result<(), ApiError> {
    let t = title.trim().chars().count();
    if t == 0 || t > 200 {
        return Err(ApiError::bad_request("title must be 1-200 characters"));
    }
    if description.len() > MAX_TEXT {
        return Err(ApiError::bad_request("description is too long (64 KiB)"));
    }
    Ok(())
}

async fn summaries(
    st: &AppState,
    issues: Vec<Issue>,
    users: &mut Users,
) -> Result<Vec<IssueSummary>, ApiError> {
    let ids: Vec<i64> = issues.iter().map(|i| i.id).collect();
    let mut labels = std::collections::HashMap::<i64, Vec<Label>>::new();
    for (i, l) in st.store.issue_labels(&ids).await? {
        labels.entry(i).or_default().push(l);
    }
    let mut out = Vec::with_capacity(issues.len());
    for i in issues {
        let milestone = match i.milestone_id {
            Some(m) => st.store.milestone(i.project_id, m).await?,
            None => None,
        };
        out.push(IssueSummary {
            column: column(&i),
            author: users.get(st, i.author_id).await?,
            assignee: match i.assignee_id {
                Some(a) => users.get(st, a).await?,
                None => None,
            },
            labels: labels.remove(&i.id).unwrap_or_default(),
            milestone,
            number: i.number,
            title: i.title,
            state: i.state,
            bounty: i.bounty,
            created_at: i.created_at,
            updated_at: i.updated_at,
        });
    }
    Ok(out)
}

/// Whether `u` is a manager (has direct reports) for bounty purposes (spec 7).
pub async fn is_manager(st: &AppState, u: &User) -> Result<bool, ApiError> {
    Ok(!st.store.direct_reports(u.id).await?.is_empty())
}

pub async fn issue_dto(
    st: &AppState,
    c: &IssueCtx,
    issue: Issue,
    viewer: &User,
) -> Result<IssueDto, ApiError> {
    let mut users = Users::default();
    let mut funders = Vec::new();
    for (uid, amount) in st.store.funders(issue.id).await? {
        funders.push(Funder {
            user: users.get(st, uid).await?,
            amount,
        });
    }
    let mut events = Vec::new();
    for e in st.store.issue_events(issue.id).await? {
        events.push(EventDto {
            actor: match e.actor_id {
                Some(a) => users.get(st, a).await?,
                None => None,
            },
            kind: e.kind,
            data: e.data,
            at: e.at,
        });
    }
    let linked: Vec<LinkedMrDto> = st
        .store
        .mrs_for_issue(issue.id)
        .await?
        .into_iter()
        .map(|(repo, number, title, state)| LinkedMrDto {
            repo,
            number,
            title,
            state,
        })
        .collect();
    let closed_by_mr = match issue.closed_by_mr_id {
        Some(id) => match st.store.mr_by_id(id).await? {
            Some(m) => {
                let repo = st
                    .store
                    .repos_for_project(c.project.id)
                    .await?
                    .into_iter()
                    .find(|r| r.id == m.repo_id)
                    .map(|r| r.name)
                    .unwrap_or_default();
                Some(LinkedMrDto {
                    repo,
                    number: m.number,
                    title: m.title,
                    state: m.state.as_str().into(),
                })
            }
            None => None,
        },
        None => None,
    };
    let open = issue.state == IssueState::Open;
    let maintainer = c.role >= Role::Maintainer;
    let author = issue.author_id == viewer.id;
    let funder = funders
        .iter()
        .any(|f| f.user.as_ref().is_some_and(|u| u.id == viewer.id));
    let can = IssueAbilities {
        claim: open && issue.assignee_id.is_none() && c.role >= Role::Developer,
        unclaim: issue.assignee_id.is_some()
            && (issue.assignee_id == Some(viewer.id) || maintainer || funder),
        assign: open && maintainer,
        fund: open && is_manager(st, viewer).await?,
        close: open && (author || maintainer),
        reopen: !open && issue.closed_by_mr_id.is_none() && (author || maintainer),
        edit: author || maintainer,
        comment: true,
    };
    let description = issue.description.clone();
    let share = issue.reviewer_share_permille;
    let summary = summaries(st, vec![issue], &mut users)
        .await?
        .pop()
        .expect("one");
    Ok(IssueDto {
        summary,
        description,
        reviewer_share_permille: share,
        closed_by_mr,
        funders,
        linked_mrs: linked,
        events,
        can,
    })
}

#[derive(Deserialize)]
pub struct ListQ {
    state: Option<String>,
    label: Option<String>,
    milestone: Option<i64>,
    assignee: Option<String>,
    q: Option<String>,
    #[serde(default)]
    page: i64,
}

pub async fn list(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(slug): Path<String>,
    Query(q): Query<ListQ>,
) -> Result<Json<Vec<IssueSummary>>, ApiError> {
    let c = ctx(&st, &u, &slug).await?;
    let state = match q.state.as_deref().unwrap_or("open") {
        "open" => Some(IssueState::Open),
        "closed" => Some(IssueState::Closed),
        "all" => None,
        other => return Err(ApiError::bad_request(format!("unknown state {other:?}"))),
    };
    let label = match q.label.as_deref().filter(|l| !l.is_empty()) {
        Some(name) => match st.store.label_by_name(c.project.id, name).await? {
            Some(l) => Some(l.id),
            None => return Ok(Json(Vec::new())),
        },
        None => None,
    };
    let assignee = match q.assignee.as_deref().filter(|a| !a.is_empty()) {
        None => None,
        Some("none") => Some(None),
        Some(name) => match st.store.user_by_username(name).await? {
            Some(u) => Some(Some(u.id)),
            None => return Ok(Json(Vec::new())),
        },
    };
    let issues = st
        .store
        .list_issues(
            c.project.id,
            &IssueFilter {
                state,
                label,
                milestone: q.milestone,
                assignee,
                q: q.q.filter(|s| !s.trim().is_empty()),
                limit: PAGE,
                offset: q.page.max(0).saturating_mul(PAGE),
            },
        )
        .await?;
    Ok(Json(summaries(&st, issues, &mut Users::default()).await?))
}

#[derive(Deserialize)]
pub struct CreateReq {
    title: String,
    #[serde(default)]
    description: String,
}

pub async fn create(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(slug): Path<String>,
    Json(req): Json<CreateReq>,
) -> Result<(StatusCode, Json<IssueDto>), ApiError> {
    let c = ctx(&st, &u, &slug).await?;
    validate_text(&req.title, &req.description)?;
    let i = st
        .store
        .create_issue(c.project.id, u.id, req.title.trim(), &req.description)
        .await?;
    Ok((StatusCode::CREATED, Json(issue_dto(&st, &c, i, &u).await?)))
}

pub async fn show(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, number)): Path<(String, String)>,
) -> Result<Json<IssueDto>, ApiError> {
    let c = ctx(&st, &u, &slug).await?;
    let i = load(&st, &c, &number).await?;
    Ok(Json(issue_dto(&st, &c, i, &u).await?))
}

/// `Some(None)` for an explicit `null`, `None` when the field is absent.
pub fn double<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

#[derive(Deserialize)]
pub struct PatchReq {
    title: Option<String>,
    description: Option<String>,
    labels: Option<Vec<i64>>,
    #[serde(default, deserialize_with = "double")]
    milestone: Option<Option<i64>>,
    #[serde(default, deserialize_with = "double")]
    assignee: Option<Option<String>>,
    state: Option<String>,
}

pub async fn update(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, number)): Path<(String, String)>,
    Json(req): Json<PatchReq>,
) -> Result<Json<IssueDto>, ApiError> {
    let c = ctx(&st, &u, &slug).await?;
    let i = load(&st, &c, &number).await?;
    let maintainer = c.role >= Role::Maintainer;
    let owner = i.author_id == u.id || maintainer;
    if (req.title.is_some() || req.description.is_some() || req.state.is_some()) && !owner {
        return Err(ApiError::forbidden(
            "only the author or a maintainer can change this quest",
        ));
    }
    if (req.labels.is_some() || req.milestone.is_some() || req.assignee.is_some()) && !maintainer {
        return Err(ApiError::forbidden(
            "labels, milestones and assignees need the maintainer role",
        ));
    }
    if req.title.is_some() || req.description.is_some() {
        let title = req.title.as_deref().unwrap_or(&i.title);
        let description = req.description.as_deref().unwrap_or(&i.description);
        validate_text(title, description)?;
        st.store
            .update_issue_text(i.id, title.trim(), description)
            .await?;
    }
    if let Some(labels) = &req.labels {
        st.store
            .set_issue_labels(c.project.id, i.id, labels)
            .await?;
    }
    if let Some(m) = req.milestone {
        st.store.set_issue_milestone(c.project.id, i.id, m).await?;
    }
    if let Some(a) = &req.assignee {
        let who = match a {
            None => None,
            Some(name) => {
                let target = st.store.user_by_username(name).await?;
                let role = match &target {
                    Some(t) => st.store.member_role(c.project.id, t.id).await?,
                    None => None,
                };
                match (target, role) {
                    (Some(t), Some(r)) if r >= Role::Developer => Some(t.id),
                    _ => {
                        return Err(ApiError::bad_request(
                            "the assignee must be a developer of this project",
                        ));
                    }
                }
            }
        };
        st.store
            .set_assignee(i.id, who, u.id)
            .await
            .map_err(quest_error)?;
    }
    match req.state.as_deref() {
        None => {}
        Some("closed") => {
            st.store.cancel_issue(i.id, u.id).await?;
        }
        Some("open") => {
            st.store
                .reopen_issue(i.id, u.id)
                .await
                .map_err(quest_error)?;
        }
        Some(other) => return Err(ApiError::bad_request(format!("cannot set state {other:?}"))),
    }
    let i = st
        .store
        .issue_by_id(i.id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(issue_dto(&st, &c, i, &u).await?))
}

pub async fn claim(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, number)): Path<(String, String)>,
) -> Result<Json<IssueDto>, ApiError> {
    let c = ctx(&st, &u, &slug).await?;
    require(c.role, Role::Developer)?;
    let i = load(&st, &c, &number).await?;
    st.store
        .claim_issue(i.id, u.id)
        .await
        .map_err(quest_error)?;
    let i = st
        .store
        .issue_by_id(i.id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(issue_dto(&st, &c, i, &u).await?))
}

pub async fn unclaim(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, number)): Path<(String, String)>,
) -> Result<Json<IssueDto>, ApiError> {
    let c = ctx(&st, &u, &slug).await?;
    let i = load(&st, &c, &number).await?;
    if i.assignee_id.is_some() {
        let funder = st
            .store
            .funders(i.id)
            .await?
            .iter()
            .any(|(f, _)| *f == u.id);
        if i.assignee_id != Some(u.id) && c.role < Role::Maintainer && !funder {
            return Err(ApiError::forbidden(
                "only the assignee, a funder or a maintainer can unassign",
            ));
        }
        st.store.set_assignee(i.id, None, u.id).await?;
    }
    let i = st
        .store
        .issue_by_id(i.id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(issue_dto(&st, &c, i, &u).await?))
}

// Comments.

#[derive(Serialize)]
pub struct CommentDto {
    id: i64,
    author: Option<UserRef>,
    body: String,
    created_at: DateTime<Utc>,
    edited_at: Option<DateTime<Utc>>,
    deleted: bool,
}

async fn comment_dto(
    st: &AppState,
    c: gg_store::IssueComment,
    users: &mut Users,
) -> Result<CommentDto, ApiError> {
    Ok(CommentDto {
        id: c.id,
        author: users.get(st, c.author_id).await?,
        body: c.body,
        created_at: c.created_at,
        edited_at: c.edited_at,
        deleted: c.deleted,
    })
}

#[derive(Deserialize)]
pub struct CommentReq {
    body: String,
}

fn validate_body(b: &str) -> Result<(), ApiError> {
    if b.trim().is_empty() || b.len() > MAX_TEXT {
        return Err(ApiError::bad_request("comments must be 1 byte to 64 KiB"));
    }
    Ok(())
}

pub async fn comments(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, number)): Path<(String, String)>,
) -> Result<Json<Vec<CommentDto>>, ApiError> {
    let c = ctx(&st, &u, &slug).await?;
    let i = load(&st, &c, &number).await?;
    let mut users = Users::default();
    let mut out = Vec::new();
    for cm in st.store.issue_comments(i.id).await? {
        out.push(comment_dto(&st, cm, &mut users).await?);
    }
    Ok(Json(out))
}

pub async fn add_comment(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, number)): Path<(String, String)>,
    Json(req): Json<CommentReq>,
) -> Result<(StatusCode, Json<CommentDto>), ApiError> {
    let c = ctx(&st, &u, &slug).await?;
    let i = load(&st, &c, &number).await?;
    validate_body(&req.body)?;
    let cm = st.store.add_issue_comment(i.id, u.id, &req.body).await?;
    Ok((
        StatusCode::CREATED,
        Json(comment_dto(&st, cm, &mut Users::default()).await?),
    ))
}

pub async fn edit_comment(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, number, id)): Path<(String, String, i64)>,
    Json(req): Json<CommentReq>,
) -> Result<Json<CommentDto>, ApiError> {
    let c = ctx(&st, &u, &slug).await?;
    let i = load(&st, &c, &number).await?;
    let cm = st
        .store
        .issue_comment(i.id, id)
        .await?
        .filter(|c| !c.deleted)
        .ok_or_else(ApiError::not_found)?;
    if cm.author_id != u.id {
        return Err(ApiError::forbidden("only the author can edit a comment"));
    }
    validate_body(&req.body)?;
    st.store.edit_issue_comment(cm.id, &req.body).await?;
    let cm = st
        .store
        .issue_comment(i.id, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(comment_dto(&st, cm, &mut Users::default()).await?))
}

pub async fn delete_comment(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, number, id)): Path<(String, String, i64)>,
) -> Result<StatusCode, ApiError> {
    let c = ctx(&st, &u, &slug).await?;
    let i = load(&st, &c, &number).await?;
    let cm = st
        .store
        .issue_comment(i.id, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if cm.author_id != u.id && c.role < Role::Maintainer {
        return Err(ApiError::forbidden(
            "only the author or a maintainer can delete a comment",
        ));
    }
    st.store.delete_issue_comment(cm.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// Labels.

#[derive(Deserialize)]
pub struct LabelReq {
    name: String,
    color: String,
}

fn validate_label(r: &LabelReq) -> Result<(), ApiError> {
    let n = r.name.trim().chars().count();
    if n == 0 || n > 50 {
        return Err(ApiError::bad_request("label names are 1-50 characters"));
    }
    if !LABEL_COLORS.contains(&r.color.as_str()) {
        return Err(ApiError::bad_request(format!(
            "colour must be one of {}",
            LABEL_COLORS.join(", ")
        )));
    }
    Ok(())
}

fn label_conflict(e: StoreError) -> ApiError {
    match e {
        StoreError::Conflict(_) => ApiError::conflict("a label with that name exists"),
        other => other.into(),
    }
}

pub async fn labels(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(slug): Path<String>,
) -> Result<Json<Vec<Label>>, ApiError> {
    let c = ctx(&st, &u, &slug).await?;
    Ok(Json(st.store.labels(c.project.id).await?))
}

pub async fn create_label(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(slug): Path<String>,
    Json(req): Json<LabelReq>,
) -> Result<(StatusCode, Json<Label>), ApiError> {
    let c = ctx(&st, &u, &slug).await?;
    require(c.role, Role::Maintainer)?;
    validate_label(&req)?;
    let l = st
        .store
        .create_label(c.project.id, req.name.trim(), &req.color)
        .await
        .map_err(label_conflict)?;
    Ok((StatusCode::CREATED, Json(l)))
}

pub async fn update_label(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, id)): Path<(String, i64)>,
    Json(req): Json<LabelReq>,
) -> Result<StatusCode, ApiError> {
    let c = ctx(&st, &u, &slug).await?;
    require(c.role, Role::Maintainer)?;
    validate_label(&req)?;
    if !st
        .store
        .update_label(c.project.id, id, req.name.trim(), &req.color)
        .await
        .map_err(label_conflict)?
    {
        return Err(ApiError::not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn delete_label(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, id)): Path<(String, i64)>,
) -> Result<StatusCode, ApiError> {
    let c = ctx(&st, &u, &slug).await?;
    require(c.role, Role::Maintainer)?;
    if !st.store.delete_label(c.project.id, id).await? {
        return Err(ApiError::not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

// Milestones.

#[derive(Deserialize)]
pub struct MilestoneReq {
    title: String,
    due_on: Option<NaiveDate>,
    state: Option<String>,
}

fn validate_milestone(r: &MilestoneReq) -> Result<(), ApiError> {
    let n = r.title.trim().chars().count();
    if n == 0 || n > 100 {
        return Err(ApiError::bad_request(
            "milestone titles are 1-100 characters",
        ));
    }
    if r.state
        .as_deref()
        .is_some_and(|s| s != "open" && s != "closed")
    {
        return Err(ApiError::bad_request("state must be open or closed"));
    }
    Ok(())
}

pub async fn milestones(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(slug): Path<String>,
) -> Result<Json<Vec<Milestone>>, ApiError> {
    let c = ctx(&st, &u, &slug).await?;
    Ok(Json(st.store.milestones(c.project.id).await?))
}

pub async fn create_milestone(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(slug): Path<String>,
    Json(req): Json<MilestoneReq>,
) -> Result<(StatusCode, Json<Milestone>), ApiError> {
    let c = ctx(&st, &u, &slug).await?;
    require(c.role, Role::Maintainer)?;
    validate_milestone(&req)?;
    let m = st
        .store
        .create_milestone(c.project.id, req.title.trim(), req.due_on)
        .await?;
    Ok((StatusCode::CREATED, Json(m)))
}

pub async fn update_milestone(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, id)): Path<(String, i64)>,
    Json(req): Json<MilestoneReq>,
) -> Result<Json<Milestone>, ApiError> {
    let c = ctx(&st, &u, &slug).await?;
    require(c.role, Role::Maintainer)?;
    validate_milestone(&req)?;
    let mut m = st
        .store
        .milestone(c.project.id, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    m.title = req.title.trim().to_string();
    m.due_on = req.due_on;
    if let Some(s) = req.state {
        m.state = s;
    }
    st.store.update_milestone(&m).await?;
    Ok(Json(m))
}

#[derive(Deserialize)]
pub struct BountyReq {
    amount: i64,
}

/// Adds gold to a quest's bounty. Managers only (spec 7), from their budget (or the mint
/// with `unlimited_gold`, R18).
pub async fn fund(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((slug, number)): Path<(String, String)>,
    Json(req): Json<BountyReq>,
) -> Result<Json<IssueDto>, ApiError> {
    let c = ctx(&st, &u, &slug).await?;
    let i = load(&st, &c, &number).await?;
    if !is_manager(&st, &u).await? {
        return Err(coded(
            StatusCode::FORBIDDEN,
            "not_a_manager",
            "only managers can put gold on quests",
        ));
    }
    if !(1..=gg_store::MAX_BOUNTY).contains(&req.amount) {
        return Err(ApiError::bad_request(
            "a bounty is between 1 and 1 000 000 000 000 gold",
        ));
    }
    st.store
        .fund_issue(i.id, u.id, req.amount, st.config.economy.unlimited_gold)
        .await
        .map_err(quest_error)?;
    let i = st
        .store
        .issue_by_id(i.id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(issue_dto(&st, &c, i, &u).await?))
}
