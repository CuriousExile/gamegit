//! Read access for browsing: revisions, commits, history, trees and file lists.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use gg_backend::{CommitInfo, EntryKind, FileEntry, TreeItem, parse_full_oid, path_components};

use crate::diff::{MAX_TREE_DEPTH, tree_of};
use crate::object::{Commit, ObjectKind, TreeEntry, bad, parse_commit, parse_tag, parse_tree};
use crate::refs::check_ref_name;
use crate::repo::Repository;
use crate::{GitError, ObjectId};

/// Follows tags until a commit; `None` for anything else or a missing object.
fn peel_to_commit(repo: &Repository, id: ObjectId) -> Result<Option<ObjectId>, GitError> {
    let mut cur = id;
    for _ in 0..64 {
        match repo.odb.read(&cur)? {
            Some((ObjectKind::Commit, _)) => return Ok(Some(cur)),
            Some((ObjectKind::Tag, data)) => cur = parse_tag(&data)?.object,
            _ => return Ok(None),
        }
    }
    Ok(None)
}

/// Commit id for a full id, full ref name, branch name or tag name (in that order).
pub fn resolve(repo: &Repository, rev: &str) -> Result<Option<ObjectId>, GitError> {
    if let Some(id) = parse_full_oid(rev) {
        return peel_to_commit(repo, id);
    }
    let candidates = [
        rev.to_string(),
        format!("refs/heads/{rev}"),
        format!("refs/tags/{rev}"),
    ];
    for name in candidates {
        if !name.starts_with("refs/") || !check_ref_name(&name) {
            continue;
        }
        if let Some(id) = repo.refs.read(&name)? {
            return peel_to_commit(repo, id);
        }
    }
    Ok(None)
}

pub use gg_backend::parse_signature;

fn load_commit(repo: &Repository, id: ObjectId) -> Result<Commit, GitError> {
    match repo.odb.read(&id)? {
        Some((ObjectKind::Commit, data)) => parse_commit(&data),
        _ => Err(GitError::NotFound),
    }
}

fn info(id: ObjectId, c: &Commit) -> CommitInfo {
    CommitInfo {
        id,
        tree: c.tree,
        parents: c.parents.clone(),
        author: parse_signature(&c.author),
        committer: parse_signature(&c.committer),
        message: String::from_utf8_lossy(&c.message).into_owned(),
    }
}

/// A commit; `NotFound` if missing or not a commit.
pub fn read_commit(repo: &Repository, id: ObjectId) -> Result<CommitInfo, GitError> {
    Ok(info(id, &load_commit(repo, id)?))
}

fn tree_entries(repo: &Repository, tree: ObjectId) -> Result<Vec<TreeEntry>, GitError> {
    match repo.odb.read(&tree)? {
        Some((ObjectKind::Tree, data)) => parse_tree(&data),
        Some(_) => Err(bad(format!("{tree} is not a tree"))),
        None => Err(GitError::NotFound),
    }
}

fn item(e: &TreeEntry) -> TreeItem {
    TreeItem {
        name: String::from_utf8_lossy(&e.name).into_owned(),
        mode: e.mode,
        oid: e.oid,
        kind: EntryKind::of_mode(e.mode),
    }
}

/// Entries of a tree in git order.
pub fn read_tree(repo: &Repository, tree: ObjectId) -> Result<Vec<TreeItem>, GitError> {
    Ok(tree_entries(repo, tree)?.iter().map(item).collect())
}

/// `(mode, id)` of the entry at `parts` below `tree`.
fn entry_at(
    repo: &Repository,
    tree: ObjectId,
    parts: &[&str],
) -> Result<Option<TreeEntry>, GitError> {
    let mut cur = tree;
    for (i, part) in parts.iter().enumerate() {
        let entries = tree_entries(repo, cur)?;
        let Some(e) = entries.into_iter().find(|e| e.name == part.as_bytes()) else {
            return Ok(None);
        };
        if i + 1 == parts.len() {
            return Ok(Some(e));
        }
        if !e.is_tree() {
            return Ok(None);
        }
        cur = e.oid;
    }
    Ok(None)
}

