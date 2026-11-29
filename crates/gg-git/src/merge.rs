//! Three-way merge of trees, with line-based content merges.

use std::collections::BTreeMap;

pub use gg_backend::{MergeOutcome, Signature};
use similar::{Algorithm, DiffTag, capture_diff_slices};

use crate::diff::{merge_base, tree_of};
use crate::object::{Commit, ObjectKind, TreeEntry, bad, parse_tree, write_commit, write_tree};
use crate::refs::{RefError, RefUpdate};
use crate::repo::Repository;
use crate::{GitError, ObjectId};

const REGULAR: u32 = 0o100644;
const EXECUTABLE: u32 = 0o100755;

fn lines(b: &[u8]) -> Vec<&[u8]> {
    b.split_inclusive(|&c| c == b'\n').collect()
}

/// Changed regions of `base` → `side`: `(base start, base end, replacement lines)`.
fn hunks<'a>(base: &[&'a [u8]], side: &[&'a [u8]]) -> Vec<(usize, usize, Vec<&'a [u8]>)> {
    let mut out: Vec<(usize, usize, Vec<&'a [u8]>)> = Vec::new();
    for op in capture_diff_slices(Algorithm::Myers, base, side) {
        let (tag, old, new) = op.as_tag_tuple();
        if tag == DiffTag::Equal {
            continue;
        }
        let repl: Vec<&[u8]> = side[new].to_vec();
        match out.last_mut() {
            Some(last) if last.1 == old.start => {
                last.1 = old.end;
                last.2.extend(repl);
            }
            _ => out.push((old.start, old.end, repl)),
        }
    }
    out
}

/// Line-based three-way merge; `None` when both sides change the same or
/// adjacent lines differently (git's conflict rule).
pub fn merge_text(base: &[u8], ours: &[u8], theirs: &[u8]) -> Option<Vec<u8>> {
    if ours == theirs {
        return Some(ours.to_vec());
    }
    if base == ours {
        return Some(theirs.to_vec());
    }
    if base == theirs {
        return Some(ours.to_vec());
    }
    let b = lines(base);
    let (o, t) = (lines(ours), lines(theirs));
    let (ho, ht) = (hunks(&b, &o), hunks(&b, &t));
    let (mut i, mut j, mut pos) = (0, 0, 0);
    let mut out: Vec<u8> = Vec::with_capacity(ours.len().max(theirs.len()));
    loop {
        let next = match (ho.get(i), ht.get(j)) {
            (None, None) => break,
            (Some(a), Some(c)) if a.0 <= c.1 && c.0 <= a.1 => {
                if a == c {
                    i += 1;
                    j += 1;
                    a
                } else {
                    return None;
                }
            }
            (Some(a), Some(c)) if a.0 < c.0 => {
                i += 1;
                a
            }
            (Some(a), None) => {
                i += 1;
                a
            }
            (_, Some(c)) => {
                j += 1;
                c
            }
        };
        for l in &b[pos..next.0] {
            out.extend_from_slice(l);
        }
        for l in &next.2 {
            out.extend_from_slice(l);
        }
        pos = next.1;
    }
    for l in &b[pos..] {
        out.extend_from_slice(l);
    }
    Some(out)
}

fn tree_entries(repo: &Repository, tree: Option<ObjectId>) -> Result<Vec<TreeEntry>, GitError> {
    let Some(t) = tree else { return Ok(Vec::new()) };
    let (_, data) = repo
        .odb
        .read(&t)?
        .ok_or_else(|| bad(format!("missing tree {t}")))?;
    parse_tree(&data)
}

fn blob(repo: &Repository, id: &ObjectId) -> Result<Vec<u8>, GitError> {
    Ok(repo
        .odb
        .read(id)?
        .ok_or_else(|| bad(format!("missing blob {id}")))?
        .1)
}

fn is_file(mode: u32) -> bool {
    mode == REGULAR || mode == EXECUTABLE
}

/// Merges one directory level; `None` = the merged directory is empty.
fn merge_rec(
    repo: &Repository,
    base: Option<ObjectId>,
    ours: Option<ObjectId>,
    theirs: Option<ObjectId>,
    prefix: &str,
    conflicts: &mut Vec<String>,
    depth: usize,
) -> Result<Option<ObjectId>, GitError> {
    if depth > crate::diff::MAX_TREE_DEPTH {
        return Err(bad(format!(
            "tree deeper than {} levels at {prefix}",
            crate::diff::MAX_TREE_DEPTH
        )));
    }
    type Three = (Option<TreeEntry>, Option<TreeEntry>, Option<TreeEntry>);
    let mut names: BTreeMap<Vec<u8>, Three> = BTreeMap::new();
    for e in tree_entries(repo, base)? {
        let k = e.name.clone();
        names.entry(k).or_default().0 = Some(e);
    }
    for e in tree_entries(repo, ours)? {
        let k = e.name.clone();
        names.entry(k).or_default().1 = Some(e);
    }
    for e in tree_entries(repo, theirs)? {
        let k = e.name.clone();
        names.entry(k).or_default().2 = Some(e);
    }
    let key = |e: &Option<TreeEntry>| e.as_ref().map(|e| (e.mode, e.oid));
    let mut merged: Vec<TreeEntry> = Vec::new();
    for (name, (b, o, t)) in names {
        let path = if prefix.is_empty() {
            String::from_utf8_lossy(&name).into_owned()
        } else {
            format!("{prefix}/{}", String::from_utf8_lossy(&name))
        };
        let chosen: Option<TreeEntry> = if key(&o) == key(&t) {
            o
        } else if key(&b) == key(&o) {
            t
        } else if key(&b) == key(&t) {
            o
        } else {
            let tree_of_entry =
                |e: &Option<TreeEntry>| e.as_ref().filter(|e| e.is_tree()).map(|e| e.oid);
            match (&o, &t) {
                (Some(oe), Some(te)) if oe.is_tree() && te.is_tree() => merge_rec(
                    repo,
                    tree_of_entry(&b),
                    Some(oe.oid),
                    Some(te.oid),
                    &path,
                    conflicts,
                    depth + 1,
                )?
                .map(|oid| TreeEntry {
                    mode: 0o40000,
                    name: name.clone(),
                    oid,
                }),
                (Some(oe), Some(te))
                    if is_file(oe.mode)
                        && is_file(te.mode)
                        && b.as_ref().is_some_and(|be| is_file(be.mode)) =>
                {
                    let be = b.as_ref().expect("base");
                    let mode = if oe.mode == te.mode {
                        Some(oe.mode)
                    } else if be.mode == oe.mode {
                        Some(te.mode)
                    } else if be.mode == te.mode {
                        Some(oe.mode)
                    } else {
                        None
                    };
                    let content = if oe.oid == te.oid {
                        Some(oe.oid)
                    } else {
                        let (bd, od, td) = (
                            blob(repo, &be.oid)?,
                            blob(repo, &oe.oid)?,
                            blob(repo, &te.oid)?,
                        );
                        let binary = [&bd, &od, &td]
                            .iter()
                            .any(|d| d[..d.len().min(8000)].contains(&0));
                        match (binary, merge_text(&bd, &od, &td)) {
                            (false, Some(m)) => Some(repo.odb.write_loose(ObjectKind::Blob, &m)?),
                            _ => None,
                        }
                    };
                    match (mode, content) {
                        (Some(mode), Some(oid)) => Some(TreeEntry {
                            mode,
                            name: name.clone(),
                            oid,
                        }),
                        _ => {
                            conflicts.push(path);
                            o
                        }
                    }
                }
                _ => {
                    // add/add, delete/modify, file/directory, links: not mergeable.
                    conflicts.push(path);
                    o
                }
            }
        };
        if let Some(e) = chosen {
            merged.push(e);
        }
    }
    if merged.is_empty() {
        return Ok(None);
    }
    Ok(Some(
        repo.odb
            .write_loose(ObjectKind::Tree, &write_tree(&merged))?,
    ))
}

/// Three-way merge of trees (or commits/tags standing for trees).
pub fn merge_trees(
    repo: &Repository,
    base: Option<ObjectId>,
    ours: ObjectId,
    theirs: ObjectId,
) -> Result<MergeOutcome, GitError> {
    let b = base.map(|x| tree_of(repo, x)).transpose()?;
    let (o, t) = (tree_of(repo, ours)?, tree_of(repo, theirs)?);
    let mut conflicts = Vec::new();
    let tree = merge_rec(repo, b, Some(o), Some(t), "", &mut conflicts, 0)?;
    if conflicts.is_empty() {
        let tree = match tree {
            Some(t) => t,
            None => repo.odb.write_loose(ObjectKind::Tree, b"")?,
        };
        Ok(MergeOutcome::Clean(tree))
    } else {
        conflicts.sort();
        conflicts.dedup();
        Ok(MergeOutcome::Conflicts(conflicts))
    }
}

/// Merges two commits over their merge base (unrelated histories are refused, like git).
pub fn merge_commits(
    repo: &Repository,
    ours: ObjectId,
    theirs: ObjectId,
) -> Result<MergeOutcome, GitError> {
    let base = merge_base(repo, ours, theirs)?
        .ok_or_else(|| bad("refusing to merge unrelated histories"))?;
    merge_trees(repo, Some(base), ours, theirs)
}

/// Removes what git's ident code removes: `<`, `>` and newlines, plus surrounding space.
fn clean_ident(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(c, '<' | '>' | '\n'))
        .collect::<String>()
        .trim()
        .to_string()
}

