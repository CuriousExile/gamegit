//! Backend-agnostic git types and the `GitBackend` trait.

use std::{collections::BTreeMap, fmt, path::Path, pin::Pin, str::FromStr};

use tokio::io::AsyncRead;

/// A SHA-1 object id.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ObjectId(pub [u8; 20]);

impl fmt::Display for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for b in self.0 {
            write!(f, "{b:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ObjectId({self})")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid object id: {0:?}")]
pub struct ParseObjectIdError(pub String);

impl FromStr for ObjectId {
    type Err = ParseObjectIdError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let bytes = s.as_bytes();
        if bytes.len() != 40 {
            return Err(ParseObjectIdError(s.into()));
        }
        let mut out = [0u8; 20];
        for (i, chunk) in bytes.chunks(2).enumerate() {
            let hi = hex_val(chunk[0]).ok_or_else(|| ParseObjectIdError(s.into()))?;
            let lo = hex_val(chunk[1]).ok_or_else(|| ParseObjectIdError(s.into()))?;
            out[i] = hi << 4 | lo;
        }
        Ok(ObjectId(out))
    }
}

fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefEntry {
    pub name: String,
    pub oid: ObjectId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefUpdate {
    pub name: String,
    pub old: Option<ObjectId>,
    pub new: Option<ObjectId>,
}

/// One file that differs between two commits; `None` = absent on that side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: String,
    pub old: Option<Vec<u8>>,
    pub new: Option<Vec<u8>>,
}

/// One file changed between two trees. Renames carry `old_path` and a similarity in percent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeChange {
    pub path: String,
    pub old_path: Option<String>,
    /// `(mode, blob id)` before; `None` when added.
    pub old: Option<(u32, ObjectId)>,
    /// `(mode, blob id)` after; `None` when deleted.
    pub new: Option<(u32, ObjectId)>,
    pub similarity: Option<u8>,
}

/// Result of a three-way merge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeOutcome {
    /// The merged tree.
    Clean(ObjectId),
    /// Paths that could not be merged automatically, sorted.
    Conflicts(Vec<String>),
}

/// Author or committer identity with time (`offset_minutes` east of UTC).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    pub name: String,
    pub email: String,
    pub time: i64,
    pub offset_minutes: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    UploadPack,
    ReceivePack,
}

impl Service {
    pub fn name(&self) -> &'static str {
        match self {
            Service::UploadPack => "git-upload-pack",
            Service::ReceivePack => "git-receive-pack",
        }
    }
}

pub type BoxRead = Pin<Box<dyn AsyncRead + Send>>;

#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("repository not found")]
    NotFound,
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("protocol: {0}")]
    Protocol(String),
    #[error("process: {0}")]
    Process(String),
}

