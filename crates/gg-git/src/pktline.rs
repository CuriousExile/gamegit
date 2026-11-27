//! pkt-line framing and side-band multiplexing.

use std::io::{self, Read, Write};

use crate::GitError;
use crate::object::bad;

/// Largest pkt-line including its 4-byte length.
pub const MAX_PKT: usize = 65520;
/// Largest side-band payload (one byte for the band number).
pub const MAX_BAND_DATA: usize = MAX_PKT - 4 - 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pkt {
    Data(Vec<u8>),
    Flush,
    Delim,
    ResponseEnd,
}

impl Pkt {
    /// Data with one trailing newline removed.
    pub fn line(&self) -> Option<&[u8]> {
        match self {
            Pkt::Data(d) => Some(d.strip_suffix(b"\n").unwrap_or(d)),
            _ => None,
        }
    }
}

/// Reads one pkt-line; `None` on a clean end of input before a length.
pub fn read_pkt(r: &mut impl Read) -> Result<Option<Pkt>, GitError> {
    let mut len = [0u8; 4];
    let mut got = 0;
    while got < 4 {
        let n = r.read(&mut len[got..])?;
        if n == 0 {
            if got == 0 {
                return Ok(None);
            }
            return Err(bad("pkt-line: truncated length"));
        }
        got += n;
    }
    let text = std::str::from_utf8(&len).map_err(|_| bad("pkt-line: bad length"))?;
    let n = usize::from_str_radix(text, 16).map_err(|_| bad("pkt-line: bad length"))?;
    match n {
        0 => Ok(Some(Pkt::Flush)),
        1 => Ok(Some(Pkt::Delim)),
        2 => Ok(Some(Pkt::ResponseEnd)),
        3 => Err(bad("pkt-line: invalid length 3")),
        n if n > MAX_PKT => Err(bad("pkt-line: too long")),
        n => {
            let mut data = vec![0u8; n - 4];
            r.read_exact(&mut data)
                .map_err(|_| bad("pkt-line: truncated payload"))?;
            Ok(Some(Pkt::Data(data)))
        }
    }
}

pub fn write_data(w: &mut impl Write, data: &[u8]) -> io::Result<()> {
    assert!(data.len() <= MAX_PKT - 4, "pkt-line payload too long");
    write!(w, "{:04x}", data.len() + 4)?;
    w.write_all(data)
}

pub fn write_line(w: &mut impl Write, line: &str) -> io::Result<()> {
    write_data(w, format!("{line}\n").as_bytes())
}

pub fn write_flush(w: &mut impl Write) -> io::Result<()> {
    w.write_all(b"0000")
}

pub fn write_delim(w: &mut impl Write) -> io::Result<()> {
    w.write_all(b"0001")
}

/// Wraps pack data in side-band packets (band 1); progress and errors go to bands 2 and 3.
pub struct SideBand<W: Write> {
    inner: W,
}

impl<W: Write> SideBand<W> {
    pub fn new(inner: W) -> SideBand<W> {
        SideBand { inner }
    }

    fn band(&mut self, band: u8, data: &[u8]) -> io::Result<()> {
        for chunk in data.chunks(MAX_BAND_DATA) {
            let mut pkt = Vec::with_capacity(chunk.len() + 1);
            pkt.push(band);
            pkt.extend_from_slice(chunk);
            write_data(&mut self.inner, &pkt)?;
        }
        Ok(())
    }

    pub fn progress(&mut self, msg: &str) -> io::Result<()> {
        self.band(2, msg.as_bytes())
    }

    pub fn error(&mut self, msg: &str) -> io::Result<()> {
        self.band(3, msg.as_bytes())
    }

    pub fn into_inner(self) -> W {
        self.inner
    }
}

impl<W: Write> Write for SideBand<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.band(1, buf)?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkt_roundtrip_and_limits() {
        let mut buf = Vec::new();
        write_data(&mut buf, b"hello\n").unwrap();
        write_delim(&mut buf).unwrap();
        write_flush(&mut buf).unwrap();
        buf.extend_from_slice(b"0002");
        assert_eq!(&buf[..10], b"000ahello\n");
        let mut r = &buf[..];
        assert_eq!(
            read_pkt(&mut r).unwrap(),
            Some(Pkt::Data(b"hello\n".to_vec()))
        );
        assert_eq!(read_pkt(&mut r).unwrap(), Some(Pkt::Delim));
        assert_eq!(read_pkt(&mut r).unwrap(), Some(Pkt::Flush));
        assert_eq!(read_pkt(&mut r).unwrap(), Some(Pkt::ResponseEnd));
        assert_eq!(read_pkt(&mut r).unwrap(), None, "clean EOF");
        assert!(read_pkt(&mut &b"fff0"[..]).is_err(), "longer than 65520");
        assert!(read_pkt(&mut &b"0003"[..]).is_err());
        assert!(read_pkt(&mut &b"00zz"[..]).is_err());
        assert!(read_pkt(&mut &b"0009ab"[..]).is_err(), "truncated payload");
        assert!(read_pkt(&mut &b"00"[..]).is_err(), "truncated length");
    }

    #[test]
    fn sideband_chunks_large_writes() {
        use std::io::Write;
        let mut out = Vec::new();
        {
            let mut sb = SideBand::new(&mut out);
            sb.write_all(&vec![7u8; 70_000]).unwrap();
            sb.progress("50%\r").unwrap();
        }
        let mut r = &out[..];
        let mut total = 0;
        let mut bands = Vec::new();
        while let Some(Pkt::Data(d)) = read_pkt(&mut r).unwrap() {
            assert!(d.len() <= 65516);
            bands.push(d[0]);
            if d[0] == 1 {
                total += d.len() - 1;
            }
        }
        assert_eq!(total, 70_000);
        assert_eq!(bands, vec![1, 1, 2]);
    }
}
