//! A player's own gold: wallet, budget (managers) and their ledger (R17: owner only).

use axum::{
    Json,
    extract::{Query, State},
};
use chrono::{DateTime, Utc};
use gg_store::{Account, AccountKind, LedgerLine, TxnKind};
use serde::{Deserialize, Serialize};

use crate::{auth::CurrentUser, error::ApiError, state::AppState};

const PAGE: i64 = 50;

#[derive(Serialize)]
pub struct Grant {
    period: String,
    amount: i64,
}

#[derive(Serialize)]
pub struct EntryDto {
    txn_id: i64,
    account: AccountKind,
    kind: TxnKind,
    amount: i64,
    balance_after: i64,
    memo: String,
    created_at: DateTime<Utc>,
    /// Links for the UI: the quest and merge request the movement belongs to.
    project: Option<String>,
    issue_number: Option<i64>,
    repo: Option<String>,
    mr_number: Option<i64>,
}

#[derive(Serialize)]
pub struct PurseDto {
    wallet: i64,
    budget: Option<i64>,
    is_manager: bool,
    direct_reports: i64,
    monthly_income: i64,
    cap: i64,
    last_grant: Option<Grant>,
    entries: Vec<EntryDto>,
}

#[derive(Deserialize)]
pub struct PurseQ {
    before: Option<i64>,
}

async fn entry(st: &AppState, account: AccountKind, l: LedgerLine) -> Result<EntryDto, ApiError> {
    let (mut project, mut issue_number, mut repo, mut mr_number) = (None, None, None, None);
    if let Some(id) = l.issue_id
        && let Some(i) = st.store.issue_by_id(id).await?
    {
        issue_number = Some(i.number);
        project = st.store.project_by_id(i.project_id).await?.map(|p| p.slug);
    }
    if let Some(id) = l.mr_id
        && let Some(m) = st.store.mr_by_id(id).await?
    {
        mr_number = Some(m.number);
        if let Some(r) = st.store.repo_by_id(m.repo_id).await? {
            if project.is_none() {
                project = st.store.project_by_id(r.project_id).await?.map(|p| p.slug);
            }
            repo = Some(r.name);
        }
    }
    Ok(EntryDto {
        txn_id: l.txn_id,
        account,
        kind: l.kind,
        amount: l.amount,
        balance_after: l.balance_after,
        memo: l.memo,
        created_at: l.created_at,
        project,
        issue_number,
        repo,
        mr_number,
    })
}

pub async fn purse(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Query(q): Query<PurseQ>,
) -> Result<Json<PurseDto>, ApiError> {
    let e = &st.config.economy;
    let reports = st.store.direct_reports(u.id).await?.len() as i64;
    let is_manager = reports > 0;
    let budget = st.store.balance(&Account::budget(u.id)).await?;
    let show_budget = is_manager || budget != 0;
    let mut lines: Vec<(AccountKind, LedgerLine)> = st
        .store
        .ledger(&Account::wallet(u.id), q.before, PAGE)
        .await?
        .into_iter()
        .map(|l| (AccountKind::Wallet, l))
        .collect();
    if show_budget {
        lines.extend(
            st.store
                .ledger(&Account::budget(u.id), q.before, PAGE)
                .await?
                .into_iter()
                .map(|l| (AccountKind::Budget, l)),
        );
    }
    lines.sort_by_key(|l| std::cmp::Reverse(l.1.txn_id));
    lines.truncate(PAGE as usize);
    let mut entries = Vec::with_capacity(lines.len());
    for (a, l) in lines {
        entries.push(entry(&st, a, l).await?);
    }
    let income = e.allowance_per_report.saturating_mul(reports);
    Ok(Json(PurseDto {
        wallet: st.store.balance(&Account::wallet(u.id)).await?,
        budget: show_budget.then_some(budget),
        is_manager,
        direct_reports: reports,
        monthly_income: income,
        cap: income.saturating_mul(e.rollover_months),
        last_grant: st
            .store
            .last_grant(u.id)
            .await?
            .map(|(period, amount)| Grant { period, amount }),
        entries,
    }))
}
