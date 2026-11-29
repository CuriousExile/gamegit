//! Scoring merge requests: building the scorer's input from git and the stored history,
//! a bounded background worker for previews, and the synchronous variant used at merge.

use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Utc};
use gg_backend::{GitBackend, GitError, ObjectId};
use gg_score::{
    FileChange, Fingerprint, SCORER_VERSION, ScoreInput, ScoreReport, ScoringProfile,
    analysable_path, known_shapes,
};
pub use gg_store::ShapeKind;
use gg_store::{MergeRequest, MrState, Store};
use tokio::sync::{Semaphore, mpsc};

use crate::state::AppState;

/// Bounds on what one merge request may feed the scorer.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub max_files: usize,
    pub max_bytes: usize,
}

pub const LIMITS: Limits = Limits {
    max_files: 2000,
    max_bytes: 64 << 20,
};
/// Concurrent scoring jobs.
const WORKERS: usize = 2;
/// Base trees whose unit shapes are kept in memory (R10).
const SHAPE_CACHE: usize = 8;
const GITLINK: u32 = 0o160000;

#[derive(Debug)]
pub enum ScoreSkip {
    /// The change is too big to score; it scores nothing.
    TooLarge(String),
    Failed(String),
}

impl From<GitError> for ScoreSkip {
    fn from(e: GitError) -> Self {
        ScoreSkip::Failed(e.to_string())
    }
}

impl From<gg_store::StoreError> for ScoreSkip {
    fn from(e: gg_store::StoreError) -> Self {
        ScoreSkip::Failed(e.to_string())
    }
}

/// The files changed between two commits, with contents (renames detected). Sizes are
/// checked against `limits` before any content is read.
pub async fn changes_between(
    git: &dyn GitBackend,
    dir: &Path,
    base: ObjectId,
    head: ObjectId,
    limits: Limits,
) -> Result<Vec<FileChange>, ScoreSkip> {
    let diff = git.diff_trees(dir, Some(base), head, true).await?;
    let diff: Vec<_> = diff
        .into_iter()
        .filter(|c| ![c.old, c.new].iter().flatten().any(|(m, _)| *m == GITLINK))
        .collect();
    if diff.len() > limits.max_files {
        return Err(ScoreSkip::TooLarge(format!(
            "{} files changed (at most {} are scored)",
            diff.len(),
            limits.max_files
        )));
    }
    let mut total = 0u64;
    let mut wanted = Vec::new();
    for c in &diff {
        for (_, oid) in [c.old, c.new].into_iter().flatten() {
            total += git.blob_size(dir, oid).await?;
            wanted.push(oid);
        }
    }
    if total > limits.max_bytes as u64 {
        return Err(ScoreSkip::TooLarge(format!(
            "more than {} MiB of changed content",
            limits.max_bytes >> 20
        )));
    }
    let mut blobs = git.read_blobs(dir, &wanted).await?.into_iter();
    let mut out = Vec::with_capacity(diff.len());
    for c in diff {
        let mut take = |side: Option<(u32, ObjectId)>| side.and_then(|_| blobs.next());
        let old = take(c.old);
        let new = take(c.new);
        out.push(FileChange {
            path: c.path,
            old_path: c.old_path,
            old,
            new,
        });
    }
    Ok(out)
}

/// How much of a base tree copy detection may read.
#[derive(Debug, Clone, Copy)]
pub struct Budget {
    pub files: usize,
    pub bytes: u64,
}

pub const BASE_BUDGET: Budget = Budget {
    files: 20_000,
    bytes: 128 << 20,
};

fn parent(p: &str) -> &str {
    p.rsplit_once('/').map_or("", |(d, _)| d)
}

/// Analysable files of `tree` for copy detection, within `budget`. Files in the directories
/// of `changed` paths come first, so a large repository still compares against the code
/// next to the change. Sizes come from the tree listing; only chosen files are read, in one
/// batch. Returns the files and whether the whole tree fitted.
pub async fn base_files(
    git: &dyn GitBackend,
    dir: &Path,
    tree: ObjectId,
    changed: &[String],
    budget: Budget,
) -> Result<Vec<(String, Vec<u8>)>, GitError> {
    Ok(select_base_files(git, dir, tree, changed, budget).await?.0)
}