#[async_trait::async_trait]
pub trait GitBackend: Send + Sync {
    /// Create a bare repository whose HEAD points at `refs/heads/<default_branch>`.
    async fn init_bare(&self, repo: &Path, default_branch: &str) -> Result<(), GitError>;
    /// All refs under `refs/`, sorted by name.
    async fn list_refs(&self, repo: &Path) -> Result<Vec<RefEntry>, GitError>;
    /// Raw ref advertisement for smart HTTP, without the `# service=` preamble.
    async fn advertise(
        &self,
        repo: &Path,
        svc: Service,
        protocol: Option<&str>,
    ) -> Result<Vec<u8>, GitError>;
    /// Repacks the repository into one pack. Unreachable objects are kept.
    /// The caller must hold the repository's push lock.
    async fn maintain(&self, repo: &Path) -> Result<(), GitError>;
    /// Best common ancestor of two commits (`None` for unrelated histories).
    async fn merge_base(
        &self,
        repo: &Path,
        a: ObjectId,
        b: ObjectId,
    ) -> Result<Option<ObjectId>, GitError>;
    /// File changes from `old` to `new` (commits or trees; `None` = empty tree), sorted by path.
    async fn diff_trees(
        &self,
        repo: &Path,
        old: Option<ObjectId>,
        new: ObjectId,
        renames: bool,
    ) -> Result<Vec<TreeChange>, GitError>;
    /// Contents of a blob.
    async fn read_blob(&self, repo: &Path, oid: ObjectId) -> Result<Vec<u8>, GitError>;
    /// Three-way merge of two commits over their merge base.
    async fn merge_commits(
        &self,
        repo: &Path,
        ours: ObjectId,
        theirs: ObjectId,
    ) -> Result<MergeOutcome, GitError>;
    /// Writes a commit object.
    async fn commit_tree(
        &self,
        repo: &Path,
        tree: ObjectId,
        parents: &[ObjectId],
        author: &Signature,
        committer: &Signature,
        message: &str,
    ) -> Result<ObjectId, GitError>;
    /// Compare-and-swap ref update (`old: None` = the ref must not exist).
    async fn update_ref(
        &self,
        repo: &Path,
        name: &str,
        old: Option<ObjectId>,
        new: ObjectId,
    ) -> Result<(), GitError>;
    /// Stateless-RPC request/response, streamed in both directions.
    async fn serve(
        &self,
        repo: &Path,
        svc: Service,
        protocol: Option<&str>,
        input: BoxRead,
    ) -> Result<BoxRead, GitError>;
}

/// Ref changes between two snapshots, sorted by ref name.
pub fn diff_refs(before: &[RefEntry], after: &[RefEntry]) -> Vec<RefUpdate> {
    let mut map: BTreeMap<&str, (Option<ObjectId>, Option<ObjectId>)> = BTreeMap::new();
    for r in before {
        map.entry(&r.name).or_default().0 = Some(r.oid);
    }
    for r in after {
        map.entry(&r.name).or_default().1 = Some(r.oid);
    }
    map.into_iter()
        .filter(|(_, (o, n))| o != n)
        .map(|(name, (old, new))| RefUpdate {
            name: name.to_string(),
            old,
            new,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "0123456789abcdef0123456789abcdef01234567";
    const B: &str = "fedcba9876543210fedcba9876543210fedcba98";

    fn r(name: &str, hex: &str) -> RefEntry {
        RefEntry {
            name: name.into(),
            oid: hex.parse().unwrap(),
        }
    }

    #[test]
    fn object_id_roundtrips_hex() {
        let id: ObjectId = A.parse().unwrap();
        assert_eq!(id.to_string(), A);
        let upper: ObjectId = A.to_uppercase().parse().unwrap();
        assert_eq!(upper, id);
    }

    #[test]
    fn object_id_rejects_bad_hex() {
        assert!(A[..39].parse::<ObjectId>().is_err());
        assert!(
            "zz23456789abcdef0123456789abcdef01234567"
                .parse::<ObjectId>()
                .is_err()
        );
        assert!(format!("{A}0").parse::<ObjectId>().is_err());
    }

    #[test]
    fn diff_refs_detects_create_update_delete() {
        let before = vec![
            r("refs/heads/main", A),
            r("refs/heads/old", A),
            r("refs/tags/v1", A),
        ];
        let after = vec![
            r("refs/heads/main", B),
            r("refs/heads/new", B),
            r("refs/tags/v1", A),
        ];
        let d = diff_refs(&before, &after);
        assert_eq!(
            d,
            vec![
                RefUpdate {
                    name: "refs/heads/main".into(),
                    old: Some(A.parse().unwrap()),
                    new: Some(B.parse().unwrap())
                },
                RefUpdate {
                    name: "refs/heads/new".into(),
                    old: None,
                    new: Some(B.parse().unwrap())
                },
                RefUpdate {
                    name: "refs/heads/old".into(),
                    old: Some(A.parse().unwrap()),
                    new: None
                },
            ]
        );
    }
}
