//! Git objects: kinds, hashing, and the tree/commit/tag formats.

use std::fmt;
use std::str::FromStr;

use sha1::{Digest, Sha1};

pub use gg_backend::{GitError, ObjectId};

/// Largest object accepted from disk or the network (2 GiB).
pub const MAX_OBJECT_SIZE: u64 = 2 << 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ObjectKind {
    Commit,
    Tree,
    Blob,
    Tag,
}

impl ObjectKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ObjectKind::Commit => "commit",
            ObjectKind::Tree => "tree",
            ObjectKind::Blob => "blob",
            ObjectKind::Tag => "tag",
        }
    }

    /// Type code in pack entry headers.
    pub fn type_code(self) -> u8 {
        match self {
            ObjectKind::Commit => 1,
            ObjectKind::Tree => 2,
            ObjectKind::Blob => 3,
            ObjectKind::Tag => 4,
        }
    }

    pub fn from_type_code(code: u8) -> Option<ObjectKind> {
        Some(match code {
            1 => ObjectKind::Commit,
            2 => ObjectKind::Tree,
            3 => ObjectKind::Blob,
            4 => ObjectKind::Tag,
            _ => return None,
        })
    }
}

impl fmt::Display for ObjectKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ObjectKind {
    type Err = GitError;
    fn from_str(s: &str) -> Result<Self, GitError> {
        Ok(match s {
            "commit" => ObjectKind::Commit,
            "tree" => ObjectKind::Tree,
            "blob" => ObjectKind::Blob,
            "tag" => ObjectKind::Tag,
            other => return Err(bad(format!("unknown object type {other:?}"))),
        })
    }
}

pub(crate) fn bad(msg: impl Into<String>) -> GitError {
    GitError::Protocol(msg.into())
}

/// The `"<kind> <len>\0"` header git hashes and stores in front of the data.
pub fn header(kind: ObjectKind, len: usize) -> Vec<u8> {
    format!("{} {len}\0", kind.as_str()).into_bytes()
}

