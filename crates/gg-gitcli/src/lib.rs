//! `GitBackend` implementation that delegates to the installed `git` binary.

use std::{
    path::{Path, PathBuf},
    process::Stdio,
};

use gg_backend::{
    BoxRead, ChangedFile, CommitInfo, EntryKind, FileEntry, GitBackend, GitError, MergeOutcome,
    ObjectId, RefEntry, Service, Signature, TreeChange, TreeItem, check_ref_name,
    parse_commit_info, parse_full_oid, path_components,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::Command,
};

/// Environment variables that would redirect git away from the repository we name explicitly.
const SCRUB_ENV: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_NAMESPACE",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_PROTOCOL",
];

#[derive(Debug, Clone)]
pub struct GitCliBackend {
    git: PathBuf,
}

impl GitCliBackend {
    pub fn new() -> Result<Self, GitError> {
        let path = std::env::var_os("PATH").unwrap_or_default();
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join("git");
            if candidate.is_file() {
                return Ok(GitCliBackend { git: candidate });
            }
        }
        Err(GitError::Process("git binary not found".into()))
    }

    fn cmd(&self, protocol: Option<&str>) -> Command {
        let mut c = Command::new(&self.git);
        for k in SCRUB_ENV {
            c.env_remove(k);
        }
        if let Some(p) = protocol {
            c.env("GIT_PROTOCOL", p);
        }
        c.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        c
    }

    async fn run(&self, mut c: Command) -> Result<Vec<u8>, GitError> {
        let out = c.output().await?;
        if !out.status.success() {
            return Err(GitError::Process(
                String::from_utf8_lossy(&out.stderr).trim().to_string(),
            ));
        }
        Ok(out.stdout)
    }
}

const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
const ZERO_OID: &str = "0000000000000000000000000000000000000000";
const GITLINK_MODE: &str = "160000";

/// Read access to trees and diffs, used by `gamegit score`. Milestone 4 lifts
/// these into `GitBackend`. `repo` may be a bare or a non-bare repository.
impl GitCliBackend {
    fn at(&self, repo: &Path) -> Command {
        let mut c = self.cmd(None);
        c.arg("-C").arg(repo);
        c
    }

    pub async fn merge_base(&self, repo: &Path, a: &str, b: &str) -> Result<ObjectId, GitError> {
        let mut c = self.at(repo);
        c.args(["merge-base", "--end-of-options", a, b]);
        let out = self.run(c).await?;
        String::from_utf8_lossy(&out)
            .trim()
            .parse()
            .map_err(|e: gg_backend::ParseObjectIdError| GitError::Protocol(e.to_string()))
    }

    /// Files that differ between `base` and `head` (no rename detection: the
    /// scorer pairs moved code itself), with both sides' contents.
    pub async fn changed_files(
        &self,
        repo: &Path,
        base: &str,
        head: &str,
    ) -> Result<Vec<ChangedFile>, GitError> {
        let mut c = self.at(repo);
        c.args([
            "diff-tree",
            "-r",
            "-z",
            "--no-renames",
            "--no-commit-id",
            "--end-of-options",
            base,
            head,
        ]);
        let out = self.run(c).await?;
        // Raw format: ":<old mode> <new mode> <old oid> <new oid> <status>\0<path>\0".
        let mut fields = out.split(|&b| b == 0).filter(|f| !f.is_empty());
        let mut entries = Vec::new();
        while let (Some(meta), Some(path)) = (fields.next(), fields.next()) {
            let meta = String::from_utf8_lossy(meta);
            let parts: Vec<&str> = meta.trim_start_matches(':').split(' ').collect();
            let [old_mode, new_mode, old_oid, new_oid, ..] = parts[..] else {
                return Err(GitError::Protocol(format!("bad diff-tree line {meta:?}")));
            };
            let blob = |mode: &str, oid: &str| {
                (oid != ZERO_OID && mode != GITLINK_MODE).then(|| oid.to_string())
            };
            entries.push((
                String::from_utf8_lossy(path).into_owned(),
                blob(old_mode, old_oid),
                blob(new_mode, new_oid),
            ));
        }
        let wanted: Vec<String> = entries
            .iter()
            .flat_map(|(_, o, n)| [o.clone(), n.clone()])
            .flatten()
            .collect();
        let mut blobs = self.cat_blobs(repo, &wanted).await?.into_iter();
        let mut files = Vec::with_capacity(entries.len());
        for (path, o, n) in entries {
            let old = if o.is_some() {
                blobs.next().flatten()
            } else {
                None
            };
            let new = if n.is_some() {
                blobs.next().flatten()
            } else {
                None
            };
            files.push(ChangedFile { path, old, new });
        }
        Ok(files)
    }

