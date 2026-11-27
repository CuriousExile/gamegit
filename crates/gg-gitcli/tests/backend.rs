use std::{path::Path, process::Command};

use gg_backend::{GitBackend, Service};
use gg_gitcli::GitCliBackend;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@t",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

/// Bare repo created by the backend with one commit pushed to main; returns (bare path, commit id).
async fn repo_with_commit(tmp: &Path) -> (std::path::PathBuf, String) {
    let bare = tmp.join("r.git");
    GitCliBackend::new()
        .unwrap()
        .init_bare(&bare, "main")
        .await
        .unwrap();
    let work = tmp.join("work");
    std::fs::create_dir(&work).unwrap();
    git(&work, &["init", "-q"]);
    std::fs::write(work.join("a.txt"), "hello").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-q", "-m", "first"]);
    git(&work, &["push", "-q", bare.to_str().unwrap(), "main"]);
    let head = git(&work, &["rev-parse", "HEAD"]).trim().to_string();
    (bare, head)
}

#[tokio::test]
async fn init_creates_bare_repo_with_default_branch() {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("x.git");
    GitCliBackend::new()
        .unwrap()
        .init_bare(&bare, "trunk")
        .await
        .unwrap();
    let head = std::fs::read_to_string(bare.join("HEAD")).unwrap();
    assert_eq!(head.trim(), "ref: refs/heads/trunk");
    assert!(bare.join("objects").is_dir());
}

#[tokio::test]
async fn list_refs_after_local_push() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, head) = repo_with_commit(tmp.path()).await;
    let refs = GitCliBackend::new()
        .unwrap()
        .list_refs(&bare)
        .await
        .unwrap();
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].name, "refs/heads/main");
    assert_eq!(refs[0].oid.to_string(), head);
}

#[tokio::test]
async fn list_refs_of_empty_repo_is_empty() {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("e.git");
    let b = GitCliBackend::new().unwrap();
    b.init_bare(&bare, "main").await.unwrap();
    assert!(b.list_refs(&bare).await.unwrap().is_empty());
}

#[tokio::test]
async fn advertise_upload_pack_v0_contains_ref() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, head) = repo_with_commit(tmp.path()).await;
    let adv = GitCliBackend::new()
        .unwrap()
        .advertise(&bare, Service::UploadPack, None)
        .await
        .unwrap();
    let s = String::from_utf8_lossy(&adv);
    assert!(s.contains(&head), "{s}");
    assert!(s.contains("refs/heads/main"), "{s}");
    assert!(
        !s.contains("# service="),
        "preamble must be added by the HTTP layer"
    );
}

#[tokio::test]
async fn advertise_v2_lists_capabilities() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, _) = repo_with_commit(tmp.path()).await;
    let adv = GitCliBackend::new()
        .unwrap()
        .advertise(&bare, Service::UploadPack, Some("version=2"))
        .await
        .unwrap();
    let s = String::from_utf8_lossy(&adv);
    assert!(s.contains("version 2"), "{s}");
    assert!(s.contains("ls-refs"), "{s}");
}

#[tokio::test]
async fn missing_repo_is_not_found() {
    let tmp = tempfile::tempdir().unwrap();
    let err = GitCliBackend::new()
        .unwrap()
        .list_refs(&tmp.path().join("nope.git"))
        .await
        .unwrap_err();
    assert!(matches!(err, gg_backend::GitError::NotFound), "{err:?}");
}

#[tokio::test]
async fn init_refuses_existing_path() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("x.git");
    std::fs::create_dir(&p).unwrap();
    assert!(
        GitCliBackend::new()
            .unwrap()
            .init_bare(&p, "main")
            .await
            .is_err()
    );
}
