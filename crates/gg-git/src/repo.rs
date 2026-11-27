//! A bare repository: layout, object database and refs.

use std::fs;
use std::path::{Path, PathBuf};

use crate::GitError;
use crate::odb::ObjectDb;
use crate::refs::RefStore;

pub struct Repository {
    pub path: PathBuf,
    pub odb: ObjectDb,
    pub refs: RefStore,
}

impl Repository {
    /// Creates a bare repository whose HEAD points at `refs/heads/<default_branch>`.
    pub fn init_bare(path: &Path, default_branch: &str) -> Result<Repository, GitError> {
        if path.exists() {
            return Err(GitError::Process(format!(
                "repository path {} already exists",
                path.display()
            )));
        }
        if !crate::refs::check_ref_name(&format!("refs/heads/{default_branch}")) {
            return Err(GitError::Protocol(format!(
                "invalid branch name {default_branch:?}"
            )));
        }
        for d in [
            "objects/info",
            "objects/pack",
            "refs/heads",
            "refs/tags",
            "info",
        ] {
            fs::create_dir_all(path.join(d))?;
        }
        fs::write(
            path.join("HEAD"),
            format!("ref: refs/heads/{default_branch}\n"),
        )?;
        fs::write(
            path.join("config"),
            "[core]\n\trepositoryformatversion = 0\n\tfilemode = true\n\tbare = true\n",
        )?;
        fs::write(
            path.join("description"),
            "Unnamed repository; edit this file 'description' to name the repository.\n",
        )?;
        Repository::open(path)
    }

    pub fn open(path: &Path) -> Result<Repository, GitError> {
        if !path.join("objects").is_dir() || !path.join("HEAD").is_file() {
            return Err(GitError::NotFound);
        }
        Ok(Repository {
            path: path.to_path_buf(),
            odb: ObjectDb::open(path.join("objects")),
            refs: RefStore::new(path.to_path_buf()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::git;

    #[test]
    fn init_is_valid_for_git() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("r.git");
        let repo = Repository::init_bare(&path, "trunk").unwrap();
        assert_eq!(git(&path, &["symbolic-ref", "HEAD"]), "refs/heads/trunk");
        assert_eq!(git(&path, &["rev-parse", "--is-bare-repository"]), "true");
        git(&path, &["fsck", "--strict"]);
        assert!(repo.refs.list().unwrap().is_empty());
        assert!(
            Repository::init_bare(&path, "main").is_err(),
            "refuses an existing path"
        );
        assert!(matches!(
            Repository::open(&tmp.path().join("nope")),
            Err(GitError::NotFound)
        ));
    }
}
