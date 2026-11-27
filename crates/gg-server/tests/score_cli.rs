//! `gamegit score` on a real repository.

use std::path::Path;
use std::process::Command;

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

fn commit(dir: &Path, file: &str, content: &str, msg: &str) -> String {
    std::fs::write(dir.join(file), content).unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", msg]);
    git(dir, &["rev-parse", "HEAD"])
}

fn score(repo: &Path, args: &[&str]) -> (String, bool) {
    let out = Command::new(env!("CARGO_BIN_EXE_gamegit"))
        .arg("score")
        .arg("--repo")
        .arg(repo)
        .args(args)
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr),
        out.status.success(),
    )
}

const BASE: &str = "pub fn get(m: &M, k: &str) -> u32 {\n    m.lookup(k)\n}\n";

#[test]
fn score_cli_reports_feature_and_zero_for_reformat() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    git(d, &["init", "-q", "-b", "main"]);
    let base = commit(d, "lib.rs", BASE, "base");
    let reformat = commit(
        d,
        "lib.rs",
        "pub fn get(m:&M,k:&str)->u32{m.lookup(k)}",
        "squash",
    );
    let feature = commit(
        d,
        "lib.rs",
        "pub fn get(m:&M,k:&str)->u32{m.lookup(k)}\npub fn put(m: &mut M, k: &str, v: u32) -> Result<(), E> {\n    if v == 0 {\n        return Err(E::Zero);\n    }\n    m.store(k, v)\n}\n",
        "put",
    );

    let (out, ok) = score(d, &[&base, &reformat]);
    assert!(ok, "{out}");
    assert!(
        out.lines()
            .last()
            .unwrap()
            .starts_with("Total: 0.000 points"),
        "{out}"
    );

    let (out, ok) = score(d, &[&reformat, &feature]);
    assert!(ok, "{out}");
    assert!(out.contains("lib.rs::put"), "{out}");
    let total: f64 = out
        .lines()
        .last()
        .unwrap()
        .trim_start_matches("Total: ")
        .split(' ')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!(total > 1.0, "{out}");

    let (json, ok) = score(d, &["--json", &reformat, &feature]);
    assert!(ok, "{json}");
    let report: gg_score::ScoreReport = serde_json::from_str(&json).expect("json report");
    assert!(report.total_milli > 1000);
    assert_eq!(report.scorer_version, gg_score::SCORER_VERSION);
}

#[test]
fn score_cli_reports_bad_revision() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    commit(dir.path(), "lib.rs", BASE, "base");
    let (out, ok) = score(dir.path(), &["HEAD", "does-not-exist"]);
    assert!(!ok);
    assert!(out.contains("does-not-exist"), "{out}");
}
