//! upload-pack: serving fetches and clones (protocol v2, and v0 with multi_ack_detailed).

use std::collections::BTreeSet;
use std::io::{Read, Write};

use crate::object::{ObjectKind, bad, parse_tag};
use crate::pack::write::PackWriter;
use crate::pktline::{Pkt, SideBand, read_pkt, write_data, write_delim, write_flush, write_line};
use crate::repo::Repository;
use crate::walk::{ShallowSpec, WalkResult, objects_to_send};
use crate::{GitError, ObjectId};

pub const AGENT: &str = concat!("gamegit/", env!("CARGO_PKG_VERSION"));
const ZERO: &str = "0000000000000000000000000000000000000000";

/// An advertised ref with its peeled value for annotated tags.
pub(crate) struct Advert {
    pub name: String,
    pub oid: ObjectId,
    pub peeled: Option<ObjectId>,
}

/// Follows annotated tags to the object they finally point at.
pub(crate) fn peel(repo: &Repository, oid: ObjectId) -> Result<Option<ObjectId>, GitError> {
    let mut cur = oid;
    let mut peeled = false;
    for _ in 0..64 {
        match repo.odb.read(&cur)? {
            Some((ObjectKind::Tag, data)) => {
                cur = parse_tag(&data)?.object;
                peeled = true;
            }
            _ => return Ok(peeled.then_some(cur)),
        }
    }
    Err(bad("tag chain too long"))
}

/// HEAD (when it resolves) followed by every ref.
pub(crate) fn adverts(repo: &Repository) -> Result<(Option<String>, Vec<Advert>), GitError> {
    let target = repo.refs.head_target()?;
    let mut out = Vec::new();
    if let Some(t) = &target
        && let Some(oid) = repo.refs.read(t)?
    {
        out.push(Advert {
            name: "HEAD".into(),
            oid,
            peeled: None,
        });
    }
    for r in repo.refs.list()? {
        let peeled = if r.name.starts_with("refs/tags/") {
            peel(repo, r.oid)?
        } else {
            None
        };
        out.push(Advert {
            name: r.name,
            oid: r.oid,
            peeled,
        });
    }
    Ok((target, out))
}

pub fn advertise_upload(
    repo: &Repository,
    protocol: Option<&str>,
    out: &mut impl Write,
) -> Result<(), GitError> {
    if protocol.is_some_and(|p| p.contains("version=2")) {
        for l in [
            "version 2",
            &format!("agent={AGENT}"),
            "ls-refs=unborn",
            "fetch=shallow",
            "server-option",
            "object-format=sha1",
        ] {
            write_line(out, l)?;
        }
        write_flush(out)?;
        return Ok(());
    }
    let (target, refs) = adverts(repo)?;
    let mut caps = format!(
        "multi_ack_detailed no-done side-band-64k side-band ofs-delta shallow no-progress include-tag object-format=sha1 agent={AGENT}"
    );
    if let Some(t) = &target
        && refs.first().is_some_and(|r| r.name == "HEAD")
    {
        caps = format!("{caps} symref=HEAD:{t}");
    }
    if refs.is_empty() {
        write_data(
            out,
            format!("{ZERO} capabilities^{{}}\0{caps}\n").as_bytes(),
        )?;
    }
    for (i, r) in refs.iter().enumerate() {
        if i == 0 {
            write_data(out, format!("{} {}\0{caps}\n", r.oid, r.name).as_bytes())?;
        } else {
            write_line(out, &format!("{} {}", r.oid, r.name))?;
        }
        if let Some(p) = r.peeled {
            write_line(out, &format!("{p} {}^{{}}", r.name))?;
        }
    }
    write_flush(out)?;
    Ok(())
}

fn parse_oid(s: &[u8]) -> Result<ObjectId, GitError> {
    std::str::from_utf8(s)
        .ok()
        .and_then(|s| s.get(..40))
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| bad("bad object id"))
}