async fn select_base_files(
    git: &dyn GitBackend,
    dir: &Path,
    tree: ObjectId,
    changed: &[String],
    budget: Budget,
) -> Result<(Vec<(String, Vec<u8>)>, bool), GitError> {
    let max_file = ScoringProfile::default().max_file_bytes as u64;
    let near: std::collections::HashSet<&str> = changed.iter().map(|p| parent(p)).collect();
    let mut files: Vec<_> = git
        .list_files(dir, tree)
        .await?
        .into_iter()
        .filter(|f| f.mode != GITLINK && f.size <= max_file && analysable_path(&f.path))
        .collect();
    files.sort_by(|a, b| {
        (!near.contains(parent(&a.path)), &a.path).cmp(&(!near.contains(parent(&b.path)), &b.path))
    });
    let mut picked = Vec::new();
    let mut bytes = 0u64;
    for f in &files {
        if picked.len() >= budget.files || bytes + f.size > budget.bytes {
            break;
        }
        bytes += f.size;
        picked.push(f);
    }
    let complete = picked.len() == files.len();
    let oids: Vec<ObjectId> = picked.iter().map(|f| f.oid).collect();
    let data = git.read_blobs(dir, &oids).await?;
    Ok((
        picked.iter().map(|f| f.path.clone()).zip(data).collect(),
        complete,
    ))
}

fn shapes_of(files: &[(String, Vec<u8>)]) -> BTreeSet<Fingerprint> {
    known_shapes(files, &Default::default(), &ScoringProfile::default())
}

/// Unit shapes a change adds and removes (stored at merge for copy and toggle detection).
pub fn shape_delta(changes: &[FileChange]) -> Vec<([u8; 16], ShapeKind)> {
    let side = |f: fn(&FileChange) -> Option<&Vec<u8>>| -> Vec<(String, Vec<u8>)> {
        changes
            .iter()
            .filter_map(|c| f(c).map(|d| (c.path.clone(), d.clone())))
            .collect()
    };
    let old = shapes_of(&side(|c| c.old.as_ref()));
    let new = shapes_of(&side(|c| c.new.as_ref()));
    new.difference(&old)
        .map(|f| (f.0, ShapeKind::Added))
        .chain(old.difference(&new).map(|f| (f.0, ShapeKind::Removed)))
        .collect()
}

/// What the stored history contributes for one author within the window.
pub struct WindowInputs {
    pub history: BTreeMap<String, u64>,
    pub recently_added: BTreeSet<Fingerprint>,
    pub removed: BTreeSet<Fingerprint>,
}

pub async fn window_inputs(
    store: &Store,
    repo_id: i64,
    author_id: i64,
    now: DateTime<Utc>,
    days: u32,
) -> Result<WindowInputs, gg_store::StoreError> {
    let since = now - Duration::days(days as i64);
    let history = store.history_for(repo_id, author_id, since).await?;
    let (added, removed) = store.shape_events_since(repo_id, since).await?;
    Ok(WindowInputs {
        history,
        recently_added: added.into_iter().map(Fingerprint).collect(),
        removed: removed.into_iter().map(Fingerprint).collect(),
    })
}

/// `(repository, base tree, scorer version, selection)`; selection is 0 when the whole tree
/// fitted the budget, otherwise a hash of the directories that were preferred.
type ShapeKey = (i64, ObjectId, u32, u64);
type Shapes = Arc<BTreeSet<Fingerprint>>;

/// LRU of known-shape sets per base tree.
#[derive(Default)]
pub struct ShapeCache(Mutex<VecDeque<(ShapeKey, Shapes)>>);

impl ShapeCache {
    fn get(&self, key: ShapeKey) -> Option<Shapes> {
        let mut q = self.0.lock().expect("shape cache");
        let i = q.iter().position(|(k, _)| *k == key)?;
        let entry = q.remove(i)?;
        let v = entry.1.clone();
        q.push_front(entry);
        Some(v)
    }

    fn put(&self, key: ShapeKey, v: Shapes) {
        let mut q = self.0.lock().expect("shape cache");
        q.retain(|(k, _)| *k != key);
        q.push_front((key, v));
        q.truncate(SHAPE_CACHE);
    }
}

fn selection_key(changed: &[String]) -> u64 {
    use std::hash::{Hash, Hasher};
    let dirs: BTreeSet<&str> = changed.iter().map(|p| parent(p)).collect();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    dirs.hash(&mut h);
    h.finish() | 1
}

