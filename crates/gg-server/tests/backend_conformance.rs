//! Both backends must agree on diffs, merge-bases and merges of the same repository.

use std::path::{Path, PathBuf};
use std::process::Command;

use gg_backend::{GitBackend, ObjectId, TreeChange};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .env("GIT_AUTHOR_DATE", "1700000000 +0000")
        .env("GIT_COMMITTER_DATE", "1700000000 +0000")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn write(dir: &Path, p: &str, c: &str) {
    let path = dir.join(p);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, c).unwrap();
}

fn commit(dir: &Path, m: &str) -> ObjectId {
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "--allow-empty", "-m", m]);
    git(dir, &["rev-parse", "HEAD"]).parse().unwrap()
}

fn backends() -> Vec<(&'static str, Box<dyn GitBackend>)> {
    vec![
        (
            "git-binary",
            Box::new(gg_gitcli::GitCliBackend::new().unwrap()),
        ),
        ("native", Box::new(gg_git::NativeBackend)),
    ]
}

/// Similarity scores are algorithm-specific; exact renames (100) are not.
fn normalized(mut v: Vec<TreeChange>) -> Vec<TreeChange> {
    for c in &mut v {
        if c.similarity != Some(100) {
            c.similarity = c.similarity.map(|_| 0);
        }
    }
    v
}

