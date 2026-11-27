//! Streaming pack v2 writer.

use std::io::{self, Write};

use flate2::Compression;
use flate2::write::ZlibEncoder;
use sha1::{Digest, Sha1};

use crate::ObjectId;
use crate::object::ObjectKind;
use crate::pack::delta::DeltaIndex;

/// Pack entry header: type and size, base-128 continued.
pub(crate) fn entry_header(type_code: u8, size: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(10);
    let mut c = (type_code << 4) | (size & 15) as u8;
    let mut s = size >> 4;
    while s != 0 {
        out.push(c | 0x80);
        c = (s & 0x7f) as u8;
        s >>= 7;
    }
    out.push(c);
    out
}

/// OFS_DELTA distance encoding (inverse of the reader's decode).
pub(crate) fn ofs_encoding(mut ofs: u64) -> Vec<u8> {
    let mut bytes = vec![(ofs & 0x7f) as u8];
    ofs >>= 7;
    while ofs != 0 {
        ofs -= 1;
        bytes.push(0x80 | (ofs & 0x7f) as u8);
        ofs >>= 7;
    }
    bytes.reverse();
    bytes
}

/// Writes a pack v2 to `w` while hashing it.
pub struct PackWriter<W: Write> {
    w: W,
    hash: Sha1,
    pos: u64,
    remaining: u32,
    last_crc: u32,
}

impl<W: Write> PackWriter<W> {
    pub fn new(w: W, count: u32) -> io::Result<PackWriter<W>> {
        let mut pw = PackWriter {
            w,
            hash: Sha1::new(),
            pos: 0,
            remaining: count,
            last_crc: 0,
        };
        let mut head = b"PACK".to_vec();
        head.extend_from_slice(&2u32.to_be_bytes());
        head.extend_from_slice(&count.to_be_bytes());
        pw.raw(&head)?;
        Ok(pw)
    }

    fn raw(&mut self, data: &[u8]) -> io::Result<()> {
        self.w.write_all(data)?;
        self.hash.update(data);
        self.pos += data.len() as u64;
        Ok(())
    }

    fn entry(&mut self, header: &[u8], body: &[u8]) -> io::Result<u64> {
        if self.remaining == 0 {
            return Err(io::Error::other("more objects than announced"));
        }
        self.remaining -= 1;
        let at = self.pos;
        self.raw(header)?;
        let mut z = ZlibEncoder::new(
            Vec::with_capacity(body.len() / 2 + 64),
            Compression::default(),
        );
        z.write_all(body)?;
        let compressed = z.finish()?;
        self.raw(&compressed)?;
        let mut crc = crc32fast::Hasher::new();
        crc.update(header);
        crc.update(&compressed);
        self.last_crc = crc.finalize();
        Ok(at)
    }

    /// Adds a whole object; returns its offset.
    pub fn add(&mut self, kind: ObjectKind, data: &[u8]) -> io::Result<u64> {
        self.entry(&entry_header(kind.type_code(), data.len() as u64), data)
    }

    /// Adds a delta against an object earlier in this pack.
    pub fn add_ofs_delta(&mut self, base_offset: u64, delta: &[u8]) -> io::Result<u64> {
        let mut h = entry_header(6, delta.len() as u64);
        h.extend_from_slice(&ofs_encoding(self.pos - base_offset));
        self.entry(&h, delta)
    }

    /// Adds a delta against an object identified by id.
    pub fn add_ref_delta(&mut self, base: &ObjectId, delta: &[u8]) -> io::Result<u64> {
        let mut h = entry_header(7, delta.len() as u64);
        h.extend_from_slice(&base.0);
        self.entry(&h, delta)
    }

    /// CRC32 of the last entry written (for the pack index).
    pub fn last_crc(&self) -> u32 {
        self.last_crc
    }

    pub fn position(&self) -> u64 {
        self.pos
    }

    /// Writes the SHA-1 trailer and returns it.
    pub fn finish(mut self) -> io::Result<[u8; 20]> {
        if self.remaining != 0 {
            return Err(io::Error::other("fewer objects than announced"));
        }
        let digest: [u8; 20] = self.hash.clone().finalize().into();
        self.w.write_all(&digest)?;
        self.w.flush()?;
        Ok(digest)
    }
}

