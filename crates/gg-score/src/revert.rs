//! Recognising a change that undoes an earlier one.

use std::collections::BTreeMap;

use crate::{Fingerprint, ScoreReport};

/// Minimum share of the original's scored transitions the candidate must undo.
const REVERT_PERMILLE: usize = 900;

/// True when `candidate` undoes `original`: it contains the inverse
/// (`after → before`) of at least 90 % of the original's unit transitions
/// that earned points. The server combines this with git's
/// `This reverts commit …` trailer to post exact reversal ledger entries;
/// the engine itself never scores negatively.
pub fn is_revert_of(original: &ScoreReport, candidate: &ScoreReport) -> bool {
    let scored: std::collections::BTreeSet<(&str, &str)> = original
        .items
        .iter()
        .filter(|i| i.points_milli > 0)
        .filter_map(|i| i.unit.as_deref().map(|u| (i.path.as_str(), u)))
        .collect();
    type Pair = (Option<Fingerprint>, Option<Fingerprint>);
    let wanted: Vec<Pair> = original
        .transitions
        .iter()
        .filter(|t| scored.contains(&(t.path.as_str(), t.unit.as_str())))
        .map(|t| (t.after, t.before))
        .collect();
    if wanted.is_empty() {
        return false;
    }
    let mut have: BTreeMap<Pair, usize> = BTreeMap::new();
    for t in &candidate.transitions {
        *have.entry((t.before, t.after)).or_default() += 1;
    }
    let mut hit = 0;
    for w in &wanted {
        if let Some(n) = have.get_mut(w).filter(|n| **n > 0) {
            *n -= 1;
            hit += 1;
        }
    }
    hit * 1000 >= wanted.len() * REVERT_PERMILLE
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FileChange, ScoreInput, score};

    fn run(old: &str, new: &str) -> ScoreReport {
        score(&ScoreInput {
            changes: vec![FileChange {
                path: "src/a.rs".into(),
                old_path: None,
                old: Some(old.into()),
                new: Some(new.into()),
            }],
            ..Default::default()
        })
    }

    const A: &str = "pub fn keep() -> u8 { 1 }\n";
    const B: &str = "pub fn keep() -> u8 { 1 }\npub fn one(x: u8) -> u8 { if x > 1 { return 0; } x }\npub fn two(y: u8) -> bool { y == verify(y) }\npub fn three(z: u8) -> u8 { match z { 0 => 1, _ => z } }\n";

    #[test]
    fn exact_revert_detected() {
        let original = run(A, B);
        assert!(original.total_milli > 0);
        assert!(is_revert_of(&original, &run(B, A)));
    }

    #[test]
    fn partial_overlap_is_not_revert() {
        let original = run(A, B);
        let partial = B.replace("pub fn one(x: u8) -> u8 { if x > 1 { return 0; } x }\n", "");
        assert!(!is_revert_of(&original, &run(B, &partial)));
    }

    #[test]
    fn unrelated_change_is_not_revert() {
        let original = run(A, B);
        let other = format!("{B}pub fn four() -> u8 {{ notify(); 4 }}\n");
        assert!(!is_revert_of(&original, &run(B, &other)));
    }

    #[test]
    fn revert_of_zero_score_change_is_false() {
        let original = run(A, "pub fn keep() -> u8 {\n    1\n}\n");
        assert_eq!(original.total_milli, 0);
        assert!(!is_revert_of(
            &original,
            &run("pub fn keep() -> u8 {\n    1\n}\n", A)
        ));
    }
}