    /// All blobs at `rev` whose path passes `keep`, sorted by path.
    pub async fn tree_blobs(
        &self,
        repo: &Path,
        rev: &str,
        keep: &(dyn Fn(&str) -> bool + Sync),
    ) -> Result<Vec<(String, Vec<u8>)>, GitError> {
        let mut c = self.at(repo);
        c.args([
            "ls-tree",
            "-r",
            "-z",
            "--full-tree",
            "--end-of-options",
            rev,
        ]);
        let out = self.run(c).await?;
        let mut picked = Vec::new();
        for entry in out.split(|&b| b == 0).filter(|e| !e.is_empty()) {
            let entry = String::from_utf8_lossy(entry);
            let Some((meta, path)) = entry.split_once('\t') else {
                continue;
            };
            let parts: Vec<&str> = meta.split(' ').collect();
            if parts.get(1) == Some(&"blob") && keep(path) {
                picked.push((path.to_string(), parts[2].to_string()));
            }
        }
        picked.sort();
        let oids: Vec<String> = picked.iter().map(|(_, o)| o.clone()).collect();
        let blobs = self.cat_blobs(repo, &oids).await?;
        Ok(picked
            .into_iter()
            .zip(blobs)
            .filter_map(|((p, _), b)| b.map(|b| (p, b)))
            .collect())
    }

    /// Value of exactly the ref `name` (no DWIM), if it exists.
    async fn exact_ref(&self, repo: &Path, name: &str) -> Result<Option<ObjectId>, GitError> {
        let mut c = self.at(repo);
        c.args(["show-ref", "--verify", "--hash", "--", name]);
        let out = c.output().await?;
        if !out.status.success() {
            return Ok(None);
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().parse().ok())
    }

    /// Follows tags to a commit; `None` for anything else or a missing object.
    async fn peel_commit(&self, repo: &Path, id: ObjectId) -> Result<Option<ObjectId>, GitError> {
        let mut c = self.at(repo);
        c.args(["rev-parse", "--verify", "--quiet", "--end-of-options"])
            .arg(format!("{id}^{{commit}}"));
        let out = c.output().await?;
        if !out.status.success() {
            return Ok(None);
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().parse().ok())
    }

    async fn commits(&self, repo: &Path, ids: &[ObjectId]) -> Result<Vec<CommitInfo>, GitError> {
        let hex: Vec<String> = ids.iter().map(ObjectId::to_string).collect();
        let objs = self.cat_objects(repo, &hex).await?;
        ids.iter()
            .zip(objs)
            .map(|(id, o)| match o {
                Some((kind, data)) if kind == "commit" => parse_commit_info(*id, &data),
                _ => Err(GitError::NotFound),
            })
            .collect()
    }

    /// `ls-tree -l -z` output: `<mode> <type> <oid> <size>\t<path>\0` (size `-` for submodules).
    fn parse_ls_tree_long(out: &[u8]) -> Result<Vec<FileEntry>, GitError> {
        let bad = |m: &str| GitError::Protocol(format!("bad ls-tree line {m:?}"));
        let mut v = Vec::new();
        for rec in out.split(|&b| b == 0).filter(|r| !r.is_empty()) {
            let tab = rec
                .iter()
                .position(|&b| b == b'\t')
                .ok_or_else(|| bad(""))?;
            let meta = String::from_utf8_lossy(&rec[..tab]);
            let parts: Vec<&str> = meta.split_whitespace().collect();
            let [mode, _, oid, size] = parts[..] else {
                return Err(bad(&meta));
            };
            v.push(FileEntry {
                path: String::from_utf8_lossy(&rec[tab + 1..]).into_owned(),
                mode: u32::from_str_radix(mode, 8).map_err(|_| bad(&meta))?,
                oid: oid.parse().map_err(|_| bad(&meta))?,
                size: if size == "-" {
                    0
                } else {
                    size.parse().map_err(|_| bad(&meta))?
                },
            });
        }
        Ok(v)
    }

