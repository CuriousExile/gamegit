//! Loose objects: `objects/xx/yyyy…`, zlib-compressed `"<kind> <size>\0<data>"`.

use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;

use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;

use crate::object::{MAX_OBJECT_SIZE, ObjectKind, bad, hash_object, header};
use crate::{GitError, ObjectId};

pub struct Loose {
    dir: PathBuf,
}

impl Loose {
    /// `dir` is the repository's `objects/` directory.
    pub fn new(dir: PathBuf) -> Loose {
        Loose { dir }
    }

    fn path(&self, id: &ObjectId) -> PathBuf {
        let hex = id.to_string();
        self.dir.join(&hex[..2]).join(&hex[2..])
    }

    pub fn contains(&self, id: &ObjectId) -> bool {
        self.path(id).is_file()
    }

    /// Kind and size without inflating the body.
    pub fn header(&self, id: &ObjectId) -> Result<Option<(ObjectKind, u64)>, GitError> {
        let Ok(file) = fs::File::open(self.path(id)) else {
            return Ok(None);
        };
        let mut z = ZlibDecoder::new(file);
        read_header(&mut z).map(Some)
    }

    pub fn read(&self, id: &ObjectId) -> Result<Option<(ObjectKind, Vec<u8>)>, GitError> {
        let file = match fs::File::open(self.path(id)) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let mut z = ZlibDecoder::new(file);
        let (kind, size) = read_header(&mut z)?;
        let mut data = Vec::with_capacity(size as usize);
        Read::by_ref(&mut z).take(size + 1).read_to_end(&mut data)?;
        if data.len() as u64 != size {
            return Err(bad(format!("loose object {id}: size mismatch")));
        }
        Ok(Some((kind, data)))
    }

    /// Writes the object if absent (temp file + rename, read-only file mode).
    pub fn write(&self, kind: ObjectKind, data: &[u8]) -> Result<ObjectId, GitError> {
        let id = hash_object(kind, data);
        let path = self.path(&id);
        if path.is_file() {
            return Ok(id);
        }
        let dir = path.parent().expect("fan-out dir");
        fs::create_dir_all(dir)?;
        let mut tmp = tempfile_in(&self.dir)?;
        {
            let mut z = ZlibEncoder::new(&mut tmp.1, Compression::default());
            z.write_all(&header(kind, data.len()))?;
            z.write_all(data)?;
            z.finish()?;
        }
        tmp.1.sync_all()?;
        set_readonly(&tmp.0)?;
        match fs::rename(&tmp.0, &path) {
            Ok(()) => Ok(id),
            Err(e) => {
                let _ = fs::remove_file(&tmp.0);
                if path.is_file() {
                    Ok(id)
                } else {
                    Err(e.into())
                }
            }
        }
    }
}

/// Reads and validates `"<kind> <size>\0"` (size checked before any allocation).
pub(crate) fn read_header(r: &mut impl Read) -> Result<(ObjectKind, u64), GitError> {
    let mut buf = Vec::with_capacity(32);
    let mut byte = [0u8; 1];
    loop {
        if r.read(&mut byte)? == 0 {
            return Err(bad("object header truncated"));
        }
        if byte[0] == 0 {
            break;
        }
        buf.push(byte[0]);
        if buf.len() > 32 {
            return Err(bad("object header too long"));
        }
    }
    let text = std::str::from_utf8(&buf).map_err(|_| bad("object header not utf-8"))?;
    let (kind, size) = text
        .split_once(' ')
        .ok_or_else(|| bad("object header malformed"))?;
    let size: u64 = size.parse().map_err(|_| bad("object size malformed"))?;
    if size > MAX_OBJECT_SIZE {
        return Err(bad(format!("object of {size} bytes exceeds the limit")));
    }
    Ok((kind.parse()?, size))
}

/// A uniquely named temporary file in `dir`, created exclusively.
pub(crate) fn tempfile_in(dir: &std::path::Path) -> std::io::Result<(PathBuf, fs::File)> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    fs::create_dir_all(dir)?;
    loop {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let path = dir.join(format!("tmp_obj_{}_{n}_{nanos}", std::process::id()));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(f) => return Ok((path, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
}

fn set_readonly(path: &std::path::Path) -> std::io::Result<()> {
    let mut perm = fs::metadata(path)?.permissions();
    perm.set_readonly(true);
    fs::set_permissions(path, perm)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::ObjectKind;
    use crate::testutil::{bare, git, git_raw};

    #[test]
    fn loose_write_is_readable_by_git() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("r.git");
        bare(&repo);
        let loose = Loose::new(repo.join("objects"));
        let id = loose.write(ObjectKind::Blob, b"native hello\n").unwrap();
        assert_eq!(
            git(&repo, &["cat-file", "-p", &id.to_string()]),
            "native hello"
        );
        assert_eq!(git(&repo, &["cat-file", "-t", &id.to_string()]), "blob");
        // Writing again is a no-op.
        assert_eq!(
            loose.write(ObjectKind::Blob, b"native hello\n").unwrap(),
            id
        );
        assert!(loose.contains(&id));
    }

    #[test]
    fn loose_reads_git_written_objects() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("r.git");
        bare(&repo);
        let out = git_raw(
            &repo,
            &["hash-object", "-w", "--stdin"],
            Some(b"from git\n"),
        );
        let id: ObjectId = String::from_utf8_lossy(&out.stdout).trim().parse().unwrap();
        let (kind, data) = Loose::new(repo.join("objects")).read(&id).unwrap().unwrap();
        assert_eq!(kind, ObjectKind::Blob);
        assert_eq!(data, b"from git\n");
        let missing: ObjectId = "0000000000000000000000000000000000000001".parse().unwrap();
        assert!(
            Loose::new(repo.join("objects"))
                .read(&missing)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn oversized_header_is_rejected() {
        use std::io::Write;
        let tmp = tempfile::tempdir().unwrap();
        let objects = tmp.path().join("objects");
        let id: ObjectId = "1111111111111111111111111111111111111111".parse().unwrap();
        let hex = id.to_string();
        std::fs::create_dir_all(objects.join(&hex[..2])).unwrap();
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(b"blob 1099511627776\0x").unwrap();
        std::fs::write(objects.join(&hex[..2]).join(&hex[2..]), z.finish().unwrap()).unwrap();
        assert!(Loose::new(objects).read(&id).is_err());
    }
}
