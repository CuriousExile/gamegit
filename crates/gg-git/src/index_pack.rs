//! Index-pack: turns an incoming pack stream into `pack-<sha>.{pack,idx}`.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use flate2::{Decompress, FlushDecompress, Status};
use sha1::{Digest, Sha1};

use crate::loose::tempfile_in;
use crate::object::{ObjectKind, bad, header};
use crate::odb::MAX_DELTA_CHAIN;
use crate::pack::delta::apply_delta;
use crate::pack::write::entry_header;
use crate::pack::{At, EntryKind, read_entry_header, write_index};
use crate::repo::Repository;
use crate::{GitError, ObjectId};

#[cfg(test)]
thread_local! {
    /// Deltas applied by index-pack on this thread (tests check linear work).
    pub(crate) static DELTAS_APPLIED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Largest pack accepted in one push.
pub const MAX_PACK_BYTES: u64 = 16 << 30;

/// Removes temp files unless disarmed.
struct TempGuard(Vec<PathBuf>);

impl Drop for TempGuard {
    fn drop(&mut self) {
        for p in &self.0 {
            let _ = fs::remove_file(p);
        }
    }
}

struct RawEntry {
    offset: u64,
    kind: EntryKind,
    size: u64,
    data_offset: u64,
    crc: u32,
}

/// Inflates the zlib stream at `start`, feeding output to `sink`; returns compressed bytes consumed.
fn inflate_stream(
    file: &fs::File,
    start: u64,
    end_limit: u64,
    expected: u64,
    mut sink: impl FnMut(&[u8]),
) -> Result<u64, GitError> {
    let mut z = Decompress::new(true);
    let mut inbuf = vec![0u8; 64 << 10];
    let mut outbuf = vec![0u8; 64 << 10];
    let mut pos = start;
    loop {
        if pos >= end_limit {
            return Err(bad("pack: truncated object data"));
        }
        let want = ((end_limit - pos) as usize).min(inbuf.len());
        let n = file.read_at(&mut inbuf[..want], pos)?;
        if n == 0 {
            return Err(bad("pack: truncated object data"));
        }
        let mut input = &inbuf[..n];
        loop {
            let before_in = z.total_in();
            let before_out = z.total_out();
            let status = z
                .decompress(input, &mut outbuf, FlushDecompress::None)
                .map_err(|e| bad(format!("pack: corrupt zlib data: {e}")))?;
            let used = (z.total_in() - before_in) as usize;
            let produced = (z.total_out() - before_out) as usize;
            if z.total_out() > expected {
                return Err(bad("pack: object larger than declared"));
            }
            sink(&outbuf[..produced]);
            input = &input[used..];
            if status == Status::StreamEnd {
                if z.total_out() != expected {
                    return Err(bad("pack: object smaller than declared"));
                }
                return Ok(z.total_in());
            }
            if input.is_empty() || (used == 0 && produced == 0) {
                break;
            }
        }
        pos = start + z.total_in();
    }
}

fn inflate_all(
    file: &fs::File,
    start: u64,
    end_limit: u64,
    size: u64,
) -> Result<Vec<u8>, GitError> {
    let mut out = Vec::with_capacity(size.min(64 << 20) as usize);
    inflate_stream(file, start, end_limit, size, |b| out.extend_from_slice(b))?;
    Ok(out)
}

/// Copies `input` to `file` (bounded), returning the length.
fn spool(first: u8, input: &mut impl Read, file: &mut fs::File) -> Result<u64, GitError> {
    file.write_all(&[first])?;
    let mut limited = input.take(MAX_PACK_BYTES);
    let n = std::io::copy(&mut limited, file)? + 1;
    if n > MAX_PACK_BYTES {
        return Err(bad("pack: larger than the push limit"));
    }
    file.flush()?;
    // Durable before anything can point at it.
    file.sync_all()?;
    Ok(n)
}

/// Reads an incoming pack (an empty input means "no pack"), validates and
/// indexes it, completes thin packs from the existing object database, and
/// moves `pack-<sha>.{pack,idx}` into place. Nothing is left behind on error.
pub fn index_pack(repo: &Repository, input: &mut impl Read) -> Result<Option<PathBuf>, GitError> {
    let dir = repo.path.join("objects/pack");
    let pack = index_pack_into(repo, input, &dir)?;
    if pack.is_some() {
        repo.odb.reload()?;
    }
    Ok(pack)
}

/// [`index_pack`] into `dir` without registering the pack (receive-pack's
/// quarantine: the pack only becomes visible once a ref update is accepted).
pub fn index_pack_into(
    repo: &Repository,
    input: &mut impl Read,
    pack_dir: &Path,
) -> Result<Option<PathBuf>, GitError> {
    let mut first = [0u8; 1];
    loop {
        match input.read(&mut first) {
            Ok(0) => return Ok(None),
            Ok(_) => break,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
    }
    let pack_dir = pack_dir.to_path_buf();
    let (tmp_pack, mut file) = tempfile_in(&pack_dir)?;
    let mut guard = TempGuard(vec![tmp_pack.clone()]);
    let len = spool(first[0], input, &mut file)?;
    drop(file);
    let file = fs::File::open(&tmp_pack)?;
    if len < 32 {
        return Err(bad("pack: too short"));
    }
    // Trailer check.
    let mut h = Sha1::new();
    let mut r = At {
        file: &file,
        pos: 0,
    }
    .take(len - 20);
    std::io::copy(&mut r, &mut HashWriter(&mut h))?;
    let mut trailer = [0u8; 20];
    file.read_exact_at(&mut trailer, len - 20)?;
    if <[u8; 20]>::from(h.finalize()) != trailer {
        return Err(bad("pack: checksum mismatch"));
    }
    let mut head = [0u8; 12];
    file.read_exact_at(&mut head, 0)?;
    if &head[..4] != b"PACK" || !matches!(u32::from_be_bytes(head[4..8].try_into().unwrap()), 2 | 3)
    {
        return Err(bad("pack: bad header"));
    }
    let count = u32::from_be_bytes(head[8..12].try_into().unwrap()) as u64;
    if count > (len - 32) / 2 {
        return Err(bad("pack: object count larger than the data"));
    }
    let data_end = len - 20;

    // Pass 1: entry boundaries, CRCs, ids of whole objects.
    // The declared count is untrusted: reserve a bounded amount and let the vectors grow.
    let reserve = (count as usize).min(1 << 16);
    let mut entries: Vec<RawEntry> = Vec::with_capacity(reserve);
    let mut ids: Vec<Option<(ObjectId, ObjectKind)>> = Vec::with_capacity(reserve);
    let mut pos = 12u64;
    for _ in 0..count {
        let mut hr =
            std::io::BufReader::with_capacity(64, At { file: &file, pos }.take(data_end - pos));
        let (kind, size, used) = read_entry_header(&mut hr, pos)?;
        let data_offset = pos + used;
        let mut id = None;
        let consumed = match kind {
            EntryKind::Full(k) => {
                let mut hasher = Sha1::new();
                hasher.update(header(k, size as usize));
                let n = inflate_stream(&file, data_offset, data_end, size, |b| hasher.update(b))?;
                id = Some((ObjectId(hasher.finalize().into()), k));
                n
            }
            _ => inflate_stream(&file, data_offset, data_end, size, |_| {})?,
        };
        let end = data_offset + consumed;
        let mut raw = vec![0u8; (end - pos) as usize];
        file.read_exact_at(&mut raw, pos)?;
        entries.push(RawEntry {
            offset: pos,
            kind,
            size,
            data_offset,
            crc: crc32fast::hash(&raw),
        });
        ids.push(id);
        pos = end;
    }
    if pos != data_end {
        return Err(bad("pack: unexpected data after the last object"));
    }

    // Pass 2: resolve deltas depth-first from each base, applying every delta exactly once.
    let by_offset: HashMap<u64, usize> = entries
        .iter()
        .enumerate()
        .map(|(i, e)| (e.offset, i))
        .collect();
    let mut ofs_children: HashMap<u64, Vec<usize>> = HashMap::new();
    let mut ref_children: HashMap<ObjectId, Vec<usize>> = HashMap::new();
    for (i, e) in entries.iter().enumerate() {
        match e.kind {
            EntryKind::OfsDelta(off) => {
                if !by_offset.contains_key(&off) {
                    return Err(bad("pack: delta base is not an object start"));
                }
                ofs_children.entry(off).or_default().push(i);
            }
            EntryKind::RefDelta(oid) => ref_children.entry(oid).or_default().push(i),
            EntryKind::Full(_) => {}
        }
    }
    let mut resolver = Resolver {
        file: &file,
        data_end,
        entries: &entries,
        ids: &mut ids,
        ofs_children: &ofs_children,
        ref_children: &ref_children,
    };
    for i in 0..entries.len() {
        if let EntryKind::Full(kind) = entries[i].kind {
            let (oid, _) = resolver.ids[i].expect("whole objects are hashed in pass 1");
            let children = resolver.children(Some(entries[i].offset), &oid);
            if !children.is_empty() {
                let data = inflate_all(&file, entries[i].data_offset, data_end, entries[i].size)?;
                resolver.resolve(kind, Arc::new(data), children)?;
            }
        }
    }
    // Thin pack: REF bases that are not in this pack come from the repository.
    let mut external: BTreeSet<ObjectId> = BTreeSet::new();
    let mut ref_bases: Vec<&ObjectId> = ref_children.keys().collect();
    ref_bases.sort();
    for oid in ref_bases {
        let waiting: Vec<usize> = ref_children[oid]
            .iter()
            .copied()
            .filter(|&c| resolver.ids[c].is_none())
            .collect();
        if waiting.is_empty() {
            continue;
        }
        if let Some((kind, data)) = repo.odb.read(oid)? {
            external.insert(*oid);
            resolver.resolve(kind, Arc::new(data), waiting)?;
        }
    }
    if resolver.ids.iter().any(|id| id.is_none()) {
        return Err(bad("pack: delta base missing"));
    }

    // Thin pack: append the external bases so the pack stands alone.
    let mut idx_entries: Vec<(ObjectId, u64, u32)> = entries
        .iter()
        .zip(&ids)
        .map(|(e, id)| (id.expect("resolved").0, e.offset, e.crc))
        .collect();
    let (final_tmp, checksum) = if external.is_empty() {
        (tmp_pack.clone(), trailer)
    } else {
        let (thin_path, mut out) = tempfile_in(&pack_dir)?;
        guard.0.push(thin_path.clone());
        let mut hasher = Sha1::new();
        let mut put = |out: &mut fs::File, bytes: &[u8]| -> Result<(), GitError> {
            out.write_all(bytes)?;
            hasher.update(bytes);
            Ok(())
        };
        let mut new_head = head;
        new_head[8..12].copy_from_slice(&((count + external.len() as u64) as u32).to_be_bytes());
        put(&mut out, &new_head)?;
        let mut body = At {
            file: &file,
            pos: 12,
        }
        .take(data_end - 12);
        let mut buf = vec![0u8; 1 << 16];
        loop {
            let n = body.read(&mut buf)?;
            if n == 0 {
                break;
            }
            put(&mut out, &buf[..n])?;
        }
        let mut offset = data_end;
        for oid in &external {
            let (kind, data) = repo
                .odb
                .read(oid)?
                .ok_or_else(|| bad("pack: base vanished"))?;
            let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            z.write_all(&data)?;
            let entry = [
                entry_header(kind.type_code(), data.len() as u64),
                z.finish()?,
            ]
            .concat();
            put(&mut out, &entry)?;
            idx_entries.push((*oid, offset, crc32fast::hash(&entry)));
            offset += entry.len() as u64;
        }
        let sum: [u8; 20] = hasher.finalize().into();
        out.write_all(&sum)?;
        out.sync_all()?;
        (thin_path, sum)
    };

    let name: String = checksum.iter().map(|b| format!("{b:02x}")).collect();
    let final_pack = pack_dir.join(format!("pack-{name}.pack"));
    let final_idx = pack_dir.join(format!("pack-{name}.idx"));
    if final_pack.exists() && final_idx.exists() {
        return Ok(Some(final_pack));
    }
    let tmp_idx = pack_dir.join(format!("tmp_idx_{name}"));
    guard.0.push(tmp_idx.clone());
    write_index(&tmp_idx, &mut idx_entries, checksum)?;
    fs::rename(&final_tmp, &final_pack)?;
    fs::rename(&tmp_idx, &final_idx)?;
    crate::refs::sync_dir(&pack_dir)?;
    Ok(Some(final_pack))
}

/// Depth-first delta resolution over one pack.
struct Resolver<'a> {
    file: &'a fs::File,
    data_end: u64,
    entries: &'a [RawEntry],
    ids: &'a mut Vec<Option<(ObjectId, ObjectKind)>>,
    ofs_children: &'a HashMap<u64, Vec<usize>>,
    ref_children: &'a HashMap<ObjectId, Vec<usize>>,
}

struct Frame {
    kind: ObjectKind,
    data: Arc<Vec<u8>>,
    children: Vec<usize>,
    next: usize,
    depth: usize,
}

impl Resolver<'_> {
    /// Deltas based on the object at `offset` (in this pack) or with id `oid`.
    fn children(&self, offset: Option<u64>, oid: &ObjectId) -> Vec<usize> {
        let mut out: Vec<usize> = offset
            .and_then(|o| self.ofs_children.get(&o))
            .cloned()
            .unwrap_or_default();
        if let Some(r) = self.ref_children.get(oid) {
            out.extend(r.iter().copied().filter(|&c| self.ids[c].is_none()));
        }
        out
    }

    /// Applies every delta below a resolved base once. A parent's data is
    /// released as soon as its last child has been produced.
    fn resolve(
        &mut self,
        kind: ObjectKind,
        data: Arc<Vec<u8>>,
        children: Vec<usize>,
    ) -> Result<(), GitError> {
        let mut stack = vec![Frame {
            kind,
            data,
            children,
            next: 0,
            depth: 0,
        }];
        while let Some(top) = stack.last_mut() {
            if top.next >= top.children.len() {
                stack.pop();
                continue;
            }
            let child = top.children[top.next];
            top.next += 1;
            let (kind, base, depth) = (top.kind, top.data.clone(), top.depth + 1);
            if top.next == top.children.len() {
                stack.pop();
            }
            if depth > MAX_DELTA_CHAIN {
                return Err(bad("pack: delta chain too deep"));
            }
            if self.ids[child].is_some() {
                continue;
            }
            let e = &self.entries[child];
            let delta = inflate_all(self.file, e.data_offset, self.data_end, e.size)?;
            let out = apply_delta(&base, &delta)?;
            drop(base);
            #[cfg(test)]
            DELTAS_APPLIED.with(|c| c.set(c.get() + 1));
            let oid = crate::object::hash_object(kind, &out);
            self.ids[child] = Some((oid, kind));
            let next = self.children(Some(e.offset), &oid);
            if !next.is_empty() {
                stack.push(Frame {
                    kind,
                    data: Arc::new(out),
                    children: next,
                    next: 0,
                    depth,
                });
            }
        }
        Ok(())
    }
}

