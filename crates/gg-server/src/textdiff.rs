//! Line diffs of blob pairs for display.

use serde::Serialize;
use similar::{Algorithm, ChangeTag};

/// Larger sides are not diffed.
pub const MAX_SIDE_BYTES: usize = 1 << 20;
/// Files with more changed lines get no hunks.
pub const MAX_CHANGED_LINES: usize = 20_000;
/// Git's binary heuristic looks at this many leading bytes.
const BINARY_PROBE: usize = 8000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LineKind {
    Context,
    Add,
    Del,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiffLine {
    pub kind: LineKind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    /// The line without its `\n` (a `\r` is kept), lossily decoded.
    pub text: String,
    /// The line is the last of its side and has no trailing newline.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_newline: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hunk {
    pub old_start: u32,
    pub old_lines: u32,
    pub new_start: u32,
    pub new_lines: u32,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BlobDiff {
    pub hunks: Vec<Hunk>,
    pub additions: u32,
    pub deletions: u32,
    pub binary: bool,
    pub too_large: bool,
}

/// Git's rule: a NUL byte among the first 8000 bytes.
pub fn is_binary(data: &[u8]) -> bool {
    data[..data.len().min(BINARY_PROBE)].contains(&0)
}

fn lines(data: &[u8]) -> Vec<&[u8]> {
    data.split_inclusive(|&b| b == b'\n').collect()
}

fn display(line: &[u8]) -> (String, bool) {
    match line.strip_suffix(b"\n") {
        Some(l) => (String::from_utf8_lossy(l).into_owned(), false),
        None => (String::from_utf8_lossy(line).into_owned(), true),
    }
}

/// Unified-diff hunks from `old` to `new` (`None` = absent) with `context` lines.
pub fn diff_blobs(old: Option<&[u8]>, new: Option<&[u8]>, context: usize) -> BlobDiff {
    let (old, new) = (old.unwrap_or_default(), new.unwrap_or_default());
    if is_binary(old) || is_binary(new) {
        return BlobDiff {
            binary: true,
            ..Default::default()
        };
    }
    if old.len() > MAX_SIDE_BYTES || new.len() > MAX_SIDE_BYTES {
        return BlobDiff {
            too_large: true,
            ..Default::default()
        };
    }
    let (a, b) = (lines(old), lines(new));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let ops = similar::capture_diff_slices_deadline(Algorithm::Myers, &a, &b, Some(deadline));
    let mut out = BlobDiff::default();
    for op in &ops {
        for c in op.iter_changes(&a, &b) {
            match c.tag() {
                ChangeTag::Insert => out.additions += 1,
                ChangeTag::Delete => out.deletions += 1,
                ChangeTag::Equal => {}
            }
        }
    }
    if (out.additions + out.deletions) as usize > MAX_CHANGED_LINES {
        out.too_large = true;
        return out;
    }
    for group in similar::group_diff_ops(ops, context) {
        let (Some(first), Some(last)) = (group.first(), group.last()) else {
            continue;
        };
        let (os, oe) = (first.old_range().start, last.old_range().end);
        let (ns, ne) = (first.new_range().start, last.new_range().end);
        let start = |s: usize, len: usize| if len == 0 { s as u32 } else { s as u32 + 1 };
        let mut hunk = Hunk {
            old_start: start(os, oe - os),
            old_lines: (oe - os) as u32,
            new_start: start(ns, ne - ns),
            new_lines: (ne - ns) as u32,
            lines: Vec::new(),
        };
        for op in &group {
            for c in op.iter_changes(&a, &b) {
                let (text, no_newline) = display(c.value());
                let kind = match c.tag() {
                    ChangeTag::Equal => LineKind::Context,
                    ChangeTag::Insert => LineKind::Add,
                    ChangeTag::Delete => LineKind::Del,
                };
                hunk.lines.push(DiffLine {
                    kind,
                    old: c.old_index().map(|i| i as u32 + 1),
                    new: c.new_index().map(|i| i as u32 + 1),
                    text,
                    no_newline,
                });
            }
        }
        out.hunks.push(hunk);
    }
    out
}

/// Most files with hunks in one response.
pub const MAX_FILES: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FileStatus {
    Added,
    Deleted,
    Modified,
    Renamed,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileDiff {
    pub path: String,
    pub old_path: Option<String>,
    pub status: FileStatus,
    pub old_oid: Option<String>,
    pub new_oid: Option<String>,
    pub old_mode: Option<String>,
    pub new_mode: Option<String>,
    pub binary: bool,
    pub too_large: bool,
    /// A submodule pointer change (no content to show).
    pub submodule: bool,
    pub additions: u32,
    pub deletions: u32,
    pub hunks: Vec<Hunk>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiffSet {
    pub files: Vec<FileDiff>,
    /// More than [`MAX_FILES`] files changed: the rest are listed without hunks.
    pub truncated: bool,
}

/// Diff of two commits or trees (`old: None` = empty tree), renames detected.
pub async fn diff_commits(
    git: &dyn gg_backend::GitBackend,
    dir: &std::path::Path,
    old: Option<gg_backend::ObjectId>,
    new: gg_backend::ObjectId,
) -> Result<DiffSet, gg_backend::GitError> {
    const GITLINK: u32 = 0o160000;
    let changes = git.diff_trees(dir, old, new, true).await?;
    let truncated = changes.len() > MAX_FILES;
    let mut files = Vec::with_capacity(changes.len());
    for (i, c) in changes.into_iter().enumerate() {
        let status = match (&c.old, &c.new, &c.old_path) {
            (None, _, _) => FileStatus::Added,
            (_, None, _) => FileStatus::Deleted,
            (_, _, Some(_)) => FileStatus::Renamed,
            _ => FileStatus::Modified,
        };
        let submodule = [c.old, c.new]
            .iter()
            .flatten()
            .any(|(mode, _)| *mode == GITLINK);
        let mut d = BlobDiff::default();
        if i < MAX_FILES && !submodule {
            // Sizes first: a huge blob is never loaded just to be summarized.
            let mut too_large = false;
            for (_, oid) in [c.old, c.new].into_iter().flatten() {
                too_large |= git.blob_size(dir, oid).await? > MAX_SIDE_BYTES as u64;
            }
            if too_large {
                d.too_large = true;
            } else {
                let read = |side: Option<(u32, gg_backend::ObjectId)>| async move {
                    match side {
                        Some((_, oid)) => git.read_blob(dir, oid).await.map(Some),
                        None => Ok(None),
                    }
                };
                let (a, b) = (read(c.old).await?, read(c.new).await?);
                d = diff_blobs(a.as_deref(), b.as_deref(), 3);
            }
        }
        let mode = |s: Option<(u32, gg_backend::ObjectId)>| s.map(|(m, _)| format!("{m:06o}"));
        files.push(FileDiff {
            path: c.path,
            old_path: c.old_path,
            status,
            old_oid: c.old.map(|(_, o)| o.to_string()),
            new_oid: c.new.map(|(_, o)| o.to_string()),
            old_mode: mode(c.old),
            new_mode: mode(c.new),
            binary: d.binary,
            too_large: d.too_large,
            submodule,
            additions: d.additions,
            deletions: d.deletions,
            hunks: d.hunks,
        });
    }
    Ok(DiffSet { files, truncated })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(h: &Hunk) -> String {
        h.lines
            .iter()
            .map(|l| match l.kind {
                LineKind::Context => ' ',
                LineKind::Add => '+',
                LineKind::Del => '-',
            })
            .collect()
    }

    #[test]
    fn added_file_is_one_hunk() {
        let d = diff_blobs(None, Some(b"a\nb\nc\n"), 3);
        assert_eq!(
            (d.additions, d.deletions, d.binary, d.too_large),
            (3, 0, false, false)
        );
        assert_eq!(d.hunks.len(), 1);
        let h = &d.hunks[0];
        assert_eq!(
            (h.old_start, h.old_lines, h.new_start, h.new_lines),
            (0, 0, 1, 3)
        );
        assert_eq!(kinds(h), "+++");
        assert_eq!(h.lines[2].new, Some(3));
        assert_eq!(h.lines[2].old, None);
        assert_eq!(h.lines[0].text, "a");
    }

    #[test]
    fn context_three_lines_and_merge_of_close_hunks() {
        let old: String = (1..=30).map(|i| format!("{i}\n")).collect();
        let near = old
            .replace("\n5\n", "\nfive\n")
            .replace("\n9\n", "\nnine\n");
        let d = diff_blobs(Some(old.as_bytes()), Some(near.as_bytes()), 3);
        assert_eq!(d.hunks.len(), 1, "changes 4 lines apart share one hunk");
        let h = &d.hunks[0];
        assert_eq!(
            (h.old_start, h.old_lines, h.new_start, h.new_lines),
            (2, 11, 2, 11)
        );
        let far = old.replace("\n5\n", "\nfive\n").replace("\n25\n", "\nx\n");
        let d = diff_blobs(Some(old.as_bytes()), Some(far.as_bytes()), 3);
        assert_eq!(d.hunks.len(), 2);
        assert_eq!(kinds(&d.hunks[0]), "   -+   ");
        assert_eq!(d.hunks[1].lines[3].old, Some(25));
        assert_eq!(d.hunks[1].lines[4].new, Some(25));
    }

    #[test]
    fn no_newline_at_eof_flag() {
        let d = diff_blobs(Some(b"a\nb"), Some(b"a\nb\n"), 3);
        assert_eq!((d.additions, d.deletions), (1, 1));
        let h = &d.hunks[0];
        let del = h.lines.iter().find(|l| l.kind == LineKind::Del).unwrap();
        assert!(del.no_newline);
        assert_eq!(del.text, "b");
        let add = h.lines.iter().find(|l| l.kind == LineKind::Add).unwrap();
        assert!(!add.no_newline);
    }

    #[test]
    fn binary_detected_by_nul() {
        let d = diff_blobs(Some(b"text\n"), Some(b"bin\0ary"), 3);
        assert!(d.binary);
        assert!(d.hunks.is_empty());
        assert_eq!((d.additions, d.deletions), (0, 0));
        assert!(is_binary(b"\x00"));
        let mut late = vec![b'a'; 9000];
        late.push(0);
        assert!(!is_binary(&late), "only the first 8000 bytes are inspected");
    }

    #[test]
    fn crlf_lines_are_kept_verbatim() {
        let d = diff_blobs(Some(b"a\r\nb\r\n"), Some(b"a\r\nc\r\n"), 3);
        let h = &d.hunks[0];
        assert_eq!(h.lines[0].text, "a\r");
        assert_eq!(h.lines[2].text, "c\r");
        let lossy = diff_blobs(None, Some(b"caf\xe9\n"), 3);
        assert_eq!(lossy.hunks[0].lines[0].text, "caf\u{fffd}");
    }

    #[tokio::test]
    async fn oversized_blobs_are_not_read() {
        let big = vec![b'x'; MAX_SIDE_BYTES + 10];
        let (_t, dir, base, head) = crate::testutil::two_commits(
            &[("small.txt", b"a\n".to_vec())],
            &[("small.txt", b"b\n".to_vec()), ("big.txt", big)],
        );
        let be = crate::testutil::Counting::default();
        let d = diff_commits(&be, &dir, Some(base), head).await.unwrap();
        let big = d.files.iter().find(|f| f.path == "big.txt").unwrap();
        assert!(big.too_large && big.hunks.is_empty());
        assert_eq!(be.read_count(), 2, "only small.txt's two sides are read");
    }

    #[test]
    fn over_limit_is_too_large() {
        let big = vec![b'x'; MAX_SIDE_BYTES + 1];
        let d = diff_blobs(None, Some(&big), 3);
        assert!(d.too_large && d.hunks.is_empty());
        let many: String = (0..MAX_CHANGED_LINES + 1)
            .map(|i| format!("{i}\n"))
            .collect();
        let d = diff_blobs(None, Some(many.as_bytes()), 3);
        assert!(d.too_large && d.hunks.is_empty());
        assert_eq!(
            d.additions as usize,
            MAX_CHANGED_LINES + 1,
            "counts stay exact"
        );
    }
}