/// Tips a client may ask for: every ref value and peeled tag target.
fn allowed_wants(repo: &Repository) -> Result<BTreeSet<ObjectId>, GitError> {
    let (_, refs) = adverts(repo)?;
    Ok(refs
        .iter()
        .flat_map(|r| [Some(r.oid), r.peeled])
        .flatten()
        .collect())
}

fn check_wants(
    repo: &Repository,
    wants: &[ObjectId],
    out: &mut impl Write,
) -> Result<(), GitError> {
    let ok = allowed_wants(repo)?;
    if let Some(w) = wants.iter().find(|w| !ok.contains(w)) {
        let msg = format!("upload-pack: not our ref {w}");
        write_line(out, &format!("ERR {msg}"))?;
        return Err(bad(msg));
    }
    Ok(())
}

/// Annotated tags whose targets are being sent (`include-tag`).
fn tags_for(repo: &Repository, walk: &mut WalkResult) -> Result<(), GitError> {
    let sent: BTreeSet<ObjectId> = walk.objects.iter().map(|(o, _)| *o).collect();
    let mut add = Vec::new();
    for r in repo.refs.list()? {
        if !r.name.starts_with("refs/tags/") || sent.contains(&r.oid) {
            continue;
        }
        if let Some(target) = peel(repo, r.oid)?
            && sent.contains(&target)
        {
            let mut cur = r.oid;
            while let Some((ObjectKind::Tag, data)) = repo.odb.read(&cur)? {
                if !sent.contains(&cur) && !add.contains(&cur) {
                    add.push(cur);
                }
                cur = parse_tag(&data)?.object;
            }
        }
    }
    for t in add {
        walk.objects.push((t, ObjectKind::Tag));
    }
    Ok(())
}

/// Writes the pack for `walk` to `out`.
pub(crate) fn write_pack(
    repo: &Repository,
    walk: &WalkResult,
    out: &mut impl Write,
) -> Result<(), GitError> {
    let mut pw = PackWriter::new(out, walk.objects.len() as u32)?;
    for (id, _) in &walk.objects {
        let (kind, data) = repo
            .odb
            .read(id)?
            .ok_or_else(|| bad(format!("missing object {id}")))?;
        pw.add(kind, &data)?;
    }
    pw.finish()?;
    Ok(())
}

/// Commits among `haves` that this repository has.
fn common(repo: &Repository, haves: &[ObjectId]) -> Vec<ObjectId> {
    haves
        .iter()
        .copied()
        .filter(|h| repo.odb.contains(h))
        .collect()
}

pub fn serve_upload(
    repo: &Repository,
    protocol: Option<&str>,
    input: &mut impl Read,
    out: &mut impl Write,
) -> Result<(), GitError> {
    if protocol.is_some_and(|p| p.contains("version=2")) {
        serve_v2(repo, input, out)
    } else {
        serve_v0(repo, input, out)
    }
}

fn serve_v2(
    repo: &Repository,
    input: &mut impl Read,
    out: &mut impl Write,
) -> Result<(), GitError> {
    loop {
        let mut command = None;
        let mut args: Vec<Vec<u8>> = Vec::new();
        let mut in_args = false;
        loop {
            match read_pkt(input)? {
                None if command.is_none() => return Ok(()),
                None => return Err(bad("request ended early")),
                Some(Pkt::Flush) => break,
                Some(Pkt::Delim) => in_args = true,
                Some(p @ Pkt::Data(_)) => {
                    let line = p.line().unwrap_or_default().to_vec();
                    if in_args {
                        args.push(line);
                    } else if let Some(c) = line.strip_prefix(b"command=") {
                        command = Some(String::from_utf8_lossy(c).to_string());
                    }
                }
                Some(Pkt::ResponseEnd) => {}
            }
        }
        match command.as_deref() {
            Some("ls-refs") => ls_refs(repo, &args, out)?,
            Some("fetch") => fetch_v2(repo, &args, out)?,
            None => return Ok(()),
            Some(other) => {
                write_line(out, &format!("ERR unknown command {other}"))?;
                return Err(bad(format!("unknown command {other}")));
            }
        }
    }
}

