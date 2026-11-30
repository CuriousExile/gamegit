//! Merging a merge request: merge commit, squash or fast-forward, with its final score.

use axum::http::StatusCode;
use gg_backend::{MergeOutcome, ObjectId, RefUpdate};
use gg_store::{FinalScore, MergeRequest, MergeSettlement, MrState, Rewards, User};
use serde_json::json;

use super::scoring::{ScoreSkip, Scored, score_now, shape_delta};
use super::{branch_ref, mergeability, oid};
use crate::{api::comments::signature, code::RepoCtx, error::ApiError, state::AppState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Merge,
    Squash,
    Ff,
}

impl Method {
    pub fn parse(s: &str) -> Option<Method> {
        Some(match s {
            "merge" => Method::Merge,
            "squash" => Method::Squash,
            "ff" => Method::Ff,
            _ => return None,
        })
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Method::Merge => "merge",
            Method::Squash => "squash",
            Method::Ff => "ff",
        }
    }
}

pub struct MergeResult {
    pub commit: ObjectId,
    pub total_milli: i64,
    pub settlement: MergeSettlement,
}

fn conflict(code: &'static str, msg: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, code, msg)
}

fn blocked(m: &super::Mergeability) -> ApiError {
    conflict("blocked", "the merge request cannot be merged yet")
        .with_details(json!({ "blockers": m.blockers, "conflicts": m.conflicts }))
}

/// Merges `mr` into its target, which the caller read as `expected_target` while holding
/// the repository's push lock. The target ref moves only if it is still `expected_target`.
pub async fn execute(
    st: &AppState,
    ctx: &RepoCtx,
    mr: &MergeRequest,
    method: Method,
    message: Option<&str>,
    merger: &User,
    expected_target: ObjectId,
) -> Result<MergeResult, ApiError> {
    if mr.state != MrState::Open {
        return Err(conflict("not_open", "the merge request is not open"));
    }
    let settings = st.store.project_settings(ctx.project.id).await?;
    let m = mergeability(st, ctx, mr, &settings, Some(method.as_str())).await?;
    if !m.can_merge {
        return Err(blocked(&m));
    }
    let head = oid(&mr.head_oid)?;
    let target = expected_target;
    // Reviewers are those who approved exactly this head (R5), read before anything moves.
    let reviewers = crate::game::rewards::reviewers(st, mr).await?;
    let base = st
        .git
        .merge_base(&ctx.dir, target, head)
        .await?
        .ok_or_else(|| conflict("no_merge_base", "the branches share no history"))?;
    // Score exactly what is merged: the current merge base up to the head.
    let mut current = mr.clone();
    if current.base_oid.as_deref() != Some(base.to_string().as_str()) {
        st.store
            .set_mr_refs(mr.id, &mr.head_oid, Some(&base.to_string()))
            .await?;
        current.base_oid = Some(base.to_string());
    }
    let (status, report, changes) = match score_now(st, &ctx.dir, &current).await {
        Ok(Scored::Ready { report, changes }) => ("ready", Some(report), changes),
        Ok(Scored::TooLarge(why)) | Err(ScoreSkip::TooLarge(why)) => {
            tracing::warn!(mr = mr.id, "merged without score: {why}");
            ("too_large", None, Vec::new())
        }
        Err(ScoreSkip::Failed(e)) => {
            return Err(ApiError::internal(format!("scoring failed: {e}")));
        }
    };
    let new = match method {
        Method::Ff => {
            if base != target {
                return Err(conflict(
                    "ff_impossible",
                    "the target branch has moved on: fast-forward needs the source branch rebased",
                ));
            }
            head
        }
        Method::Merge | Method::Squash => {
            let tree = match st.git.merge_commits(&ctx.dir, target, head).await? {
                MergeOutcome::Clean(t) => t,
                MergeOutcome::Conflicts(paths) => {
                    return Err(conflict("blocked", "the branches conflict").with_details(
                        json!({ "blockers": [{"kind": "conflicts"}], "conflicts": paths }),
                    ));
                }
            };
            let committer = signature(merger);
            let see = format!(
                "See merge request {}/{}!{}",
                ctx.project.slug, ctx.repo.name, mr.number
            );
            if method == Method::Merge {
                let msg = format!(
                    "Merge branch '{}' into '{}'\n\n{}\n\n{see}\n",
                    mr.source_branch, mr.target_branch, mr.title
                );
                st.git
                    .commit_tree(
                        &ctx.dir,
                        tree,
                        &[target, head],
                        &committer,
                        &committer,
                        &msg,
                    )
                    .await?
            } else {
                let author = match st.store.user_by_id(mr.author_id).await? {
                    Some(u) => signature(&u),
                    None => committer.clone(),
                };
                let msg = match message.map(str::trim).filter(|m| !m.is_empty()) {
                    Some(m) => format!("{m}\n"),
                    None if mr.description.trim().is_empty() => format!("{}\n\n{see}\n", mr.title),
                    None => format!("{}\n\n{}\n\n{see}\n", mr.title, mr.description.trim()),
                };
                st.git
                    .commit_tree(&ctx.dir, tree, &[target], &author, &committer, &msg)
                    .await?
            }
        }
    };
    let target_ref = branch_ref(&mr.target_branch);
    st.git
        .update_ref(&ctx.dir, &target_ref, Some(target), new)
        .await
        .map_err(|_| {
            conflict(
                "target_moved",
                "the target branch changed; reload and try again",
            )
        })?;
    let updates = [RefUpdate {
        name: target_ref,
        old: Some(target),
        new: Some(new),
    }];
    if let Err(e) = st
        .store
        .log_ref_updates(ctx.repo.id, merger.id, &updates)
        .await
    {
        tracing::error!("logging merge: {e}");
    }
    let total = report.as_ref().map_or(0, |r| r.total_milli as i64);
    let history: Vec<(String, i64)> = report
        .as_ref()
        .map(|r| {
            r.groups
                .iter()
                .map(|(k, v)| (k.clone(), *v as i64))
                .collect()
        })
        .unwrap_or_default();
    let fin = FinalScore {
        status: status.into(),
        base_oid: base.to_string(),
        head_oid: mr.head_oid.clone(),
        scorer_version: gg_score::SCORER_VERSION as i32,
        report: match &report {
            Some(r) => serde_json::to_value(r).map_err(ApiError::internal)?,
            None => json!({ "items": [], "groups": {}, "transitions": [], "total_milli": 0 }),
        },
        total_milli: total,
    };
    let shapes = shape_delta(&changes);
    // R4/R6: a merge that reverts earlier work reverses it and earns no XP itself.
    let reverts =
        crate::game::revert::candidates_for_merge(st, ctx, &current, head, base, report.as_ref())
            .await?;
    let rewards = Rewards {
        reviewers,
        award_xp: reverts.is_empty(),
        reverts,
    };
    let mut attempt = 0;
    let settled = loop {
        attempt += 1;
        let r = st
            .store
            .merge_mr_tx(gg_store::MergeRecord {
                mr_id: mr.id,
                merged_by: Some(merger.id),
                method: method.as_str(),
                merge_commit_oid: Some(&new.to_string()),
                score: Some(fin.clone()),
                history: &history,
                shapes: &shapes,
                rewards: Some(rewards.clone()),
            })
            .await;
        match r {
            Err(e) if attempt < 3 && retryable(&e) => {
                tracing::warn!(mr = mr.id, attempt, "retrying merge settlement: {e}");
                tokio::time::sleep(std::time::Duration::from_millis(50 * attempt)).await;
            }
            other => break other,
        }
    };
    let settlement = match settled {
        Ok(s) if s.merged => s,
        // R9: the ref moved but the merge was not recorded; a later push or reconcile marks
        // the MR merged by push, and its score is lost.
        Ok(s) => {
            tracing::error!(
                mr = mr.id,
                "merge applied to git but the MR was no longer open"
            );
            s
        }
        Err(e) => {
            tracing::error!(mr = mr.id, "merge applied to git but not recorded: {e}");
            return Err(e.into());
        }
    };
    super::on_push(st, ctx, &updates, merger).await;
    Ok(MergeResult {
        commit: new,
        total_milli: total,
        settlement,
    })
}