pub fn hash_object(kind: ObjectKind, data: &[u8]) -> ObjectId {
    let mut h = Sha1::new();
    h.update(header(kind, data.len()));
    h.update(data);
    ObjectId(h.finalize().into())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeEntry {
    pub mode: u32,
    pub name: Vec<u8>,
    pub oid: ObjectId,
}

impl TreeEntry {
    pub fn is_tree(&self) -> bool {
        self.mode == 0o40000
    }
    pub fn is_gitlink(&self) -> bool {
        self.mode == 0o160000
    }
}

pub fn parse_tree(data: &[u8]) -> Result<Vec<TreeEntry>, GitError> {
    let mut out = Vec::new();
    let mut rest = data;
    while !rest.is_empty() {
        let sp = rest
            .iter()
            .position(|&b| b == b' ')
            .ok_or_else(|| bad("tree: missing mode"))?;
        let mode = std::str::from_utf8(&rest[..sp])
            .ok()
            .and_then(|m| u32::from_str_radix(m, 8).ok())
            .ok_or_else(|| bad("tree: bad mode"))?;
        rest = &rest[sp + 1..];
        let nul = rest
            .iter()
            .position(|&b| b == 0)
            .ok_or_else(|| bad("tree: missing name end"))?;
        let name = rest[..nul].to_vec();
        rest = &rest[nul + 1..];
        if rest.len() < 20 || name.is_empty() {
            return Err(bad("tree: truncated entry"));
        }
        let mut id = [0u8; 20];
        id.copy_from_slice(&rest[..20]);
        rest = &rest[20..];
        out.push(TreeEntry {
            mode,
            name,
            oid: ObjectId(id),
        });
    }
    Ok(out)
}

/// Git's tree order: names compared as if directories ended in `/`.
pub fn tree_order(a: &TreeEntry, b: &TreeEntry) -> std::cmp::Ordering {
    let key = |e: &TreeEntry| {
        let mut k = e.name.clone();
        if e.is_tree() {
            k.push(b'/');
        }
        k
    };
    key(a).cmp(&key(b))
}

pub fn write_tree(entries: &[TreeEntry]) -> Vec<u8> {
    let mut sorted: Vec<&TreeEntry> = entries.iter().collect();
    sorted.sort_by(|a, b| tree_order(a, b));
    let mut out = Vec::new();
    for e in sorted {
        out.extend_from_slice(format!("{:o} ", e.mode).as_bytes());
        out.extend_from_slice(&e.name);
        out.push(0);
        out.extend_from_slice(&e.oid.0);
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub tree: ObjectId,
    pub parents: Vec<ObjectId>,
    pub author: Vec<u8>,
    pub committer: Vec<u8>,
    /// Other headers in order (`encoding`, `gpgsig`, `mergetag`, …); multi-line values joined by `\n`.
    pub extra: Vec<(Vec<u8>, Vec<u8>)>,
    pub message: Vec<u8>,
}

impl Commit {
    /// Committer timestamp (seconds since the epoch), 0 if unparsable.
    pub fn commit_time(&self) -> i64 {
        signature_time(&self.committer)
    }
}

/// Seconds-since-epoch field of `Name <email> <time> <tz>`.
pub fn signature_time(sig: &[u8]) -> i64 {
    let s = String::from_utf8_lossy(sig);
    let mut parts = s.rsplitn(3, ' ');
    let _tz = parts.next();
    parts.next().and_then(|t| t.parse().ok()).unwrap_or(0)
}

/// Header lines and message of a commit or tag.
/// `(key, value)` header lines of a commit or tag.
type Headers = Vec<(Vec<u8>, Vec<u8>)>;

fn split_headers(data: &[u8]) -> Result<(Headers, Vec<u8>), GitError> {
    let mut headers: Headers = Vec::new();
    let mut pos = 0;
    loop {
        if pos >= data.len() {
            return Ok((headers, Vec::new()));
        }
        let end = data[pos..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(data.len(), |i| pos + i);
        let line = &data[pos..end];
        pos = (end + 1).min(data.len() + 1);
        if line.is_empty() {
            let msg = if pos <= data.len() {
                data[pos.min(data.len())..].to_vec()
            } else {
                Vec::new()
            };
            return Ok((headers, msg));
        }
        if let Some(cont) = line.strip_prefix(b" ") {
            let last = headers
                .last_mut()
                .ok_or_else(|| bad("continuation without header"))?;
            last.1.push(b'\n');
            last.1.extend_from_slice(cont);
            continue;
        }
        let sp = line.iter().position(|&b| b == b' ').unwrap_or(line.len());
        let value = if sp < line.len() {
            line[sp + 1..].to_vec()
        } else {
            Vec::new()
        };
        headers.push((line[..sp].to_vec(), value));
    }
}

fn parse_oid(v: &[u8]) -> Result<ObjectId, GitError> {
    std::str::from_utf8(v)
        .ok()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| bad("bad object id"))
}

pub fn parse_commit(data: &[u8]) -> Result<Commit, GitError> {
    let (headers, message) = split_headers(data)?;
    let mut tree = None;
    let mut parents = Vec::new();
    let mut author = None;
    let mut committer = None;
    let mut extra = Vec::new();
    for (k, v) in headers {
        match k.as_slice() {
            b"tree" if tree.is_none() => tree = Some(parse_oid(&v)?),
            b"parent" => parents.push(parse_oid(&v)?),
            b"author" if author.is_none() => author = Some(v),
            b"committer" if committer.is_none() => committer = Some(v),
            _ => extra.push((k, v)),
        }
    }
    Ok(Commit {
        tree: tree.ok_or_else(|| bad("commit without tree"))?,
        parents,
        author: author.unwrap_or_default(),
        committer: committer.unwrap_or_default(),
        extra,
        message,
    })
}

fn push_header(out: &mut Vec<u8>, key: &[u8], value: &[u8]) {
    out.extend_from_slice(key);
    out.push(b' ');
    for (i, line) in value.split(|&b| b == b'\n').enumerate() {
        if i > 0 {
            out.extend_from_slice(b"\n ");
        }
        out.extend_from_slice(line);
    }
    out.push(b'\n');
}

pub fn write_commit(c: &Commit) -> Vec<u8> {
    let mut out = Vec::new();
    push_header(&mut out, b"tree", c.tree.to_string().as_bytes());
    for p in &c.parents {
        push_header(&mut out, b"parent", p.to_string().as_bytes());
    }
    push_header(&mut out, b"author", &c.author);
    push_header(&mut out, b"committer", &c.committer);
    for (k, v) in &c.extra {
        push_header(&mut out, k, v);
    }
    out.push(b'\n');
    out.extend_from_slice(&c.message);
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub object: ObjectId,
    pub kind: ObjectKind,
    pub name: Vec<u8>,
    pub tagger: Option<Vec<u8>>,
    pub message: Vec<u8>,
}

pub fn parse_tag(data: &[u8]) -> Result<Tag, GitError> {
    let (headers, message) = split_headers(data)?;
    let get = |k: &[u8]| headers.iter().find(|(h, _)| h == k).map(|(_, v)| v.clone());
    let kind = get(b"type").ok_or_else(|| bad("tag without type"))?;
    Ok(Tag {
        object: parse_oid(&get(b"object").ok_or_else(|| bad("tag without object"))?)?,
        kind: String::from_utf8_lossy(&kind).parse()?,
        name: get(b"tag").unwrap_or_default(),
        tagger: get(b"tagger"),
        message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oid(s: &str) -> ObjectId {
        s.parse().unwrap()
    }

    #[test]
    fn hash_matches_git() {
        assert_eq!(
            hash_object(ObjectKind::Blob, b"hello"),
            oid("b6fc4c620b67d95f953a5c1c1230aaab5db5a1b0")
        );
        assert_eq!(
            hash_object(ObjectKind::Tree, b""),
            oid("4b825dc642cb6eb9a060e54bf8d69288fbee4904")
        );
        assert_eq!(ObjectKind::from_type_code(3), Some(ObjectKind::Blob));
        assert_eq!(ObjectKind::Tag.type_code(), 4);
        assert_eq!("commit".parse::<ObjectKind>().unwrap(), ObjectKind::Commit);
    }

    #[test]
    fn tree_roundtrip_and_git_order() {
        let a = oid("b6fc4c620b67d95f953a5c1c1230aaab5db5a1b0");
        let entries = vec![
            TreeEntry {
                mode: 0o100644,
                name: b"a.txt".to_vec(),
                oid: a,
            },
            TreeEntry {
                mode: 0o40000,
                name: b"a".to_vec(),
                oid: a,
            },
            TreeEntry {
                mode: 0o100755,
                name: b"a-b".to_vec(),
                oid: a,
            },
        ];
        let data = write_tree(&entries);
        let parsed = parse_tree(&data).unwrap();
        let names: Vec<&[u8]> = parsed.iter().map(|e| e.name.as_slice()).collect();
        // Directories sort as if their name ended in '/': "a-b" < "a.txt" < "a/".
        assert_eq!(names, vec![&b"a-b"[..], b"a.txt", b"a"]);
        assert_eq!(parsed[2].mode, 0o40000);
        assert_eq!(write_tree(&parsed), data);
        assert!(data.starts_with(b"100755 a-b\0"));
        assert!(parse_tree(b"100644 x").is_err());
    }

    const COMMIT: &[u8] = b"tree 4b825dc642cb6eb9a060e54bf8d69288fbee4904\nparent b6fc4c620b67d95f953a5c1c1230aaab5db5a1b0\nauthor A <a@x> 1700000000 +0100\ncommitter C <c@x> 1700000001 +0100\nencoding ISO-8859-1\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n abc\n -----END PGP SIGNATURE-----\n\nSubject\n\nBody with trailing spaces   \n";

    #[test]
    fn commit_roundtrip_preserves_gpgsig_and_message_bytes() {
        let c = parse_commit(COMMIT).unwrap();
        assert_eq!(c.tree, oid("4b825dc642cb6eb9a060e54bf8d69288fbee4904"));
        assert_eq!(
            c.parents,
            vec![oid("b6fc4c620b67d95f953a5c1c1230aaab5db5a1b0")]
        );
        assert_eq!(c.author, b"A <a@x> 1700000000 +0100");
        assert_eq!(c.extra.len(), 2);
        assert_eq!(c.extra[1].0, b"gpgsig");
        assert_eq!(c.message, b"Subject\n\nBody with trailing spaces   \n");
        assert_eq!(write_commit(&c), COMMIT);
        assert_eq!(c.commit_time(), 1700000001);
    }

    #[test]
    fn tag_parse() {
        let data = b"object b6fc4c620b67d95f953a5c1c1230aaab5db5a1b0\ntype commit\ntag v1.0\ntagger T <t@x> 1700000000 +0000\n\nRelease\n";
        let t = parse_tag(data).unwrap();
        assert_eq!(t.kind, ObjectKind::Commit);
        assert_eq!(t.name, b"v1.0");
        assert_eq!(t.tagger.as_deref(), Some(&b"T <t@x> 1700000000 +0000"[..]));
        assert_eq!(t.message, b"Release\n");
    }
}
