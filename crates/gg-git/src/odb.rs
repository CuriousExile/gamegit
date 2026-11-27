//! Object database: loose objects plus every pack, re-scanned on misses.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use crate::loose::Loose;
use crate::object::{ObjectKind, bad};
use crate::pack::delta::apply_delta;
use crate::pack::{EntryKind, Pack};
use crate::{GitError, ObjectId};

/// Longest delta chain followed before giving up.
pub const MAX_DELTA_CHAIN: usize = 4096;
const CACHE_BYTES: usize = 64 << 20;

/// Resolved objects keyed by `(pack identity, offset)`; cleared whenever the pack list changes.
type CacheMap = HashMap<(usize, u64), (ObjectKind, Arc<Vec<u8>>)>;

#[derive(Default)]
struct Cache {
    map: CacheMap,
    bytes: usize,
}

pub struct ObjectDb {
    dir: PathBuf,
    loose: Loose,
    packs: RwLock<Vec<Arc<Pack>>>,
    /// Packs of a push under check (receive-pack quarantine); readable here only.
    quarantine: RwLock<Vec<Arc<Pack>>>,
    cache: Mutex<Cache>,
}

impl ObjectDb {
    /// `dir` is the repository's `objects/` directory.
    pub fn open(dir: PathBuf) -> ObjectDb {
        let db = ObjectDb {
            loose: Loose::new(dir.clone()),
            dir,
            packs: RwLock::new(Vec::new()),
            quarantine: RwLock::new(Vec::new()),
            cache: Mutex::new(Cache::default()),
        };
        let _ = db.reload();
        db
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn loose(&self) -> &Loose {
        &self.loose
    }

    /// Re-scans `objects/pack` (another process may have added or removed packs).
    pub fn reload(&self) -> Result<(), GitError> {
        let pack_dir = self.dir.join("pack");
        let mut found = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&pack_dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().is_some_and(|x| x == "idx") {
                    let pack = p.with_extension("pack");
                    if pack.is_file() {
                        found.push((pack, p));
                    }
                }
            }
        }
        found.sort();
        let mut packs = self.packs.write().expect("packs lock");
        let mut next = Vec::with_capacity(found.len());
        for (pack, idx) in found {
            if let Some(existing) = packs.iter().find(|p| p.pack_path == pack) {
                next.push(existing.clone());
            } else if let Ok(p) = Pack::open(&pack, &idx) {
                next.push(Arc::new(p));
            }
        }
        *packs = next;
        self.cache.lock().expect("cache").map.clear();
        Ok(())
    }

    pub fn packs(&self) -> Vec<Arc<Pack>> {
        self.packs.read().expect("packs lock").clone()
    }

    /// `(cache key, pack, offset)` of an object in a registered or quarantined pack.
    fn in_packs(&self, id: &ObjectId) -> Option<(usize, Arc<Pack>, u64)> {
        let find = |list: &[Arc<Pack>]| {
            list.iter().find_map(|p| {
                p.index
                    .lookup(id)
                    .map(|o| (Arc::as_ptr(p) as usize, p.clone(), o))
            })
        };
        find(&self.packs.read().expect("packs lock"))
            .or_else(|| find(&self.quarantine.read().expect("quarantine lock")))
    }

    /// Makes a not-yet-registered pack readable through this handle (and only it).
    pub fn add_quarantine(&self, pack_path: &Path) -> Result<(), GitError> {
        let pack = Pack::open(pack_path, &pack_path.with_extension("idx"))?;
        self.quarantine
            .write()
            .expect("quarantine lock")
            .push(Arc::new(pack));
        Ok(())
    }

    pub fn clear_quarantine(&self) {
        self.quarantine.write().expect("quarantine lock").clear();
        self.cache.lock().expect("cache").map.clear();
    }

    pub fn contains(&self, id: &ObjectId) -> bool {
        if self.in_packs(id).is_some() || self.loose.contains(id) {
            return true;
        }
        let _ = self.reload();
        self.in_packs(id).is_some()
    }

    pub fn read(&self, id: &ObjectId) -> Result<Option<(ObjectKind, Vec<u8>)>, GitError> {
        self.read_depth(id, 0)
    }

    fn read_depth(
        &self,
        id: &ObjectId,
        depth: usize,
    ) -> Result<Option<(ObjectKind, Vec<u8>)>, GitError> {
        if depth > MAX_DELTA_CHAIN {
            return Err(bad("delta chain too deep"));
        }
        if let Some((i, pack, off)) = self.in_packs(id) {
            return self.read_packed(i, &pack, off, depth).map(Some);
        }
        if let Some(found) = self.loose.read(id)? {
            return Ok(Some(found));
        }
        self.reload()?;
        match self.in_packs(id) {
            Some((i, pack, off)) => self.read_packed(i, &pack, off, depth).map(Some),
            None => Ok(None),
        }
    }

    /// Object at `offset` in `pack`, resolving delta chains iteratively.
    pub fn read_packed(
        &self,
        pack_no: usize,
        pack: &Pack,
        offset: u64,
        depth: usize,
    ) -> Result<(ObjectKind, Vec<u8>), GitError> {
        let mut deltas: Vec<(u64, Vec<u8>)> = Vec::new();
        let mut off = offset;
        let (kind, mut data) = loop {
            if let Some((k, d)) = self.cache.lock().expect("cache").map.get(&(pack_no, off)) {
                break (*k, d.as_ref().clone());
            }
            let e = pack.entry(off)?;
            match e.kind {
                EntryKind::Full(k) => break (k, pack.inflate(&e)?),
                EntryKind::OfsDelta(base) => {
                    deltas.push((off, pack.inflate(&e)?));
                    off = base;
                }
                EntryKind::RefDelta(base) => {
                    deltas.push((off, pack.inflate(&e)?));
                    let found = self.read_depth(&base, depth + deltas.len())?;
                    break found.ok_or_else(|| bad(format!("missing delta base {base}")))?;
                }
            }
            if deltas.len() > MAX_DELTA_CHAIN {
                return Err(bad("delta chain too deep"));
            }
        };
        while let Some((at, delta)) = deltas.pop() {
            data = apply_delta(&data, &delta)?;
            self.remember(pack_no, at, kind, &data);
        }
        Ok((kind, data))
    }

    fn remember(&self, pack_no: usize, off: u64, kind: ObjectKind, data: &[u8]) {
        if data.len() > CACHE_BYTES / 16 {
            return;
        }
        let mut c = self.cache.lock().expect("cache");
        if c.bytes + data.len() > CACHE_BYTES {
            c.map.clear();
            c.bytes = 0;
        }
        c.bytes += data.len();
        c.map
            .insert((pack_no, off), (kind, Arc::new(data.to_vec())));
    }

    /// Kind and size from headers only: loose headers, pack entry headers and
    /// delta result sizes (nothing is inflated beyond a few bytes).
    pub fn kind_and_size(&self, id: &ObjectId) -> Result<Option<(ObjectKind, u64)>, GitError> {
        self.kind_and_size_depth(id, 0)
    }

    fn kind_and_size_depth(
        &self,
        id: &ObjectId,
        depth: usize,
    ) -> Result<Option<(ObjectKind, u64)>, GitError> {
        if depth > MAX_DELTA_CHAIN {
            return Err(bad("delta chain too deep"));
        }
        let Some((_, pack, offset)) = self.in_packs(id) else {
            if let Some(h) = self.loose.header(id)? {
                return Ok(Some(h));
            }
            self.reload()?;
            return match self.in_packs(id) {
                Some(_) => self.kind_and_size_depth(id, depth + 1),
                None => Ok(None),
            };
        };
        let first = pack.entry(offset)?;
        let size = match first.kind {
            EntryKind::Full(k) => return Ok(Some((k, first.size))),
            _ => pack.delta_result_size(&first)?,
        };
        // The kind is the kind of the chain's base.
        let mut e = first;
        for _ in 0..MAX_DELTA_CHAIN {
            match e.kind {
                EntryKind::Full(k) => return Ok(Some((k, size))),
                EntryKind::OfsDelta(base) => e = pack.entry(base)?,
                EntryKind::RefDelta(base) => {
                    let found = self.kind_and_size_depth(&base, depth + 1)?;
                    return Ok(found.map(|(k, _)| (k, size)));
                }
            }
        }
        Err(bad("delta chain too deep"))
    }

    pub fn write_loose(&self, kind: ObjectKind, data: &[u8]) -> Result<ObjectId, GitError> {
        self.loose.write(kind, data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::hash_object;
    use crate::testutil::{bare, git};

    #[test]
    fn reads_repo_packed_by_git_gc() {
        let tmp = tempfile::tempdir().unwrap();
        let work = tmp.path().join("w");
        std::fs::create_dir(&work).unwrap();
        git(&work, &["init", "-q"]);
        let mut content = String::new();
        for i in 0..40 {
            content.push_str(&format!(
                "line {i}: some text that repeats with small changes {}\n",
                i * 7
            ));
            std::fs::write(work.join("file.txt"), &content).unwrap();
            std::fs::write(work.join(format!("n{}.txt", i % 5)), format!("{i}\n")).unwrap();
            git(&work, &["add", "-A"]);
            git(&work, &["commit", "-q", "-m", &format!("c{i}")]);
        }
        git(&work, &["tag", "-a", "v1", "-m", "release"]);
        git(&work, &["gc", "-q", "--aggressive"]);
        assert!(
            std::fs::read_dir(work.join(".git/objects/pack"))
                .unwrap()
                .count()
                >= 2
        );
        let odb = ObjectDb::open(work.join(".git/objects"));
        let listing = git(&work, &["rev-list", "--objects", "--all"]);
        let mut n = 0;
        for line in listing.lines() {
            let id: ObjectId = line[..40].parse().unwrap();
            let (kind, data) = odb
                .read(&id)
                .unwrap()
                .unwrap_or_else(|| panic!("{id} missing"));
            assert_eq!(hash_object(kind, &data), id);
            n += 1;
        }
        assert!(n > 100);
        let tag: ObjectId = git(&work, &["rev-parse", "v1"]).parse().unwrap();
        assert_eq!(odb.read(&tag).unwrap().unwrap().0, ObjectKind::Tag);
    }

    #[test]
    fn pack_rescan_finds_new_pack() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("r.git");
        bare(&repo);
        let odb = ObjectDb::open(repo.join("objects"));
        let work = tmp.path().join("w");
        std::fs::create_dir(&work).unwrap();
        git(&work, &["init", "-q"]);
        std::fs::write(work.join("a"), "x").unwrap();
        git(&work, &["add", "."]);
        git(&work, &["commit", "-q", "-m", "x"]);
        let head: ObjectId = git(&work, &["rev-parse", "HEAD"]).parse().unwrap();
        assert!(odb.read(&head).unwrap().is_none());
        git(&work, &["push", "-q", repo.to_str().unwrap(), "main"]);
        git(&repo, &["repack", "-q", "-a", "-d"]);
        assert!(odb.contains(&head));
        assert_eq!(odb.read(&head).unwrap().unwrap().0, ObjectKind::Commit);
    }
}
