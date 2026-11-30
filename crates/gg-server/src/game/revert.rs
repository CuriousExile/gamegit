//! Recognising reverts (R4) and reversing what the reverted merge requests earned.

use std::collections::BTreeSet;

use chrono::{Duration, Utc};
use gg_backend::{ObjectId, RefUpdate};
use gg_score::ScoreReport;
use gg_store::MergeRequest;

use crate::{code::RepoCtx, error::ApiError, state::AppState};

/// Commits scanned per push or merge.
const SCAN: usize = 250;
/// Restored-state detection looks this far back …
const WINDOW_DAYS: i64 = 90;
/// … at this many candidates.
const CANDIDATES: i64 = 50;

/// Commits named by git's `This reverts commit <40-hex>` lines (abbreviated ids ignored).
pub fn trailer_targets(messages: &[String]) -> BTreeSet<ObjectId> {
    const NEEDLE: &str = "This reverts commit ";
    let mut out = BTreeSet::new();
    for m in messages {
        let mut rest = m.as_str();
        while let Some(i) = rest.find(NEEDLE) {
            let after = &rest[i + NEEDLE.len()..];
            let hex: String = after
                .chars()
                .take_while(|c| c.is_ascii_hexdigit())
                .collect();
            if hex.len() == 40
                && let Ok(oid) = hex.parse::<ObjectId>()
            {
                out.insert(oid);
            }
            rest = after;
        }
    }
    out
}

fn paths(report: &ScoreReport) -> BTreeSet<&str> {
    report
        .items
        .iter()
        .map(|i| i.path.as_str())
        .chain(report.transitions.iter().map(|t| t.path.as_str()))
        .collect()
}

/// The final report of merge request `id`, if it was scored.
async fn original_report(st: &AppState, id: i64) -> Result<Option<ScoreReport>, ApiError> {
    Ok(st
        .store
        .final_score(id)
        .await?
        .and_then(|s| s.report)
        .and_then(|r| serde_json::from_value::<ScoreReport>(r).ok()))
}

/// Whether `candidate` undoes merge request `id` (R4).
async fn undoes(st: &AppState, id: i64, candidate: &ScoreReport) -> Result<bool, ApiError> {
    Ok(original_report(st, id)
        .await?
        .is_some_and(|o| gg_score::is_revert_of(&o, candidate)))
}

/// The scored change of a single pushed commit (against its first parent).
async fn commit_report(
    st: &AppState,
    ctx: &RepoCtx,
    c: &gg_backend::CommitInfo,
    author: i64,
) -> Option<ScoreReport> {
    let parent = *c.parents.first()?;
    let input = crate::mr::scoring::build_input(
        st,
        &ctx.dir,
        ctx.repo.id,
        author,
        parent,
        c.id,
        Utc::now(),
    )
    .await
    .ok()?;
    crate::mr::scoring::run_scorer(input).await.ok()
}

/// Merge requests that `mr` (about to merge `base..head`, scored as `report`) reverts.
pub async fn candidates_for_merge(
    st: &AppState,
    ctx: &RepoCtx,
    mr: &MergeRequest,
    head: ObjectId,
    base: ObjectId,
    report: Option<&ScoreReport>,
) -> Result<Vec<i64>, ApiError> {
    let commits = st
        .git
        .log(&ctx.dir, head, Some(base), None, 0, SCAN)
        .await?;
    let messages: Vec<String> = commits.into_iter().map(|c| c.message).collect();
    let Some(report) = report else {
        return Ok(Vec::new());
    };
    // A trailer only names the candidate; the change itself must undo it (finding 1).
    let mut out = BTreeSet::new();
    let mut named = false;
    for oid in trailer_targets(&messages) {
        if let Some(id) = st
            .store
            .merged_mr_by_oid(ctx.repo.id, &oid.to_string(), None)
            .await?
            && id != mr.id
        {
            named = true;
            if undoes(st, id, report).await? {
                out.insert(id);
            }
        }
    }
    if !named {
        let mine = paths(report);
        let since = Utc::now() - Duration::days(WINDOW_DAYS);
        for c in st
            .store
            .revert_candidates(ctx.repo.id, since, mr.id, CANDIDATES)
            .await?
        {
            let Ok(original) = serde_json::from_value::<ScoreReport>(c.report) else {
                continue;
            };
            if paths(&original).is_disjoint(&mine) {
                continue;
            }
            if gg_score::is_revert_of(&original, report) {
                out.insert(c.mr_id);
            }
        }
    }
    Ok(out.into_iter().collect())
}

/// After a push (under the push lock): a `git revert` of a merged merge request pushed to that
/// merge request's target branch reverses it. Only updates of existing branches are scanned.
pub async fn on_push(st: &AppState, ctx: &RepoCtx, updates: &[RefUpdate]) {
    for u in updates {
        let (Some(branch), Some(old), Some(new)) =
            (u.name.strip_prefix("refs/heads/"), u.old, u.new)
        else {
            continue;
        };
        let commits = match st.git.log(&ctx.dir, new, Some(old), None, 0, SCAN).await {
            Ok(c) => c,
            Err(e) => {
                tracing::error!("scanning pushed commits for reverts: {e}");
                continue;
            }
        };
        for c in commits {
            for target in trailer_targets(std::slice::from_ref(&c.message)) {
                let found = st
                    .store
                    .merged_mr_by_oid(ctx.repo.id, &target.to_string(), Some(branch))
                    .await;
                match found {
                    Ok(Some(original)) => {
                        // The commit must actually undo the original, not just say so.
                        let author = st
                            .store
                            .mr_by_id(original)
                            .await
                            .ok()
                            .flatten()
                            .map_or(0, |m| m.author_id);
                        let reverts = match commit_report(st, ctx, &c, author).await {
                            Some(r) => undoes(st, original, &r).await.unwrap_or(false),
                            None => false,
                        };
                        if !reverts {
                            tracing::info!(mr = original, commit = %c.id, "revert trailer without a matching change: ignored");
                            continue;
                        }
                        match st
                            .store
                            .reverse_mr(original, None, Some(&c.id.to_string()))
                            .await
                        {
                            Ok(true) => tracing::info!(mr = original, "reverted by push"),
                            Ok(false) => {}
                            Err(e) => tracing::error!(mr = original, "reversing: {e}"),
                        }
                    }
                    Ok(None) => {}
                    Err(e) => tracing::error!("looking up reverted merge request: {e}"),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trailer_targets_parse_git_wording() {
        let a = "a".repeat(40);
        let b = "b".repeat(40);
        let msgs = vec![
            format!("Revert \"x\"\n\nThis reverts commit {a}.\n"),
            format!("Revert\n\nThis reverts commit {b}, reversing\nchanges made to {a}.\n"),
            "This reverts commit abc123.".to_string(),
            format!("This reverts commit {a}ff"),
        ];
        let got: Vec<String> = trailer_targets(&msgs)
            .iter()
            .map(|o| o.to_string())
            .collect();
        assert_eq!(got, [a, b]);
    }
}