pub fn format_signature(s: &Signature) -> Vec<u8> {
    let sign = if s.offset_minutes < 0 { '-' } else { '+' };
    let m = s.offset_minutes.unsigned_abs();
    format!(
        "{} <{}> {} {sign}{:02}{:02}",
        clean_ident(&s.name),
        clean_ident(&s.email),
        s.time,
        m / 60,
        m % 60
    )
    .into_bytes()
}

/// Writes a commit object (message stored exactly as given).
pub fn commit_tree(
    repo: &Repository,
    tree: ObjectId,
    parents: &[ObjectId],
    author: &Signature,
    committer: &Signature,
    message: &str,
) -> Result<ObjectId, GitError> {
    if !matches!(repo.odb.read(&tree)?, Some((ObjectKind::Tree, _))) {
        return Err(bad(format!("{tree} is not a tree")));
    }
    let c = Commit {
        tree,
        parents: parents.to_vec(),
        author: format_signature(author),
        committer: format_signature(committer),
        extra: Vec::new(),
        message: message.as_bytes().to_vec(),
    };
    repo.odb.write_loose(ObjectKind::Commit, &write_commit(&c))
}

/// Compare-and-swap update of one ref (`old: None` = must not exist yet).
pub fn update_ref(
    repo: &Repository,
    name: &str,
    old: Option<ObjectId>,
    new: ObjectId,
) -> Result<(), GitError> {
    let res = repo.refs.transaction(
        &[RefUpdate {
            name: name.to_string(),
            old,
            new: Some(new),
        }],
        true,
    );
    match res.into_iter().next().expect("one result") {
        Ok(()) => Ok(()),
        Err(RefError::Io(e)) => Err(GitError::Process(e)),
        Err(e) => Err(GitError::Protocol(format!("cannot update {name}: {e}"))),
    }
}