/// A 10-commit history covering adds, edits, deletes, renames, modes and file/dir swaps.
fn scripted() -> (tempfile::TempDir, PathBuf, Vec<ObjectId>) {
    let tmp = tempfile::tempdir().unwrap();
    let w = tmp.path().join("w");
    std::fs::create_dir(&w).unwrap();
    git(&w, &["init", "-q"]);
    let body: String = (0..60).map(|i| format!("fn line_{i}() {{}}\n")).collect();
    let mut ids = Vec::new();
    write(&w, "src/lib.rs", &body);
    write(&w, "README.md", "# demo\n");
    write(&w, "docs/a/deep/file.txt", "deep\n");
    ids.push(commit(&w, "1 initial"));
    write(&w, "src/lib.rs", &body.replace("line_3", "line_three"));
    ids.push(commit(&w, "2 edit"));
    std::fs::create_dir_all(w.join("src/core")).unwrap();
    git(&w, &["mv", "src/lib.rs", "src/core/lib.rs"]);
    ids.push(commit(&w, "3 exact rename"));
    std::fs::remove_file(w.join("src/core/lib.rs")).unwrap();
    write(
        &w,
        "src/core/engine.rs",
        &body.replace("line_7", "line_seven"),
    );
    ids.push(commit(&w, "4 similar rename"));
    {
        use std::os::unix::fs::PermissionsExt;
        write(&w, "run.sh", "echo hi\n");
        ids.push(commit(&w, "5 add script"));
        std::fs::set_permissions(w.join("run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
        ids.push(commit(&w, "6 make executable"));
    }
    std::fs::remove_dir_all(w.join("docs")).unwrap();
    write(&w, "docs", "now a file\n");
    ids.push(commit(&w, "7 dir becomes file"));
    std::fs::remove_file(w.join("docs")).unwrap();
    write(&w, "docs/index.md", "back to a dir\n");
    ids.push(commit(&w, "8 file becomes dir"));
    write(&w, "a/b/c.txt", "nested\n");
    std::fs::remove_file(w.join("README.md")).unwrap();
    ids.push(commit(&w, "9 add nested, delete readme"));
    write(&w, "src/core/engine.rs", &"totally different\n".repeat(20));
    ids.push(commit(&w, "10 rewrite"));
    (tmp, w.join(".git"), ids)
}

#[tokio::test]
async fn backends_agree_on_tree_diffs() {
    let (_tmp, repo, ids) = scripted();
    let all = backends();
    for renames in [true, false] {
        let mut prev: Option<ObjectId> = None;
        for id in &ids {
            let mut results = Vec::new();
            for (name, b) in &all {
                let changes = b
                    .diff_trees(&repo, prev, *id, renames)
                    .await
                    .unwrap_or_else(|e| panic!("{name}: {e}"));
                results.push((name, normalized(changes)));
            }
            assert_eq!(
                results[0].1, results[1].1,
                "diff {prev:?}..{id} (renames: {renames})"
            );
            prev = Some(*id);
        }
    }
    // Renames were really exercised.
    let r = all[1]
        .1
        .diff_trees(&repo, Some(ids[1]), ids[2], true)
        .await
        .unwrap();
    assert_eq!(r[0].old_path.as_deref(), Some("src/lib.rs"));
    let r = all[1]
        .1
        .diff_trees(&repo, Some(ids[2]), ids[3], true)
        .await
        .unwrap();
    assert_eq!(r[0].old_path.as_deref(), Some("src/core/lib.rs"), "{r:?}");
}

#[tokio::test]
async fn backends_agree_on_merge_base_and_blobs() {
    let (_tmp, repo, ids) = scripted();
    let w = repo.parent().unwrap().to_path_buf();
    git(&w, &["checkout", "-q", "-b", "side", &ids[4].to_string()]);
    write(&w, "side.txt", "side\n");
    let side = commit(&w, "side");
    let all = backends();
    for (a, b, expect) in [
        (ids[9], side, Some(ids[4])),
        (ids[2], ids[7], Some(ids[2])),
        (side, side, Some(side)),
    ] {
        for (name, be) in &all {
            assert_eq!(be.merge_base(&repo, a, b).await.unwrap(), expect, "{name}");
        }
    }
    let blob: ObjectId = git(&w, &["rev-parse", "side:side.txt"]).parse().unwrap();
    for (_, be) in &all {
        assert_eq!(be.read_blob(&repo, blob).await.unwrap(), b"side\n");
    }
}

use gg_backend::{MergeOutcome, Signature};

/// Repo with `main` and `side` branching from a common base; returns (repo, main tip, side tip).
fn branches(
    setup: impl Fn(&Path),
    on_main: impl Fn(&Path),
    on_side: impl Fn(&Path),
) -> (tempfile::TempDir, PathBuf, ObjectId, ObjectId) {
    let tmp = tempfile::tempdir().unwrap();
    let w = tmp.path().join("w");
    std::fs::create_dir(&w).unwrap();
    git(&w, &["init", "-q"]);
    setup(&w);
    let base = commit(&w, "base");
    on_main(&w);
    let main = commit(&w, "main");
    git(&w, &["checkout", "-q", "-b", "side", &base.to_string()]);
    on_side(&w);
    let side = commit(&w, "side");
    (tmp, w.join(".git"), main, side)
}

const TEXT: &str = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\n";

#[tokio::test]
async fn backends_agree_on_merges() {
    type Edit = fn(&Path);
    let scenarios: Vec<(&str, Edit, Edit, Edit, bool)> = vec![
        (
            "disjoint files",
            |w| {
                write(w, "a.txt", TEXT);
                write(w, "b.txt", TEXT);
            },
            |w| write(w, "a.txt", "changed a\n"),
            |w| write(w, "b/new.txt", "side\n"),
            true,
        ),
        (
            "same change both sides",
            |w| write(w, "a.txt", TEXT),
            |w| write(w, "a.txt", &TEXT.replace("two", "TWO")),
            |w| write(w, "a.txt", &TEXT.replace("two", "TWO")),
            true,
        ),
        (
            "non-overlapping hunks",
            |w| write(w, "a.txt", TEXT),
            |w| write(w, "a.txt", &TEXT.replace("two", "TWO")),
            |w| write(w, "a.txt", &TEXT.replace("seven", "SEVEN")),
            true,
        ),
        (
            "overlapping hunks",
            |w| write(w, "a.txt", TEXT),
            |w| write(w, "a.txt", &TEXT.replace("four", "FOUR")),
            |w| write(w, "a.txt", &TEXT.replace("four", "4")),
            false,
        ),
        (
            "delete/modify",
            |w| {
                write(w, "a.txt", TEXT);
                write(w, "keep.txt", "k\n");
            },
            |w| std::fs::remove_file(w.join("a.txt")).unwrap(),
            |w| write(w, "a.txt", &TEXT.replace("one", "ONE")),
            false,
        ),
        (
            "add/add different",
            |w| write(w, "keep.txt", "k\n"),
            |w| write(w, "new.txt", "mine\n"),
            |w| write(w, "new.txt", "theirs\n"),
            false,
        ),
        (
            "nested and mode",
            |w| {
                write(w, "src/x/y.rs", TEXT);
                write(w, "run.sh", "echo\n");
            },
            |w| write(w, "src/x/y.rs", &TEXT.replace("eight", "EIGHT")),
            |w| {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(w.join("run.sh"), std::fs::Permissions::from_mode(0o755))
                    .unwrap();
                write(w, "src/z.rs", "z\n");
            },
            true,
        ),
    ];
    for (name, setup, on_main, on_side, clean) in scenarios {
        let (_tmp, repo, main, side) = branches(setup, on_main, on_side);
        let mut outcomes = Vec::new();
        for (be_name, be) in backends() {
            let out = be
                .merge_commits(&repo, main, side)
                .await
                .unwrap_or_else(|e| panic!("{name} / {be_name}: {e}"));
            outcomes.push(out);
        }
        assert_eq!(outcomes[0], outcomes[1], "{name}");
        assert_eq!(
            matches!(outcomes[0], MergeOutcome::Clean(_)),
            clean,
            "{name}: {:?}",
            outcomes[0]
        );
    }
}

#[tokio::test]
async fn commit_tree_and_update_ref_create_merge_commit() {
    let (_tmp, repo, main, side) = branches(
        |w| write(w, "a.txt", TEXT),
        |w| write(w, "m.txt", "m\n"),
        |w| write(w, "s.txt", "s\n"),
    );
    let author = Signature {
        name: "Quest Master".into(),
        email: "qm@example.invalid".into(),
        time: 1_700_000_100,
        offset_minutes: 90,
    };
    let committer = Signature {
        name: "Gamegit".into(),
        email: "bot@example.invalid".into(),
        time: 1_700_000_200,
        offset_minutes: -300,
    };
    let mut ids = Vec::new();
    for (name, be) in backends() {
        let MergeOutcome::Clean(tree) = be.merge_commits(&repo, main, side).await.unwrap() else {
            panic!("{name}: conflict")
        };
        let id = be
            .commit_tree(
                &repo,
                tree,
                &[main, side],
                &author,
                &committer,
                "Merge side into main\n\nQuest #7\n",
            )
            .await
            .unwrap();
        ids.push(id);
    }
    assert_eq!(ids[0], ids[1], "same inputs, same commit");
    let all = backends();
    let (native, cli) = (&all[1].1, &all[0].1);
    native
        .update_ref(&repo, "refs/heads/merged", None, ids[0])
        .await
        .unwrap();
    assert!(
        native
            .update_ref(&repo, "refs/heads/merged", None, main)
            .await
            .is_err(),
        "must not exist"
    );
    assert!(
        cli.update_ref(&repo, "refs/heads/merged", Some(main), side)
            .await
            .is_err(),
        "stale old value"
    );
    cli.update_ref(&repo, "refs/heads/merged", Some(ids[0]), side)
        .await
        .unwrap();
    native
        .update_ref(&repo, "refs/heads/merged", Some(side), ids[0])
        .await
        .unwrap();
    let w = repo.parent().unwrap();
    assert_eq!(git(w, &["rev-parse", "merged"]), ids[0].to_string());
    assert_eq!(
        git(
            w,
            &[
                "log",
                "-1",
                "--format=%an|%ae|%ad|%cn|%cd",
                "--date=raw",
                "merged"
            ]
        ),
        "Quest Master|qm@example.invalid|1700000100 +0130|Gamegit|1700000200 -0500"
    );
    git(w, &["fsck", "--strict"]);
}

// ---------- browse API ----------

fn git_t(dir: &Path, t: i64, args: &[&str]) -> String {
    let date = format!("{t} +0100");
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "tag.gpgsign=false",
        ])
        .args(args)
        .env("GIT_AUTHOR_DATE", &date)
        .env("GIT_COMMITTER_DATE", &date)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn commit_t(dir: &Path, t: i64, m: &str) -> ObjectId {
    git_t(dir, t, &["add", "-A"]);
    git_t(dir, t, &["commit", "-q", "--allow-empty", "-m", m]);
    git_t(dir, t, &["rev-parse", "HEAD"]).parse().unwrap()
}

const UNI: &str = "dir with space/ünï.rs";

/// Twelve commits on `main` with distinct dates, `feature/x` merged back with a merge
/// commit, two commits with equal timestamps on different branches, tags, odd paths,
/// a binary file and a submodule entry.
fn browse_repo() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let w = tmp.path().join("w");
    std::fs::create_dir(&w).unwrap();
    git_t(&w, 0, &["init", "-q"]);
    let t0 = 1_700_000_000;
    write(&w, UNI, "fn a() {}\n");
    write(&w, "-dash.rs", "fn dash() {}\n");
    std::fs::write(w.join("bin.dat"), b"\x00\x01\x02binary\x00").unwrap();
    write(&w, "src/lib.rs", "pub fn lib() {}\n");
    commit_t(&w, t0, "c1 initial");
    for i in 2..=4 {
        write(&w, "src/lib.rs", &format!("pub fn lib() {{}}\n// {i}\n"));
        if i == 3 {
            write(&w, UNI, "fn a() {}\nfn b() {}\n");
        }
        commit_t(&w, t0 + i * 100, &format!("c{i}"));
    }
    git_t(&w, t0, &["tag", "light"]);
    git_t(&w, t0 + 450, &["checkout", "-q", "-b", "feature/x"]);
    write(&w, UNI, "fn a() {}\nfn b() {}\nfn feature() {}\n");
    commit_t(&w, t0 + 500, "f1 feature edits unicode file");
    write(&w, "feature.rs", "fn f() {}\n");
    commit_t(&w, t0 + 700, "f2 same time as c6");
    git_t(&w, t0, &["checkout", "-q", "main"]);
    write(&w, "src/main.rs", "fn main() {}\n");
    commit_t(&w, t0 + 600, "c5");
    git_t(&w, t0 + 600, &["tag", "-a", "v1", "-m", "release one"]);
    write(&w, "src/main.rs", "fn main() { lib(); }\n");
    commit_t(&w, t0 + 700, "c6 same time as f2");
    git_t(
        &w,
        t0 + 800,
        &[
            "merge",
            "-q",
            "--no-ff",
            "-m",
            "c7 merge feature/x",
            "feature/x",
        ],
    );
    let blob = git_t(&w, t0, &["rev-parse", "HEAD:src/lib.rs"]);
    git_t(
        &w,
        t0,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{blob},vendor/sub"),
        ],
    );
    git_t(&w, t0 + 900, &["commit", "-q", "-m", "c8 submodule"]);
    for i in 9..=12 {
        // Explicit add: `add -A` would stage the removal of the worktree-less submodule.
        write(&w, "-dash.rs", &format!("fn dash() {{}}\n// {i}\n"));
        git_t(&w, 0, &["add", "--", "-dash.rs"]);
        git_t(&w, t0 + i * 100, &["commit", "-q", "-m", &format!("c{i}")]);
    }
    (tmp, w.join(".git"))
}

