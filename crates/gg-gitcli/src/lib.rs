//! `GitBackend` implementation that delegates to the installed `git` binary.

use std::{
    path::{Path, PathBuf},
    process::Stdio,
};

use gg_backend::{BoxRead, GitBackend, GitError, ObjectId, RefEntry, Service};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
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