/// Replaces the existing blob at `path` below `tree` (mode kept) and writes the
/// changed trees; returns the new root tree.
pub fn write_file(
    repo: &Repository,
    tree: ObjectId,
    path: &str,
    content: &[u8],
) -> Result<ObjectId, GitError> {
    let parts = gg_backend::path_components(path)
        .filter(|p| !p.is_empty())
        .ok_or_else(|| bad(format!("invalid path {path:?}")))?;
    fn rec(
        repo: &Repository,
        tree: ObjectId,
        parts: &[&str],
        content: &[u8],
    ) -> Result<ObjectId, GitError> {
        let mut entries = match repo.odb.read(&tree)? {
            Some((ObjectKind::Tree, data)) => crate::object::parse_tree(&data)?,
            _ => return Err(bad(format!("{tree} is not a tree"))),
        };
        let e = entries
            .iter_mut()
            .find(|e| e.name == parts[0].as_bytes())
            .ok_or_else(|| bad(format!("no such file: {}", parts[0])))?;
        if parts.len() == 1 {
            if e.is_tree() || e.is_gitlink() {
                return Err(bad(format!("{} is not a file", parts[0])));
            }
            e.oid = repo.odb.write_loose(ObjectKind::Blob, content)?;
        } else {
            if !e.is_tree() {
                return Err(bad(format!("{} is not a directory", parts[0])));
            }
            e.oid = rec(repo, e.oid, &parts[1..], content)?;
        }
        repo.odb
            .write_loose(ObjectKind::Tree, &crate::object::write_tree(&entries))
    }
    if parts.len() > crate::diff::MAX_TREE_DEPTH {
        return Err(bad("path too deep"));
    }
    rec(repo, crate::diff::tree_of(repo, tree)?, &parts, content)
}