struct HashWriter<'a>(&'a mut Sha1);

impl Write for HashWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.update(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::{ObjectKind, hash_object};
    use crate::pack::write::{PackWriter, entry_header};
    use crate::testutil::{git, git_raw};

    fn history(dir: &Path, n: usize) -> Vec<String> {
        std::fs::create_dir_all(dir).unwrap();
        git(dir, &["init", "-q"]);
        let mut text = String::new();
        let mut ids = Vec::new();
        for i in 0..n {
            text.push_str(&format!(
                "line {i} of a file that grows slowly and deltas well\n"
            ));
            std::fs::write(dir.join("big.txt"), &text).unwrap();
            git(dir, &["add", "."]);
            git(dir, &["commit", "-q", "-m", &format!("c{i}")]);
            ids.push(git(dir, &["rev-parse", "HEAD"]));
        }
        ids
    }

    fn pack_files(repo: &Repository) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(repo.path.join("objects/pack"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn indexes_pack_from_git_pack_objects() {
        let tmp = tempfile::tempdir().unwrap();
        let w = tmp.path().join("w");
        history(&w, 30);
        let out = git_raw(
            &w,
            &["pack-objects", "--revs", "--all", "--stdout"],
            Some(b""),
        );
        assert!(out.status.success());
        let repo = Repository::init_bare(&tmp.path().join("r.git"), "main").unwrap();
        let idx_pack = index_pack(&repo, &mut &out.stdout[..])
            .unwrap()
            .expect("a pack");
        assert!(idx_pack.extension().is_some_and(|e| e == "pack"));
        for line in git(&w, &["rev-list", "--objects", "--all"]).lines() {
            let id: ObjectId = line[..40].parse().unwrap();
            let (kind, data) = repo
                .odb
                .read(&id)
                .unwrap()
                .unwrap_or_else(|| panic!("{id} missing"));
            assert_eq!(hash_object(kind, &data), id);
        }
        let idx = idx_pack.with_extension("idx");
        git(&repo.path, &["verify-pack", idx.to_str().unwrap()]);
        assert_eq!(
            index_pack(&repo, &mut &b""[..]).unwrap(),
            None,
            "empty input = no pack"
        );
    }

    #[test]
    fn thin_pack_is_completed() {
        let tmp = tempfile::tempdir().unwrap();
        let w = tmp.path().join("w");
        let ids = history(&w, 12);
        let receiver = Repository::init_bare(&tmp.path().join("r.git"), "main").unwrap();
        // Receiver has everything up to the second-to-last commit.
        let base = &ids[10];
        let full = git_raw(
            &w,
            &["pack-objects", "--revs", "--stdout"],
            Some(format!("{base}\n").as_bytes()),
        );
        index_pack(&receiver, &mut &full.stdout[..]).unwrap();
        let thin = git_raw(
            &w,
            &["pack-objects", "--revs", "--thin", "--stdout"],
            Some(format!("{}\n^{base}\n", ids[11]).as_bytes()),
        );
        assert!(thin.status.success());
        let pack = index_pack(&receiver, &mut &thin.stdout[..])
            .unwrap()
            .unwrap();
        // Self-contained after completion: git resolves every delta with no other objects around.
        let solo = tmp.path().join("solo.git");
        crate::testutil::bare(&solo);
        let bytes = std::fs::read(&pack).unwrap();
        // Without --strict (history is absent), index-pack still fails on any unresolved delta.
        let res = git_raw(&solo, &["index-pack", "--stdin"], Some(&bytes));
        assert!(
            res.status.success(),
            "{}",
            String::from_utf8_lossy(&res.stderr)
        );
        let tip: ObjectId = ids[11].parse().unwrap();
        assert!(receiver.odb.contains(&tip));
    }

    #[test]
    fn truncated_pack_leaves_no_trace() {
        let tmp = tempfile::tempdir().unwrap();
        let w = tmp.path().join("w");
        history(&w, 10);
        let out = git_raw(
            &w,
            &["pack-objects", "--revs", "--all", "--stdout"],
            Some(b""),
        );
        let repo = Repository::init_bare(&tmp.path().join("r.git"), "main").unwrap();
        let half = &out.stdout[..out.stdout.len() / 2];
        assert!(index_pack(&repo, &mut &half[..]).is_err());
        assert!(pack_files(&repo).is_empty(), "{:?}", pack_files(&repo));
    }

    fn raw_pack(entries: &[Vec<u8>]) -> Vec<u8> {
        use sha1::{Digest, Sha1};
        let mut p = b"PACK".to_vec();
        p.extend_from_slice(&2u32.to_be_bytes());
        p.extend_from_slice(&(entries.len() as u32).to_be_bytes());
        for e in entries {
            p.extend_from_slice(e);
        }
        let d: [u8; 20] = Sha1::digest(&p).into();
        p.extend_from_slice(&d);
        p
    }

    fn zlib(data: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(data).unwrap();
        z.finish().unwrap()
    }

    #[test]
    fn hostile_packs_are_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = Repository::init_bare(&tmp.path().join("r.git"), "main").unwrap();
        let mut good = Vec::new();
        let mut pw = PackWriter::new(&mut good, 1).unwrap();
        pw.add(ObjectKind::Blob, b"hello").unwrap();
        pw.finish().unwrap();

        let mut bad_trailer = good.clone();
        *bad_trailer.last_mut().unwrap() ^= 1;

        let blob = [entry_header(3, 8), zlib(b"abcdefgh")].concat();
        let delta = [8u8, 4, 0x80 | 0x01 | 0x10, 6, 4];
        let ofs = [
            entry_header(6, delta.len() as u64),
            vec![(blob.len()) as u8],
            zlib(&delta),
        ]
        .concat();
        let out_of_bounds = raw_pack(&[blob.clone(), ofs]);

        let huge = raw_pack(&[[
            vec![0xb0 | 0x0f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x0f],
            zlib(b"x"),
        ]
        .concat()]);
        let type5 = raw_pack(&[[entry_header(5, 1), zlib(b"x")].concat()]);
        let missing: ObjectId = "1234567890123456789012345678901234567890".parse().unwrap();
        let ref_delta =
            raw_pack(&[[entry_header(7, 3), missing.0.to_vec(), zlib(&[1, 1, 1])].concat()]);
        let count_lie = {
            let mut p = good.clone();
            p[11] = 200;
            p
        };

        for (name, pack) in [
            ("bad trailer", bad_trailer),
            ("copy outside base", out_of_bounds),
            ("2^60 size", huge),
            ("type 5", type5),
            ("missing ref base", ref_delta),
            ("count lie", count_lie),
        ] {
            assert!(
                index_pack(&repo, &mut &pack[..]).is_err(),
                "{name} accepted"
            );
            assert!(
                pack_files(&repo).is_empty(),
                "{name} left {:?}",
                pack_files(&repo)
            );
        }
        assert!(index_pack(&repo, &mut &good[..]).unwrap().is_some());
    }
}
