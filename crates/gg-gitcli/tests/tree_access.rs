//! Reading trees and diffs through the git binary (used by `gamegit score`).

use std::path::Path;
use std::process::Command;

use gg_gitcli::GitCliBackend;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

fn repo() -> (tempfile::TempDir, String, String) {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    git(d, &["init", "-q", "-b", "main"]);
    std::fs::create_dir_all(d.join("src")).unwrap();
    std::fs::write(d.join("src/a.rs"), "fn a() {}\n").unwrap();
    std::fs::write(d.join("src/gone.rs"), "fn g() {}\n").unwrap();
    std::fs::write(d.join("README.md"), "# x\n").unwrap();
    git(d, &["add", "."]);
    git(d, &["commit", "-q", "-m", "base"]);
    let base = git(d, &["rev-parse", "HEAD"]);
    std::fs::write(d.join("src/a.rs"), "fn a() { b(); }\n").unwrap();
    std::fs::remove_file(d.join("src/gone.rs")).unwrap();
    std::fs::write(d.join("src/new file.rs"), "fn n() {}\n").unwrap();
    git(d, &["add", "-A"]);
    git(d, &["commit", "-q", "-m", "change"]);
    let head = git(d, &["rev-parse", "HEAD"]);
    (dir, base, head)
}

#[tokio::test]
async fn changed_files_reports_add_modify_delete() {
    let (dir, base, head) = repo();
    let git = GitCliBackend::new().unwrap();
    let mut files = git.changed_files(dir.path(), &base, &head).await.unwrap();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let summary: Vec<(&str, bool, bool)> = files
        .iter()
        .map(|f| (f.path.as_str(), f.old.is_some(), f.new.is_some()))
        .collect();
    assert_eq!(
        summary,
        vec![
            ("src/a.rs", true, true),
            ("src/gone.rs", true, false),
            ("src/new file.rs", false, true)
        ]
    );
    assert_eq!(files[0].old.as_deref(), Some(&b"fn a() {}\n"[..]));
    assert_eq!(files[0].new.as_deref(), Some(&b"fn a() { b(); }\n"[..]));
    let mb = git.merge_base(dir.path(), &base, &head).await.unwrap();
    assert_eq!(mb.to_string(), base);
}

#[tokio::test]
async fn tree_blobs_filters_paths() {
    let (dir, base, _) = repo();
    let git = GitCliBackend::new().unwrap();
    let blobs = git
        .tree_blobs(dir.path(), &base, &|p: &str| p.ends_with(".rs"))
        .await
        .unwrap();
    let paths: Vec<&str> = blobs.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(paths, vec!["src/a.rs", "src/gone.rs"]);
    assert_eq!(blobs[1].1, b"fn g() {}\n");
}

#[tokio::test]
async fn bad_revision_is_an_error() {
    let (dir, base, _) = repo();
    let git = GitCliBackend::new().unwrap();
    assert!(
        git.changed_files(dir.path(), &base, "no-such-rev")
            .await
            .is_err()
    );
}