/// Transient database failures worth retrying: the settlement is idempotent (it only acts on
/// an open merge request), so a rolled-back attempt can run again.
pub fn retryable(e: &gg_store::StoreError) -> bool {
    match e {
        gg_store::StoreError::Db(gg_store::sqlx::Error::PoolTimedOut) => true,
        gg_store::StoreError::Db(gg_store::sqlx::Error::Database(d)) => {
            matches!(d.code().as_deref(), Some("40P01") | Some("40001"))
        }
        _ => false,
    }
}

/// The merge endpoint's work: lock, re-read, merge.
pub async fn merge_now(
    st: &AppState,
    ctx: &RepoCtx,
    number: i64,
    method: Method,
    message: Option<&str>,
    merger: &User,
) -> Result<(MergeRequest, MergeResult), ApiError> {
    // The expensive copy-detection input is prepared before taking the lock.
    if let Some(m) = st.store.mr_by_number(ctx.repo.id, number).await? {
        super::scoring::warm(st, &ctx.dir, &m).await;
    }
    let _guard = st.push_lock(ctx.repo.id).lock_owned().await;
    let mr = st
        .store
        .mr_by_number(ctx.repo.id, number)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if mr.state != MrState::Open {
        return Err(conflict("not_open", "the merge request is not open"));
    }
    let Some(target) = super::branch_tip(st, ctx, &mr.target_branch).await? else {
        let settings = st.store.project_settings(ctx.project.id).await?;
        return Err(blocked(
            &mergeability(st, ctx, &mr, &settings, Some(method.as_str())).await?,
        ));
    };
    let res = execute(st, ctx, &mr, method, message, merger, target).await?;
    let mr = st
        .store
        .mr_by_id(mr.id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok((mr, res))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transient_store_errors_are_retried() {
        assert!(retryable(&gg_store::StoreError::Db(
            sqlx::Error::PoolTimedOut
        )));
        assert!(!retryable(&gg_store::StoreError::Invalid("x".into())));
        assert!(!retryable(&gg_store::StoreError::Conflict("x".into())));
        assert!(!retryable(&gg_store::StoreError::Db(
            sqlx::Error::RowNotFound
        )));
    }
}