/// Shapes of the analysable units in the base tree (copy detection), cached; one
/// computation at a time, so concurrent jobs for the same base share the result.
pub async fn base_shapes(
    st: &AppState,
    repo_id: i64,
    dir: &Path,
    base: ObjectId,
    changed: &[String],
) -> Result<Shapes, ScoreSkip> {
    let tree = st.git.read_commit(dir, base).await?.tree;
    let full = (repo_id, tree, SCORER_VERSION, 0);
    let partial = (repo_id, tree, SCORER_VERSION, selection_key(changed));
    for key in [full, partial] {
        if let Some(v) = st.scoring.shapes.get(key) {
            return Ok(v);
        }
    }
    let _one = st.scoring.compute.lock().await;
    for key in [full, partial] {
        if let Some(v) = st.scoring.shapes.get(key) {
            return Ok(v);
        }
    }
    let (files, complete) =
        select_base_files(st.git.as_ref(), dir, tree, changed, BASE_BUDGET).await?;
    let shapes = Arc::new(
        tokio::task::spawn_blocking(move || shapes_of(&files))
            .await
            .map_err(|e| ScoreSkip::Failed(e.to_string()))?,
    );
    st.scoring
        .shapes
        .put(if complete { full } else { partial }, shapes.clone());
    Ok(shapes)
}

/// Computes and caches the base shapes for the merge request's current revisions, so a merge
/// does not have to do it while holding the repository's push lock.
pub async fn warm(st: &AppState, dir: &Path, mr: &MergeRequest) {
    let (Ok(head), Some(Ok(base))) = (
        mr.head_oid.parse::<ObjectId>(),
        mr.base_oid.as_deref().map(str::parse::<ObjectId>),
    ) else {
        return;
    };
    let changed: Vec<String> = match st.git.diff_trees(dir, Some(base), head, true).await {
        Ok(d) => d.into_iter().map(|c| c.path).collect(),
        Err(_) => return,
    };
    if let Err(e) = base_shapes(st, mr.repo_id, dir, base, &changed).await {
        tracing::debug!(mr = mr.id, "warming base shapes: {e:?}");
    }
}

/// The scorer's input for `base..head` by `author_id` at time `now`.
pub async fn build_input(
    st: &AppState,
    dir: &Path,
    repo_id: i64,
    author_id: i64,
    base: ObjectId,
    head: ObjectId,
    now: DateTime<Utc>,
) -> Result<ScoreInput, ScoreSkip> {
    let changes = changes_between(st.git.as_ref(), dir, base, head, LIMITS).await?;
    let profile = ScoringProfile::default();
    let w = window_inputs(
        &st.store,
        repo_id,
        author_id,
        now,
        profile.history_window_days,
    )
    .await?;
    let changed: Vec<String> = changes.iter().map(|c| c.path.clone()).collect();
    let mut known = (*base_shapes(st, repo_id, dir, base, &changed).await?).clone();
    known.extend(w.removed);
    Ok(ScoreInput {
        changes,
        known,
        history: w.history,
        rules: Default::default(),
        recently_added: w.recently_added,
    })
}

/// Runs the scorer off the async runtime; a panic becomes an error.
pub async fn run_scorer(input: ScoreInput) -> Result<ScoreReport, String> {
    tokio::task::spawn_blocking(move || gg_score::score(&input))
        .await
        .map_err(|e| {
            if e.is_panic() {
                let p = e.into_panic();
                let msg = p
                    .downcast_ref::<&str>()
                    .map(|s| s.to_string())
                    .or_else(|| p.downcast_ref::<String>().cloned())
                    .unwrap_or_else(|| "unknown panic".into());
                format!("scorer panicked: {msg}")
            } else {
                format!("scorer cancelled: {e}")
            }
        })
}

/// Outcome of scoring a merge request now.
pub enum Scored {
    Ready {
        report: ScoreReport,
        changes: Vec<FileChange>,
    },
    TooLarge(String),
}

