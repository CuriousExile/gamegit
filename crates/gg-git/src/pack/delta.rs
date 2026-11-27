//! Git's delta format: base size, result size, then copy/insert instructions.

use crate::GitError;
use crate::object::{MAX_OBJECT_SIZE, bad};

/// Little-endian base-128 size at `*pos`.
pub(crate) fn read_size(d: &[u8], pos: &mut usize) -> Result<u64, GitError> {
    let mut size = 0u64;
    let mut shift = 0;
    loop {
        let b = *d.get(*pos).ok_or_else(|| bad("delta: truncated size"))?;
        *pos += 1;
        if shift > 63 {
            return Err(bad("delta: size overflow"));
        }
        size |= ((b & 0x7f) as u64) << shift;
        shift += 7;
        if b & 0x80 == 0 {
            return Ok(size);
        }
    }
}

/// Applies `delta` to `base`, validating every instruction.
pub fn apply_delta(base: &[u8], delta: &[u8]) -> Result<Vec<u8>, GitError> {
    let mut pos = 0;
    let src = read_size(delta, &mut pos)?;
    let dst = read_size(delta, &mut pos)?;
    if src != base.len() as u64 {
        return Err(bad("delta: base size mismatch"));
    }
    if dst > MAX_OBJECT_SIZE {
        return Err(bad("delta: result too large"));
    }
    let mut out = Vec::with_capacity(dst as usize);
    while pos < delta.len() {
        let op = delta[pos];
        pos += 1;
        if op & 0x80 != 0 {
            let mut offset = 0usize;
            let mut size = 0usize;
            for i in 0..4 {
                if op & (1 << i) != 0 {
                    let b = *delta.get(pos).ok_or_else(|| bad("delta: truncated copy"))?;
                    pos += 1;
                    offset |= (b as usize) << (8 * i);
                }
            }
            for i in 0..3 {
                if op & (0x10 << i) != 0 {
                    let b = *delta.get(pos).ok_or_else(|| bad("delta: truncated copy"))?;
                    pos += 1;
                    size |= (b as usize) << (8 * i);
                }
            }
            if size == 0 {
                size = 0x10000;
            }
            let end = offset
                .checked_add(size)
                .ok_or_else(|| bad("delta: copy overflow"))?;
            if end > base.len() {
                return Err(bad("delta: copy outside base"));
            }
            out.extend_from_slice(&base[offset..end]);
        } else if op != 0 {
            let n = op as usize;
            let chunk = delta
                .get(pos..pos + n)
                .ok_or_else(|| bad("delta: truncated insert"))?;
            out.extend_from_slice(chunk);
            pos += n;
        } else {
            return Err(bad("delta: reserved opcode 0"));
        }
        if out.len() as u64 > dst {
            return Err(bad("delta: result longer than declared"));
        }
    }
    if out.len() as u64 != dst {
        return Err(bad("delta: result size mismatch"));
    }
    Ok(out)
}

const BLOCK: usize = 16;