fn rev(repo: &Path, r: &str) -> ObjectId {
    git(repo.parent().unwrap(), &["rev-parse", r])
        .parse()
        .unwrap()
}

#[tokio::test]
async fn backends_agree_on_resolve() {
    let (_tmp, repo) = browse_repo();
    let main = rev(&repo, "main");
    let blob = rev(&repo, "main:src/lib.rs");
    let cases: Vec<(String, Option<ObjectId>)> = vec![
        ("main".into(), Some(main)),
        ("feature/x".into(), Some(rev(&repo, "feature/x"))),
        ("v1".into(), Some(rev(&repo, "v1^{commit}"))),
        ("light".into(), Some(rev(&repo, "light"))),
        ("refs/heads/main".into(), Some(main)),
        (main.to_string(), Some(main)),
        ("nope".into(), None),
        (blob.to_string(), None),
        ("main~1".into(), None),
        ("-dash".into(), None),
    ];
    for (name, be) in backends() {
        for (input, want) in &cases {
            assert_eq!(
                &be.resolve(&repo, input).await.unwrap(),
                want,
                "{name}: {input}"
            );
        }
    }
}

#[tokio::test]
async fn backends_agree_on_log() {
    let (_tmp, repo) = browse_repo();
    let main = rev(&repo, "main");
    let ex = rev(&repo, "main~3");
    let mut results = Vec::new();
    for (name, be) in backends() {
        let all = be.log(&repo, main, None, None, 0, 100).await.unwrap();
        let excl = be.log(&repo, main, Some(ex), None, 0, 100).await.unwrap();
        let path = be.log(&repo, main, None, Some(UNI), 0, 100).await.unwrap();
        let page = be.log(&repo, main, None, None, 2, 3).await.unwrap();
        assert_eq!(all.len(), 14, "{name}");
        assert_eq!(excl.len(), 3, "{name}");
        assert_eq!(page.len(), 3, "{name}");
        assert_eq!(page[0].id, all[2].id, "{name}");
        results.push((all, excl, path, page));
    }
    assert_eq!(results[0], results[1]);
    // Matches the real git.
    let want: Vec<String> = git(repo.parent().unwrap(), &["rev-list", "main", "--", UNI])
        .lines()
        .map(str::to_string)
        .collect();
    let got: Vec<String> = results[1].2.iter().map(|c| c.id.to_string()).collect();
    assert_eq!(got, want);
    let c = &results[1].0[0];
    assert_eq!(c.message, "c12\n");
    assert_eq!(c.author.time, 1_700_001_200);
    assert_eq!(c.author.offset_minutes, 60);
    assert_eq!(c.author.email, "t@example.invalid");
}

