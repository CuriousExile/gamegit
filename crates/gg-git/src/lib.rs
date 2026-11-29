//! Native git implementation in git's own on-disk layout.

pub mod browse;
pub mod diff;
pub mod index_pack;
pub mod loose;
pub mod maintain;
pub mod merge;
pub mod object;
pub mod odb;
pub mod pack;
pub mod pktline;
pub mod receive_pack;
pub mod refs;
#[cfg(test)]
mod regressions;
pub mod repo;
#[cfg(test)]
pub(crate) mod testutil;
pub mod upload_pack;
pub mod walk;

pub use gg_backend::{GitError, ObjectId};

use std::io::Write;
use std::path::{Path, PathBuf};

use gg_backend::{BoxRead, CommitInfo, FileEntry, GitBackend, RefEntry, Service, TreeItem};
use tokio_util::io::SyncIoBridge;

use crate::repo::Repository;

/// The native git backend: no `git` binary involved.
#[derive(Debug, Clone, Copy, Default)]
pub struct NativeBackend;

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, GitError> + Send + 'static,
) -> Result<T, GitError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| GitError::Process(format!("worker failed: {e}")))?
}

#[async_trait::async_trait]
impl GitBackend for NativeBackend {
    async fn init_bare(&self, repo: &Path, default_branch: &str) -> Result<(), GitError> {
        let (repo, branch) = (repo.to_path_buf(), default_branch.to_string());
        blocking(move || Repository::init_bare(&repo, &branch).map(|_| ())).await
    }

    async fn list_refs(&self, repo: &Path) -> Result<Vec<RefEntry>, GitError> {
        let repo = repo.to_path_buf();
        blocking(move || Repository::open(&repo)?.refs.list()).await
    }

    async fn merge_base(
        &self,
        repo: &Path,
        a: ObjectId,
        b: ObjectId,
    ) -> Result<Option<ObjectId>, GitError> {
        let repo = repo.to_path_buf();
        blocking(move || diff::merge_base(&Repository::open(&repo)?, a, b)).await
    }

    async fn diff_trees(
        &self,
        repo: &Path,
        old: Option<ObjectId>,
        new: ObjectId,
        renames: bool,
    ) -> Result<Vec<gg_backend::TreeChange>, GitError> {
        let repo = repo.to_path_buf();
        blocking(move || diff::diff_trees(&Repository::open(&repo)?, old, new, renames)).await
    }

    async fn read_blob(&self, repo: &Path, oid: ObjectId) -> Result<Vec<u8>, GitError> {
        let repo = repo.to_path_buf();
        blocking(move || match Repository::open(&repo)?.odb.read(&oid)? {
            Some((object::ObjectKind::Blob, data)) => Ok(data),
            Some(_) => Err(GitError::Protocol(format!("{oid} is not a blob"))),
            None => Err(GitError::NotFound),
        })
        .await
    }

    async fn read_blobs(&self, repo: &Path, oids: &[ObjectId]) -> Result<Vec<Vec<u8>>, GitError> {
        let (repo, oids) = (repo.to_path_buf(), oids.to_vec());
        blocking(move || {
            let r = Repository::open(&repo)?;
            oids.iter()
                .map(|oid| match r.odb.read(oid)? {
                    Some((object::ObjectKind::Blob, data)) => Ok(data),
                    Some(_) => Err(GitError::Protocol(format!("{oid} is not a blob"))),
                    None => Err(GitError::NotFound),
                })
                .collect()
        })
        .await
    }

    async fn blob_size(&self, repo: &Path, oid: ObjectId) -> Result<u64, GitError> {
        let repo = repo.to_path_buf();
        blocking(
            move || match Repository::open(&repo)?.odb.kind_and_size(&oid)? {
                Some((object::ObjectKind::Blob, size)) => Ok(size),
                Some(_) => Err(GitError::Protocol(format!("{oid} is not a blob"))),
                None => Err(GitError::NotFound),
            },
        )
        .await
    }

    async fn merge_commits(
        &self,
        repo: &Path,
        ours: ObjectId,
        theirs: ObjectId,
    ) -> Result<gg_backend::MergeOutcome, GitError> {
        let repo = repo.to_path_buf();
        blocking(move || merge::merge_commits(&Repository::open(&repo)?, ours, theirs)).await
    }

    async fn commit_tree(
        &self,
        repo: &Path,
        tree: ObjectId,
        parents: &[ObjectId],
        author: &gg_backend::Signature,
        committer: &gg_backend::Signature,
        message: &str,
    ) -> Result<ObjectId, GitError> {
        let (repo, parents, author, committer, message) = (
            repo.to_path_buf(),
            parents.to_vec(),
            author.clone(),
            committer.clone(),
            message.to_string(),
        );
        blocking(move || {
            merge::commit_tree(
                &Repository::open(&repo)?,
                tree,
                &parents,
                &author,
                &committer,
                &message,
            )
        })
        .await
    }

