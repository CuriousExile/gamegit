//! Pack files (`.pack`) and their v2 indexes (`.idx`).

use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

use sha1::{Digest, Sha1};

use crate::object::{MAX_OBJECT_SIZE, ObjectKind, bad};
use crate::{GitError, ObjectId};

const IDX_MAGIC: &[u8; 4] = b"\xfftOc";

/// A v2 pack index held in memory (about 28 bytes per object).
pub struct PackIndex {
    data: Vec<u8>,
    count: usize,
}

impl PackIndex {
    pub fn open(path: &Path) -> Result<PackIndex, GitError> {
        let data = fs::read(path)?;
        if data.len() < 8 + 1024 + 40 || &data[..4] != IDX_MAGIC || data[4..8] != [0, 0, 0, 2] {
            return Err(bad(format!("{}: not a v2 pack index", path.display())));
        }
        let count = u32::from_be_bytes(data[8 + 255 * 4..8 + 256 * 4].try_into().unwrap()) as usize;
        let min = 8 + 1024 + count * 28 + 40;
        if data.len() < min {
            return Err(bad(format!("{}: truncated index", path.display())));
        }
        let idx = PackIndex { data, count };
        // 64-bit offset table must cover every large-offset reference.
        let large = (0..count)
            .filter(|&i| idx.off32(i) & 0x8000_0000 != 0)
            .count();
        if idx.data.len() < min + large * 8 {
            return Err(bad(format!("{}: truncated 64-bit offsets", path.display())));
        }
        Ok(idx)
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    fn fanout(&self, b: usize) -> usize {
        u32::from_be_bytes(self.data[8 + b * 4..12 + b * 4].try_into().unwrap()) as usize
    }

    fn name(&self, i: usize) -> &[u8] {
        let s = 8 + 1024 + i * 20;
        &self.data[s..s + 20]
    }

    fn crc(&self, i: usize) -> u32 {
        let s = 8 + 1024 + self.count * 20 + i * 4;
        u32::from_be_bytes(self.data[s..s + 4].try_into().unwrap())
    }

    fn off32(&self, i: usize) -> u32 {
        let s = 8 + 1024 + self.count * 24 + i * 4;
        u32::from_be_bytes(self.data[s..s + 4].try_into().unwrap())
    }

    fn offset(&self, i: usize) -> u64 {
        let o = self.off32(i);
        if o & 0x8000_0000 == 0 {
            return o as u64;
        }
        let s = 8 + 1024 + self.count * 28 + (o & 0x7fff_ffff) as usize * 8;
        self.data
            .get(s..s + 8)
            .map_or(u64::MAX, |b| u64::from_be_bytes(b.try_into().unwrap()))
    }

    pub fn lookup(&self, id: &ObjectId) -> Option<u64> {
        let first = id.0[0] as usize;
        let lo = if first == 0 {
            0
        } else {
            self.fanout(first - 1)
        };
        let hi = self.fanout(first).min(self.count);
        let (mut lo, mut hi) = (lo, hi);
        while lo < hi {
            let mid = (lo + hi) / 2;
            match self.name(mid).cmp(&id.0[..]) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => return Some(self.offset(mid)),
            }
        }
        None
    }

    /// `(id, offset, crc32)` in id order.
    pub fn iter(&self) -> impl Iterator<Item = (ObjectId, u64, u32)> + '_ {
        (0..self.count).map(|i| {
            let mut id = [0u8; 20];
            id.copy_from_slice(self.name(i));
            (ObjectId(id), self.offset(i), self.crc(i))
        })
    }

    pub fn pack_checksum(&self) -> [u8; 20] {
        let s = self.data.len() - 40;
        self.data[s..s + 20].try_into().unwrap()
    }
}