/// Scores the merge request's current `base..head` with fresh history (used at merge time).
pub async fn score_now(st: &AppState, dir: &Path, mr: &MergeRequest) -> Result<Scored, ScoreSkip> {
    let head = mr::oid(&mr.head_oid).map_err(|e| ScoreSkip::Failed(e.message))?;
    let Some(base) = mr.base_oid.as_deref() else {
        return Err(ScoreSkip::Failed("merge request has no merge base".into()));
    };
    let base = mr::oid(base).map_err(|e| ScoreSkip::Failed(e.message))?;
    match build_input(st, dir, mr.repo_id, mr.author_id, base, head, Utc::now()).await {
        Ok(input) => {
            let changes = input.changes.clone();
            let report = run_scorer(input).await.map_err(ScoreSkip::Failed)?;
            Ok(Scored::Ready { report, changes })
        }
        Err(ScoreSkip::TooLarge(m)) => Ok(Scored::TooLarge(m)),
        Err(e) => Err(e),
    }
}

use crate::mr;

/// Queue of merge requests whose preview score must be (re)computed.
pub struct ScoringWorker {
    tx: Mutex<Option<mpsc::UnboundedSender<i64>>>,
    pub shapes: ShapeCache,
    /// Serializes base-shape computations (they are memory and CPU heavy).
    compute: tokio::sync::Mutex<()>,
}

impl Default for ScoringWorker {
    fn default() -> Self {
        ScoringWorker {
            tx: Mutex::new(None),
            shapes: ShapeCache::default(),
            compute: tokio::sync::Mutex::new(()),
        }
    }
}

impl ScoringWorker {
    /// Asks for the preview score of `mr_id` at its current head and base.
    pub fn enqueue(&self, mr_id: i64) {
        if let Some(tx) = self.tx.lock().expect("scoring queue").as_ref() {
            let _ = tx.send(mr_id);
        }
    }

    /// Starts the worker loop for `st` (once; needs a tokio runtime).
    pub fn start(st: &AppState) {
        let mut slot = st.scoring.tx.lock().expect("scoring queue");
        if slot.is_some() || tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let (tx, mut rx) = mpsc::unbounded_channel::<i64>();
        *slot = Some(tx);
        let st = st.clone();
        tokio::spawn(async move {
            let sem = Arc::new(Semaphore::new(WORKERS));
            let busy: Arc<Mutex<HashSet<i64>>> = Default::default();
            while let Some(id) = rx.recv().await {
                if !busy.lock().expect("busy set").insert(id) {
                    // Already running: it re-checks the head when done.
                    continue;
                }
                let (st, sem, busy) = (st.clone(), sem.clone(), busy.clone());
                tokio::spawn(async move {
                    let _permit = sem.acquire_owned().await;
                    loop {
                        match preview(&st, id).await {
                            Ok(true) => continue,
                            Ok(false) => break,
                            Err(e) => {
                                tracing::error!(mr = id, "scoring: {e}");
                                break;
                            }
                        }
                    }
                    busy.lock().expect("busy set").remove(&id);
                });
            }
        });
    }
}

