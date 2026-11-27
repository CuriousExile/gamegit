//! Tree diff with rename detection, and merge-base.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub use gg_backend::TreeChange;

use crate::object::{ObjectKind, TreeEntry, bad, parse_commit, parse_tag, parse_tree};
use crate::repo::Repository;
use crate::{GitError, ObjectId};

/// Deepest directory nesting diff and merge follow; deeper trees are refused
/// with an error (instead of exhausting the thread's stack).
pub const MAX_TREE_DEPTH: usize = 256;

/// Minimum similarity (percent) for a delete/add pair to count as a rename (git's `-M`).
pub const RENAME_THRESHOLD: u8 = 50;
/// Above this many delete × add candidate pairs, only exact renames are detected.
const MAX_RENAME_PAIRS: usize = 250_000;

/// The tree a commit, tag or tree id stands for.
pub fn tree_of(repo: &Repository, id: ObjectId) -> Result<ObjectId, GitError> {
    let mut cur = id;
    for _ in 0..64 {
        let (kind, data) = repo
            .odb
            .read(&cur)?
            .ok_or_else(|| bad(format!("missing object {cur}")))?;
        match kind {
            ObjectKind::Tree => return Ok(cur),
            ObjectKind::Commit => return Ok(parse_commit(&data)?.tree),
            ObjectKind::Tag => cur = parse_tag(&data)?.object,
            ObjectKind::Blob => return Err(bad(format!("{id} is a blob, not a tree"))),
        }
    }
    Err(bad("tag chain too long"))
}

fn entries(repo: &Repository, tree: Option<ObjectId>) -> Result<Vec<TreeEntry>, GitError> {
    let Some(t) = tree else { return Ok(Vec::new()) };
    let (_, data) = repo
        .odb
        .read(&t)?
        .ok_or_else(|| bad(format!("missing tree {t}")))?;
    parse_tree(&data)
}

fn join(prefix: &str, name: &[u8]) -> String {
    let n = String::from_utf8_lossy(name);
    if prefix.is_empty() {
        n.into_owned()
    } else {
        format!("{prefix}/{n}")
    }
}

/// Recursive file-level diff of two trees (subtrees with equal ids are skipped).
fn diff_rec(
    repo: &Repository,
    a: Option<ObjectId>,
    b: Option<ObjectId>,
    prefix: &str,
    out: &mut Vec<TreeChange>,
    depth: usize,
) -> Result<(), GitError> {
    if depth > MAX_TREE_DEPTH {
        return Err(bad(format!(
            "tree deeper than {MAX_TREE_DEPTH} levels at {prefix}"
        )));
    }
    if a == b {
        return Ok(());
    }
    let mut map: BTreeMap<Vec<u8>, (Option<TreeEntry>, Option<TreeEntry>)> = BTreeMap::new();
    for e in entries(repo, a)? {
        let key = e.name.clone();
        map.entry(key).or_default().0 = Some(e);
    }
    for e in entries(repo, b)? {
        let key = e.name.clone();
        map.entry(key).or_default().1 = Some(e);
    }
    for (name, (old, new)) in map {
        let path = join(prefix, &name);
        let old_tree = old.as_ref().filter(|e| e.is_tree()).map(|e| e.oid);
        let new_tree = new.as_ref().filter(|e| e.is_tree()).map(|e| e.oid);
        let old_file = old
            .as_ref()
            .filter(|e| !e.is_tree())
            .map(|e| (e.mode, e.oid));
        let new_file = new
            .as_ref()
            .filter(|e| !e.is_tree())
            .map(|e| (e.mode, e.oid));
        if old_tree.is_some() || new_tree.is_some() {
            diff_rec(repo, old_tree, new_tree, &path, out, depth + 1)?;
        }
        if old_file != new_file {
            out.push(TreeChange {
                path,
                old_path: None,
                old: old_file,
                new: new_file,
                similarity: None,
            });
        }
    }
    Ok(())
}

/// Similarity (percent) of two contents: bytes in common lines over the larger size.
fn similarity(a: &[u8], b: &[u8]) -> u8 {
    if a.is_empty() && b.is_empty() {
        return 100;
    }
    let mut lines: BTreeMap<&[u8], u32> = BTreeMap::new();
    for l in a.split_inclusive(|&c| c == b'\n') {
        *lines.entry(l).or_default() += 1;
    }
    let mut common = 0usize;
    for l in b.split_inclusive(|&c| c == b'\n') {
        if let Some(n) = lines.get_mut(l).filter(|n| **n > 0) {
            *n -= 1;
            common += l.len();
        }
    }
    (common * 100 / a.len().max(b.len())) as u8
}