#[tokio::test]
async fn backends_agree_on_trees_and_paths() {
    let (_tmp, repo) = browse_repo();
    let main = rev(&repo, "main");
    let tree = rev(&repo, "main^{tree}");
    let mut results = Vec::new();
    for (name, be) in backends() {
        let root = be.read_tree(&repo, tree).await.unwrap();
        let sub = be
            .lookup_path(&repo, main, "dir with space")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(sub.kind, gg_backend::EntryKind::Tree, "{name}");
        let inner = be.read_tree(&repo, sub.oid).await.unwrap();
        let file = be.lookup_path(&repo, main, UNI).await.unwrap().unwrap();
        assert_eq!(file.kind, gg_backend::EntryKind::Blob, "{name}");
        let rootp = be.lookup_path(&repo, main, "").await.unwrap().unwrap();
        assert_eq!(rootp.oid, tree, "{name}");
        let missing = be.lookup_path(&repo, main, "src/nope.rs").await.unwrap();
        assert!(missing.is_none(), "{name}");
        let under_file = be.lookup_path(&repo, main, "src/lib.rs/x").await.unwrap();
        assert!(under_file.is_none(), "{name}");
        let subm = be
            .lookup_path(&repo, main, "vendor/sub")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(subm.kind, gg_backend::EntryKind::Submodule, "{name}");
        let files = be.list_files(&repo, tree).await.unwrap();
        assert!(
            files.iter().any(|f| f.path == UNI && f.mode == 0o100644),
            "{name}"
        );
        assert!(
            files
                .iter()
                .any(|f| f.path == "vendor/sub" && f.mode == 0o160000)
        );
        let mut sorted = files.clone();
        sorted.sort_by(|a, b| a.path.cmp(&b.path));
        assert_eq!(files, sorted, "{name}: sorted by path");
        results.push((root, inner, file, subm, files));
    }
    assert_eq!(results[0], results[1]);
    let names: Vec<&str> = results[0].0.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "-dash.rs",
            "bin.dat",
            "dir with space",
            "feature.rs",
            "src",
            "vendor"
        ]
    );
}