/// Computes the preview row for the merge request's current revisions.
/// Returns `true` when the head moved meanwhile (score again).
async fn preview(st: &AppState, mr_id: i64) -> Result<bool, String> {
    let Some(mr) = st.store.mr_by_id(mr_id).await.map_err(|e| e.to_string())? else {
        return Ok(false);
    };
    let Some(base) = mr.base_oid.clone() else {
        return Ok(false);
    };
    if mr.state != MrState::Open {
        return Ok(false);
    }
    let (row, created) = st
        .store
        .upsert_pending_score(mr.id, &base, &mr.head_oid, SCORER_VERSION as i32)
        .await
        .map_err(|e| e.to_string())?;
    if !created && row.status == "ready" {
        return Ok(false);
    }
    let dir = st.repo_dir(mr.repo_id);
    let (status, report, total, error) = match score_now(st, &dir, &mr).await {
        Ok(Scored::Ready { report, .. }) => {
            let total = report.total_milli as i64;
            let json = serde_json::to_value(&report).map_err(|e| e.to_string())?;
            ("ready", Some(json), Some(total), None)
        }
        Ok(Scored::TooLarge(m)) => ("too_large", None, Some(0), Some(m)),
        Err(ScoreSkip::TooLarge(m)) => ("too_large", None, Some(0), Some(m)),
        Err(ScoreSkip::Failed(m)) => ("failed", None, None, Some(m)),
    };
    st.store
        .finish_score(row.id, status, report, total, error.as_deref())
        .await
        .map_err(|e| e.to_string())?;
    let now = st.store.mr_by_id(mr_id).await.map_err(|e| e.to_string())?;
    Ok(now.is_some_and(|n| {
        n.state == MrState::Open && (n.head_oid != mr.head_oid || n.base_oid != mr.base_oid)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gg_score::FileChange;

    fn change(old: Option<&str>, new: Option<&str>) -> FileChange {
        FileChange {
            path: "src/a.rs".into(),
            old_path: None,
            old: old.map(|s| s.as_bytes().to_vec()),
            new: new.map(|s| s.as_bytes().to_vec()),
        }
    }

    const A: &str = "pub fn a(x: u8) -> u8 { if x > 1 { return 2; } x }\n";
    const AB: &str = "pub fn a(x: u8) -> u8 { if x > 1 { return 2; } x }\npub fn b(y: u8) -> bool { if y == 3 { return true; } check(y) }\n";

    #[test]
    fn shape_delta_added_and_removed() {
        let added = shape_delta(&[change(Some(A), Some(AB))]);
        assert!(!added.is_empty());
        assert!(added.iter().all(|(_, k)| *k == ShapeKind::Added));
        let removed = shape_delta(&[change(Some(AB), Some(A))]);
        assert!(!removed.is_empty());
        assert!(removed.iter().all(|(_, k)| *k == ShapeKind::Removed));
        let a: Vec<_> = added.iter().map(|(s, _)| *s).collect();
        let r: Vec<_> = removed.iter().map(|(s, _)| *s).collect();
        assert_eq!(a, r, "the same unit added, then removed");
        assert!(shape_delta(&[change(Some(A), Some(A))]).is_empty());
        assert!(
            !shape_delta(&[change(None, Some(A))]).is_empty(),
            "new file"
        );
    }

    fn git(dir: &std::path::Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .current_dir(dir)
            .args([
                "-c",
                "user.name=T",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    #[tokio::test]
    async fn oversized_change_is_skipped() {
        let tmp = tempfile::tempdir().unwrap();
        let w = tmp.path();
        git(w, &["init", "-q"]);
        std::fs::write(w.join("keep.rs"), "fn k() {}\n").unwrap();
        git(w, &["add", "-A"]);
        git(w, &["commit", "-q", "-m", "base"]);
        let base: gg_backend::ObjectId = git(w, &["rev-parse", "HEAD"]).parse().unwrap();
        for i in 0..3 {
            std::fs::write(
                w.join(format!("f{i}.rs")),
                format!("fn f{i}() {{}}\n").repeat(100),
            )
            .unwrap();
        }
        git(w, &["add", "-A"]);
        git(w, &["commit", "-q", "-m", "head"]);
        let head: gg_backend::ObjectId = git(w, &["rev-parse", "HEAD"]).parse().unwrap();
        let be = gg_git::NativeBackend;
        let dir = w.join(".git");
        let ok = changes_between(
            &be,
            &dir,
            base,
            head,
            Limits {
                max_files: 3,
                max_bytes: 1 << 20,
            },
        )
        .await
        .unwrap();
        assert_eq!(ok.len(), 3);
        assert!(ok.iter().all(|c| c.old.is_none() && c.new.is_some()));
        let files = changes_between(
            &be,
            &dir,
            base,
            head,
            Limits {
                max_files: 2,
                max_bytes: 1 << 20,
            },
        )
        .await;
        assert!(matches!(files, Err(ScoreSkip::TooLarge(_))), "{files:?}");
        let bytes = changes_between(
            &be,
            &dir,
            base,
            head,
            Limits {
                max_files: 10,
                max_bytes: 1000,
            },
        )
        .await;
        assert!(matches!(bytes, Err(ScoreSkip::TooLarge(_))), "{bytes:?}");
    }

    #[tokio::test]
    async fn oversized_change_is_rejected_before_reading() {
        let (_t, dir, base, head) = crate::testutil::two_commits(
            &[("a.rs", b"fn a() {}\n".to_vec())],
            &[
                ("a.rs", b"fn b() {}\n".to_vec()),
                ("big.rs", vec![b'/'; 5000]),
            ],
        );
        let be = crate::testutil::Counting::default();
        let r = changes_between(
            &be,
            &dir,
            base,
            head,
            Limits {
                max_files: 10,
                max_bytes: 4000,
            },
        )
        .await;
        assert!(matches!(r, Err(ScoreSkip::TooLarge(_))), "{r:?}");
        assert_eq!(
            be.read_count(),
            0,
            "sizes are checked before any content is read"
        );
    }

    #[tokio::test]
    async fn base_files_respect_budget_and_prefer_nearby() {
        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        for i in 0..6 {
            files.push((
                format!("far/f{i}.rs"),
                format!("fn f{i}() {{}}\n").repeat(20).into_bytes(),
            ));
        }
        files.push(("src/near.rs".into(), b"fn near() {}\n".repeat(20)));
        files.push(("src/huge.rs".into(), vec![b' '; 2_000_000]));
        files.push(("README.md".into(), b"docs".to_vec()));
        let refs: Vec<(&str, Vec<u8>)> =
            files.iter().map(|(p, c)| (p.as_str(), c.clone())).collect();
        let (_t, dir, _, head) = crate::testutil::two_commits(&[], &refs);
        let be = crate::testutil::Counting::default();
        let tree = be.read_commit(&dir, head).await.unwrap().tree;
        // Room for exactly two ordinary files: the one next to the change comes first.
        let room = (files[6].1.len() + files[0].1.len()) as u64;
        let picked = base_files(
            &be,
            &dir,
            tree,
            &["src/new.rs".to_string()],
            Budget {
                files: 100,
                bytes: room,
            },
        )
        .await
        .unwrap();
        let paths: Vec<&str> = picked.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(paths, ["src/near.rs", "far/f0.rs"]);
        assert_eq!(
            be.read_count(),
            2,
            "huge, non-code and over-budget files are never read"
        );
    }

    #[sqlx::test(migrations = "../gg-store/migrations")]
    async fn build_input_uses_history_window(pool: sqlx::PgPool) {
        use gg_store::{FinalScore, NewUser, Store};
        let store = Store::from_pool(pool.clone());
        let u = store
            .create_user(NewUser {
                username: "alice".into(),
                email: "a@example.test".into(),
                display_name: "A".into(),
                password_hash: None,
                is_admin: false,
            })
            .await
            .unwrap();
        let p = store.create_project("guild", "G", "", u.id).await.unwrap();
        let r = store.create_repo(p.id, "castle").await.unwrap();
        for (src, key, age) in [("old", "src/old.rs", 20_i32), ("new", "src/new.rs", 3_i32)] {
            let m = store
                .create_mr(r.id, u.id, "t", "", src, "main", "aa", Some("bb"))
                .await
                .unwrap();
            let fin = FinalScore {
                status: "ready".into(),
                base_oid: "bb".into(),
                head_oid: "aa".into(),
                scorer_version: 1,
                report: serde_json::json!({}),
                total_milli: 1,
            };
            let shape = if age == 20 { [1u8; 16] } else { [2u8; 16] };
            store
                .merge_mr_tx(gg_store::MergeRecord {
                    mr_id: m.id,
                    merged_by: Some(u.id),
                    method: "merge",
                    merge_commit_oid: None,
                    score: Some(fin),
                    history: &[(key.into(), 5000)],
                    shapes: &[
                        (shape, ShapeKind::Added),
                        ([age as u8; 16], ShapeKind::Removed),
                    ],
                    rewards: None,
                })
                .await
                .unwrap();
            for table in ["score_history SET merged_at", "shape_events SET at"] {
                sqlx::query(&format!(
                    "UPDATE {table} = now() - make_interval(days => $1) WHERE mr_id = $2"
                ))
                .bind(age)
                .bind(m.id)
                .execute(&pool)
                .await
                .unwrap();
            }
        }
        let w = window_inputs(&store, r.id, u.id, chrono::Utc::now(), 14)
            .await
            .unwrap();
        assert_eq!(w.history.keys().collect::<Vec<_>>(), ["src/new.rs"]);
        assert_eq!(w.history["src/new.rs"], 5000);
        assert!(w.recently_added.contains(&gg_score::Fingerprint([2u8; 16])));
        assert!(!w.recently_added.contains(&gg_score::Fingerprint([1u8; 16])));
        assert!(w.removed.contains(&gg_score::Fingerprint([3u8; 16])));
        assert!(!w.removed.contains(&gg_score::Fingerprint([20u8; 16])));
    }
}
