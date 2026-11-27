//! References: loose files and `packed-refs`, symbolic HEAD, compare-and-swap transactions.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub use gg_backend::{RefEntry, RefUpdate};

use crate::{GitError, ObjectId};

/// `git check-ref-format` rules for names under `refs/`.
pub fn check_ref_name(name: &str) -> bool {
    if !name.starts_with("refs/")
        || name.ends_with('/')
        || name.ends_with('.')
        || name.contains("..")
        || name.contains("@{")
    {
        return false;
    }
    if name
        .chars()
        .any(|c| (c as u32) < 0x20 || c == '\u{7f}' || " ~^:?*[\\".contains(c))
    {
        return false;
    }
    name.split('/').all(|part| {
        !part.is_empty() && !part.starts_with('.') && !part.ends_with(".lock") && part != "@"
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefError {
    /// The ref's current value is not the expected old value.
    Stale,
    /// Another writer holds the lock.
    Busy,
    /// Not a valid ref name.
    Invalid,
    /// Not applied because another update of an atomic transaction failed.
    Aborted,
    /// A ref with this name as a directory (or a parent of it as a file) exists.
    NameConflict,
    Io(String),
}

impl std::fmt::Display for RefError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RefError::Stale => f.write_str("stale info"),
            RefError::Busy => f.write_str("failed to lock"),
            RefError::Invalid => f.write_str("funny refname"),
            RefError::Aborted => f.write_str("atomic push failed"),
            RefError::NameConflict => f.write_str("refname conflict with an existing ref"),
            RefError::Io(e) => write!(f, "{e}"),
        }
    }
}

fn parse_oid(s: &str) -> Option<ObjectId> {
    s.trim().parse().ok()
}

#[derive(Default)]
struct Packed {
    refs: BTreeMap<String, ObjectId>,
    peeled: BTreeMap<String, ObjectId>,
}

pub struct RefStore {
    dir: PathBuf,
}

impl RefStore {
    /// `dir` is the repository directory (containing `HEAD`, `refs/`, `packed-refs`).
    pub fn new(dir: PathBuf) -> RefStore {
        RefStore { dir }
    }