/// The entry at `path` in a commit's (or tree's) tree; `""` is the root tree itself.
pub fn lookup_path(
    repo: &Repository,
    commit: ObjectId,
    path: &str,
) -> Result<Option<TreeItem>, GitError> {
    let parts = path_components(path).ok_or_else(|| bad(format!("invalid path {path:?}")))?;
    let tree = tree_of(repo, commit)?;
    if parts.is_empty() {
        return Ok(Some(TreeItem {
            name: String::new(),
            mode: 0o40000,
            oid: tree,
            kind: EntryKind::Tree,
        }));
    }
    Ok(entry_at(repo, tree, &parts)?.as_ref().map(item))
}

/// All blobs and submodules below `tree`, sorted by path.
pub fn list_files(repo: &Repository, tree: ObjectId) -> Result<Vec<FileEntry>, GitError> {
    fn rec(
        repo: &Repository,
        tree: ObjectId,
        prefix: &str,
        depth: usize,
        out: &mut Vec<FileEntry>,
    ) -> Result<(), GitError> {
        if depth > MAX_TREE_DEPTH {
            return Err(bad("tree nesting too deep"));
        }
        for e in tree_entries(repo, tree)? {
            let name = String::from_utf8_lossy(&e.name);
            let path = if prefix.is_empty() {
                name.into_owned()
            } else {
                format!("{prefix}/{name}")
            };
            if e.is_tree() {
                rec(repo, e.oid, &path, depth + 1, out)?;
            } else {
                let size = if e.is_gitlink() {
                    0
                } else {
                    match repo.odb.kind_and_size(&e.oid)? {
                        Some((_, size)) => size,
                        None => return Err(bad(format!("missing blob {}", e.oid))),
                    }
                };
                out.push(FileEntry {
                    path,
                    mode: e.mode,
                    oid: e.oid,
                    size,
                });
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    rec(repo, tree_of(repo, tree)?, "", 0, &mut out)?;
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

const UNINTERESTING: u8 = 1;
/// Extra pops after everything queued is uninteresting (git's `SLOP`).
const SLOP: usize = 5;

struct Walk<'r> {
    repo: &'r Repository,
    heap: BinaryHeap<(i64, Reverse<u64>, ObjectId)>,
    flags: HashMap<ObjectId, u8>,
    commits: HashMap<ObjectId, Commit>,
    seq: u64,
}

impl Walk<'_> {
    fn commit(&mut self, id: ObjectId) -> Result<&Commit, GitError> {
        if !self.commits.contains_key(&id) {
            let c = load_commit(self.repo, id)?;
            self.commits.insert(id, c);
        }
        Ok(&self.commits[&id])
    }

    /// Queues `id` once (by committer date, ties in insertion order).
    fn push(&mut self, id: ObjectId, flags: u8) -> Result<(), GitError> {
        if self.flags.contains_key(&id) {
            if flags & UNINTERESTING != 0 {
                self.mark_uninteresting(id);
            }
            return Ok(());
        }
        self.flags.insert(id, flags);
        let t = self.commit(id)?.commit_time();
        self.seq += 1;
        self.heap.push((t, Reverse(self.seq), id));
        Ok(())
    }

    /// Marks `id` and every already-loaded ancestor uninteresting.
    fn mark_uninteresting(&mut self, id: ObjectId) {
        let mut stack = vec![id];
        while let Some(id) = stack.pop() {
            let f = self.flags.entry(id).or_insert(0);
            if *f & UNINTERESTING != 0 {
                continue;
            }
            *f |= UNINTERESTING;
            if let Some(c) = self.commits.get(&id) {
                stack.extend(c.parents.iter().copied());
            }
        }
    }

    fn everybody_uninteresting(&self) -> bool {
        self.heap
            .iter()
            .all(|(_, _, id)| self.flags[id] & UNINTERESTING != 0)
    }
}

fn same_entry(a: &Option<TreeEntry>, b: &Option<TreeEntry>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.mode == b.mode && a.oid == b.oid,
        _ => false,
    }
}

/// `git rev-list include ^exclude [-- path]` in git's default order, paged.
pub fn log(
    repo: &Repository,
    include: ObjectId,
    exclude: Option<ObjectId>,
    path: Option<&str>,
    skip: usize,
    limit: usize,
) -> Result<Vec<CommitInfo>, GitError> {
    let parts = match path.filter(|p| !p.is_empty()) {
        Some(p) => Some(path_components(p).ok_or_else(|| bad(format!("invalid path {p:?}")))?),
        None => None,
    };
    let mut w = Walk {
        repo,
        heap: BinaryHeap::new(),
        flags: HashMap::new(),
        commits: HashMap::new(),
        seq: 0,
    };
    w.push(include, 0)?;
    if let Some(x) = exclude {
        w.push(x, UNINTERESTING)?;
    }
    let limited = exclude.is_some();
    let want = skip.saturating_add(limit);
    let mut shown: Vec<ObjectId> = Vec::new();
    let mut slop = SLOP;
    let mut entries: HashMap<ObjectId, Option<TreeEntry>> = HashMap::new();
    while let Some((_, _, id)) = w.heap.pop() {
        let parents = w.commit(id)?.parents.clone();
        if w.flags[&id] & UNINTERESTING != 0 {
            for p in parents {
                w.push(p, UNINTERESTING)?;
            }
            if w.everybody_uninteresting() {
                slop -= 1;
                if slop == 0 {
                    break;
                }
            } else {
                slop = SLOP;
            }
            continue;
        }
        let (follow, show) = match &parts {
            None => (parents, true),
            Some(parts) => {
                let mut entry =
                    |w: &mut Walk, c: ObjectId| -> Result<Option<TreeEntry>, GitError> {
                        if let Some(e) = entries.get(&c) {
                            return Ok(e.clone());
                        }
                        let tree = w.commit(c)?.tree;
                        let e = entry_at(repo, tree, parts)?;
                        entries.insert(c, e.clone());
                        Ok(e)
                    };
                let mine = entry(&mut w, id)?;
                if parents.is_empty() {
                    (parents, mine.is_some())
                } else {
                    let (mut relevant, mut relevant_change, mut irrelevant_change) =
                        (false, false, false);
                    let mut pruned = None;
                    for &p in &parents {
                        let interesting = w.flags.get(&p).is_none_or(|f| f & UNINTERESTING == 0);
                        let same = same_entry(&mine, &entry(&mut w, p)?);
                        if same && interesting {
                            pruned = Some(p);
                            break;
                        }
                        if interesting {
                            relevant = true;
                            relevant_change |= !same;
                        } else {
                            irrelevant_change |= !same;
                        }
                    }
                    match pruned {
                        Some(p) => (vec![p], false),
                        None => (
                            parents,
                            if relevant {
                                relevant_change
                            } else {
                                irrelevant_change
                            },
                        ),
                    }
                }
            }
        };
        for p in follow {
            w.push(p, 0)?;
        }
        if show {
            shown.push(id);
        }
        // A limited walk ends only after uninteresting pops (git's limit_list).
        if !limited && shown.len() >= want {
            break;
        }
    }
    let page: Vec<ObjectId> = shown
        .into_iter()
        .filter(|id| w.flags[id] & UNINTERESTING == 0)
        .skip(skip)
        .take(limit)
        .collect();
    page.into_iter()
        .map(|id| Ok(info(id, w.commit(id)?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo::Repository;
    use crate::testutil::git;
    use std::path::Path;

    fn at(dir: &Path, t: i64, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .current_dir(dir)
            .args(["-c", "user.name=T", "-c", "user.email=t@example.invalid"])
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "init.defaultBranch=main",
            ])
            .args(args)
            .env("GIT_AUTHOR_DATE", format!("{t} +0000"))
            .env("GIT_COMMITTER_DATE", format!("{t} +0000"))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn change(dir: &Path, t: i64, file: &str, content: &str, msg: &str) {
        std::fs::write(dir.join(file), content).unwrap();
        at(dir, t, &["add", "-A"]);
        at(dir, t, &["commit", "-q", "-m", msg]);
    }

    fn ids(v: &[gg_backend::CommitInfo]) -> Vec<String> {
        v.iter().map(|c| c.id.to_string()).collect()
    }

    fn rev_list(dir: &Path, args: &[&str]) -> Vec<String> {
        let mut a = vec!["rev-list"];
        a.extend_from_slice(args);
        git(dir, &a).lines().map(str::to_string).collect()
    }

    /// Two branches merged twice, with interleaved dates and one tie.
    fn history() -> (tempfile::TempDir, std::path::PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let w = tmp.path().to_path_buf();
        at(&w, 0, &["init", "-q"]);
        let t = 1_600_000_000;
        change(&w, t, "a.txt", "1\n", "a1");
        change(&w, t + 10, "b.txt", "1\n", "b1");
        at(&w, t, &["checkout", "-q", "-b", "side"]);
        change(&w, t + 20, "a.txt", "side\n", "s1 touches a");
        change(&w, t + 40, "c.txt", "1\n", "s2 tie");
        at(&w, t, &["checkout", "-q", "main"]);
        change(&w, t + 30, "b.txt", "2\n", "m1");
        change(&w, t + 40, "b.txt", "3\n", "m2 tie");
        at(
            &w,
            t + 50,
            &["merge", "-q", "--no-ff", "-m", "merge side", "side"],
        );
        at(&w, t, &["checkout", "-q", "side"]);
        change(&w, t + 60, "a.txt", "side2\n", "s3 touches a");
        at(&w, t, &["checkout", "-q", "main"]);
        change(&w, t + 70, "a.txt", "main\n", "m3 touches a");
        // Conflicting merge resolved to content different from both parents.
        let _ = std::process::Command::new("git")
            .current_dir(&w)
            .args(["-c", "user.name=T", "-c", "user.email=t@example.invalid"])
            .args(["merge", "-q", "--no-ff", "side"])
            .output();
        std::fs::write(w.join("a.txt"), "resolved\n").unwrap();
        at(&w, t + 80, &["add", "-A"]);
        at(&w, t + 80, &["commit", "-q", "-m", "merge side again"]);
        change(&w, t + 90, "b.txt", "4\n", "m4");
        (tmp, w)
    }

    #[test]
    fn log_matches_git_rev_list_order() {
        let (_t, w) = history();
        let repo = Repository::open(&w.join(".git")).unwrap();
        let main = resolve(&repo, "main").unwrap().unwrap();
        let side = resolve(&repo, "side").unwrap().unwrap();
        let all = log(&repo, main, None, None, 0, 100).unwrap();
        assert_eq!(ids(&all), rev_list(&w, &["main"]));
        let excl = log(&repo, main, Some(side), None, 0, 100).unwrap();
        assert_eq!(ids(&excl), rev_list(&w, &["main", "^side"]));
        let page = log(&repo, main, None, None, 3, 2).unwrap();
        assert_eq!(
            ids(&page),
            rev_list(&w, &["--skip=3", "--max-count=2", "main"])
        );
        let c = read_commit(&repo, main).unwrap();
        assert_eq!(c.message, "m4\n");
        assert_eq!(c.parents.len(), 1);
        assert!(read_commit(&repo, c.tree).is_err());
    }

    #[test]
    fn path_log_simplifies_merges() {
        let (_t, w) = history();
        let repo = Repository::open(&w.join(".git")).unwrap();
        let main = resolve(&repo, "main").unwrap().unwrap();
        for path in ["a.txt", "b.txt", "c.txt", "missing.txt"] {
            let got = log(&repo, main, None, Some(path), 0, 100).unwrap();
            assert_eq!(ids(&got), rev_list(&w, &["main", "--", path]), "{path}");
        }
        let side = resolve(&repo, "side").unwrap().unwrap();
        let got = log(&repo, main, Some(side), Some("a.txt"), 0, 100).unwrap();
        assert_eq!(ids(&got), rev_list(&w, &["main", "^side", "--", "a.txt"]));
    }
}
