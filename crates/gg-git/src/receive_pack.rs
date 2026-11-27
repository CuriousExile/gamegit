//! receive-pack: accepting pushes with report-status, atomic and delete-refs.

use std::collections::BTreeSet;
use std::io::{Read, Write};

pub use gg_backend::RefUpdate;

use crate::index_pack::index_pack_into;
use crate::object::{ObjectKind, bad, parse_commit, parse_tag, parse_tree};
use crate::pack::PackIndex;
use crate::pktline::{Pkt, SideBand, read_pkt, write_data, write_flush, write_line};
use crate::refs::check_ref_name;
use crate::repo::Repository;
use crate::upload_pack::AGENT;
use crate::{GitError, ObjectId};

const ZERO: &str = "0000000000000000000000000000000000000000";

pub fn advertise_receive(repo: &Repository, out: &mut impl Write) -> Result<(), GitError> {
    let caps = format!(
        "report-status report-status-v2 delete-refs side-band-64k quiet atomic ofs-delta object-format=sha1 agent={AGENT}"
    );
    let refs = repo.refs.list()?;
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
    }
    write_flush(out)?;
    Ok(())
}

struct Command {
    old: Option<ObjectId>,
    new: Option<ObjectId>,
    name: String,
}

fn parse_id(s: &str) -> Result<Option<ObjectId>, GitError> {
    if s == ZERO {
        return Ok(None);
    }
    s.parse()
        .map(Some)
        .map_err(|_| bad(format!("bad object id {s:?}")))
}

/// Every object reachable from `tip` exists. Only objects of this push (in
/// quarantine) are walked; anything already in the repository was accepted
/// connected before (receive-pack only ever registers verified packs). `seen`
/// is shared across a push's commands; blobs are checked by existence only.
fn connected(
    repo: &Repository,
    tip: ObjectId,
    new_objects: &BTreeSet<ObjectId>,
    seen: &mut BTreeSet<ObjectId>,
) -> Result<bool, GitError> {
    let mut stack = vec![(tip, None::<ObjectKind>)];
    while let Some((id, hint)) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        if !new_objects.contains(&id) {
            if !repo.odb.contains(&id) {
                return Ok(false);
            }
            continue;
        }
        if hint == Some(ObjectKind::Blob) {
            continue;
        }
        let Some((kind, data)) = repo.odb.read(&id)? else {
            return Ok(false);
        };
        match kind {
            ObjectKind::Commit => {
                let c = parse_commit(&data)?;
                stack.push((c.tree, Some(ObjectKind::Tree)));
                stack.extend(c.parents.into_iter().map(|p| (p, Some(ObjectKind::Commit))));
            }
            ObjectKind::Tree => {
                for e in parse_tree(&data)? {
                    if !e.is_gitlink() {
                        stack.push((
                            e.oid,
                            Some(if e.is_tree() {
                                ObjectKind::Tree
                            } else {
                                ObjectKind::Blob
                            }),
                        ));
                    }
                }
            }
            ObjectKind::Tag => stack.push((parse_tag(&data)?.object, None)),
            ObjectKind::Blob => {}
        }
    }
    Ok(true)
}

/// Removes a push's quarantine directory and forgets its pack.
struct Quarantine<'a> {
    repo: &'a Repository,
    dir: std::path::PathBuf,
}