    /// `ls-tree -z` output: `<mode> <type> <oid>\t<path>\0`.
    fn parse_ls_tree(out: &[u8]) -> Result<Vec<(u32, ObjectId, String)>, GitError> {
        let mut v = Vec::new();
        for rec in out.split(|&b| b == 0).filter(|r| !r.is_empty()) {
            let tab = rec
                .iter()
                .position(|&b| b == b'\t')
                .ok_or_else(|| GitError::Protocol("bad ls-tree line".into()))?;
            let meta = String::from_utf8_lossy(&rec[..tab]);
            let mut parts = meta.split(' ');
            let (Some(mode), Some(_), Some(oid)) = (parts.next(), parts.next(), parts.next())
            else {
                return Err(GitError::Protocol(format!("bad ls-tree line {meta:?}")));
            };
            let mode = u32::from_str_radix(mode, 8)
                .map_err(|_| GitError::Protocol(format!("bad mode {mode}")))?;
            let oid = oid
                .parse()
                .map_err(|e: gg_backend::ParseObjectIdError| GitError::Protocol(e.to_string()))?;
            v.push((
                mode,
                oid,
                String::from_utf8_lossy(&rec[tab + 1..]).into_owned(),
            ));
        }
        Ok(v)
    }

    /// Contents of many blobs through one `cat-file --batch` process (`None`: missing or not a blob).
    async fn cat_blobs(
        &self,
        repo: &Path,
        oids: &[String],
    ) -> Result<Vec<Option<Vec<u8>>>, GitError> {
        Ok(self
            .cat_objects(repo, oids)
            .await?
            .into_iter()
            .map(|o| o.and_then(|(kind, data)| (kind == "blob").then_some(data)))
            .collect())
    }

    /// `(type, contents)` of many objects through one `cat-file --batch` process.
    async fn cat_objects(
        &self,
        repo: &Path,
        oids: &[String],
    ) -> Result<Vec<Option<(String, Vec<u8>)>>, GitError> {
        if oids.is_empty() {
            return Ok(Vec::new());
        }
        let mut c = self.at(repo);
        c.args(["cat-file", "--batch"]).stdin(Stdio::piped());
        let mut child = c.spawn()?;
        let mut stdin = child.stdin.take().expect("piped stdin");
        let request: Vec<u8> = oids
            .iter()
            .flat_map(|o| format!("{o}\n").into_bytes())
            .collect();
        // Written concurrently: git's output could otherwise fill the pipe and deadlock.
        let writer = tokio::spawn(async move {
            let r = stdin.write_all(&request).await;
            drop(stdin);
            r
        });
        let mut out = BufReader::new(child.stdout.take().expect("piped stdout"));
        let mut blobs = Vec::with_capacity(oids.len());
        for _ in oids {
            let mut header = String::new();
            out.read_line(&mut header).await?;
            let parts: Vec<&str> = header.trim_end().split(' ').collect();
            if parts.get(1) == Some(&"missing") || parts.len() < 3 {
                blobs.push(None);
                continue;
            }
            let size: usize = parts[2]
                .parse()
                .map_err(|_| GitError::Protocol(format!("bad cat-file header {header:?}")))?;
            let mut buf = vec![0u8; size + 1];
            out.read_exact(&mut buf).await?;
            buf.pop();
            blobs.push(Some((parts[1].to_string(), buf)));
        }
        writer
            .await
            .map_err(|e| GitError::Process(e.to_string()))??;
        let status = child.wait().await?;
        if !status.success() {
            return Err(GitError::Process(format!("cat-file exited with {status}")));
        }
        Ok(blobs)
    }
}