/// Pairs deletions with additions: identical content first, then by similarity.
fn detect_renames(
    repo: &Repository,
    changes: Vec<TreeChange>,
) -> Result<Vec<TreeChange>, GitError> {
    let is_file = |m: u32| m != 0o160000;
    let (mut dels, mut adds, mut rest): (Vec<TreeChange>, Vec<TreeChange>, Vec<TreeChange>) =
        (Vec::new(), Vec::new(), Vec::new());
    for c in changes {
        match (c.old, c.new) {
            (Some((m, _)), None) if is_file(m) => dels.push(c),
            (None, Some((m, _))) if is_file(m) => adds.push(c),
            _ => rest.push(c),
        }
    }
    let mut used_del = vec![false; dels.len()];
    let mut used_add = vec![false; adds.len()];
    let mut renamed = Vec::new();
    let pair = |d: usize, a: usize, score: u8| TreeChange {
        path: adds[a].path.clone(),
        old_path: Some(dels[d].path.clone()),
        old: dels[d].old,
        new: adds[a].new,
        similarity: Some(score),
    };
    // Exact: same blob id.
    let mut by_oid: BTreeMap<ObjectId, Vec<usize>> = BTreeMap::new();
    for (i, d) in dels.iter().enumerate() {
        by_oid.entry(d.old.expect("old").1).or_default().push(i);
    }
    for (a, add) in adds.iter().enumerate() {
        if let Some(ds) = by_oid.get_mut(&add.new.expect("new").1)
            && let Some(pos) = ds.iter().position(|&d| !used_del[d])
        {
            let d = ds.remove(pos);
            used_del[d] = true;
            used_add[a] = true;
            renamed.push(pair(d, a, 100));
        }
    }
    // Similar content, best pairs first.
    let open_d: Vec<usize> = (0..dels.len()).filter(|&d| !used_del[d]).collect();
    let open_a: Vec<usize> = (0..adds.len()).filter(|&a| !used_add[a]).collect();
    if !open_d.is_empty() && !open_a.is_empty() && open_d.len() * open_a.len() <= MAX_RENAME_PAIRS {
        let load = |id: ObjectId| -> Result<Vec<u8>, GitError> {
            Ok(repo.odb.read(&id)?.map(|(_, d)| d).unwrap_or_default())
        };
        let del_data: Vec<Vec<u8>> = open_d
            .iter()
            .map(|&d| load(dels[d].old.expect("old").1))
            .collect::<Result<_, _>>()?;
        let add_data: Vec<Vec<u8>> = open_a
            .iter()
            .map(|&a| load(adds[a].new.expect("new").1))
            .collect::<Result<_, _>>()?;
        let mut cands = Vec::new();
        for (i, dd) in del_data.iter().enumerate() {
            for (j, ad) in add_data.iter().enumerate() {
                let (small, large) = (dd.len().min(ad.len()), dd.len().max(ad.len()));
                if small * 100 < large * RENAME_THRESHOLD as usize {
                    continue;
                }
                let s = similarity(dd, ad);
                if s >= RENAME_THRESHOLD {
                    cands.push((
                        std::cmp::Reverse(s),
                        adds[open_a[j]].path.clone(),
                        dels[open_d[i]].path.clone(),
                        open_d[i],
                        open_a[j],
                    ));
                }
            }
        }
        cands.sort();
        for (std::cmp::Reverse(s), _, _, d, a) in cands {
            if !used_del[d] && !used_add[a] {
                used_del[d] = true;
                used_add[a] = true;
                renamed.push(pair(d, a, s));
            }
        }
    }
    let mut out = rest;
    out.extend(renamed);
    out.extend(
        dels.into_iter()
            .zip(used_del)
            .filter(|(_, u)| !u)
            .map(|(c, _)| c),
    );
    out.extend(
        adds.into_iter()
            .zip(used_add)
            .filter(|(_, u)| !u)
            .map(|(c, _)| c),
    );
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// File changes from `old` to `new` (commits, tags or trees; `None` = empty tree).
pub fn diff_trees(
    repo: &Repository,
    old: Option<ObjectId>,
    new: ObjectId,
    renames: bool,
) -> Result<Vec<TreeChange>, GitError> {
    let a = old.map(|o| tree_of(repo, o)).transpose()?;
    let b = tree_of(repo, new)?;
    let mut out = Vec::new();
    diff_rec(repo, a, Some(b), "", &mut out, 0)?;
    if renames {
        detect_renames(repo, out)
    } else {
        out.sort_by(|x, y| x.path.cmp(&y.path));
        Ok(out)
    }
}

fn parents(repo: &Repository, c: &ObjectId) -> Result<(Vec<ObjectId>, i64), GitError> {
    let (_, data) = repo
        .odb
        .read(c)?
        .ok_or_else(|| bad(format!("missing commit {c}")))?;
    let commit = parse_commit(&data)?;
    let t = commit.commit_time();
    Ok((commit.parents, t))
}

fn ancestors(repo: &Repository, start: ObjectId) -> Result<BTreeSet<ObjectId>, GitError> {
    let mut seen = BTreeSet::new();
    let mut q = VecDeque::from([start]);
    while let Some(c) = q.pop_front() {
        if seen.insert(c) {
            q.extend(parents(repo, &c)?.0);
        }
    }
    Ok(seen)
}

const PARENT1: u8 = 1;
const PARENT2: u8 = 2;
const STALE: u8 = 4;
const RESULT: u8 = 8;

/// git's paint-down-to-common: walks newest-first from both sides and stops as
/// soon as every queued commit is known to be below a common ancestor, so the
/// cost follows the distance to the merge base, not the length of history.
fn paint_down_to_common(
    repo: &Repository,
    a: ObjectId,
    b: ObjectId,
) -> Result<Vec<ObjectId>, GitError> {
    use std::collections::{BinaryHeap, HashMap};
    let mut flags: HashMap<ObjectId, u8> = HashMap::new();
    let mut heap: BinaryHeap<(i64, ObjectId)> = BinaryHeap::new();
    let mut results = Vec::new();
    flags.insert(a, PARENT1);
    heap.push((parents(repo, &a)?.1, a));
    *flags.entry(b).or_default() |= PARENT2;
    heap.push((parents(repo, &b)?.1, b));
    while heap.iter().any(|(_, c)| flags[c] & STALE == 0) {
        let Some((_, c)) = heap.pop() else { break };
        let mut f = flags[&c] & (PARENT1 | PARENT2 | STALE);
        if f & (PARENT1 | PARENT2) == (PARENT1 | PARENT2) {
            if flags[&c] & RESULT == 0 {
                *flags.get_mut(&c).expect("flagged") |= RESULT;
                results.push(c);
            }
            f |= STALE;
        }
        for p in parents(repo, &c)?.0 {
            let pf = flags.entry(p).or_default();
            if *pf & f == f {
                continue;
            }
            *pf |= f;
            heap.push((parents(repo, &p)?.1, p));
        }
    }
    Ok(results
        .into_iter()
        .filter(|c| flags[c] & STALE == 0)
        .collect())
}

/// Best common ancestor of two commits: a common ancestor that is not an
/// ancestor of another common ancestor; ties broken by newest commit time,
/// then smallest id (deterministic for criss-cross histories).
pub fn merge_base(
    repo: &Repository,
    a: ObjectId,
    b: ObjectId,
) -> Result<Option<ObjectId>, GitError> {
    if a == b {
        return Ok(Some(a));
    }
    let mut candidates = paint_down_to_common(repo, a, b)?;
    if candidates.len() > 1 {
        // Criss-cross (rare): drop candidates below another candidate.
        let mut below: BTreeSet<ObjectId> = BTreeSet::new();
        for c in &candidates {
            for p in parents(repo, c)?.0 {
                if !below.contains(&p) {
                    below.extend(ancestors(repo, p)?);
                }
            }
        }
        candidates.retain(|c| !below.contains(c));
    }
    let mut best: Vec<(i64, ObjectId)> = Vec::new();
    for c in candidates {
        best.push((parents(repo, &c)?.1, c));
    }
    best.sort_by(|x, y| y.0.cmp(&x.0).then(x.1.cmp(&y.1)));
    Ok(best.first().map(|(_, c)| *c))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::git;

    struct W {
        _tmp: tempfile::TempDir,
        dir: std::path::PathBuf,
    }

    impl W {
        fn new() -> W {
            let tmp = tempfile::tempdir().unwrap();
            let dir = tmp.path().join("w");
            std::fs::create_dir(&dir).unwrap();
            git(&dir, &["init", "-q"]);
            W { _tmp: tmp, dir }
        }
        fn write(&self, p: &str, c: &str) {
            let path = self.dir.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, c).unwrap();
        }
        fn commit(&self, m: &str) -> ObjectId {
            git(&self.dir, &["add", "-A"]);
            git(&self.dir, &["commit", "-q", "--allow-empty", "-m", m]);
            git(&self.dir, &["rev-parse", "HEAD"]).parse().unwrap()
        }
        fn repo(&self) -> Repository {
            Repository::open(&self.dir.join(".git")).unwrap()
        }
    }

    fn summary(changes: &[TreeChange]) -> Vec<String> {
        changes
            .iter()
            .map(|c| match (&c.old, &c.new, &c.old_path) {
                (None, Some(_), _) => format!("A {}", c.path),
                (Some(_), None, _) => format!("D {}", c.path),
                (Some(_), Some(_), Some(o)) => format!("R {o} -> {}", c.path),
                (Some(a), Some(b), None) if a.0 != b.0 => format!("T {}", c.path),
                _ => format!("M {}", c.path),
            })
            .collect()
    }

    #[test]
    fn diff_add_modify_delete_and_mode_change() {
        let w = W::new();
        w.write("a.txt", "a\n");
        w.write("dir/b.txt", "b\n");
        w.write("run.sh", "echo\n");
        w.write("gone.txt", "bye\n");
        let c1 = w.commit("1");
        w.write("a.txt", "a2\n");
        w.write("dir/new.txt", "n\n");
        std::fs::remove_file(w.dir.join("gone.txt")).unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(w.dir.join("run.sh"), std::fs::Permissions::from_mode(0o755))
                .unwrap();
        }
        let c2 = w.commit("2");
        let repo = w.repo();
        let changes = diff_trees(&repo, Some(c1), c2, true).unwrap();
        assert_eq!(
            summary(&changes),
            vec!["M a.txt", "A dir/new.txt", "D gone.txt", "T run.sh"]
        );
        let root = diff_trees(&repo, None, c1, false).unwrap();
        assert_eq!(root.len(), 4);
        assert!(root.iter().all(|c| c.old.is_none()));
    }

    #[test]
    fn exact_rename_detected() {
        let w = W::new();
        w.write("old/name.rs", "fn main() {}\n");
        let c1 = w.commit("1");
        std::fs::create_dir(w.dir.join("new")).unwrap();
        git(&w.dir, &["mv", "old/name.rs", "new/place.rs"]);
        let c2 = w.commit("2");
        let changes = diff_trees(&w.repo(), Some(c1), c2, true).unwrap();
        assert_eq!(summary(&changes), vec!["R old/name.rs -> new/place.rs"]);
        assert_eq!(changes[0].similarity, Some(100));
        let plain = diff_trees(&w.repo(), Some(c1), c2, false).unwrap();
        assert_eq!(summary(&plain), vec!["A new/place.rs", "D old/name.rs"]);
    }

    #[test]
    fn similar_rename_detected() {
        let w = W::new();
        let body: String = (0..40).map(|i| format!("line number {i}\n")).collect();
        w.write("a.txt", &body);
        let c1 = w.commit("1");
        std::fs::remove_file(w.dir.join("a.txt")).unwrap();
        w.write("b.txt", &body.replace("line number 7\n", "changed line\n"));
        let c2 = w.commit("2");
        let changes = diff_trees(&w.repo(), Some(c1), c2, true).unwrap();
        assert_eq!(summary(&changes), vec!["R a.txt -> b.txt"]);
        assert!(changes[0].similarity.unwrap() >= 90);
    }

    #[test]
    fn dissimilar_is_delete_plus_add() {
        let w = W::new();
        w.write("a.txt", &"alpha\n".repeat(30));
        let c1 = w.commit("1");
        std::fs::remove_file(w.dir.join("a.txt")).unwrap();
        w.write("b.txt", &"omega\n".repeat(30));
        let c2 = w.commit("2");
        let changes = diff_trees(&w.repo(), Some(c1), c2, true).unwrap();
        assert_eq!(summary(&changes), vec!["D a.txt", "A b.txt"]);
    }

    #[test]
    fn merge_base_criss_cross_is_deterministic() {
        let w = W::new();
        let base = w.commit("base");
        git(&w.dir, &["checkout", "-q", "-b", "a"]);
        w.write("a", "1");
        let a1 = w.commit("a1");
        git(&w.dir, &["checkout", "-q", "-b", "b", &base.to_string()]);
        w.write("b", "1");
        let b1 = w.commit("b1");
        // Criss-cross: each side merges the other's first commit.
        git(&w.dir, &["merge", "-q", "--no-edit", "a"]);
        let b2: ObjectId = git(&w.dir, &["rev-parse", "HEAD"]).parse().unwrap();
        git(&w.dir, &["checkout", "-q", "a"]);
        git(&w.dir, &["merge", "-q", "--no-edit", &b1.to_string()]);
        let a2: ObjectId = git(&w.dir, &["rev-parse", "HEAD"]).parse().unwrap();
        let repo = w.repo();
        let m1 = merge_base(&repo, a2, b2).unwrap().unwrap();
        let m2 = merge_base(&repo, b2, a2).unwrap().unwrap();
        assert_eq!(m1, m2);
        assert!(m1 == a1 || m1 == b1);
        assert_eq!(merge_base(&repo, a1, b1).unwrap(), Some(base));
        assert_eq!(merge_base(&repo, base, a2).unwrap(), Some(base));
    }
}
