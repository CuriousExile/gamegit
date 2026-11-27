//! Repository maintenance: repacking everything into one deltified pack.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::FileExt;

use crate::loose::tempfile_in;
use crate::object::{ObjectKind, parse_tree};
use crate::pack::write::write_objects;
use crate::pack::write_index;
use crate::repo::Repository;
use crate::walk::name_hash;
use crate::{GitError, ObjectId};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RepackStats {
    pub objects: u64,
    pub packs_removed: usize,
    pub loose_removed: usize,
}

/// Loose object ids in `objects/xx/…`.
fn loose_ids(repo: &Repository) -> Vec<ObjectId> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(repo.path.join("objects")) else {
        return out;
    };
    for dir in rd.flatten() {
        let d = dir.file_name().to_string_lossy().to_string();
        if d.len() != 2 || !d.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        if let Ok(files) = fs::read_dir(dir.path()) {
            for f in files.flatten() {
                if let Ok(id) =
                    format!("{d}{}", f.file_name().to_string_lossy()).parse::<ObjectId>()
                {
                    out.push(id);
                }
            }
        }
    }
    out
}

/// Writes every object (loose and packed, reachable or not) into one deltified
/// pack, then removes the old packs (except `.keep` ones) and the loose copies.
/// The caller must hold the repository's push lock.
pub fn repack(repo: &Repository) -> Result<RepackStats, GitError> {
    repo.odb.reload()?;
    let old_packs = repo.odb.packs();
    let mut ids: BTreeSet<ObjectId> = old_packs
        .iter()
        .flat_map(|p| p.index.iter().map(|(id, _, _)| id))
        .collect();
    let loose = loose_ids(repo);
    ids.extend(loose.iter().copied());
    if ids.is_empty() {
        return Ok(RepackStats::default());
    }
    let mut objects: Vec<(ObjectId, ObjectKind)> = Vec::with_capacity(ids.len());
    let mut hints: BTreeMap<ObjectId, u32> = BTreeMap::new();
    for id in &ids {
        let Some((kind, _)) = repo.odb.kind_and_size(id)? else {
            continue;
        };
        if kind == ObjectKind::Tree
            && let Some((_, data)) = repo.odb.read(id)?
        {
            for e in parse_tree(&data)? {
                hints.entry(e.oid).or_insert_with(|| name_hash(&e.name));
            }
        }
        objects.push((*id, kind));
    }
    let pack_dir = repo.path.join("objects/pack");
    let (tmp, file) = tempfile_in(&pack_dir)?;
    let result = (|| -> Result<RepackStats, GitError> {
        let mut entries =
            write_objects(repo, &objects, &hints, std::io::BufWriter::new(&file), true)?;
        file.sync_all()?;
        let len = file.metadata()?.len();
        let mut sum = [0u8; 20];
        fs::File::open(&tmp)?.read_exact_at(&mut sum, len - 20)?;
        let name: String = sum.iter().map(|b| format!("{b:02x}")).collect();
        let final_pack = pack_dir.join(format!("pack-{name}.pack"));
        let final_idx = pack_dir.join(format!("pack-{name}.idx"));
        let tmp_idx = pack_dir.join(format!("tmp_idx_{name}"));
        write_index(&tmp_idx, &mut entries, sum)?;
        fs::rename(&tmp, &final_pack)?;
        fs::rename(&tmp_idx, &final_idx)?;
        let mut stats = RepackStats {
            objects: entries.len() as u64,
            ..Default::default()
        };
        for p in &old_packs {
            if p.pack_path == final_pack || p.pack_path.with_extension("keep").exists() {
                continue;
            }
            let _ = fs::remove_file(p.pack_path.with_extension("idx"));
            let _ = fs::remove_file(&p.pack_path);
            stats.packs_removed += 1;
        }
        for id in &loose {
            let hex = id.to_string();
            let path = repo.path.join("objects").join(&hex[..2]).join(&hex[2..]);
            if fs::remove_file(&path).is_ok() {
                stats.loose_removed += 1;
            }
            let _ = fs::remove_dir(path.parent().expect("fan-out dir"));
        }
        repo.odb.reload()?;
        Ok(stats)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{git, git_raw};

    #[test]
    fn repack_preserves_every_object_and_git_fsck_passes() {
        let tmp = tempfile::tempdir().unwrap();
        let w = tmp.path().join("w");
        std::fs::create_dir(&w).unwrap();
        git(&w, &["init", "-q"]);
        for i in 0..8 {
            std::fs::write(w.join("f.txt"), format!("{}\n", "x".repeat(200 + i))).unwrap();
            git(&w, &["add", "."]);
            git(&w, &["commit", "-q", "-m", &format!("{i}")]);
            if i == 3 {
                git(&w, &["repack", "-q", "-d"]);
            }
        }
        // An unreachable loose blob must survive (no pruning).
        let out = git_raw(&w, &["hash-object", "-w", "--stdin"], Some(b"dangling\n"));
        let dangling = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let before = git(&w, &["cat-file", "--batch-all-objects", "--batch-check"]);
        let repo = Repository::open(&w.join(".git")).unwrap();
        let stats = repack(&repo).unwrap();
        assert_eq!(stats.objects as usize, before.lines().count());
        let packs: Vec<_> = std::fs::read_dir(w.join(".git/objects/pack"))
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "pack"))
            .collect();
        assert_eq!(packs.len(), 1);
        let loose = std::fs::read_dir(w.join(".git/objects"))
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().len() == 2)
            .count();
        assert_eq!(loose, 0, "loose objects removed");
        assert_eq!(
            git(&w, &["cat-file", "--batch-all-objects", "--batch-check"]),
            before
        );
        git(&w, &["cat-file", "-e", &dangling]);
        git(&w, &["fsck", "--strict"]);
        // Repacking again is stable.
        repack(&Repository::open(&w.join(".git")).unwrap()).unwrap();
        git(&w, &["fsck", "--strict"]);
    }
}
