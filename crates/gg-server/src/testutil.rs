//! Test helpers: a backend that records which blobs are read.

use std::path::Path;
use std::sync::{Arc, Mutex};

use gg_backend::*;

/// Delegates to the native backend and records every blob whose contents are read.
#[derive(Clone, Default)]
pub struct Counting {
    pub reads: Arc<Mutex<Vec<ObjectId>>>,
}

impl Counting {
    pub fn read_count(&self) -> usize {
        self.reads.lock().unwrap().len()
    }
}

#[async_trait::async_trait]
impl GitBackend for Counting {
    async fn init_bare(&self, r: &Path, b: &str) -> Result<(), GitError> {
        gg_git::NativeBackend.init_bare(r, b).await
    }
    async fn list_refs(&self, r: &Path) -> Result<Vec<RefEntry>, GitError> {
        gg_git::NativeBackend.list_refs(r).await
    }
    async fn advertise(&self, r: &Path, s: Service, p: Option<&str>) -> Result<Vec<u8>, GitError> {
        gg_git::NativeBackend.advertise(r, s, p).await
    }
    async fn maintain(&self, r: &Path) -> Result<(), GitError> {
        gg_git::NativeBackend.maintain(r).await
    }
    async fn merge_base(
        &self,
        r: &Path,
        a: ObjectId,
        b: ObjectId,
    ) -> Result<Option<ObjectId>, GitError> {
        gg_git::NativeBackend.merge_base(r, a, b).await
    }
    async fn diff_trees(
        &self,
        r: &Path,
        o: Option<ObjectId>,
        n: ObjectId,
        x: bool,
    ) -> Result<Vec<TreeChange>, GitError> {
        gg_git::NativeBackend.diff_trees(r, o, n, x).await
    }
    async fn read_blob(&self, r: &Path, oid: ObjectId) -> Result<Vec<u8>, GitError> {
        self.reads.lock().unwrap().push(oid);
        gg_git::NativeBackend.read_blob(r, oid).await
    }
    async fn read_blobs(&self, r: &Path, oids: &[ObjectId]) -> Result<Vec<Vec<u8>>, GitError> {
        self.reads.lock().unwrap().extend_from_slice(oids);
        gg_git::NativeBackend.read_blobs(r, oids).await
    }
    async fn blob_size(&self, r: &Path, oid: ObjectId) -> Result<u64, GitError> {
        gg_git::NativeBackend.blob_size(r, oid).await
    }
    async fn merge_commits(
        &self,
        r: &Path,
        a: ObjectId,
        b: ObjectId,
    ) -> Result<MergeOutcome, GitError> {
        gg_git::NativeBackend.merge_commits(r, a, b).await
    }
    async fn commit_tree(
        &self,
        r: &Path,
        t: ObjectId,
        p: &[ObjectId],
        a: &Signature,
        c: &Signature,
        m: &str,
    ) -> Result<ObjectId, GitError> {
        gg_git::NativeBackend.commit_tree(r, t, p, a, c, m).await
    }
    async fn update_ref(
        &self,
        r: &Path,
        n: &str,
        o: Option<ObjectId>,
        x: ObjectId,
    ) -> Result<(), GitError> {
        gg_git::NativeBackend.update_ref(r, n, o, x).await
    }
    async fn resolve(&self, r: &Path, v: &str) -> Result<Option<ObjectId>, GitError> {
        gg_git::NativeBackend.resolve(r, v).await
    }
    async fn read_commit(&self, r: &Path, id: ObjectId) -> Result<CommitInfo, GitError> {
        gg_git::NativeBackend.read_commit(r, id).await
    }
    async fn log(
        &self,
        r: &Path,
        i: ObjectId,
        e: Option<ObjectId>,
        p: Option<&str>,
        s: usize,
        l: usize,
    ) -> Result<Vec<CommitInfo>, GitError> {
        gg_git::NativeBackend.log(r, i, e, p, s, l).await
    }
    async fn read_tree(&self, r: &Path, t: ObjectId) -> Result<Vec<TreeItem>, GitError> {
        gg_git::NativeBackend.read_tree(r, t).await
    }
    async fn lookup_path(
        &self,
        r: &Path,
        c: ObjectId,
        p: &str,
    ) -> Result<Option<TreeItem>, GitError> {
        gg_git::NativeBackend.lookup_path(r, c, p).await
    }
    async fn list_files(&self, r: &Path, t: ObjectId) -> Result<Vec<FileEntry>, GitError> {
        gg_git::NativeBackend.list_files(r, t).await
    }
    async fn write_file(
        &self,
        r: &Path,
        t: ObjectId,
        p: &str,
        c: &[u8],
    ) -> Result<ObjectId, GitError> {
        gg_git::NativeBackend.write_file(r, t, p, c).await
    }
    async fn delete_ref(&self, r: &Path, n: &str, o: ObjectId) -> Result<(), GitError> {
        gg_git::NativeBackend.delete_ref(r, n, o).await
    }
    async fn serve(
        &self,
        r: &Path,
        s: Service,
        p: Option<&str>,
        i: BoxRead,
    ) -> Result<BoxRead, GitError> {
        gg_git::NativeBackend.serve(r, s, p, i).await
    }
}

/// A non-bare repository in a temp dir with `base` and `head` commits; returns (tmp, git dir, base, head).
pub fn two_commits(
    base_files: &[(&str, Vec<u8>)],
    head_files: &[(&str, Vec<u8>)],
) -> (tempfile::TempDir, std::path::PathBuf, ObjectId, ObjectId) {
    let tmp = tempfile::tempdir().unwrap();
    let w = tmp.path().to_path_buf();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(&w)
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
    };
    git(&["init", "-q"]);
    let mut ids = Vec::new();
    for files in [base_files, head_files] {
        for (p, c) in files {
            let path = w.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, c).unwrap();
        }
        git(&["add", "-A"]);
        git(&["commit", "-q", "--allow-empty", "-m", "c"]);
        ids.push(git(&["rev-parse", "HEAD"]).parse::<ObjectId>().unwrap());
    }
    (tmp, w.join(".git"), ids[0], ids[1])
}