#[tokio::test]
async fn backends_agree_on_write_file() {
    let (_tmp, repo) = browse_repo();
    let tree = rev(&repo, "main^{tree}");
    let mut ids = Vec::new();
    for (name, be) in backends() {
        let t = be
            .write_file(&repo, tree, UNI, "fn changed() {}\n".as_bytes())
            .await
            .unwrap();
        assert!(
            be.write_file(&repo, tree, "src/missing.rs", b"x")
                .await
                .is_err(),
            "{name}: missing path"
        );
        assert!(
            be.write_file(&repo, tree, "src", b"x").await.is_err(),
            "{name}: directory"
        );
        ids.push(t);
    }
    assert_eq!(ids[0], ids[1]);
    let w = repo.parent().unwrap();
    assert_eq!(
        git(w, &["cat-file", "-p", &format!("{}:{UNI}", ids[0])]),
        "fn changed() {}"
    );
    assert_eq!(
        git(w, &["rev-parse", &format!("{}:src", ids[0])]),
        git(w, &["rev-parse", "main:src"])
    );
    git(w, &["fsck", "--strict"]);
}

#[tokio::test]
async fn delete_ref_is_cas() {
    let (_tmp, repo) = browse_repo();
    let main = rev(&repo, "main");
    let feat = rev(&repo, "feature/x");
    for (name, be) in backends() {
        let r = format!("refs/heads/del-{name}");
        be.update_ref(&repo, &r, None, feat).await.unwrap();
        assert!(
            be.delete_ref(&repo, &r, main).await.is_err(),
            "{name}: stale"
        );
        assert_eq!(be.resolve(&repo, &r).await.unwrap(), Some(feat), "{name}");
        be.delete_ref(&repo, &r, feat).await.unwrap();
        assert_eq!(be.resolve(&repo, &r).await.unwrap(), None, "{name}");
    }
}