impl Drop for Quarantine<'_> {
    fn drop(&mut self) {
        self.repo.odb.clear_quarantine();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Handles one push request; returns the ref updates that were applied.
pub fn serve_receive(
    repo: &Repository,
    input: &mut impl Read,
    out: &mut impl Write,
) -> Result<Vec<RefUpdate>, GitError> {
    let mut commands = Vec::new();
    let mut caps: Vec<String> = Vec::new();
    loop {
        match read_pkt(input)? {
            Some(Pkt::Flush) => break,
            None if commands.is_empty() => break,
            // Cut off before the end of the command list: apply nothing.
            None => return Err(bad("push request ended before its command list did")),
            Some(Pkt::Data(d)) => {
                let (line, cap_part) = match d.iter().position(|&b| b == 0) {
                    Some(nul) => (&d[..nul], Some(&d[nul + 1..])),
                    None => (&d[..], None),
                };
                if let Some(c) = cap_part {
                    caps = String::from_utf8_lossy(c)
                        .split_whitespace()
                        .map(str::to_string)
                        .collect();
                }
                let line = String::from_utf8_lossy(line).trim_end().to_string();
                if line.starts_with("shallow ") {
                    continue;
                }
                let mut parts = line.splitn(3, ' ');
                let (Some(old), Some(new), Some(name)) = (parts.next(), parts.next(), parts.next())
                else {
                    return Err(bad(format!("bad push command {line:?}")));
                };
                commands.push(Command {
                    old: parse_id(old)?,
                    new: parse_id(new)?,
                    name: name.to_string(),
                });
            }
            Some(_) => {}
        }
    }
    if commands.is_empty() {
        return Ok(Vec::new());
    }
    let cap = |c: &str| caps.iter().any(|x| x == c);

    // Incoming objects stay in quarantine until a ref update that needs them passes its checks.
    let needs_pack = commands.iter().any(|c| c.new.is_some());
    let quarantine = Quarantine {
        repo,
        dir: repo.path.join("objects").join(format!(
            "incoming-{}-{}",
            std::process::id(),
            unique()
        )),
    };
    let mut quarantined: Option<std::path::PathBuf> = None;
    let unpack: Result<BTreeSet<ObjectId>, String> = if needs_pack {
        match std::fs::create_dir_all(&quarantine.dir)
            .map_err(GitError::from)
            .and_then(|()| index_pack_into(repo, input, &quarantine.dir))
        {
            Ok(Some(pack)) => {
                let ids = PackIndex::open(&pack.with_extension("idx"))
                    .map(|idx| idx.iter().map(|(id, _, _)| id).collect::<BTreeSet<_>>());
                match (ids, repo.odb.add_quarantine(&pack)) {
                    (Ok(ids), Ok(())) => {
                        quarantined = Some(pack);
                        Ok(ids)
                    }
                    (Err(e), _) | (_, Err(e)) => Err(e.to_string()),
                }
            }
            Ok(None) => Ok(BTreeSet::new()),
            Err(e) => Err(e.to_string()),
        }
    } else {
        Ok(BTreeSet::new())
    };

    let mut status: Vec<Result<(), String>> = Vec::with_capacity(commands.len());
    let mut applied = Vec::new();
    match &unpack {
        Err(_) => {
            status = commands
                .iter()
                .map(|_| Err("unpacker error".to_string()))
                .collect()
        }
        Ok(new_objects) => {
            let mut seen = BTreeSet::new();
            for c in &commands {
                status.push(if !check_ref_name(&c.name) {
                    Err("funny refname".into())
                } else if let Some(new) = c.new {
                    if connected(repo, new, new_objects, &mut seen)? {
                        Ok(())
                    } else {
                        Err("missing necessary objects".into())
                    }
                } else {
                    Ok(())
                });
            }
            let atomic = cap("atomic");
            if atomic && status.iter().any(|s| s.is_err()) {
                for s in status.iter_mut() {
                    if s.is_ok() {
                        *s = Err("atomic push failed".into());
                    }
                }
            } else {
                let idx: Vec<usize> = (0..commands.len()).filter(|&i| status[i].is_ok()).collect();
                // Something will be applied: the pack becomes part of the repository first.
                if let (Some(pack), false) = (&quarantined, idx.is_empty())
                    && let Err(e) = register(repo, pack)
                {
                    for &i in &idx {
                        status[i] = Err(format!("cannot store objects: {e}"));
                    }
                    drop(quarantine);
                    return report(&commands, &status, &Err(e.to_string()), &caps, out)
                        .map(|()| Vec::new());
                }
                let updates: Vec<RefUpdate> = idx
                    .iter()
                    .map(|&i| RefUpdate {
                        name: commands[i].name.clone(),
                        old: commands[i].old,
                        new: commands[i].new,
                    })
                    .collect();
                for (k, res) in repo
                    .refs
                    .transaction(&updates, atomic)
                    .into_iter()
                    .enumerate()
                {
                    match res {
                        Ok(()) => applied.push(updates[k].clone()),
                        Err(e) => status[idx[k]] = Err(e.to_string()),
                    }
                }
            }
        }
    }

    report(&commands, &status, &unpack, &caps, out)?;
    drop(quarantine);
    Ok(applied)
}

/// Moves a verified pack from quarantine into `objects/pack` (pack first, then index).
fn register(repo: &Repository, pack: &std::path::Path) -> Result<(), GitError> {
    let dir = repo.path.join("objects/pack");
    let name = pack.file_name().expect("pack name");
    let target = dir.join(name);
    if !target.exists() {
        std::fs::rename(pack, &target)?;
    }
    let idx_target = target.with_extension("idx");
    if !idx_target.exists() {
        std::fs::rename(pack.with_extension("idx"), &idx_target)?;
    }
    crate::refs::sync_dir(&dir)?;
    repo.odb.reload()
}

fn unique() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Ordering::Relaxed)
}