/// A private index file path for one plumbing sequence, removed on drop.
struct TempIndex(PathBuf);

impl TempIndex {
    fn new() -> Result<TempIndex, GitError> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let name = format!(
            "gamegit-index-{}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        Ok(TempIndex(std::env::temp_dir().join(name)))
    }
}

impl Drop for TempIndex {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(self.0.with_extension("lock"));
    }
}

fn ensure_repo(repo: &Path) -> Result<(), GitError> {
    if repo.join("objects").is_dir() {
        Ok(())
    } else {
        Err(GitError::NotFound)
    }
}

fn svc_cmd(svc: Service) -> &'static str {
    match svc {
        Service::UploadPack => "upload-pack",
        Service::ReceivePack => "receive-pack",
    }
}

#[async_trait::async_trait]
impl GitBackend for GitCliBackend {
    async fn init_bare(&self, repo: &Path, default_branch: &str) -> Result<(), GitError> {
        if repo.exists() {
            return Err(GitError::Process(format!(
                "repository path {} already exists",
                repo.display()
            )));
        }
        let mut c = self.cmd(None);
        c.arg("init")
            .arg("--quiet")
            .arg("--bare")
            .arg(format!("--initial-branch={default_branch}"))
            .arg(repo);
        self.run(c).await?;
        Ok(())
    }

    async fn list_refs(&self, repo: &Path) -> Result<Vec<RefEntry>, GitError> {
        ensure_repo(repo)?;
        let mut c = self.cmd(None);
        c.arg("--git-dir").arg(repo).args([
            "for-each-ref",
            "--format=%(objectname) %(refname)",
            "refs/",
        ]);
        let out = self.run(c).await?;
        let text = String::from_utf8(out).map_err(|e| GitError::Protocol(e.to_string()))?;
        let mut refs = Vec::new();
        for line in text.lines() {
            let (oid, name) = line
                .split_once(' ')
                .ok_or_else(|| GitError::Protocol(format!("bad ref line {line:?}")))?;
            let oid: ObjectId = oid
                .parse()
                .map_err(|e: gg_backend::ParseObjectIdError| GitError::Protocol(e.to_string()))?;
            refs.push(RefEntry {
                name: name.to_string(),
                oid,
            });
        }
        refs.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(refs)
    }

    async fn merge_base(
        &self,
        repo: &Path,
        a: ObjectId,
        b: ObjectId,
    ) -> Result<Option<ObjectId>, GitError> {
        ensure_repo(repo)?;
        let mut c = self.at(repo);
        c.args([
            "merge-base",
            "--end-of-options",
            &a.to_string(),
            &b.to_string(),
        ]);
        let out = c.output().await?;
        match out.status.code() {
            Some(0) => String::from_utf8_lossy(&out.stdout)
                .trim()
                .parse()
                .map(Some)
                .map_err(|e: gg_backend::ParseObjectIdError| GitError::Protocol(e.to_string())),
            Some(1) if out.stdout.is_empty() => Ok(None),
            _ => Err(GitError::Process(
                String::from_utf8_lossy(&out.stderr).trim().to_string(),
            )),
        }
    }