fn ls_refs(repo: &Repository, args: &[Vec<u8>], out: &mut impl Write) -> Result<(), GitError> {
    let has = |a: &str| args.iter().any(|x| x == a.as_bytes());
    let prefixes: Vec<String> = args
        .iter()
        .filter_map(|a| a.strip_prefix(b"ref-prefix "))
        .map(|p| String::from_utf8_lossy(p).to_string())
        .collect();
    let (target, refs) = adverts(repo)?;
    let wanted =
        |name: &str| prefixes.is_empty() || prefixes.iter().any(|p| name.starts_with(p.as_str()));
    let mut head_listed = false;
    for r in &refs {
        if !wanted(&r.name) {
            continue;
        }
        let mut line = format!("{} {}", r.oid, r.name);
        if r.name == "HEAD" {
            head_listed = true;
            if has("symrefs")
                && let Some(t) = &target
            {
                line.push_str(&format!(" symref-target:{t}"));
            }
        }
        if has("peel")
            && let Some(p) = r.peeled
        {
            line.push_str(&format!(" peeled:{p}"));
        }
        write_line(out, &line)?;
    }
    if !head_listed
        && has("unborn")
        && wanted("HEAD")
        && let Some(t) = &target
    {
        write_line(out, &format!("unborn HEAD symref-target:{t}"))?;
    }
    write_flush(out)?;
    Ok(())
}

fn fetch_v2(repo: &Repository, args: &[Vec<u8>], out: &mut impl Write) -> Result<(), GitError> {
    let mut wants = Vec::new();
    let mut haves = Vec::new();
    let mut done = false;
    let mut progress = true;
    let mut include_tag = false;
    let mut spec = ShallowSpec::default();
    for a in args {
        if let Some(w) = a.strip_prefix(b"want ") {
            wants.push(parse_oid(w)?);
        } else if let Some(h) = a.strip_prefix(b"have ") {
            haves.push(parse_oid(h)?);
        } else if let Some(s) = a.strip_prefix(b"shallow ") {
            spec.client_shallow.push(parse_oid(s)?);
        } else if let Some(d) = a.strip_prefix(b"deepen ") {
            let n: u32 = std::str::from_utf8(d)
                .ok()
                .and_then(|d| d.parse().ok())
                .filter(|&n| n > 0)
                .ok_or_else(|| bad("bad deepen"))?;
            spec.depth = Some(n);
        } else if a == b"done" {
            done = true;
        } else if a == b"no-progress" {
            progress = false;
        } else if a == b"include-tag" {
            include_tag = true;
        } else if a.starts_with(b"deepen-")
            || a.starts_with(b"filter")
            || a.starts_with(b"want-ref")
        {
            let msg = format!("unsupported argument {}", String::from_utf8_lossy(a));
            write_line(out, &format!("ERR {msg}"))?;
            return Err(bad(msg));
        }
    }
    check_wants(repo, &wants, out)?;
    let common = common(repo, &haves);
    if !done {
        write_line(out, "acknowledgments")?;
        if common.is_empty() {
            write_line(out, "NAK")?;
        }
        for c in &common {
            write_line(out, &format!("ACK {c}"))?;
        }
        if common.is_empty() {
            // Not ready: the client sends more haves (or done) in its next request.
            write_flush(out)?;
            return Ok(());
        }
        write_line(out, "ready")?;
        write_delim(out)?;
    }
    let mut walk = objects_to_send(&repo.odb, &wants, &common, &spec)?;
    if spec.depth.is_some() || !spec.client_shallow.is_empty() {
        write_line(out, "shallow-info")?;
        for s in &walk.new_shallow {
            write_line(out, &format!("shallow {s}"))?;
        }
        for s in &walk.new_unshallow {
            write_line(out, &format!("unshallow {s}"))?;
        }
        write_delim(out)?;
    }
    if include_tag {
        tags_for(repo, &mut walk)?;
    }
    write_line(out, "packfile")?;
    let mut sb = SideBand::new(&mut *out);
    if progress {
        sb.progress(&format!(
            "Enumerating objects: {}, done.\n",
            walk.objects.len()
        ))?;
    }
    write_pack(repo, &walk, &mut sb)?;
    write_flush(out)?;
    Ok(())
}