/// Writes a v2 index for `entries` (`(id, offset, crc32)`, sorted here).
pub fn write_index(
    path: &Path,
    entries: &mut [(ObjectId, u64, u32)],
    pack_checksum: [u8; 20],
) -> io::Result<()> {
    entries.sort_by_key(|a| a.0);
    let mut out = Vec::with_capacity(8 + 1024 + entries.len() * 28 + 40);
    out.extend_from_slice(IDX_MAGIC);
    out.extend_from_slice(&2u32.to_be_bytes());
    let mut counts = [0u32; 256];
    for (id, _, _) in entries.iter() {
        counts[id.0[0] as usize] += 1;
    }
    let mut acc = 0u32;
    for c in counts {
        acc += c;
        out.extend_from_slice(&acc.to_be_bytes());
    }
    for (id, _, _) in entries.iter() {
        out.extend_from_slice(&id.0);
    }
    for (_, _, crc) in entries.iter() {
        out.extend_from_slice(&crc.to_be_bytes());
    }
    let mut large = Vec::new();
    for (_, off, _) in entries.iter() {
        if *off < 0x8000_0000 {
            out.extend_from_slice(&(*off as u32).to_be_bytes());
        } else {
            out.extend_from_slice(&(0x8000_0000 | large.len() as u32).to_be_bytes());
            large.push(*off);
        }
    }
    for off in large {
        out.extend_from_slice(&off.to_be_bytes());
    }
    out.extend_from_slice(&pack_checksum);
    let digest: [u8; 20] = Sha1::digest(&out).into();
    out.extend_from_slice(&digest);
    let tmp = path.with_extension("idx.tmp");
    let mut f = fs::File::create(&tmp)?;
    f.write_all(&out)?;
    f.sync_all()?;
    fs::rename(tmp, path)
}

/// Where an entry's data comes from.
pub enum EntryKind {
    Full(ObjectKind),
    OfsDelta(u64),
    RefDelta(ObjectId),
}

pub struct Entry {
    pub kind: EntryKind,
    pub size: u64,
    /// Offset of the zlib stream.
    pub data_offset: u64,
}

/// Reads a file sequentially from a position, without seeking a shared handle.
pub(crate) struct At<'a> {
    pub file: &'a fs::File,
    pub pos: u64,
}

impl Read for At<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.file.read_at(buf, self.pos)?;
        self.pos += n as u64;
        Ok(n)
    }
}

/// Parses a pack entry header (type, size, delta base) from `r`; returns bytes consumed.
pub(crate) fn read_entry_header(
    r: &mut impl Read,
    entry_offset: u64,
) -> Result<(EntryKind, u64, u64), GitError> {
    let mut byte = [0u8; 1];
    let mut next = |r: &mut dyn Read| -> Result<u8, GitError> {
        r.read_exact(&mut byte)
            .map_err(|_| bad("pack: truncated entry header"))?;
        Ok(byte[0])
    };
    let mut used = 1u64;
    let mut c = next(r)?;
    let type_code = (c >> 4) & 7;
    let mut size = (c & 15) as u64;
    let mut shift = 4;
    while c & 0x80 != 0 {
        c = next(r)?;
        used += 1;
        if shift > 60 {
            return Err(bad("pack: entry size overflow"));
        }
        size |= ((c & 0x7f) as u64) << shift;
        shift += 7;
    }
    if size > MAX_OBJECT_SIZE {
        return Err(bad(format!(
            "pack: entry of {size} bytes exceeds the limit"
        )));
    }
    let kind = match type_code {
        6 => {
            let mut c = next(r)?;
            used += 1;
            let mut ofs = (c & 0x7f) as u64;
            while c & 0x80 != 0 {
                c = next(r)?;
                used += 1;
                if ofs > (u64::MAX >> 8) {
                    return Err(bad("pack: delta offset overflow"));
                }
                ofs = ((ofs + 1) << 7) | (c & 0x7f) as u64;
            }
            if ofs == 0 || ofs > entry_offset {
                return Err(bad("pack: delta base before start of pack"));
            }
            EntryKind::OfsDelta(entry_offset - ofs)
        }
        7 => {
            let mut id = [0u8; 20];
            r.read_exact(&mut id)
                .map_err(|_| bad("pack: truncated delta base id"))?;
            used += 20;
            EntryKind::RefDelta(ObjectId(id))
        }
        t => EntryKind::Full(
            ObjectKind::from_type_code(t)
                .ok_or_else(|| bad(format!("pack: unknown object type {t}")))?,
        ),
    };
    Ok((kind, size, used))
}