    async fn diff_trees(
        &self,
        repo: &Path,
        old: Option<ObjectId>,
        new: ObjectId,
        renames: bool,
    ) -> Result<Vec<TreeChange>, GitError> {
        ensure_repo(repo)?;
        let old = old.map_or_else(|| EMPTY_TREE.to_string(), |o| o.to_string());
        let mut c = self.at(repo);
        c.args([
            "diff-tree",
            "-r",
            "-z",
            "--no-commit-id",
            if renames { "-M" } else { "--no-renames" },
            "--end-of-options",
            &old,
            &new.to_string(),
        ]);
        let out = self.run(c).await?;
        let mut fields = out.split(|&b| b == 0).filter(|f| !f.is_empty());
        let mut changes = Vec::new();
        let side = |mode: &str, oid: &str| -> Result<Option<(u32, ObjectId)>, GitError> {
            let m = u32::from_str_radix(mode, 8)
                .map_err(|_| GitError::Protocol(format!("bad mode {mode}")))?;
            if m == 0 {
                return Ok(None);
            }
            let id = oid
                .parse()
                .map_err(|e: gg_backend::ParseObjectIdError| GitError::Protocol(e.to_string()))?;
            Ok(Some((m, id)))
        };
        while let Some(meta) = fields.next() {
            let meta = String::from_utf8_lossy(meta).to_string();
            let parts: Vec<&str> = meta.trim_start_matches(':').split(' ').collect();
            let [om, nm, oo, no, status] = parts[..] else {
                return Err(GitError::Protocol(format!("bad diff-tree line {meta:?}")));
            };
            let path = fields
                .next()
                .map(|p| String::from_utf8_lossy(p).into_owned())
                .ok_or_else(|| GitError::Protocol("missing path".into()))?;
            if status.starts_with('R') || status.starts_with('C') {
                let dst = fields
                    .next()
                    .map(|p| String::from_utf8_lossy(p).into_owned())
                    .ok_or_else(|| GitError::Protocol("missing rename target".into()))?;
                changes.push(TreeChange {
                    path: dst,
                    old_path: Some(path),
                    old: side(om, oo)?,
                    new: side(nm, no)?,
                    similarity: status[1..].parse().ok(),
                });
            } else {
                changes.push(TreeChange {
                    path,
                    old_path: None,
                    old: side(om, oo)?,
                    new: side(nm, no)?,
                    similarity: None,
                });
            }
        }
        changes.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(changes)
    }

    async fn read_blob(&self, repo: &Path, oid: ObjectId) -> Result<Vec<u8>, GitError> {
        ensure_repo(repo)?;
        let mut c = self.at(repo);
        c.args(["cat-file", "blob", &oid.to_string()]);
        self.run(c).await
    }

    async fn read_blobs(&self, repo: &Path, oids: &[ObjectId]) -> Result<Vec<Vec<u8>>, GitError> {
        ensure_repo(repo)?;
        let hex: Vec<String> = oids.iter().map(ObjectId::to_string).collect();
        self.cat_objects(repo, &hex)
            .await?
            .into_iter()
            .zip(oids)
            .map(|(o, oid)| match o {
                Some((kind, data)) if kind == "blob" => Ok(data),
                Some(_) => Err(GitError::Protocol(format!("{oid} is not a blob"))),
                None => Err(GitError::NotFound),
            })
            .collect()
    }

    async fn blob_size(&self, repo: &Path, oid: ObjectId) -> Result<u64, GitError> {
        ensure_repo(repo)?;
        let mut c = self.at(repo);
        c.args(["cat-file", "--batch-check=%(objecttype) %(objectsize)"])
            .stdin(Stdio::piped());
        let mut child = c.spawn()?;
        let mut stdin = child.stdin.take().expect("piped stdin");
        stdin.write_all(format!("{oid}\n").as_bytes()).await?;
        drop(stdin);
        let out = child.wait_with_output().await?;
        let line = String::from_utf8_lossy(&out.stdout);
        match line.trim().split_once(' ') {
            Some(("blob", size)) => size
                .parse()
                .map_err(|_| GitError::Protocol(format!("bad size for {oid}"))),
            Some((_, "missing")) | None => Err(GitError::NotFound),
            Some(_) => Err(GitError::Protocol(format!("{oid} is not a blob"))),
        }
    }