/// report-status: `unpack …` then one `ok`/`ng` line per command.
fn report(
    commands: &[Command],
    status: &[Result<(), String>],
    unpack: &Result<BTreeSet<ObjectId>, String>,
    caps: &[String],
    out: &mut impl Write,
) -> Result<(), GitError> {
    let cap = |c: &str| caps.iter().any(|x| x == c);
    if !(cap("report-status") || cap("report-status-v2")) {
        return Ok(());
    }
    let mut report = Vec::new();
    match unpack {
        Ok(_) => write_line(&mut report, "unpack ok")?,
        Err(e) => write_line(&mut report, &format!("unpack {}", e.replace('\n', " ")))?,
    }
    for (c, s) in commands.iter().zip(status) {
        match s {
            Ok(()) => write_line(&mut report, &format!("ok {}", c.name))?,
            Err(e) => write_line(&mut report, &format!("ng {} {e}", c.name))?,
        }
    }
    write_flush(&mut report)?;
    if cap("side-band-64k") {
        let mut sb = SideBand::new(&mut *out);
        sb.write_all(&report)?;
        write_flush(out)?;
    } else {
        out.write_all(&report)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pktline::{Pkt, read_pkt};
    use crate::testutil::{git, git_raw};

    const ZERO: &str = "0000000000000000000000000000000000000000";

    struct Setup {
        _tmp: tempfile::TempDir,
        repo: Repository,
        work: std::path::PathBuf,
        c1: String,
        c2: String,
    }

    fn setup() -> Setup {
        let tmp = tempfile::tempdir().unwrap();
        let work = tmp.path().join("w");
        std::fs::create_dir(&work).unwrap();
        git(&work, &["init", "-q"]);
        std::fs::write(work.join("a"), "1").unwrap();
        git(&work, &["add", "."]);
        git(&work, &["commit", "-q", "-m", "1"]);
        let c1 = git(&work, &["rev-parse", "HEAD"]);
        std::fs::write(work.join("a"), "2").unwrap();
        git(&work, &["commit", "-qam", "2"]);
        let c2 = git(&work, &["rev-parse", "HEAD"]);
        let repo = Repository::init_bare(&tmp.path().join("r.git"), "main").unwrap();
        Setup {
            _tmp: tmp,
            repo,
            work,
            c1,
            c2,
        }
    }

    fn pack_for(s: &Setup, revs: &str) -> Vec<u8> {
        let out = git_raw(
            &s.work,
            &["pack-objects", "--revs", "--stdout"],
            Some(revs.as_bytes()),
        );
        assert!(out.status.success());
        out.stdout
    }

    fn push(
        s: &Setup,
        commands: &[String],
        caps: &str,
        pack: &[u8],
    ) -> (Vec<String>, Vec<RefUpdate>) {
        let mut req = Vec::new();
        for (i, c) in commands.iter().enumerate() {
            if i == 0 {
                crate::pktline::write_data(&mut req, format!("{c}\0{caps}\n").as_bytes()).unwrap();
            } else {
                crate::pktline::write_line(&mut req, c).unwrap();
            }
        }
        req.extend_from_slice(b"0000");
        req.extend_from_slice(pack);
        let mut out = Vec::new();
        let applied = serve_receive(&s.repo, &mut &req[..], &mut out).unwrap();
        (report_lines(&out, caps.contains("side-band-64k")), applied)
    }

    fn report_lines(out: &[u8], sideband: bool) -> Vec<String> {
        let mut r = out;
        let mut inner = Vec::new();
        let mut lines = Vec::new();
        while let Some(p) = read_pkt(&mut r).unwrap() {
            if let Pkt::Data(d) = p {
                if sideband {
                    if d[0] == 1 {
                        inner.extend_from_slice(&d[1..]);
                    }
                } else {
                    lines.push(String::from_utf8_lossy(&d).trim_end().to_string());
                }
            }
        }
        let mut r = &inner[..];
        while let Some(p) = read_pkt(&mut r).unwrap() {
            if let Pkt::Data(d) = p {
                lines.push(String::from_utf8_lossy(&d).trim_end().to_string());
            }
        }
        lines
    }

    #[test]
    fn advertisement_lists_refs_and_capabilities() {
        let s = setup();
        let mut out = Vec::new();
        advertise_receive(&s.repo, &mut out).unwrap();
        let text = String::from_utf8_lossy(&out).to_string();
        assert!(
            text.contains(&format!("{ZERO} capabilities^{{}}\0")),
            "{text}"
        );
        for cap in [
            "report-status",
            "delete-refs",
            "side-band-64k",
            "atomic",
            "ofs-delta",
        ] {
            assert!(text.contains(cap), "{cap}");
        }
    }

    #[test]
    fn push_creates_branch_and_reports_ok() {
        let s = setup();
        let pack = pack_for(&s, &format!("{}\n", s.c2));
        let (lines, applied) = push(
            &s,
            &[format!("{ZERO} {} refs/heads/main", s.c2)],
            "report-status side-band-64k agent=git/2",
            &pack,
        );
        assert_eq!(lines, vec!["unpack ok", "ok refs/heads/main"]);
        assert_eq!(applied.len(), 1);
        assert_eq!(
            s.repo
                .refs
                .read("refs/heads/main")
                .unwrap()
                .unwrap()
                .to_string(),
            s.c2
        );
        // git agrees the repository is complete.
        git(&s.repo.path, &["fsck", "--strict"]);
    }

    #[test]
    fn delete_only_push_needs_no_pack() {
        let s = setup();
        let pack = pack_for(&s, &format!("{}\n", s.c2));
        push(
            &s,
            &[
                format!("{ZERO} {} refs/heads/main", s.c2),
                format!("{ZERO} {} refs/heads/old", s.c1),
            ],
            "report-status",
            &pack,
        );
        let (lines, applied) = push(
            &s,
            &[format!("{} {ZERO} refs/heads/old", s.c1)],
            "report-status delete-refs",
            b"",
        );
        assert_eq!(lines, vec!["unpack ok", "ok refs/heads/old"]);
        assert!(applied[0].new.is_none());
        assert_eq!(s.repo.refs.read("refs/heads/old").unwrap(), None);
    }

    #[test]
    fn atomic_push_failure_changes_nothing() {
        let s = setup();
        let pack = pack_for(&s, &format!("{}\n", s.c2));
        push(
            &s,
            &[format!("{ZERO} {} refs/heads/main", s.c1)],
            "report-status",
            &pack,
        );
        let (lines, applied) = push(
            &s,
            &[
                format!("{ZERO} {} refs/heads/feature", s.c2),
                format!("{} {} refs/heads/main", s.c2, s.c2),
            ],
            "report-status atomic",
            b"",
        );
        assert_eq!(lines[0], "unpack ok");
        assert!(
            lines[1].starts_with("ng refs/heads/feature")
                && lines[2].starts_with("ng refs/heads/main"),
            "{lines:?}"
        );
        assert!(applied.is_empty());
        assert_eq!(s.repo.refs.read("refs/heads/feature").unwrap(), None);
        assert_eq!(
            s.repo
                .refs
                .read("refs/heads/main")
                .unwrap()
                .unwrap()
                .to_string(),
            s.c1
        );
    }

    #[test]
    fn funny_refname_is_rejected() {
        let s = setup();
        let pack = pack_for(&s, &format!("{}\n", s.c2));
        let (lines, applied) = push(
            &s,
            &[format!("{ZERO} {} refs/heads/bad..name", s.c2)],
            "report-status",
            &pack,
        );
        assert_eq!(
            lines,
            vec!["unpack ok", "ng refs/heads/bad..name funny refname"]
        );
        assert!(applied.is_empty());
    }

    #[test]
    fn missing_objects_are_rejected() {
        let s = setup();
        let pack = pack_for(&s, &format!("{}\n", s.c1));
        let (lines, _) = push(
            &s,
            &[format!("{ZERO} {} refs/heads/main", s.c2)],
            "report-status",
            &pack,
        );
        assert_eq!(
            lines,
            vec!["unpack ok", "ng refs/heads/main missing necessary objects"]
        );
        assert_eq!(s.repo.refs.read("refs/heads/main").unwrap(), None);
        // A corrupt pack: unpack error, every command refused.
        let mut bad = pack_for(&s, &format!("{}\n", s.c2));
        let n = bad.len();
        bad[n - 1] ^= 0xff;
        let (lines, _) = push(
            &s,
            &[format!("{ZERO} {} refs/heads/main", s.c2)],
            "report-status",
            &bad,
        );
        assert!(
            lines[0].starts_with("unpack ") && lines[0] != "unpack ok",
            "{lines:?}"
        );
        assert_eq!(lines[1], "ng refs/heads/main unpacker error");
    }
}