/// Inflates exactly `size` bytes from a zlib stream.
pub(crate) fn inflate_exact(r: impl Read, size: u64) -> Result<Vec<u8>, GitError> {
    let mut z = flate2::read::ZlibDecoder::new(r);
    let mut out = Vec::with_capacity(size.min(64 << 20) as usize);
    Read::by_ref(&mut z)
        .take(size + 1)
        .read_to_end(&mut out)
        .map_err(|e| bad(format!("pack: corrupt zlib data: {e}")))?;
    if out.len() as u64 != size {
        return Err(bad("pack: inflated size mismatch"));
    }
    Ok(out)
}

pub struct Pack {
    pub pack_path: PathBuf,
    pub index: PackIndex,
    file: fs::File,
}

impl Pack {
    pub fn open(pack_path: &Path, idx_path: &Path) -> Result<Pack, GitError> {
        let index = PackIndex::open(idx_path)?;
        let file = fs::File::open(pack_path)?;
        let mut head = [0u8; 12];
        file.read_exact_at(&mut head, 0)?;
        if &head[..4] != b"PACK"
            || !matches!(u32::from_be_bytes(head[4..8].try_into().unwrap()), 2 | 3)
        {
            return Err(bad(format!("{}: not a pack", pack_path.display())));
        }
        if u32::from_be_bytes(head[8..12].try_into().unwrap()) as usize != index.len() {
            return Err(bad(format!(
                "{}: object count differs from index",
                pack_path.display()
            )));
        }
        Ok(Pack {
            pack_path: pack_path.to_path_buf(),
            index,
            file,
        })
    }

    pub fn entry(&self, offset: u64) -> Result<Entry, GitError> {
        let mut r = io::BufReader::with_capacity(
            64,
            At {
                file: &self.file,
                pos: offset,
            },
        );
        let (kind, size, used) = read_entry_header(&mut r, offset)?;
        Ok(Entry {
            kind,
            size,
            data_offset: offset + used,
        })
    }

    /// Size of the object a delta entry produces (read from the delta's own header).
    pub fn delta_result_size(&self, e: &Entry) -> Result<u64, GitError> {
        let mut z = flate2::read::ZlibDecoder::new(io::BufReader::new(At {
            file: &self.file,
            pos: e.data_offset,
        }));
        let mut head = Vec::with_capacity(20);
        Read::by_ref(&mut z)
            .take(20)
            .read_to_end(&mut head)
            .map_err(|err| bad(format!("pack: corrupt delta: {err}")))?;
        let mut pos = 0;
        delta::read_size(&head, &mut pos)?;
        delta::read_size(&head, &mut pos)
    }

    pub fn inflate(&self, e: &Entry) -> Result<Vec<u8>, GitError> {
        let r = io::BufReader::new(At {
            file: &self.file,
            pos: e.data_offset,
        });
        inflate_exact(r, e.size)
    }
}

pub mod delta;
pub mod write;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_64bit_offset_index() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("x.idx");
        let a: ObjectId = "1111111111111111111111111111111111111111".parse().unwrap();
        let b: ObjectId = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".parse().unwrap();
        let c: ObjectId = "0000000000000000000000000000000000000005".parse().unwrap();
        let mut entries = vec![
            (b, 5_000_000_000u64, 7u32),
            (a, 12, 1),
            (c, 3_000_000_000, 2),
        ];
        write_index(&path, &mut entries, [9u8; 20]).unwrap();
        let idx = PackIndex::open(&path).unwrap();
        assert_eq!(idx.lookup(&a), Some(12));
        assert_eq!(idx.lookup(&b), Some(5_000_000_000));
        assert_eq!(idx.lookup(&c), Some(3_000_000_000));
        assert_eq!(idx.len(), 3);
        let missing: ObjectId = "2222222222222222222222222222222222222222".parse().unwrap();
        assert_eq!(idx.lookup(&missing), None);
        let all: Vec<_> = idx.iter().collect();
        assert_eq!(all[0], (c, 3_000_000_000, 2));
        assert_eq!(idx.pack_checksum(), [9u8; 20]);
    }
}
