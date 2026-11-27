//! Line heuristic for files without a structural frontend (or with syntax errors).

use std::collections::BTreeMap;

use crate::{Reason, ScoringProfile};

const COMMENT_PREFIXES: &[&str] = &["#", "//", "--", ";", "/*", "*"];

fn code_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !COMMENT_PREFIXES.iter().any(|p| l.starts_with(p)))
}

/// Raw milli-points for added non-blank, non-comment lines that the old
/// version did not already contain (multiset), so reordering and
/// re-indenting earn nothing. Capped per file.
pub fn fallback_score(
    old: Option<&str>,
    new: Option<&str>,
    profile: &ScoringProfile,
) -> (u64, Vec<Reason>) {
    let mut have: BTreeMap<&str, u32> = BTreeMap::new();
    for l in old.map(code_lines).into_iter().flatten() {
        *have.entry(l).or_default() += 1;
    }
    let mut added = 0u64;
    let mut first = None;
    for (i, l) in new.unwrap_or("").lines().enumerate() {
        let t = l.trim();
        if t.is_empty() || COMMENT_PREFIXES.iter().any(|p| t.starts_with(p)) {
            continue;
        }
        match have.get_mut(t) {
            Some(n) if *n > 0 => *n -= 1,
            _ => {
                added += 1;
                first.get_or_insert(i as u32 + 1);
            }
        }
    }
    let raw = (added * profile.statement * profile.fallback_permille / 1000)
        .min(profile.fallback_cap_per_file);
    if added == 0 {
        return (0, Vec::new());
    }
    let reasons = vec![Reason {
        line: first,
        text: format!("+{added} lines (line heuristic)"),
        points_milli: raw as i64,
    }];
    (raw, reasons)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_counts_new_code_lines_only() {
        let p = ScoringProfile::default();
        let old = "#!/bin/sh\nset -e\necho start\n";
        let new = "#!/bin/sh\n# build it\nset -e\n\n   echo start\nmake all\nmake install\n";
        let (raw, reasons) = fallback_score(Some(old), Some(new), &p);
        assert_eq!(raw, 2 * p.statement * p.fallback_permille / 1000);
        assert_eq!(reasons.len(), 1);
        assert_eq!(reasons[0].points_milli as u64, raw);
        // Reordering existing lines adds nothing.
        let (raw, _) = fallback_score(Some("a\nb\nc\n"), Some("c\nb\na\n"), &p);
        assert_eq!(raw, 0);
        let (raw, _) = fallback_score(None, Some("// only\n/* comments */\n-- here\n; too\n"), &p);
        assert_eq!(raw, 0);
    }

    #[test]
    fn fallback_is_capped() {
        let p = ScoringProfile::default();
        let new: String = (0..10_000).map(|i| format!("line {i}\n")).collect();
        let (raw, _) = fallback_score(None, Some(&new), &p);
        assert_eq!(raw, p.fallback_cap_per_file);
    }
}