/// Delta search window and limits.
const WINDOW: usize = 10;
const MAX_DEPTH: u8 = 50;
const MAX_DELTA_SOURCE: usize = 16 << 20;

/// Writes `objects` as one pack, deltifying trees and blobs against the previous
/// objects of the same kind in a window sorted by (kind, name hash, size). Bases
/// are referenced by offset when `ofs_delta`, else by id. Returns the index entries.
pub fn write_objects<W: Write>(
    repo: &crate::repo::Repository,
    objects: &[(ObjectId, ObjectKind)],
    name_hashes: &std::collections::BTreeMap<ObjectId, u32>,
    out: W,
    ofs_delta: bool,
) -> Result<Vec<(ObjectId, u64, u32)>, crate::GitError> {
    use std::collections::VecDeque;
    use std::sync::Arc;
    let mut plain: Vec<(ObjectId, ObjectKind)> = Vec::new();
    let mut deltable: Vec<(ObjectId, ObjectKind, u64)> = Vec::new();
    for &(id, kind) in objects {
        if matches!(kind, ObjectKind::Tree | ObjectKind::Blob) {
            let size = repo.odb.kind_and_size(&id)?.map_or(0, |(_, s)| s);
            deltable.push((id, kind, size));
        } else {
            plain.push((id, kind));
        }
    }
    deltable.sort_by(|a, b| {
        let ha = name_hashes.get(&a.0).copied().unwrap_or(0);
        let hb = name_hashes.get(&b.0).copied().unwrap_or(0);
        (a.1.type_code(), ha, std::cmp::Reverse(a.2), a.0).cmp(&(
            b.1.type_code(),
            hb,
            std::cmp::Reverse(b.2),
            b.0,
        ))
    });
    let order: Vec<(ObjectId, ObjectKind)> = plain
        .into_iter()
        .chain(deltable.into_iter().map(|(i, k, _)| (i, k)))
        .collect();
    let mut pw = PackWriter::new(out, order.len() as u32)?;
    let mut entries = Vec::with_capacity(order.len());
    struct Slot {
        id: ObjectId,
        offset: u64,
        data: Arc<Vec<u8>>,
        depth: u8,
        kind: ObjectKind,
        /// Built the first time this object is tried as a base, then reused.
        index: Option<Option<DeltaIndex>>,
    }
    let mut window: VecDeque<Slot> = VecDeque::new();
    for (id, _) in order {
        let (real_kind, data) = repo
            .odb
            .read(&id)?
            .ok_or_else(|| crate::object::bad(format!("missing object {id}")))?;
        let mut best: Option<(Vec<u8>, usize)> = None;
        if matches!(real_kind, ObjectKind::Tree | ObjectKind::Blob)
            && data.len() >= 32
            && data.len() <= MAX_DELTA_SOURCE
        {
            for (wi, slot) in window.iter_mut().enumerate() {
                if slot.kind != real_kind
                    || slot.depth >= MAX_DEPTH
                    || slot.data.len() * 4 < data.len()
                    || data.len() * 4 < slot.data.len()
                {
                    continue;
                }
                let index = slot
                    .index
                    .get_or_insert_with(|| DeltaIndex::new(&slot.data));
                if let Some(d) = index.as_ref().and_then(|ix| ix.delta(&slot.data, &data))
                    && best.as_ref().is_none_or(|(b, _)| d.len() < b.len())
                {
                    best = Some((d, wi));
                }
            }
        }
        let (offset, depth) = match best {
            Some((delta, wi)) => {
                let base = &window[wi];
                let off = if ofs_delta {
                    pw.add_ofs_delta(base.offset, &delta)?
                } else {
                    pw.add_ref_delta(&base.id, &delta)?
                };
                (off, base.depth + 1)
            }
            None => (pw.add(real_kind, &data)?, 0),
        };
        entries.push((id, offset, pw.last_crc()));
        if matches!(real_kind, ObjectKind::Tree | ObjectKind::Blob)
            && data.len() <= MAX_DELTA_SOURCE
        {
            window.push_back(Slot {
                id,
                offset,
                data: Arc::new(data),
                depth,
                kind: real_kind,
                index: None,
            });
            if window.len() > WINDOW {
                window.pop_front();
            }
        }
    }
    pw.finish()?;
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo::Repository;
    use crate::testutil::{bare, git, git_raw};

    #[test]
    fn clone_pack_is_smaller_with_deltas() {
        let tmp = tempfile::tempdir().unwrap();
        let w = tmp.path().join("w");
        std::fs::create_dir(&w).unwrap();
        git(&w, &["init", "-q"]);
        let mut text: String = (0..700)
            .map(|i| format!("line {i:04} of a config file\n"))
            .collect();
        for i in 0..50 {
            text.push_str(&format!("revision {i}\n"));
            std::fs::write(w.join("big.txt"), &text).unwrap();
            git(&w, &["add", "."]);
            git(&w, &["commit", "-q", "-m", &format!("r{i}")]);
        }
        let repo = Repository::open(&w.join(".git")).unwrap();
        let tip: ObjectId = git(&w, &["rev-parse", "HEAD"]).parse().unwrap();
        let walk =
            crate::walk::objects_to_send(&repo.odb, &[tip], &[], &Default::default()).unwrap();
        let mut plain = Vec::new();
        let mut pw = PackWriter::new(&mut plain, walk.objects.len() as u32).unwrap();
        for (id, _) in &walk.objects {
            let (k, d) = repo.odb.read(id).unwrap().unwrap();
            pw.add(k, &d).unwrap();
        }
        pw.finish().unwrap();
        let mut deltified = Vec::new();
        write_objects(
            &repo,
            &walk.objects,
            &walk.name_hashes,
            &mut deltified,
            true,
        )
        .unwrap();
        assert!(
            deltified.len() * 4 < plain.len(),
            "{} vs {}",
            deltified.len(),
            plain.len()
        );
        let target = tmp.path().join("t.git");
        bare(&target);
        let res = git_raw(
            &target,
            &["index-pack", "--stdin", "--strict"],
            Some(&deltified),
        );
        assert!(
            res.status.success(),
            "{}",
            String::from_utf8_lossy(&res.stderr)
        );
        // REF deltas (no ofs-delta negotiated) are valid too.
        let mut refd = Vec::new();
        write_objects(&repo, &walk.objects, &walk.name_hashes, &mut refd, false).unwrap();
        let target2 = tmp.path().join("t2.git");
        bare(&target2);
        let res = git_raw(
            &target2,
            &["index-pack", "--stdin", "--strict"],
            Some(&refd),
        );
        assert!(
            res.status.success(),
            "{}",
            String::from_utf8_lossy(&res.stderr)
        );
    }

    #[test]
    fn written_pack_passes_git_index_pack() {
        let tmp = tempfile::tempdir().unwrap();
        let w = tmp.path().join("w");
        std::fs::create_dir(&w).unwrap();
        git(&w, &["init", "-q"]);
        for i in 0..6 {
            std::fs::write(
                w.join(format!("f{}.txt", i % 3)),
                format!("content {i}\n").repeat(50),
            )
            .unwrap();
            git(&w, &["add", "."]);
            git(&w, &["commit", "-q", "-m", &format!("c{i}")]);
        }
        git(&w, &["tag", "-a", "v1", "-m", "tag"]);
        let repo = Repository::open(&w.join(".git")).unwrap();
        let mut ids: Vec<ObjectId> = git(&w, &["rev-list", "--objects", "--all"])
            .lines()
            .map(|l| l[..40].parse().unwrap())
            .collect();
        ids.push(git(&w, &["rev-parse", "v1"]).parse().unwrap());
        ids.sort();
        ids.dedup();
        let mut out = Vec::new();
        let mut pw = PackWriter::new(&mut out, ids.len() as u32).unwrap();
        for id in &ids {
            let (kind, data) = repo.odb.read(id).unwrap().unwrap();
            pw.add(kind, &data).unwrap();
        }
        let checksum = pw.finish().unwrap();
        assert_eq!(&out[out.len() - 20..], &checksum);
        let target = tmp.path().join("t.git");
        bare(&target);
        let res = git_raw(&target, &["index-pack", "--stdin", "--strict"], Some(&out));
        assert!(
            res.status.success(),
            "{}",
            String::from_utf8_lossy(&res.stderr)
        );
        for id in &ids {
            git(&target, &["cat-file", "-e", &id.to_string()]);
        }
    }
}
