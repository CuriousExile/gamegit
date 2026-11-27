//! Which objects a fetch must send: `objects(wants) − objects(haves)`, with shallow depth.

use std::collections::{BTreeSet, VecDeque};

use crate::object::{ObjectKind, bad, parse_commit, parse_tag, parse_tree};
use crate::odb::ObjectDb;
use crate::{GitError, ObjectId};

#[derive(Clone, Debug, Default)]
pub struct ShallowSpec {
    /// Commits to send counting from each want (1 = just the wants).
    pub depth: Option<u32>,
    /// Commits the client already has as shallow (their parents are missing).
    pub client_shallow: Vec<ObjectId>,
}

#[derive(Clone, Debug, Default)]
pub struct WalkResult {
    pub objects: Vec<(ObjectId, ObjectKind)>,
    /// Path-name hash of trees and blobs (groups similar files for delta search).
    pub name_hashes: std::collections::BTreeMap<ObjectId, u32>,
    pub new_shallow: Vec<ObjectId>,
    pub new_unshallow: Vec<ObjectId>,
}

/// git's pack name hash: later characters weigh most, whitespace ignored.
pub fn name_hash(name: &[u8]) -> u32 {
    let mut h: u32 = 0;
    for &c in name {
        if !c.is_ascii_whitespace() {
            h = (h >> 2).wrapping_add((c as u32) << 24);
        }
    }
    h
}

/// Ancestors of the client's commits, expanded newest-first on demand.
struct HaveSet<'a> {
    odb: &'a ObjectDb,
    shallow: &'a BTreeSet<ObjectId>,
    known: BTreeSet<ObjectId>,
    frontier: std::collections::BinaryHeap<(i64, ObjectId)>,
}

impl<'a> HaveSet<'a> {
    fn new(odb: &'a ObjectDb, shallow: &'a BTreeSet<ObjectId>) -> HaveSet<'a> {
        HaveSet {
            odb,
            shallow,
            known: BTreeSet::new(),
            frontier: std::collections::BinaryHeap::new(),
        }
    }

    fn add(&mut self, c: ObjectId) -> Result<(), GitError> {
        if self.known.insert(c) {
            let (_, data) = read(self.odb, &c)?;
            self.frontier.push((parse_commit(&data)?.commit_time(), c));
        }
        Ok(())
    }

    /// Whether `c` (committed at `time`) is an ancestor of a have.
    fn reaches(&mut self, c: ObjectId, time: i64) -> Result<bool, GitError> {
        while !self.known.contains(&c) {
            let Some(&(t, top)) = self.frontier.peek() else {
                break;
            };
            // Older than `c`: under normal clocks `c` cannot be below. With clock
            // skew this only means sending a few objects the client already has.
            if t < time {
                break;
            }
            self.frontier.pop();
            if self.shallow.contains(&top) {
                continue;
            }
            let (_, data) = read(self.odb, &top)?;
            for p in parse_commit(&data)?.parents {
                if self.odb.contains(&p) {
                    self.add(p)?;
                }
            }
        }
        Ok(self.known.contains(&c))
    }
}

fn read(odb: &ObjectDb, id: &ObjectId) -> Result<(ObjectKind, Vec<u8>), GitError> {
    odb.read(id)?
        .ok_or_else(|| bad(format!("missing object {id}")))
}

/// Peels tags; returns the commit an object points at, if any.
fn peel_to_commit(
    odb: &ObjectDb,
    id: ObjectId,
    tags: &mut Vec<ObjectId>,
) -> Result<Option<ObjectId>, GitError> {
    let mut cur = id;
    for _ in 0..64 {
        let (kind, data) = read(odb, &cur)?;
        match kind {
            ObjectKind::Commit => return Ok(Some(cur)),
            ObjectKind::Tag => {
                tags.push(cur);
                cur = parse_tag(&data)?.object;
            }
            _ => return Ok(None),
        }
    }
    Err(bad("tag chain too long"))
}

/// Adds a tree and everything below it to `set` (iteratively).
fn mark_tree(odb: &ObjectDb, root: ObjectId, set: &mut BTreeSet<ObjectId>) -> Result<(), GitError> {
    let mut stack = vec![root];
    while let Some(t) = stack.pop() {
        if !set.insert(t) {
            continue;
        }
        let (_, data) = read(odb, &t)?;
        for e in parse_tree(&data)? {
            if e.is_gitlink() {
                continue;
            }
            if e.is_tree() {
                stack.push(e.oid);
            } else {
                set.insert(e.oid);
            }
        }
    }
    Ok(())
}

