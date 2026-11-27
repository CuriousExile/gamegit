//! Regression tests for the milestone 3 review findings (hostile input, scale, integrity).

use std::io::Write;
use std::time::Instant;

use sha1::{Digest, Sha1};

use crate::ObjectId;
use crate::object::{ObjectKind, hash_object};
use crate::pack::write::{entry_header, ofs_encoding};
use crate::refs::{RefError, RefUpdate};
use crate::repo::Repository;
use crate::testutil::{git, git_raw};

const ZERO: &str = "0000000000000000000000000000000000000000";

fn zlib(data: &[u8]) -> Vec<u8> {
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    z.write_all(data).unwrap();
    z.finish().unwrap()
}

fn full(kind: ObjectKind, data: &[u8]) -> Vec<u8> {
    [
        entry_header(kind.type_code(), data.len() as u64),
        zlib(data),
    ]
    .concat()
}

fn finish_pack(entries: &[Vec<u8>]) -> Vec<u8> {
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

fn varint(mut n: u64) -> Vec<u8> {
    let mut v = Vec::new();
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            v.push(b);
            return v;
        }
        v.push(b | 0x80);
    }
}

/// Delta copying the whole base, then inserting `extra`.
fn delta_copy_all(base_len: usize, extra: &[u8]) -> Vec<u8> {
    let mut d = varint(base_len as u64);
    d.extend(varint((base_len + extra.len()) as u64));
    let mut off = 0usize;
    while off < base_len {
        let n = (base_len - off).min(0xffff00);
        d.push(0x80 | 0x0f | 0x70);
        d.extend_from_slice(&(off as u32).to_le_bytes());
        d.extend_from_slice(&(n as u32).to_le_bytes()[..3]);
        off += n;
    }
    for ch in extra.chunks(127) {
        d.push(ch.len() as u8);
        d.extend_from_slice(ch);
    }
    d
}

