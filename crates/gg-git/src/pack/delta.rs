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