pub fn objects_to_send(
    odb: &ObjectDb,
    wants: &[ObjectId],
    haves: &[ObjectId],
    shallow: &ShallowSpec,
) -> Result<WalkResult, GitError> {
    let client_shallow: BTreeSet<ObjectId> = shallow.client_shallow.iter().copied().collect();

    // Commits the client has, explored lazily newest-first (only as deep as the walk needs).
    let mut have_set = HaveSet::new(odb, &client_shallow);
    let mut have_tips = Vec::new();
    for h in haves {
        if odb.contains(h) {
            let mut ignore = Vec::new();
            if let Some(c) = peel_to_commit(odb, *h, &mut ignore)? {
                have_set.add(c)?;
                have_tips.push(c);
            }
        }
    }

    let mut out = WalkResult::default();
    let mut tags = Vec::new();
    let mut starts = Vec::new();
    // Trees or blobs wanted directly (a tag pointing at a tree, say).
    let mut extra_roots: Vec<ObjectId> = Vec::new();
    for w in wants {
        match peel_to_commit(odb, *w, &mut tags)? {
            Some(c) => starts.push(c),
            None => extra_roots.push(*w),
        }
    }
    for t in &tags {
        out.objects.push((*t, ObjectKind::Tag));
    }

    // Interesting commits, breadth first with depth.
    let mut sent: Vec<ObjectId> = Vec::new();
    let mut seen: BTreeSet<ObjectId> = BTreeSet::new();
    let mut boundary: BTreeSet<ObjectId> = have_tips.iter().copied().collect();
    let mut q: VecDeque<(ObjectId, u32)> = starts.into_iter().map(|c| (c, 1)).collect();
    while let Some((c, d)) = q.pop_front() {
        if !seen.insert(c) {
            continue;
        }
        let (_, data) = read(odb, &c)?;
        let commit = parse_commit(&data)?;
        let has = have_set.reaches(c, commit.commit_time())?;
        if has && !client_shallow.contains(&c) {
            boundary.insert(c);
            // Without a depth request the client's history below is complete. With one
            // (deepen / unshallow), walk on through it toward its shallow boundary.
            if shallow.depth.is_none() || client_shallow.is_empty() {
                continue;
            }
        }
        if !has {
            sent.push(c);
        }
        let at_limit = shallow.depth.is_some_and(|limit| d >= limit);
        if at_limit {
            if !has && !commit.parents.is_empty() && !client_shallow.contains(&c) {
                out.new_shallow.push(c);
            }
            continue;
        }
        if client_shallow.contains(&c) && !commit.parents.is_empty() {
            out.new_unshallow.push(c);
        }
        for p in commit.parents {
            q.push_back((p, d + 1));
        }
    }

    // Trees and blobs the client already has, via the boundary commits.
    let mut uninteresting: BTreeSet<ObjectId> = BTreeSet::new();
    for b in &boundary {
        let (_, data) = read(odb, b)?;
        mark_tree(odb, parse_commit(&data)?.tree, &mut uninteresting)?;
    }

    for c in &sent {
        out.objects.push((*c, ObjectKind::Commit));
    }
    let mut emitted: BTreeSet<ObjectId> = BTreeSet::new();
    let mut roots = Vec::new();
    for c in &sent {
        let (_, data) = read(odb, c)?;
        roots.push(parse_commit(&data)?.tree);
    }
    for r in extra_roots {
        // Peeled tags end at the tag's target; a blob root is sent on its own.
        let mut ignore = Vec::new();
        let mut target = r;
        while let (ObjectKind::Tag, data) = read(odb, &target)? {
            ignore.push(target);
            target = parse_tag(&data)?.object;
        }
        match read(odb, &target)?.0 {
            ObjectKind::Tree => roots.push(target),
            kind => {
                if emitted.insert(target) {
                    out.objects.push((target, kind));
                }
            }
        }
    }
    for root in roots {
        let mut stack = vec![root];
        while let Some(t) = stack.pop() {
            if uninteresting.contains(&t) || !emitted.insert(t) {
                continue;
            }
            out.objects.push((t, ObjectKind::Tree));
            let (_, tdata) = read(odb, &t)?;
            for e in parse_tree(&tdata)?.into_iter().rev() {
                if e.is_gitlink() || uninteresting.contains(&e.oid) {
                    continue;
                }
                out.name_hashes
                    .entry(e.oid)
                    .or_insert_with(|| name_hash(&e.name));
                if e.is_tree() {
                    stack.push(e.oid);
                } else if emitted.insert(e.oid) {
                    out.objects.push((e.oid, ObjectKind::Blob));
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo::Repository;
    use crate::testutil::git;

    fn setup() -> (tempfile::TempDir, Repository, Vec<ObjectId>, Vec<ObjectId>) {
        let tmp = tempfile::tempdir().unwrap();
        let w = tmp.path().join("w");
        std::fs::create_dir(&w).unwrap();
        git(&w, &["init", "-q"]);
        let mut main = Vec::new();
        for i in 0..5 {
            std::fs::write(w.join("f.txt"), format!("v{i}\n")).unwrap();
            git(&w, &["add", "."]);
            git(&w, &["commit", "-q", "-m", &format!("m{i}")]);
            main.push(git(&w, &["rev-parse", "HEAD"]).parse().unwrap());
        }
        git(&w, &["checkout", "-q", "-b", "topic"]);
        let mut topic = Vec::new();
        for i in 0..2 {
            std::fs::create_dir_all(w.join("dir")).unwrap();
            std::fs::write(w.join(format!("dir/t{i}.txt")), format!("t{i}\n")).unwrap();
            git(&w, &["add", "."]);
            git(&w, &["commit", "-q", "-m", &format!("t{i}")]);
            topic.push(git(&w, &["rev-parse", "HEAD"]).parse().unwrap());
        }
        let repo = Repository::open(&w.join(".git")).unwrap();
        (tmp, repo, main, topic)
    }

    #[test]
    fn walk_excludes_haves() {
        let (tmp, repo, main, topic) = setup();
        let r =
            objects_to_send(&repo.odb, &[topic[1]], &[main[4]], &ShallowSpec::default()).unwrap();
        let commits: Vec<ObjectId> = r
            .objects
            .iter()
            .filter(|(_, k)| *k == ObjectKind::Commit)
            .map(|(o, _)| *o)
            .collect();
        assert_eq!(commits.len(), 2);
        assert!(commits.contains(&topic[0]) && commits.contains(&topic[1]));
        // Exactly what `git rev-list --objects topic ^main` lists.
        let w = tmp.path().join("w");
        let expected = git(&w, &["rev-list", "--objects", "topic", "^main"]);
        let mut want: Vec<String> = expected.lines().map(|l| l[..40].to_string()).collect();
        let mut got: Vec<String> = r.objects.iter().map(|(o, _)| o.to_string()).collect();
        want.sort();
        got.sort();
        assert_eq!(got, want);
        assert_eq!(r.objects[0].1, ObjectKind::Commit, "commits come first");
    }

    #[test]
    fn walk_depth_one_marks_shallow() {
        let (_tmp, repo, main, _topic) = setup();
        let spec = ShallowSpec {
            depth: Some(1),
            client_shallow: vec![],
        };
        let r = objects_to_send(&repo.odb, &[main[4]], &[], &spec).unwrap();
        let commits: Vec<ObjectId> = r
            .objects
            .iter()
            .filter(|(_, k)| *k == ObjectKind::Commit)
            .map(|(o, _)| *o)
            .collect();
        assert_eq!(commits, vec![main[4]]);
        assert_eq!(r.new_shallow, vec![main[4]]);
        // Deepening to 3 from a client that is shallow at main[4].
        let spec = ShallowSpec {
            depth: Some(3),
            client_shallow: vec![main[4]],
        };
        let r = objects_to_send(&repo.odb, &[main[4]], &[main[4]], &spec).unwrap();
        let commits: Vec<ObjectId> = r
            .objects
            .iter()
            .filter(|(_, k)| *k == ObjectKind::Commit)
            .map(|(o, _)| *o)
            .collect();
        assert_eq!(commits.len(), 2, "{commits:?}");
        assert!(commits.contains(&main[3]) && commits.contains(&main[2]));
        assert_eq!(r.new_shallow, vec![main[2]]);
        assert_eq!(r.new_unshallow, vec![main[4]]);
    }

    #[test]
    fn unshallow_walks_through_commits_the_client_has() {
        let (_tmp, repo, main, _topic) = setup();
        // Client has main[2..=4] with main[2] shallow; it asks for "infinite" depth.
        let spec = ShallowSpec {
            depth: Some(0x7fff_ffff),
            client_shallow: vec![main[2]],
        };
        let r =
            objects_to_send(&repo.odb, &[main[4]], &[main[4], main[3], main[2]], &spec).unwrap();
        let commits: Vec<ObjectId> = r
            .objects
            .iter()
            .filter(|(_, k)| *k == ObjectKind::Commit)
            .map(|(o, _)| *o)
            .collect();
        assert_eq!(commits, vec![main[1], main[0]]);
        assert_eq!(r.new_unshallow, vec![main[2]]);
        assert!(r.new_shallow.is_empty());
    }
}