#[cfg(test)]
thread_local! {
    /// Base indexes built on this thread (tests check each base is indexed once).
    pub(crate) static INDEX_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn hash16(b: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &x in b {
        h ^= x as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn write_size(out: &mut Vec<u8>, mut n: u64) {
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn flush_insert(out: &mut Vec<u8>, pending: &[u8]) {
    for chunk in pending.chunks(127) {
        out.push(chunk.len() as u8);
        out.extend_from_slice(chunk);
    }
}

fn emit_copy(out: &mut Vec<u8>, mut offset: usize, mut len: usize) {
    while len > 0 {
        let n = len.min(0xff_ffff);
        let mut op = 0x80u8;
        let mut args = Vec::with_capacity(7);
        for i in 0..4 {
            let b = ((offset >> (8 * i)) & 0xff) as u8;
            if b != 0 {
                op |= 1 << i;
                args.push(b);
            }
        }
        for i in 0..3 {
            let b = ((n >> (8 * i)) & 0xff) as u8;
            if b != 0 {
                op |= 0x10 << i;
                args.push(b);
            }
        }
        out.push(op);
        out.extend_from_slice(&args);
        offset += n;
        len -= n;
    }
}

/// Block index of a delta base, built once and reused for every target tried against it.
pub struct DeltaIndex {
    map: std::collections::HashMap<u64, Vec<u32>>,
}

impl DeltaIndex {
    /// `None` when `base` is too small (or too large) to serve as a delta base.
    pub fn new(base: &[u8]) -> Option<DeltaIndex> {
        if base.len() < BLOCK || base.len() > u32::MAX as usize {
            return None;
        }
        #[cfg(test)]
        INDEX_BUILDS.with(|c| c.set(c.get() + 1));
        let mut map: std::collections::HashMap<u64, Vec<u32>> =
            std::collections::HashMap::with_capacity(base.len() / BLOCK + 1);
        for start in (0..=base.len() - BLOCK).step_by(BLOCK) {
            let v = map.entry(hash16(&base[start..start + BLOCK])).or_default();
            if v.len() < 32 {
                v.push(start as u32);
            }
        }
        Some(DeltaIndex { map })
    }

    /// A delta turning `base` (the indexed buffer) into `target`, or `None` when it
    /// would not be at most about half the size of `target`.
    pub fn delta(&self, base: &[u8], target: &[u8]) -> Option<Vec<u8>> {
        if target.len() < BLOCK {
            return None;
        }
        let index = &self.map;
        let limit = target.len() / 2 + 32;
        let mut out = Vec::with_capacity(limit.min(1 << 20));
        write_size(&mut out, base.len() as u64);
        write_size(&mut out, target.len() as u64);
        let mut pending: Vec<u8> = Vec::new();
        let mut i = 0;
        while i < target.len() {
            let (mut best_len, mut best_off) = (0usize, 0usize);
            if i + BLOCK <= target.len()
                && let Some(cands) = index.get(&hash16(&target[i..i + BLOCK]))
            {
                for &off in cands {
                    let off = off as usize;
                    let n = base[off..]
                        .iter()
                        .zip(&target[i..])
                        .take_while(|(a, b)| a == b)
                        .count();
                    if n > best_len {
                        best_len = n;
                        best_off = off;
                    }
                }
            }
            if best_len >= BLOCK {
                // Grow the match backwards over bytes queued for insertion.
                let mut back = 0;
                while back < pending.len()
                    && best_off > back
                    && base[best_off - back - 1] == target[i - back - 1]
                {
                    back += 1;
                }
                pending.truncate(pending.len() - back);
                flush_insert(&mut out, &pending);
                pending.clear();
                emit_copy(&mut out, best_off - back, best_len + back);
                i += best_len;
            } else {
                pending.push(target[i]);
                i += 1;
            }
            if out.len() + pending.len() > limit {
                return None;
            }
        }
        flush_insert(&mut out, &pending);
        (out.len() <= limit).then_some(out)
    }
}

/// A delta turning `base` into `target`, or `None` when it would not be at most
/// about half the size of `target` (storing the object whole is then better).
pub fn create_delta(base: &[u8], target: &[u8]) -> Option<Vec<u8>> {
    DeltaIndex::new(base)?.delta(base, target)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hand-built delta: copy base[2..5], insert "XY", copy base[0..1].
    fn sample() -> Vec<u8> {
        vec![
            8,
            6,
            0x80 | 0x01 | 0x10,
            2,
            3,
            2,
            b'X',
            b'Y',
            0x80 | 0x10,
            1,
        ]
    }

    #[test]
    fn apply_delta_copy_and_insert() {
        assert_eq!(apply_delta(b"abcdefgh", &sample()).unwrap(), b"cdeXYa");
    }

    /// Small deterministic generator (no external crates needed).
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            self.0 >> 33
        }
    }

    #[test]
    fn delta_roundtrip_property() {
        let mut r = Lcg(42);
        for case in 0..200 {
            let len = (r.next() % 5000) as usize + 1;
            let base: Vec<u8> = (0..len).map(|_| (r.next() % 7) as u8 + b'a').collect();
            let mut target = base.clone();
            for _ in 0..(r.next() % 12) {
                let at = (r.next() as usize) % (target.len() + 1);
                match r.next() % 3 {
                    0 => {
                        let n = (r.next() % 40) as usize;
                        let ins: Vec<u8> = (0..n).map(|_| (r.next() % 26) as u8 + b'A').collect();
                        target.splice(at..at, ins);
                    }
                    1 => {
                        let end = (at + (r.next() % 60) as usize).min(target.len());
                        target.drain(at..end);
                    }
                    _ => {
                        if at < target.len() {
                            target[at] = b'#';
                        }
                    }
                }
            }
            if let Some(d) = create_delta(&base, &target) {
                assert_eq!(apply_delta(&base, &d).unwrap(), target, "case {case}");
                assert!(d.len() <= target.len() / 2 + 32);
            }
        }
        // Mostly-equal large buffers must delta well.
        let base: Vec<u8> = (0..20_000u32)
            .flat_map(|i| format!("{i:08}\n").into_bytes())
            .collect();
        let mut target = base.clone();
        target.extend_from_slice(b"appended line\n");
        let d = create_delta(&base, &target).expect("delta");
        assert!(d.len() < 200, "{}", d.len());
        assert_eq!(apply_delta(&base, &d).unwrap(), target);
    }

    #[test]
    fn delta_out_of_bounds_is_error() {
        // copy 4 bytes from offset 6 of an 8-byte base
        let d = vec![8, 4, 0x80 | 0x01 | 0x10, 6, 4];
        assert!(apply_delta(b"abcdefgh", &d).is_err());
        // opcode 0 is reserved
        assert!(apply_delta(b"abcdefgh", &[8, 1, 0]).is_err());
        // truncated insert
        assert!(apply_delta(b"abcdefgh", &[8, 3, 3, b'a']).is_err());
    }

    #[test]
    fn delta_size_mismatch_is_error() {
        assert!(
            apply_delta(b"abcdefg", &sample()).is_err(),
            "wrong base size"
        );
        let mut d = sample();
        d[1] = 7; // declared result size too large
        assert!(apply_delta(b"abcdefgh", &d).is_err());
        // declared result of 2^60 bytes is refused before allocating
        let mut huge = vec![8];
        huge.extend_from_slice(&[0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x10]);
        assert!(apply_delta(b"abcdefgh", &huge).is_err());
    }
}