#[tokio::test]
async fn backends_agree_on_sizes_and_batch_reads() {
    let (_tmp, repo) = browse_repo();
    let tree = rev(&repo, "main^{tree}");
    let lib = rev(&repo, "main:src/lib.rs");
    let bin = rev(&repo, "main:bin.dat");
    let mut results = Vec::new();
    for (name, be) in backends() {
        assert_eq!(
            be.blob_size(&repo, lib).await.unwrap(),
            be.read_blob(&repo, lib).await.unwrap().len() as u64,
            "{name}"
        );
        assert!(
            be.blob_size(&repo, tree).await.is_err(),
            "{name}: a tree is not a blob"
        );
        let files = be.list_files(&repo, tree).await.unwrap();
        for f in files.iter().filter(|f| f.mode != 0o160000) {
            assert_eq!(
                f.size,
                be.blob_size(&repo, f.oid).await.unwrap(),
                "{name}: {}",
                f.path
            );
        }
        let batch = be.read_blobs(&repo, &[lib, bin, lib]).await.unwrap();
        assert_eq!(batch.len(), 3, "{name}");
        assert_eq!(batch[0], be.read_blob(&repo, lib).await.unwrap(), "{name}");
        assert_eq!(batch[1], be.read_blob(&repo, bin).await.unwrap(), "{name}");
        assert!(be.read_blobs(&repo, &[tree]).await.is_err(), "{name}");
        results.push(files);
    }
    assert_eq!(results[0], results[1]);
}
