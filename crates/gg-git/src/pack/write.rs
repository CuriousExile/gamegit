//! Streaming pack v2 writer.

use std::io::{self, Write};

use flate2::Compression;
use flate2::write::ZlibEncoder;
use sha1::{Digest, Sha1};

use crate::ObjectId;
use crate::object::ObjectKind;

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
}

impl<W: Write> PackWriter<W> {
    pub fn new(w: W, count: u32) -> io::Result<PackWriter<W>> {
        let mut pw = PackWriter {
            w,
            hash: Sha1::new(),
            pos: 0,
            remaining: count,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo::Repository;
    use crate::testutil::{bare, git, git_raw};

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