    async fn merge_commits(
        &self,
        repo: &Path,
        ours: ObjectId,
        theirs: ObjectId,
    ) -> Result<MergeOutcome, GitError> {
        ensure_repo(repo)?;
        let mut c = self.at(repo);
        c.args([
            "merge-tree",
            "--write-tree",
            "-z",
            "--name-only",
            "--no-messages",
            &ours.to_string(),
            &theirs.to_string(),
        ]);
        let out = c.output().await?;
        let mut fields = out
            .stdout
            .split(|&b| b == 0)
            .filter(|f| !f.is_empty())
            .map(|f| String::from_utf8_lossy(f).into_owned());
        let tree = fields.next();
        match out.status.code() {
            Some(0) => {
                let tree =
                    tree.ok_or_else(|| GitError::Protocol("merge-tree printed no tree".into()))?;
                tree.trim()
                    .parse()
                    .map(MergeOutcome::Clean)
                    .map_err(|e: gg_backend::ParseObjectIdError| GitError::Protocol(e.to_string()))
            }
            Some(1) => {
                let mut paths: Vec<String> = fields.collect();
                paths.sort();
                paths.dedup();
                Ok(MergeOutcome::Conflicts(paths))
            }
            _ => Err(GitError::Process(
                String::from_utf8_lossy(&out.stderr).trim().to_string(),
            )),
        }
    }

    async fn commit_tree(
        &self,
        repo: &Path,
        tree: ObjectId,
        parents: &[ObjectId],
        author: &Signature,
        committer: &Signature,
        message: &str,
    ) -> Result<ObjectId, GitError> {
        ensure_repo(repo)?;
        let date = |s: &Signature| {
            let m = s.offset_minutes.unsigned_abs();
            format!(
                "{} {}{:02}{:02}",
                s.time,
                if s.offset_minutes < 0 { '-' } else { '+' },
                m / 60,
                m % 60
            )
        };
        let mut c = self.at(repo);
        c.args(["commit-tree", "--no-gpg-sign", &tree.to_string()]);
        for p in parents {
            c.arg("-p").arg(p.to_string());
        }
        c.args(["-F", "-"])
            .env("GIT_AUTHOR_NAME", &author.name)
            .env("GIT_AUTHOR_EMAIL", &author.email)
            .env("GIT_AUTHOR_DATE", date(author))
            .env("GIT_COMMITTER_NAME", &committer.name)
            .env("GIT_COMMITTER_EMAIL", &committer.email)
            .env("GIT_COMMITTER_DATE", date(committer))
            .stdin(Stdio::piped());
        let mut child = c.spawn()?;
        let mut stdin = child.stdin.take().expect("piped stdin");
        stdin.write_all(message.as_bytes()).await?;
        drop(stdin);
        let out = child.wait_with_output().await?;
        if !out.status.success() {
            return Err(GitError::Process(
                String::from_utf8_lossy(&out.stderr).trim().to_string(),
            ));
        }
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse()
            .map_err(|e: gg_backend::ParseObjectIdError| GitError::Protocol(e.to_string()))
    }