    fn packed(&self) -> Result<Packed, GitError> {
        let text = match fs::read_to_string(self.dir.join("packed-refs")) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Packed::default()),
            Err(e) => return Err(e.into()),
        };
        let mut p = Packed::default();
        let mut last: Option<String> = None;
        for line in text.lines() {
            if line.starts_with('#') || line.is_empty() {
                continue;
            }
            if let Some(peel) = line.strip_prefix('^') {
                if let (Some(name), Some(id)) = (&last, parse_oid(peel)) {
                    p.peeled.insert(name.clone(), id);
                }
                continue;
            }
            if let Some((id, name)) = line.split_once(' ')
                && let Some(id) = parse_oid(id)
            {
                p.refs.insert(name.to_string(), id);
                last = Some(name.to_string());
            }
        }
        Ok(p)
    }

    fn loose(&self, name: &str) -> Result<Option<ObjectId>, GitError> {
        match fs::read_to_string(self.dir.join(name)) {
            Ok(t) => {
                let t = t.trim();
                if let Some(target) = t.strip_prefix("ref: ") {
                    if target == name {
                        return Ok(None);
                    }
                    return self.read(target);
                }
                Ok(parse_oid(t))
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::IsADirectory
                ) =>
            {
                Ok(None)
            }
            Err(e) if e.raw_os_error() == Some(20) => Ok(None), // ENOTDIR: a parent is a file
            Err(e) => Err(e.into()),
        }
    }

    pub fn read(&self, name: &str) -> Result<Option<ObjectId>, GitError> {
        if let Some(id) = self.loose(name)? {
            return Ok(Some(id));
        }
        Ok(self.packed()?.refs.get(name).copied())
    }

    /// All refs under `refs/`, loose values overriding packed ones, sorted by name.
    pub fn list(&self) -> Result<Vec<RefEntry>, GitError> {
        let mut all: BTreeMap<String, ObjectId> = self.packed()?.refs;
        fn walk(
            dir: &Path,
            prefix: &str,
            store: &RefStore,
            out: &mut BTreeMap<String, ObjectId>,
        ) -> Result<(), GitError> {
            let Ok(rd) = fs::read_dir(dir) else {
                return Ok(());
            };
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                let full = format!("{prefix}/{name}");
                let p = e.path();
                if p.is_dir() {
                    walk(&p, &full, store, out)?;
                } else if !name.ends_with(".lock")
                    && check_ref_name(&full)
                    && let Some(id) = store.loose(&full)?
                {
                    out.insert(full, id);
                }
            }
            Ok(())
        }
        walk(&self.dir.join("refs"), "refs", self, &mut all)?;
        Ok(all
            .into_iter()
            .map(|(name, oid)| RefEntry { name, oid })
            .collect())
    }

    /// Target of a symbolic HEAD (`refs/heads/main`), whether or not it exists yet.
    pub fn head_target(&self) -> Result<Option<String>, GitError> {
        let text = fs::read_to_string(self.dir.join("HEAD"))?;
        Ok(text.trim().strip_prefix("ref: ").map(str::to_string))
    }

    pub fn set_head(&self, branch_ref: &str) -> Result<(), GitError> {
        write_atomic(
            &self.dir.join("HEAD"),
            format!("ref: {branch_ref}\n").as_bytes(),
        )
    }

    /// Peeled value recorded in `packed-refs` (`^…` line), if any.
    pub fn peeled(&self, name: &str) -> Result<Option<ObjectId>, GitError> {
        Ok(self.packed()?.peeled.get(name).copied())
    }

    /// Applies `updates` with compare-and-swap semantics. With `atomic`, a single
    /// failure leaves every ref unchanged (the others report `Aborted`).
    pub fn transaction(&self, updates: &[RefUpdate], atomic: bool) -> Vec<Result<(), RefError>> {
        let mut results: Vec<Result<(), RefError>> = vec![Ok(()); updates.len()];
        let mut locks: Vec<Option<PathBuf>> = vec![None; updates.len()];
        // A ref may not be a "directory" of another (refs/heads/a vs refs/heads/a/b):
        // git cannot check out or clone such a pair.
        let deleting: std::collections::BTreeSet<&str> = updates
            .iter()
            .filter(|u| u.new.is_none())
            .map(|u| u.name.as_str())
            .collect();
        let mut names: Vec<String> = match self.list() {
            Ok(l) => l
                .into_iter()
                .map(|r| r.name)
                .filter(|n| !deleting.contains(n.as_str()))
                .collect(),
            Err(e) => return vec![Err(RefError::Io(e.to_string())); updates.len()],
        };
        let clashes = |names: &[String], name: &str| {
            names.iter().any(|n| {
                n.len() != name.len()
                    && (n.starts_with(&format!("{name}/")) || name.starts_with(&format!("{n}/")))
            })
        };
        for (i, u) in updates.iter().enumerate() {
            if !check_ref_name(&u.name) {
                results[i] = Err(RefError::Invalid);
                continue;
            }
            if u.new.is_some() {
                if clashes(&names, &u.name) {
                    results[i] = Err(RefError::NameConflict);
                    continue;
                }
                names.push(u.name.clone());
            }
            match self.lock(&u.name) {
                Ok(l) => locks[i] = Some(l),
                Err(e) => results[i] = Err(e),
            }
        }
        for (i, u) in updates.iter().enumerate() {
            if results[i].is_ok() {
                match self.read(&u.name) {
                    Ok(cur) if cur == u.old => {}
                    Ok(_) => results[i] = Err(RefError::Stale),
                    Err(e) => results[i] = Err(RefError::Io(e.to_string())),
                }
            }
        }
        let any_failed = results.iter().any(|r| r.is_err());
        if atomic && any_failed {
            for (i, r) in results.iter_mut().enumerate() {
                if r.is_ok() {
                    *r = Err(RefError::Aborted);
                }
                release(&locks[i]);
            }
            return results;
        }
        let deletes: Vec<&str> = updates
            .iter()
            .zip(&results)
            .filter(|(u, r)| r.is_ok() && u.new.is_none())
            .map(|(u, _)| u.name.as_str())
            .collect();
        if !deletes.is_empty()
            && let Err(e) = self.remove_packed(&deletes)
        {
            for (i, u) in updates.iter().enumerate() {
                if results[i].is_ok() && u.new.is_none() {
                    results[i] = Err(e.clone());
                }
            }
        }
        for (i, u) in updates.iter().enumerate() {
            let Some(lock) = &locks[i] else { continue };
            if results[i].is_err() {
                release(&locks[i]);
                continue;
            }
            let path = self.dir.join(&u.name);
            let applied = match u.new {
                Some(id) => fs::OpenOptions::new()
                    .write(true)
                    .truncate(true)
                    .open(lock)
                    .and_then(|mut f| {
                        f.write_all(format!("{id}\n").as_bytes())?;
                        f.sync_all()
                    })
                    .and_then(|()| fs::rename(lock, &path))
                    .and_then(|()| sync_dir(path.parent().expect("ref dir"))),
                None => {
                    let r = match fs::remove_file(&path) {
                        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                        _ => Ok(()),
                    };
                    let _ = fs::remove_file(lock);
                    self.prune_dirs(&path);
                    r
                }
            };
            if let Err(e) = applied {
                release(&locks[i]);
                results[i] = Err(RefError::Io(e.to_string()));
            }
        }
        results
    }

    /// Creates `<ref>.lock` exclusively.
    fn lock(&self, name: &str) -> Result<PathBuf, RefError> {
        let path = self.dir.join(format!("{name}.lock"));
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| RefError::Io(e.to_string()))?;
        }
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(_) => Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(RefError::Busy),
            Err(e) => Err(RefError::Io(e.to_string())),
        }
    }

    /// Drops deleted names from `packed-refs` (under `packed-refs.lock`).
    fn remove_packed(&self, names: &[&str]) -> Result<(), RefError> {
        let text = match fs::read_to_string(self.dir.join("packed-refs")) {
            Ok(t) => t,
            Err(_) => return Ok(()),
        };
        if !names
            .iter()
            .any(|n| text.contains(&format!(" {n}\n")) || text.ends_with(&format!(" {n}")))
        {
            return Ok(());
        }
        let lock = self.dir.join("packed-refs.lock");
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock)
        {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Err(RefError::Busy),
            Err(e) => return Err(RefError::Io(e.to_string())),
        }
        let mut out = String::new();
        let mut skipping = false;
        for line in text.lines() {
            if line.starts_with('^') {
                if !skipping {
                    out.push_str(line);
                    out.push('\n');
                }
                continue;
            }
            skipping = line
                .split_once(' ')
                .is_some_and(|(_, n)| names.contains(&n));
            if !skipping {
                out.push_str(line);
                out.push('\n');
            }
        }
        let r =
            fs::write(&lock, out).and_then(|()| fs::rename(&lock, self.dir.join("packed-refs")));
        if r.is_err() {
            let _ = fs::remove_file(&lock);
        }
        r.map_err(|e| RefError::Io(e.to_string()))
    }

    /// Removes now-empty directories between a deleted ref and `refs/<kind>/`.
    fn prune_dirs(&self, path: &Path) {
        let stop = self.dir.join("refs");
        let mut dir = path.parent();
        while let Some(d) = dir {
            if d == stop || d.parent() == Some(stop.as_path()) || fs::remove_dir(d).is_err() {
                break;
            }
            dir = d.parent();
        }
    }
}

