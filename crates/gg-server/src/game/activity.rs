//! Commit activity for contribution calendars: pushes and merges are indexed as they happen,
//! existing history once at startup. A commit counts on the day it was made where its author
//! was (git records the author's UTC offset), like GitHub.

use chrono::{DateTime, NaiveDate, Utc};
use gg_backend::{CommitInfo, ObjectId, RefUpdate};
use gg_store::CommitSeen;

use crate::{code::RepoCtx, state::AppState};

/// Commits indexed per pushed ref (and per branch in the backfill).
pub const MAX_COMMITS: usize = 5000;

/// The calendar day of the commit on the author's own clock (their recorded UTC offset).
fn seen(c: &CommitInfo) -> CommitSeen {
    let local = c.author.time + i64::from(c.author.offset_minutes) * 60;
    let day: NaiveDate = DateTime::<Utc>::from_timestamp(local, 0)
        .unwrap_or_default()
        .date_naive();
    CommitSeen {
        oid: c.id.to_string(),
        email: c.author.email.clone(),
        day,
    }
}

async fn index(
    st: &AppState,
    repo_id: i64,
    dir: &std::path::Path,
    new: ObjectId,
    old: Option<ObjectId>,
) -> Result<u64, String> {
    let commits = st
        .git
        .log(dir, new, old, None, 0, MAX_COMMITS)
        .await
        .map_err(|e| e.to_string())?;
    let seen: Vec<CommitSeen> = commits.iter().map(seen).collect();
    st.store
        .record_commits(repo_id, &seen)
        .await
        .map_err(|e| e.to_string())
}

/// After a push or merge: index the commits each branch update brought in.
pub async fn on_push(st: &AppState, ctx: &RepoCtx, updates: &[RefUpdate]) {
    for u in updates {
        let (true, Some(new)) = (u.name.starts_with("refs/heads/"), u.new) else {
            continue;
        };
        if let Err(e) = index(st, ctx.repo.id, &ctx.dir, new, u.old).await {
            tracing::error!(repo = ctx.repo.id, "indexing pushed commits: {e}");
        }
    }
}

/// Indexes the branches of every repository not indexed yet; returns how many were done.
pub async fn backfill(st: &AppState) -> usize {
    let repos = match st.store.unindexed_repos().await {
        Ok(r) => r,
        Err(e) => {
            tracing::error!("listing repositories to index: {e}");
            return 0;
        }
    };
    let mut done = 0;
    for r in repos {
        let dir = st.repo_dir(r.id);
        let refs = match st.git.list_refs(&dir).await {
            Ok(refs) => refs,
            Err(e) => {
                tracing::warn!(repo = r.id, "indexing history: {e}");
                continue;
            }
        };
        let mut ok = true;
        for rf in refs.iter().filter(|x| x.name.starts_with("refs/heads/")) {
            if let Err(e) = index(st, r.id, &dir, rf.oid, None).await {
                tracing::warn!(repo = r.id, "indexing {}: {e}", rf.name);
                ok = false;
            }
        }
        if ok && st.store.mark_indexed(r.id).await.is_ok() {
            done += 1;
        }
    }
    done
}

/// Runs [`backfill`] once in the background.
pub fn start(st: &AppState) {
    let st = st.clone();
    tokio::spawn(async move {
        let n = backfill(&st).await;
        if n > 0 {
            tracing::info!("indexed commit history of {n} repositories");
        }
    });
}