    async fn update_ref(
        &self,
        repo: &Path,
        name: &str,
        old: Option<ObjectId>,
        new: ObjectId,
    ) -> Result<(), GitError> {
        let (repo, name) = (repo.to_path_buf(), name.to_string());
        blocking(move || merge::update_ref(&Repository::open(&repo)?, &name, old, new)).await
    }

    async fn resolve(&self, repo: &Path, rev: &str) -> Result<Option<ObjectId>, GitError> {
        let (repo, rev) = (repo.to_path_buf(), rev.to_string());
        blocking(move || browse::resolve(&Repository::open(&repo)?, &rev)).await
    }

    async fn read_commit(&self, repo: &Path, id: ObjectId) -> Result<CommitInfo, GitError> {
        let repo = repo.to_path_buf();
        blocking(move || browse::read_commit(&Repository::open(&repo)?, id)).await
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
        let (repo, path) = (repo.to_path_buf(), path.map(str::to_string));
        blocking(move || {
            browse::log(
                &Repository::open(&repo)?,
                include,
                exclude,
                path.as_deref(),
                skip,
                limit,
            )
        })
        .await
    }

    async fn read_tree(&self, repo: &Path, tree: ObjectId) -> Result<Vec<TreeItem>, GitError> {
        let repo = repo.to_path_buf();
        blocking(move || browse::read_tree(&Repository::open(&repo)?, tree)).await
    }

    async fn lookup_path(
        &self,
        repo: &Path,
        commit: ObjectId,
        path: &str,
    ) -> Result<Option<TreeItem>, GitError> {
        let (repo, path) = (repo.to_path_buf(), path.to_string());
        blocking(move || browse::lookup_path(&Repository::open(&repo)?, commit, &path)).await
    }

    async fn list_files(&self, repo: &Path, tree: ObjectId) -> Result<Vec<FileEntry>, GitError> {
        let repo = repo.to_path_buf();
        blocking(move || browse::list_files(&Repository::open(&repo)?, tree)).await
    }

    async fn write_file(
        &self,
        repo: &Path,
        tree: ObjectId,
        path: &str,
        content: &[u8],
    ) -> Result<ObjectId, GitError> {
        let (repo, path, content) = (repo.to_path_buf(), path.to_string(), content.to_vec());
        blocking(move || merge::write_file(&Repository::open(&repo)?, tree, &path, &content)).await
    }

    async fn delete_ref(&self, repo: &Path, name: &str, old: ObjectId) -> Result<(), GitError> {
        let (repo, name) = (repo.to_path_buf(), name.to_string());
        blocking(move || merge::delete_ref(&Repository::open(&repo)?, &name, old)).await
    }

    async fn maintain(&self, repo: &Path) -> Result<(), GitError> {
        let repo = repo.to_path_buf();
        blocking(move || maintain::repack(&Repository::open(&repo)?).map(|_| ())).await
    }

    async fn advertise(
        &self,
        repo: &Path,
        svc: Service,
        protocol: Option<&str>,
    ) -> Result<Vec<u8>, GitError> {
        let (repo, protocol) = (repo.to_path_buf(), protocol.map(str::to_string));
        blocking(move || {
            let r = Repository::open(&repo)?;
            let mut out = Vec::new();
            match svc {
                Service::UploadPack => {
                    upload_pack::advertise_upload(&r, protocol.as_deref(), &mut out)?
                }
                Service::ReceivePack => receive_pack::advertise_receive(&r, &mut out)?,
            }
            Ok(out)
        })
        .await
    }

    async fn serve(
        &self,
        repo: &Path,
        svc: Service,
        protocol: Option<&str>,
        input: BoxRead,
    ) -> Result<BoxRead, GitError> {
        let path: PathBuf = repo.to_path_buf();
        let protocol = protocol.map(str::to_string);
        let r = blocking({
            let path = path.clone();
            move || Repository::open(&path)
        })
        .await?;
        let (client, server) = tokio::io::duplex(64 << 10);
        let handle = tokio::runtime::Handle::current();
        tokio::task::spawn_blocking(move || {
            let mut reader =
                std::io::BufReader::new(SyncIoBridge::new_with_handle(input, handle.clone()));
            let mut writer = std::io::BufWriter::with_capacity(
                64 << 10,
                SyncIoBridge::new_with_handle(server, handle),
            );
            let res = match svc {
                Service::UploadPack => {
                    upload_pack::serve_upload(&r, protocol.as_deref(), &mut reader, &mut writer)
                }
                Service::ReceivePack => {
                    receive_pack::serve_receive(&r, &mut reader, &mut writer).map(|_| ())
                }
            };
            let flushed = writer.flush();
            match (res, flushed) {
                (Err(e), _) => tracing::warn!("{} in {}: {e}", svc.name(), path.display()),
                (Ok(()), Err(e)) => tracing::debug!("{}: client went away: {e}", svc.name()),
                _ => {}
            }
            // Dropping the writer closes the pipe: the client sees the end of the response.
        });
        Ok(Box::pin(client))
    }
}