fn release(lock: &Option<PathBuf>) {
    if let Some(l) = lock {
        let _ = fs::remove_file(l);
    }
}

/// Writes via a temp file and rename.
pub(crate) fn write_atomic(path: &Path, data: &[u8]) -> Result<(), GitError> {
    let tmp = path.with_extension("tmp-write");
    let mut f = fs::File::create(&tmp)?;
    f.write_all(data)?;
    f.sync_all()?;
    fs::rename(&tmp, path)?;
    sync_dir(path.parent().expect("parent dir"))?;
    Ok(())
}

/// Makes a rename in `dir` durable (the directory entry itself is flushed).
pub(crate) fn sync_dir(dir: &Path) -> std::io::Result<()> {
    fs::File::open(dir)?.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo::Repository;
    use crate::testutil::git;

    #[test]
    fn ref_name_rules() {
        for ok in [
            "refs/heads/main",
            "refs/heads/feature/x-1",
            "refs/tags/v1.0",
            "refs/heads/ümlaut",
        ] {
            assert!(check_ref_name(ok), "{ok}");
        }
        for bad in [
            "main",
            "refs/heads/../x",
            "refs/heads/a.lock",
            "refs/heads/a..b",
            "refs/heads/a\u{1}b",
            "refs/heads/a b",
            "refs/heads/a~1",
            "refs/heads/a^",
            "refs/heads/a:b",
            "refs/heads/a?",
            "refs/heads/a*",
            "refs/heads/a[",
            "refs/heads/a\\b",
            "refs/heads/a@{1}",
            "refs/heads/",
            "refs/heads/a.",
            "refs/heads//a",
            "refs/heads/.hidden",
            "refs/heads/a/.b",
            "refs/heads/@",
            "refs/heads/a\u{7f}",
        ] {
            assert!(!check_ref_name(bad), "{bad:?}");
        }
    }

    fn repo_with_commits() -> (tempfile::TempDir, Repository, ObjectId, ObjectId) {
        let tmp = tempfile::tempdir().unwrap();
        let work = tmp.path().join("w");
        std::fs::create_dir(&work).unwrap();
        git(&work, &["init", "-q"]);
        git(&work, &["commit", "-q", "--allow-empty", "-m", "a"]);
        let a: ObjectId = git(&work, &["rev-parse", "HEAD"]).parse().unwrap();
        git(&work, &["commit", "-q", "--allow-empty", "-m", "b"]);
        let b: ObjectId = git(&work, &["rev-parse", "HEAD"]).parse().unwrap();
        let repo = Repository::open(&work.join(".git")).unwrap();
        (tmp, repo, a, b)
    }

    #[test]
    fn list_merges_loose_and_packed() {
        let (tmp, repo, a, b) = repo_with_commits();
        let work = tmp.path().join("w");
        git(&work, &["branch", "old", &a.to_string()]);
        git(&work, &["tag", "-a", "v1", "-m", "t", &a.to_string()]);
        git(&work, &["pack-refs", "--all"]);
        git(&work, &["update-ref", "refs/heads/old", &b.to_string()]);
        git(&work, &["update-ref", "refs/heads/new", &a.to_string()]);
        let native: Vec<String> = repo
            .refs
            .list()
            .unwrap()
            .iter()
            .map(|r| format!("{} {}", r.oid, r.name))
            .collect();
        let reference = git(
            &work,
            &["for-each-ref", "--format=%(objectname) %(refname)"],
        );
        assert_eq!(native.join("\n"), reference);
        assert_eq!(repo.refs.read("refs/heads/old").unwrap(), Some(b));
        assert_eq!(
            repo.refs.head_target().unwrap().as_deref(),
            Some("refs/heads/main")
        );
        let peeled = repo.refs.peeled("refs/tags/v1").unwrap();
        assert_eq!(peeled, Some(a));
    }

    #[test]
    fn cas_rejects_stale_old_value() {
        let (_tmp, repo, a, b) = repo_with_commits();
        let res = repo.refs.transaction(
            &[RefUpdate {
                name: "refs/heads/main".into(),
                old: Some(a),
                new: Some(a),
            }],
            false,
        );
        assert_eq!(res, vec![Err(RefError::Stale)]);
        assert_eq!(repo.refs.read("refs/heads/main").unwrap(), Some(b));
        let res = repo.refs.transaction(
            &[RefUpdate {
                name: "refs/heads/main".into(),
                old: None,
                new: Some(a),
            }],
            false,
        );
        assert_eq!(
            res,
            vec![Err(RefError::Stale)],
            "creating an existing ref is stale"
        );
        let res = repo.refs.transaction(
            &[RefUpdate {
                name: "refs/heads/main".into(),
                old: Some(b),
                new: Some(a),
            }],
            false,
        );
        assert_eq!(res, vec![Ok(())]);
        assert_eq!(repo.refs.read("refs/heads/main").unwrap(), Some(a));
    }

    #[test]
    fn lock_held_means_busy() {
        let (_tmp, repo, a, b) = repo_with_commits();
        let lock = repo.path.join("refs/heads/main.lock");
        std::fs::write(&lock, "someone else").unwrap();
        let res = repo.refs.transaction(
            &[RefUpdate {
                name: "refs/heads/main".into(),
                old: Some(b),
                new: Some(a),
            }],
            false,
        );
        assert_eq!(res, vec![Err(RefError::Busy)]);
        assert_eq!(
            std::fs::read_to_string(&lock).unwrap(),
            "someone else",
            "foreign lock untouched"
        );
        assert_eq!(repo.refs.read("refs/heads/main").unwrap(), Some(b));
        let res = repo.refs.transaction(
            &[RefUpdate {
                name: "refs/heads/bad..name".into(),
                old: None,
                new: Some(a),
            }],
            false,
        );
        assert_eq!(res, vec![Err(RefError::Invalid)]);
    }

    #[test]
    fn atomic_transaction_is_all_or_nothing() {
        let (_tmp, repo, a, b) = repo_with_commits();
        let ups = [
            RefUpdate {
                name: "refs/heads/x".into(),
                old: None,
                new: Some(a),
            },
            RefUpdate {
                name: "refs/heads/main".into(),
                old: Some(a),
                new: Some(a),
            },
        ];
        let res = repo.refs.transaction(&ups, true);
        assert_eq!(res, vec![Err(RefError::Aborted), Err(RefError::Stale)]);
        assert_eq!(repo.refs.read("refs/heads/x").unwrap(), None);
        let res = repo.refs.transaction(&ups, false);
        assert_eq!(res, vec![Ok(()), Err(RefError::Stale)]);
        assert_eq!(repo.refs.read("refs/heads/x").unwrap(), Some(a));
        assert!(!repo.path.join("refs/heads/x.lock").exists());
        let _ = b;
    }

    #[test]
    fn delete_packed_ref() {
        let (tmp, repo, a, _b) = repo_with_commits();
        let work = tmp.path().join("w");
        git(&work, &["branch", "gone", &a.to_string()]);
        git(&work, &["branch", "kept", &a.to_string()]);
        git(&work, &["branch", "nested/deep", &a.to_string()]);
        git(&work, &["pack-refs", "--all"]);
        let res = repo.refs.transaction(
            &[
                RefUpdate {
                    name: "refs/heads/gone".into(),
                    old: Some(a),
                    new: None,
                },
                RefUpdate {
                    name: "refs/heads/nested/deep".into(),
                    old: Some(a),
                    new: None,
                },
            ],
            false,
        );
        assert_eq!(res, vec![Ok(()), Ok(())]);
        let show = git(&work, &["show-ref"]);
        assert!(
            !show.contains("refs/heads/gone") && !show.contains("nested/deep"),
            "{show}"
        );
        assert!(show.contains("refs/heads/kept"));
        assert!(!work.join(".git/packed-refs.lock").exists());
    }
}
