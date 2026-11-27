//! `gamegit score`: rate the changes between two revisions of a local repository.

use std::fmt::Write as _;
use std::path::Path;

use gg_gitcli::GitCliBackend;
use gg_score::{
    FileChange, ItemKind, ScoreInput, ScoreReport, ScoringProfile, analysable_path, known_shapes,
    score,
};

/// Scores `merge-base(base, head)..head`, the way a merge request is scored.
/// Shapes of all code at the merge base count as known (copies are detected);
/// there is no author history, so diminishing returns start from zero.
pub async fn run(repo: &Path, base: &str, head: &str) -> anyhow::Result<(ScoreReport, String)> {
    let git = GitCliBackend::new()?;
    let start = git
        .merge_base(repo, base, head)
        .await
        .map_err(|e| anyhow::anyhow!("cannot find a merge base of {base} and {head}: {e}"))?
        .to_string();
    let changes = git
        .changed_files(repo, &start, head)
        .await
        .map_err(|e| anyhow::anyhow!("cannot diff {start}..{head}: {e}"))?
        .into_iter()
        .map(|f| FileChange {
            path: f.path,
            old_path: None,
            old: f.old,
            new: f.new,
        })
        .collect();
    let profile = ScoringProfile::default();
    let base_files = git
        .tree_blobs(repo, &start, &|p: &str| analysable_path(p))
        .await?;
    let input = ScoreInput {
        changes,
        known: known_shapes(&base_files, &Default::default(), &profile),
        ..Default::default()
    };
    let report = score(&input);
    let header = format!(
        "Score of {}..{} (scorer v{})",
        &start[..start.len().min(10)],
        head,
        report.scorer_version
    );
    Ok((report, header))
}

fn kind_name(k: ItemKind) -> &'static str {
    match k {
        ItemKind::Added => "added",
        ItemKind::BehaviourChange => "behaviour",
        ItemKind::Refactor => "refactor",
        ItemKind::Moved => "moved",
        ItemKind::Duplicate => "copy",
        ItemKind::Removed => "removed",
        ItemKind::Fallback => "lines",
        ItemKind::Ignored => "ignored",
        ItemKind::Curve => "curve",
        ItemKind::Reach => "reach",
    }
}

/// Human-readable breakdown; the last line is always `Total: <points> points`.
pub fn render(report: &ScoreReport, header: &str) -> String {
    let pts = |m: i64| m as f64 / 1000.0;
    let mut out = format!("{header}\n\n");
    for i in &report.items {
        let target = match &i.unit {
            Some(u) => format!("{}::{u}", i.path),
            None if i.path.is_empty() => "(whole change)".to_string(),
            None => i.path.clone(),
        };
        let _ = writeln!(
            out,
            "{:>9.3}  {:<9}  {target}",
            pts(i.points_milli),
            kind_name(i.kind)
        );
        for r in &i.reasons {
            let line = r.line.map(|l| format!("L{l}")).unwrap_or_default();
            let _ = writeln!(
                out,
                "{:>9}  {:>+9.3}  {line:<6} {}",
                "",
                pts(r.points_milli),
                r.text
            );
        }
    }
    let _ = write!(out, "\nTotal: {:.3} points", pts(report.total_milli as i64));
    out
}