    async fn update_ref(
        &self,
        repo: &Path,
        name: &str,
        old: Option<ObjectId>,
        new: ObjectId,
    ) -> Result<(), GitError> {
        ensure_repo(repo)?;
        let old = old.map_or_else(|| ZERO_OID.to_string(), |o| o.to_string());
        let mut c = self.at(repo);
        c.args(["update-ref", "--no-deref", name, &new.to_string(), &old]);
        let out = c.output().await?;
        if out.status.success() {
            Ok(())
        } else {
            Err(GitError::Protocol(format!(
                "cannot update {name}: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )))
        }
    }

    async fn resolve(&self, repo: &Path, rev: &str) -> Result<Option<ObjectId>, GitError> {
        ensure_repo(repo)?;
        if let Some(id) = parse_full_oid(rev) {
            return self.peel_commit(repo, id).await;
        }
        for name in [
            rev.to_string(),
            format!("refs/heads/{rev}"),
            format!("refs/tags/{rev}"),
        ] {
            if !name.starts_with("refs/") || !check_ref_name(&name) {
                continue;
            }
            if let Some(id) = self.exact_ref(repo, &name).await? {
                return self.peel_commit(repo, id).await;
            }
        }
        Ok(None)
    }

    async fn read_commit(&self, repo: &Path, id: ObjectId) -> Result<CommitInfo, GitError> {
        ensure_repo(repo)?;
        Ok(self.commits(repo, &[id]).await?.remove(0))
    }

    async fn log(
        &self,
        repo: &Path,
        include: ObjectId,
        exclude: Option<ObjectId>,
        path: Option<&str>,
        skip: usize,
        limit: usize,
    ) -> Result<Vec<CommitInfo>, GitError> {
        ensure_repo(repo)?;
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut c = self.at(repo);
        c.args(["--literal-pathspecs", "rev-list"])
            .arg(format!("--skip={skip}"))
            .arg(format!("--max-count={limit}"))
            .arg("--end-of-options")
            .arg(include.to_string());
        if let Some(x) = exclude {
            c.arg(format!("^{x}"));
        }
        if let Some(p) = path.filter(|p| !p.is_empty()) {
            if path_components(p).is_none() {
                return Err(GitError::Protocol(format!("invalid path {p:?}")));
            }
            c.arg("--").arg(p);
        }
        let out = self.run(c).await?;
        let ids: Vec<ObjectId> = String::from_utf8_lossy(&out)
            .lines()
            .map(|l| {
                l.parse()
                    .map_err(|e: gg_backend::ParseObjectIdError| GitError::Protocol(e.to_string()))
            })
            .collect::<Result<_, _>>()?;
        self.commits(repo, &ids).await
    }

    async fn read_tree(&self, repo: &Path, tree: ObjectId) -> Result<Vec<TreeItem>, GitError> {
        ensure_repo(repo)?;
        let mut c = self.at(repo);
        c.args(["ls-tree", "-z", "--end-of-options", &tree.to_string()]);
        Ok(Self::parse_ls_tree(&self.run(c).await?)?
            .into_iter()
            .map(|(mode, oid, name)| TreeItem {
                name,
                mode,
                oid,
                kind: EntryKind::of_mode(mode),
            })
            .collect())
    }

    async fn lookup_path(
        &self,
        repo: &Path,
        commit: ObjectId,
        path: &str,
    ) -> Result<Option<TreeItem>, GitError> {
        ensure_repo(repo)?;
        let parts = path_components(path)
            .ok_or_else(|| GitError::Protocol(format!("invalid path {path:?}")))?;
        if parts.is_empty() {
            let mut c = self.at(repo);
            c.args(["rev-parse", "--verify", "--end-of-options"])
                .arg(format!("{commit}^{{tree}}"));
            let oid = String::from_utf8_lossy(&self.run(c).await?)
                .trim()
                .parse()
                .map_err(|e: gg_backend::ParseObjectIdError| GitError::Protocol(e.to_string()))?;
            return Ok(Some(TreeItem {
                name: String::new(),
                mode: 0o40000,
                oid,
                kind: EntryKind::Tree,
            }));
        }
        let mut c = self.at(repo);
        c.args(["--literal-pathspecs", "ls-tree", "-z", "--full-tree"])
            .arg(commit.to_string())
            .arg("--")
            .arg(path);
        Ok(Self::parse_ls_tree(&self.run(c).await?)?
            .into_iter()
            .find(|(_, _, p)| p == path)
            .map(|(mode, oid, _)| TreeItem {
                name: parts[parts.len() - 1].to_string(),
                mode,
                oid,
                kind: EntryKind::of_mode(mode),
            }))
    }

    async fn list_files(&self, repo: &Path, tree: ObjectId) -> Result<Vec<FileEntry>, GitError> {
        ensure_repo(repo)?;
        let mut c = self.at(repo);
        c.args([
            "ls-tree",
            "-r",
            "-l",
            "-z",
            "--full-tree",
            "--end-of-options",
            &tree.to_string(),
        ]);
        let mut v: Vec<FileEntry> = Self::parse_ls_tree_long(&self.run(c).await?)?;
        v.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(v)
    }

    async fn write_file(
        &self,
        repo: &Path,
        tree: ObjectId,
        path: &str,
        content: &[u8],
    ) -> Result<ObjectId, GitError> {
        ensure_repo(repo)?;
        let entry = self
            .lookup_path(repo, tree, path)
            .await?
            .filter(|e| e.kind == EntryKind::Blob && !path.is_empty())
            .ok_or_else(|| GitError::Protocol(format!("no such file: {path}")))?;
        let tmp = TempIndex::new()?;
        let with_index = |args: &[&str]| {
            let mut c = self.at(repo);
            c.env("GIT_INDEX_FILE", &tmp.0).args(args);
            c
        };
        self.run(with_index(&["read-tree", &tree.to_string()]))
            .await?;
        let mut c = self.at(repo);
        c.args(["hash-object", "-w", "--no-filters", "--stdin"])
            .stdin(Stdio::piped());
        let mut child = c.spawn()?;
        let mut stdin = child.stdin.take().expect("piped stdin");
        let data = content.to_vec();
        let writer = tokio::spawn(async move {
            let r = stdin.write_all(&data).await;
            drop(stdin);
            r
        });
        let out = child.wait_with_output().await?;
        writer
            .await
            .map_err(|e| GitError::Process(e.to_string()))??;
        if !out.status.success() {
            return Err(GitError::Process(
                String::from_utf8_lossy(&out.stderr).trim().to_string(),
            ));
        }
        let blob = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let info = format!("{:o},{blob},{path}", entry.mode);
        self.run(with_index(&["update-index", "--cacheinfo", &info]))
            .await?;
        String::from_utf8_lossy(&self.run(with_index(&["write-tree"])).await?)
            .trim()
            .parse()
            .map_err(|e: gg_backend::ParseObjectIdError| GitError::Protocol(e.to_string()))
    }

    async fn delete_ref(&self, repo: &Path, name: &str, old: ObjectId) -> Result<(), GitError> {
        ensure_repo(repo)?;
        let mut c = self.at(repo);
        c.args(["update-ref", "-d", "--no-deref", name, &old.to_string()]);
        let out = c.output().await?;
        if out.status.success() {
            Ok(())
        } else {
            Err(GitError::Protocol(format!(
                "cannot delete {name}: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )))
        }
    }

    async fn maintain(&self, repo: &Path) -> Result<(), GitError> {
        ensure_repo(repo)?;
        let mut c = self.cmd(None);
        c.arg("--git-dir")
            .arg(repo)
            .args(["gc", "--quiet", "--prune=never"]);
        self.run(c).await?;
        Ok(())
    }

    async fn advertise(
        &self,
        repo: &Path,
        svc: Service,
        protocol: Option<&str>,
    ) -> Result<Vec<u8>, GitError> {
        ensure_repo(repo)?;
        let mut c = self.cmd(protocol);
        c.arg(svc_cmd(svc))
            .args(["--stateless-rpc", "--advertise-refs"])
            .arg(repo);
        self.run(c).await
    }

    async fn serve(
        &self,
        repo: &Path,
        svc: Service,
        protocol: Option<&str>,
        mut input: BoxRead,
    ) -> Result<BoxRead, GitError> {
        ensure_repo(repo)?;
        let mut c = self.cmd(protocol);
        c.arg(svc_cmd(svc))
            .arg("--stateless-rpc")
            .arg(repo)
            .stdin(Stdio::piped());
        let mut child = c.spawn()?;
        let mut stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        let mut stderr = child.stderr.take().expect("piped stderr");
        let name = svc.name();
        tokio::spawn(async move {
            if let Err(e) = tokio::io::copy(&mut input, &mut stdin).await {
                tracing::debug!("{name}: request stream ended early: {e}");
            }
            let _ = stdin.shutdown().await;
            drop(stdin);
        });
        tokio::spawn(async move {
            let mut err = Vec::new();
            let _ = stderr.read_to_end(&mut err).await;
            match child.wait().await {
                Ok(status) if status.success() => {}
                Ok(status) => tracing::warn!(
                    "{name} exited with {status}: {}",
                    String::from_utf8_lossy(&err).trim()
                ),
                Err(e) => tracing::warn!("{name} wait failed: {e}"),
            }
        });
        Ok(Box::pin(stdout))
    }
}