/// Compare-and-swap delete of one ref.
pub fn delete_ref(repo: &Repository, name: &str, old: ObjectId) -> Result<(), GitError> {
    let res = repo.refs.transaction(
        &[RefUpdate {
            name: name.to_string(),
            old: Some(old),
            new: None,
        }],
        true,
    );
    match res.into_iter().next().expect("one result") {
        Ok(()) => Ok(()),
        Err(RefError::Io(e)) => Err(GitError::Process(e)),
        Err(e) => Err(GitError::Protocol(format!("cannot delete {name}: {e}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_merge(base: &str, ours: &str, theirs: &str) -> Option<String> {
        merge_text(base.as_bytes(), ours.as_bytes(), theirs.as_bytes())
            .map(|v| String::from_utf8(v).unwrap())
    }

    const BASE: &str = "a\nb\nc\nd\ne\nf\ng\n";

    #[test]
    fn non_overlapping_hunks_in_one_file_merge() {
        let ours = BASE.replace("b\n", "B\n");
        let theirs = BASE.replace("f\n", "F\n");
        assert_eq!(
            text_merge(BASE, &ours, &theirs).unwrap(),
            "a\nB\nc\nd\ne\nF\ng\n"
        );
        // Insertions far apart.
        let ours = BASE.replace("a\n", "a\nnew1\n");
        let theirs = BASE.replace("g\n", "g\nnew2\n");
        assert_eq!(
            text_merge(BASE, &ours, &theirs).unwrap(),
            "a\nnew1\nb\nc\nd\ne\nf\ng\nnew2\n"
        );
    }

    #[test]
    fn same_change_both_sides_is_clean() {
        let both = BASE.replace("d\n", "D\n");
        assert_eq!(text_merge(BASE, &both, &both).unwrap(), both);
    }

    #[test]
    fn overlapping_hunks_conflict() {
        assert!(
            text_merge(
                BASE,
                &BASE.replace("d\n", "X\n"),
                &BASE.replace("d\n", "Y\n")
            )
            .is_none()
        );
        assert!(
            text_merge(
                BASE,
                &BASE.replace("c\nd\n", "Q\n"),
                &BASE.replace("d\ne\n", "R\n")
            )
            .is_none()
        );
    }

    #[test]
    fn missing_final_newline_is_preserved() {
        let base = "x\ny\nz";
        assert_eq!(text_merge(base, "X\ny\nz", "x\ny\nZ").unwrap(), "X\ny\nZ");
    }
}