fn tree_bytes(entries: &[(&str, &str, ObjectId)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (mode, name, id) in entries {
        out.extend_from_slice(format!("{mode} {name}\0").as_bytes());
        out.extend_from_slice(&id.0);
    }
    out
}

fn commit_bytes(tree: ObjectId, parent: Option<ObjectId>, msg: &str) -> Vec<u8> {
    let mut s = format!("tree {tree}\n");
    if let Some(p) = parent {
        s += &format!("parent {p}\n");
    }
    s += "author A <a@x> 1700000000 +0000\ncommitter A <a@x> 1700000000 +0000\n\n";
    s += msg;
    s.into_bytes()
}

fn push(
    repo: &Repository,
    cmds: &[String],
    pack: &[u8],
    flush: bool,
) -> (String, Result<Vec<RefUpdate>, crate::GitError>) {
    let mut req = Vec::new();
    for (i, c) in cmds.iter().enumerate() {
        if i == 0 {
            crate::pktline::write_data(&mut req, format!("{c}\0report-status atomic\n").as_bytes())
                .unwrap();
        } else {
            crate::pktline::write_line(&mut req, c).unwrap();
        }
    }
    if flush {
        req.extend_from_slice(b"0000");
        req.extend_from_slice(pack);
    }
    let mut out = Vec::new();
    let r = crate::receive_pack::serve_receive(repo, &mut &req[..], &mut out);
    (String::from_utf8_lossy(&out).to_string(), r)
}

fn pack_dir_files(repo: &Repository) -> Vec<String> {
    std::fs::read_dir(repo.path.join("objects/pack"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect()
}

#[test]
fn rejected_push_leaves_no_objects_and_retry_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = Repository::init_bare(&tmp.path().join("r.git"), "main").unwrap();
    let missing_tree: ObjectId = "4b825dc642cb6eb9a060e54bf8d69288fbee4904".parse().unwrap();
    let c = commit_bytes(missing_tree, None, "dangling\n");
    let cid = hash_object(ObjectKind::Commit, &c);
    let (out, _) = push(
        &repo,
        &[format!("{ZERO} {cid} refs/heads/evil")],
        &finish_pack(&[full(ObjectKind::Commit, &c)]),
        true,
    );
    assert!(
        out.contains("ng refs/heads/evil missing necessary objects"),
        "{out}"
    );
    assert!(
        pack_dir_files(&repo).is_empty(),
        "rejected pack must not stay: {:?}",
        pack_dir_files(&repo)
    );
    assert!(!repo.odb.contains(&cid));
    let (out, _) = push(
        &Repository::open(&repo.path).unwrap(),
        &[format!("{ZERO} {cid} refs/heads/evil")],
        &finish_pack(&[]),
        true,
    );
    assert!(out.contains("ng refs/heads/evil"), "{out}");
    assert_eq!(repo.refs.read("refs/heads/evil").unwrap(), None);
    // No quarantine directories are left behind either.
    let leftovers: Vec<_> = std::fs::read_dir(repo.path.join("objects"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with("incoming"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[test]
fn truncated_command_list_applies_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let w = tmp.path().join("w");
    std::fs::create_dir(&w).unwrap();
    git(&w, &["init", "-q"]);
    git(&w, &["commit", "-q", "--allow-empty", "-m", "x"]);
    let tip = git(&w, &["rev-parse", "HEAD"]);
    let repo = Repository::open(&w.join(".git")).unwrap();
    let (_, r) = push(
        &repo,
        &[
            format!("{ZERO} {tip} refs/heads/a"),
            format!("{ZERO} {tip} refs/heads/b"),
        ],
        b"",
        false,
    );
    assert!(r.is_err());
    assert_eq!(repo.refs.read("refs/heads/a").unwrap(), None);
}

#[test]
fn long_delta_chain_indexes_in_linear_time() {
    // A base above the base cache limit and an 80-deep OFS chain: each delta must be applied once.
    let tmp = tempfile::tempdir().unwrap();
    let repo = Repository::init_bare(&tmp.path().join("r.git"), "main").unwrap();
    let size = 17 << 20;
    let base: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
    let mut entries = vec![full(ObjectKind::Blob, &base)];
    let mut offsets = vec![12u64];
    let mut pos = 12 + entries[0].len() as u64;
    let mut len = size;
    for i in 0..80 {
        let extra = format!("{i}");
        let d = delta_copy_all(len, extra.as_bytes());
        len += extra.len();
        let mut e = entry_header(6, d.len() as u64);
        e.extend(ofs_encoding(pos - offsets[i]));
        e.extend(zlib(&d));
        offsets.push(pos);
        pos += e.len() as u64;
        entries.push(e);
    }
    let pack = finish_pack(&entries);
    crate::index_pack::DELTAS_APPLIED.with(|c| c.set(0));
    crate::index_pack::index_pack(&repo, &mut &pack[..])
        .unwrap()
        .unwrap();
    let applied = crate::index_pack::DELTAS_APPLIED.with(|c| c.get());
    assert_eq!(applied, 80, "each delta is applied exactly once");
}

fn deep_tree(repo: &Repository, depth: usize, leaf: &[u8]) -> ObjectId {
    let blob = repo.odb.write_loose(ObjectKind::Blob, leaf).unwrap();
    let mut tid = repo
        .odb
        .write_loose(ObjectKind::Tree, &tree_bytes(&[("100644", "f", blob)]))
        .unwrap();
    for _ in 0..depth {
        tid = repo
            .odb
            .write_loose(ObjectKind::Tree, &tree_bytes(&[("40000", "d", tid)]))
            .unwrap();
    }
    tid
}

#[test]
fn deep_trees_are_errors_not_crashes() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("r.git");
    let repo = Repository::init_bare(&path, "main").unwrap();
    let a = deep_tree(&repo, 600, b"one\n");
    let b = deep_tree(&repo, 600, b"two\n");
    let c = deep_tree(&repo, 600, b"three\n");
    // tokio's blocking threads have 2 MiB stacks.
    let h = std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(move || {
            let repo = Repository::open(&path).unwrap();
            let d = crate::diff::diff_trees(&repo, Some(a), b, true).is_err();
            let m = crate::merge::merge_trees(&repo, Some(a), b, c).is_err();
            (d, m)
        })
        .unwrap();
    assert_eq!(h.join().expect("no stack overflow"), (true, true));
}

#[test]
fn directory_file_ref_conflicts_are_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let w = tmp.path().join("w");
    std::fs::create_dir(&w).unwrap();
    git(&w, &["init", "-q"]);
    git(&w, &["commit", "-q", "--allow-empty", "-m", "x"]);
    let tip: ObjectId = git(&w, &["rev-parse", "HEAD"]).parse().unwrap();
    git(&w, &["branch", "a/b"]);
    git(&w, &["branch", "loose"]);
    git(&w, &["pack-refs", "--all"]);
    git(&w, &["branch", "other"]);
    let repo = Repository::open(&w.join(".git")).unwrap();
    let up = |name: &str| RefUpdate {
        name: name.into(),
        old: None,
        new: Some(tip),
    };
    assert_eq!(
        repo.refs.transaction(&[up("refs/heads/a")], false),
        vec![Err(RefError::NameConflict)],
        "packed a/b blocks a"
    );
    assert_eq!(
        repo.refs.transaction(&[up("refs/heads/other/x")], false),
        vec![Err(RefError::NameConflict)],
        "loose other blocks other/x"
    );
    assert_eq!(
        repo.refs
            .transaction(&[up("refs/heads/n"), up("refs/heads/n/m")], false)[1],
        Err(RefError::NameConflict),
        "within one transaction"
    );
    // Deleting a/b in the same transaction frees the name.
    let res = repo.refs.transaction(
        &[
            RefUpdate {
                name: "refs/heads/a/b".into(),
                old: Some(tip),
                new: None,
            },
            up("refs/heads/a"),
        ],
        false,
    );
    assert_eq!(res, vec![Ok(()), Ok(())]);
    let clone = tmp.path().join("c");
    let out = git_raw(
        tmp.path(),
        &[
            "clone",
            "-q",
            w.join(".git").to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
        None,
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Linear history of `n` commits via fast-import (fast to build).
fn long_history(dir: &std::path::Path, n: usize) -> Vec<ObjectId> {
    std::fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q", "--bare"]);
    let mut script = String::new();
    for i in 0..n {
        let content = format!(
            "{}revision {i}\n",
            "a line of a configuration file that rarely changes\n".repeat(40)
        );
        script.push_str(&format!("commit refs/heads/main\nmark :{}\ncommitter T <t@x> {} +0000\ndata 2\nc\nM 100644 inline f.txt\ndata {}\n{content}\n", i + 1, 1_700_000_000 + i, content.len()));
    }
    let out = git_raw(dir, &["fast-import", "--quiet"], Some(script.as_bytes()));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    git(dir, &["rev-list", "--reverse", "main"])
        .lines()
        .map(|l| l.parse().unwrap())
        .collect()
}

#[test]
fn history_walks_scale_with_the_change_not_the_history() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("r.git");
    let ids = long_history(&path, 20_000);
    let repo = Repository::open(&path).unwrap();
    let tip = *ids.last().unwrap();
    let back = ids[ids.len() - 11];
    let t = Instant::now();
    assert_eq!(
        crate::diff::merge_base(&repo, tip, back).unwrap(),
        Some(back)
    );
    assert!(
        t.elapsed().as_millis() < 500,
        "merge_base took {:?}",
        t.elapsed()
    );
    let t = Instant::now();
    let walk = crate::walk::objects_to_send(
        &repo.odb,
        &[tip],
        &[ids[ids.len() - 2]],
        &Default::default(),
    )
    .unwrap();
    assert_eq!(
        walk.objects
            .iter()
            .filter(|(_, k)| *k == ObjectKind::Commit)
            .count(),
        1
    );
    assert!(
        t.elapsed().as_millis() < 500,
        "incremental walk took {:?}",
        t.elapsed()
    );
}

#[test]
fn pack_generation_indexes_each_base_once() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("r.git");
    let ids = long_history(&path, 3_000);
    git(&path, &["repack", "-q", "-a", "-d"]);
    let repo = Repository::open(&path).unwrap();
    let walk =
        crate::walk::objects_to_send(&repo.odb, &[*ids.last().unwrap()], &[], &Default::default())
            .unwrap();
    crate::pack::delta::INDEX_BUILDS.with(|c| c.set(0));
    let mut out = Vec::new();
    crate::pack::write::write_objects(&repo, &walk.objects, &walk.name_hashes, &mut out, true)
        .unwrap();
    let builds = crate::pack::delta::INDEX_BUILDS.with(|c| c.get());
    // One index per object that served as a delta base, not one per (object, window slot) pair.
    assert!(
        builds <= walk.objects.len(),
        "{builds} index builds for {} objects",
        walk.objects.len()
    );
}

#[test]
fn commit_signatures_are_sanitised() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("r.git");
    let repo = Repository::init_bare(&path, "main").unwrap();
    let tree = repo.odb.write_loose(ObjectKind::Tree, b"").unwrap();
    let evil = crate::merge::Signature {
        name: "Eve <eve@x> 1 +0000\nX".into(),
        email: "e<v>e@x\n".into(),
        time: 1,
        offset_minutes: 0,
    };
    let id = crate::merge::commit_tree(&repo, tree, &[], &evil, &evil, "m\n").unwrap();
    repo.refs.transaction(
        &[RefUpdate {
            name: "refs/heads/main".into(),
            old: None,
            new: Some(id),
        }],
        false,
    );
    git(&path, &["fsck", "--strict"]);
    let (_, data) = repo.odb.read(&id).unwrap().unwrap();
    let text = String::from_utf8_lossy(&data);
    assert!(
        text.contains("author Eve eve@x 1 +0000X <eve@x> 1 +0000"),
        "{text}"
    );
}