fn serve_v0(
    repo: &Repository,
    input: &mut impl Read,
    out: &mut impl Write,
) -> Result<(), GitError> {
    let mut wants = Vec::new();
    let mut caps: Vec<String> = Vec::new();
    let mut spec = ShallowSpec::default();
    // Want section.
    loop {
        match read_pkt(input)? {
            None => return Ok(()),
            Some(Pkt::Flush) => break,
            Some(p @ Pkt::Data(_)) => {
                let line = p.line().unwrap_or_default();
                if let Some(rest) = line.strip_prefix(b"want ") {
                    wants.push(parse_oid(rest)?);
                    if caps.is_empty() && rest.len() > 41 {
                        let tail = String::from_utf8_lossy(&rest[41..]).to_string();
                        caps = tail
                            .split(' ')
                            .filter(|c| !c.is_empty())
                            .map(str::to_string)
                            .collect();
                    }
                } else if let Some(s) = line.strip_prefix(b"shallow ") {
                    spec.client_shallow.push(parse_oid(s)?);
                } else if let Some(d) = line.strip_prefix(b"deepen ") {
                    let n: u32 = std::str::from_utf8(d)
                        .ok()
                        .and_then(|d| d.parse().ok())
                        .filter(|&n| n > 0)
                        .ok_or_else(|| bad("bad deepen"))?;
                    spec.depth = Some(n);
                }
            }
            Some(_) => {}
        }
    }
    if wants.is_empty() {
        return Ok(());
    }
    check_wants(repo, &wants, out)?;
    let cap = |c: &str| caps.iter().any(|x| x == c);
    if spec.depth.is_some() {
        let boundary = objects_to_send(&repo.odb, &wants, &[], &spec)?;
        for s in &boundary.new_shallow {
            write_line(out, &format!("shallow {s}"))?;
        }
        for s in &boundary.new_unshallow {
            write_line(out, &format!("unshallow {s}"))?;
        }
        write_flush(out)?;
    }
    // Negotiation (multi_ack_detailed, no-done), as git's upload-pack does it.
    let detailed = cap("multi_ack_detailed");
    let no_done = cap("no-done");
    let mut common_all: Vec<ObjectId> = Vec::new();
    let mut last: Option<ObjectId> = None;
    let (mut got_common, mut got_other) = (false, false);
    loop {
        match read_pkt(input)? {
            None => return Ok(()),
            Some(Pkt::Flush) => {
                let mut ready = false;
                if detailed && got_common && !got_other {
                    ready = true;
                    write_line(out, &format!("ACK {} ready", last.expect("common")))?;
                }
                write_line(out, "NAK")?;
                if no_done && ready {
                    write_line(out, &format!("ACK {}", last.expect("common")))?;
                    break;
                }
                // Stateless: the client sends a new request with more haves.
                return Ok(());
            }
            Some(p @ Pkt::Data(_)) => {
                let line = p.line().unwrap_or_default().to_vec();
                if let Some(h) = line.strip_prefix(b"have ") {
                    let h = parse_oid(h)?;
                    if repo.odb.contains(&h) {
                        got_common = true;
                        last = Some(h);
                        common_all.push(h);
                        if detailed {
                            write_line(out, &format!("ACK {h} common"))?;
                        }
                    } else {
                        got_other = true;
                    }
                } else if line == b"done" {
                    match last {
                        Some(l) => write_line(out, &format!("ACK {l}"))?,
                        None => write_line(out, "NAK")?,
                    }
                    break;
                }
            }
            Some(_) => {}
        }
    }
    let mut walk = objects_to_send(&repo.odb, &wants, &common_all, &spec)?;
    if cap("include-tag") {
        tags_for(repo, &mut walk)?;
    }
    if cap("side-band-64k") || cap("side-band") {
        let mut sb = SideBand::new(&mut *out);
        if !cap("no-progress") {
            sb.progress(&format!(
                "Enumerating objects: {}, done.\n",
                walk.objects.len()
            ))?;
        }
        write_pack(repo, &walk, &mut sb)?;
        write_flush(out)?;
    } else {
        write_pack(repo, &walk, out)?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::pktline::{Pkt, read_pkt};
    use crate::testutil::{bare, git, git_raw};

    pub(crate) fn req(lines: &[&str]) -> Vec<u8> {
        let mut out = Vec::new();
        for l in lines {
            match *l {
                "0000" => out.extend_from_slice(b"0000"),
                "0001" => out.extend_from_slice(b"0001"),
                l => crate::pktline::write_line(&mut out, l).unwrap(),
            }
        }
        out
    }

    /// Text lines and side-band pack bytes of a response.
    pub(crate) fn parse(resp: &[u8]) -> (Vec<String>, Vec<u8>) {
        let mut r = resp;
        let mut lines = Vec::new();
        let mut pack = Vec::new();
        let mut in_pack = false;
        while let Some(p) = read_pkt(&mut r).unwrap() {
            match p {
                Pkt::Data(d) if in_pack => {
                    if d[0] == 1 {
                        pack.extend_from_slice(&d[1..]);
                    } else if d[0] == 3 {
                        lines.push(format!("ERR {}", String::from_utf8_lossy(&d[1..])));
                    }
                }
                Pkt::Data(d) => {
                    let s = String::from_utf8_lossy(&d).trim_end().to_string();
                    if s == "packfile" {
                        in_pack = true;
                    }
                    lines.push(s);
                }
                Pkt::Delim => lines.push("0001".into()),
                Pkt::Flush => lines.push("0000".into()),
                Pkt::ResponseEnd => lines.push("0002".into()),
            }
        }
        (lines, pack)
    }

    pub(crate) struct Fixture {
        pub tmp: tempfile::TempDir,
        pub repo: Repository,
        pub c1: String,
        pub c2: String,
    }

    pub(crate) fn fixture() -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let w = tmp.path().join("w");
        std::fs::create_dir(&w).unwrap();
        git(&w, &["init", "-q"]);
        std::fs::write(w.join("a.txt"), "one\n").unwrap();
        git(&w, &["add", "."]);
        git(&w, &["commit", "-q", "-m", "one"]);
        let c1 = git(&w, &["rev-parse", "HEAD"]);
        git(&w, &["tag", "-a", "v1", "-m", "first"]);
        std::fs::create_dir(w.join("sub")).unwrap();
        std::fs::write(w.join("sub/b.txt"), "two\n").unwrap();
        git(&w, &["add", "."]);
        git(&w, &["commit", "-q", "-m", "two"]);
        let c2 = git(&w, &["rev-parse", "HEAD"]);
        let repo = Repository::open(&w.join(".git")).unwrap();
        Fixture { tmp, repo, c1, c2 }
    }

    fn run(f: &Fixture, protocol: Option<&str>, request: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        serve_upload(&f.repo, protocol, &mut &request[..], &mut out).unwrap();
        out
    }

    fn index_into_fresh(f: &Fixture, pack: &[u8]) -> std::path::PathBuf {
        let target = f.tmp.path().join(format!("t{}.git", pack.len()));
        bare(&target);
        let res = git_raw(&target, &["index-pack", "--stdin"], Some(pack));
        assert!(
            res.status.success(),
            "{}",
            String::from_utf8_lossy(&res.stderr)
        );
        target
    }

    #[test]
    fn v2_advertisement() {
        let f = fixture();
        let mut out = Vec::new();
        advertise_upload(&f.repo, Some("version=2"), &mut out).unwrap();
        let (lines, _) = parse(&out);
        assert_eq!(lines[0], "version 2");
        assert!(lines.contains(&"ls-refs=unborn".to_string()));
        assert!(lines.contains(&"fetch=shallow".to_string()));
        assert_eq!(lines.last().unwrap(), "0000");
        let mut v0 = Vec::new();
        advertise_upload(&f.repo, None, &mut v0).unwrap();
        let (lines, _) = parse(&v0);
        assert!(
            lines[0].starts_with(&format!("{} HEAD\0", f.c2)),
            "{:?}",
            lines[0]
        );
        assert!(
            lines[0].contains("multi_ack_detailed")
                && lines[0].contains("symref=HEAD:refs/heads/main")
        );
        assert!(
            lines
                .iter()
                .any(|l| l == &format!("{} refs/tags/v1^{{}}", f.c1))
        );
    }

    #[test]
    fn v2_ls_refs_lists_symref_and_peeled_tags() {
        let f = fixture();
        let out = run(
            &f,
            Some("version=2"),
            &req(&[
                "command=ls-refs",
                "object-format=sha1",
                "0001",
                "symrefs",
                "peel",
                "unborn",
                "0000",
            ]),
        );
        let (lines, _) = parse(&out);
        assert_eq!(
            lines[0],
            format!("{} HEAD symref-target:refs/heads/main", f.c2)
        );
        assert!(lines.contains(&format!("{} refs/heads/main", f.c2)));
        assert!(
            lines
                .iter()
                .any(|l| l.ends_with(&format!("refs/tags/v1 peeled:{}", f.c1))),
            "{lines:?}"
        );
        let out = run(
            &f,
            Some("version=2"),
            &req(&["command=ls-refs", "0001", "ref-prefix refs/tags/", "0000"]),
        );
        let (lines, _) = parse(&out);
        assert_eq!(lines.len(), 2, "{lines:?}");
    }

    #[test]
    fn v2_fetch_full_clone_pack_is_valid() {
        let f = fixture();
        let out = run(
            &f,
            Some("version=2"),
            &req(&[
                "command=fetch",
                "0001",
                "ofs-delta",
                &format!("want {}", f.c2),
                "done",
                "0000",
            ]),
        );
        let (lines, pack) = parse(&out);
        assert_eq!(lines[0], "packfile", "{lines:?}");
        let target = index_into_fresh(&f, &pack);
        let w = f.tmp.path().join("w");
        for l in git(&w, &["rev-list", "--objects", &f.c2]).lines() {
            git(&target, &["cat-file", "-e", &l[..40]]);
        }
    }

    #[test]
    fn v2_fetch_incremental_sends_only_new_objects() {
        let f = fixture();
        let out = run(
            &f,
            Some("version=2"),
            &req(&[
                "command=fetch",
                "0001",
                &format!("want {}", f.c2),
                &format!("have {}", f.c1),
                "done",
                "0000",
            ]),
        );
        let (_, pack) = parse(&out);
        let count = u32::from_be_bytes(pack[8..12].try_into().unwrap());
        let w = f.tmp.path().join("w");
        let expected = git(&w, &["rev-list", "--objects", &f.c2, &format!("^{}", f.c1)])
            .lines()
            .count();
        assert_eq!(count as usize, expected);
        // Negotiation without done: acknowledgments, then ready + pack.
        let out = run(
            &f,
            Some("version=2"),
            &req(&[
                "command=fetch",
                "0001",
                &format!("want {}", f.c2),
                &format!("have {}", f.c1),
                "0000",
            ]),
        );
        let (lines, pack) = parse(&out);
        assert_eq!(
            &lines[..4],
            &[
                "acknowledgments".to_string(),
                format!("ACK {}", f.c1),
                "ready".into(),
                "0001".into()
            ],
            "{lines:?}"
        );
        assert!(!pack.is_empty());
        // Unknown haves only: NAK and the response ends.
        let unknown = "1234567890123456789012345678901234567890";
        let out = run(
            &f,
            Some("version=2"),
            &req(&[
                "command=fetch",
                "0001",
                &format!("want {}", f.c2),
                &format!("have {unknown}"),
                "0000",
            ]),
        );
        let (lines, pack) = parse(&out);
        assert_eq!(lines, vec!["acknowledgments", "NAK", "0000"]);
        assert!(pack.is_empty());
    }

    #[test]
    fn v2_fetch_shallow() {
        let f = fixture();
        let out = run(
            &f,
            Some("version=2"),
            &req(&[
                "command=fetch",
                "0001",
                &format!("want {}", f.c2),
                "deepen 1",
                "done",
                "0000",
            ]),
        );
        let (lines, _) = parse(&out);
        assert_eq!(
            &lines[..3],
            &[
                "shallow-info".to_string(),
                format!("shallow {}", f.c2),
                "0001".into()
            ],
            "{lines:?}"
        );
    }

    #[test]
    fn v0_negotiation_acks_common_and_sends_pack() {
        let f = fixture();
        let unknown = "1234567890123456789012345678901234567890";
        let want = format!(
            "want {} multi_ack_detailed no-done side-band-64k ofs-delta agent=git/2",
            f.c2
        );
        // Mixed batch: not ready yet.
        let out = run(
            &f,
            None,
            &req(&[
                &want,
                "0000",
                &format!("have {}", f.c1),
                &format!("have {unknown}"),
                "0000",
            ]),
        );
        let (lines, _) = parse(&out);
        assert_eq!(lines, vec![format!("ACK {} common", f.c1), "NAK".into()]);
        // All-common batch: ready, then the pack without waiting for done.
        let out = run(
            &f,
            None,
            &req(&[&want, "0000", &format!("have {}", f.c1), "0000"]),
        );
        let (lines, _) = parse_v0(&out);
        assert_eq!(
            lines,
            vec![
                format!("ACK {} common", f.c1),
                format!("ACK {} ready", f.c1),
                "NAK".into(),
                format!("ACK {}", f.c1)
            ]
        );
        // Clone: no haves, done.
        let out = run(&f, None, &req(&[&want, "0000", "done"]));
        let (lines, pack) = parse_v0(&out);
        assert_eq!(lines, vec!["NAK".to_string()]);
        index_into_fresh(&f, &pack);
    }

    /// v0: ACK/NAK lines, then side-band packets.
    fn parse_v0(resp: &[u8]) -> (Vec<String>, Vec<u8>) {
        let mut r = resp;
        let mut lines = Vec::new();
        let mut pack = Vec::new();
        while let Some(p) = read_pkt(&mut r).unwrap() {
            if let Pkt::Data(d) = p {
                if d.starts_with(b"ACK") || d.starts_with(b"NAK") {
                    lines.push(String::from_utf8_lossy(&d).trim_end().to_string());
                } else if d[0] == 1 {
                    pack.extend_from_slice(&d[1..]);
                }
            }
        }
        (lines, pack)
    }

    #[test]
    fn unadvertised_want_is_error() {
        let f = fixture();
        let w = f.tmp.path().join("w");
        let blob = git(&w, &["rev-parse", "HEAD:a.txt"]);
        let mut out = Vec::new();
        let res = serve_upload(
            &f.repo,
            Some("version=2"),
            &mut &req(&[
                "command=fetch",
                "0001",
                &format!("want {blob}"),
                "done",
                "0000",
            ])[..],
            &mut out,
        );
        assert!(res.is_err() || String::from_utf8_lossy(&out).contains("ERR"));
        assert!(
            String::from_utf8_lossy(&out).contains("not our ref"),
            "{}",
            String::from_utf8_lossy(&out)
        );
    }
}
