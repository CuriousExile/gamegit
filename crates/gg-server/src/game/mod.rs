//! Game layer: allowances, quests, rewards, reverts, levels.

pub mod activity;
pub mod allowance;
pub mod revert;
pub mod rewards;

use std::collections::BTreeSet;

use gg_store::{Issue, IssueState};

/// A player's level (R8): reaching level L needs `50 × L × (L − 1)` points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Level {
    pub level: u32,
    pub rank: &'static str,
    /// Points needed for this level and the next (`None` at the maximum).
    pub floor: i64,
    pub next: Option<i64>,
}

pub const MAX_LEVEL: u32 = 99;

fn threshold(l: u32) -> i64 {
    50 * l as i64 * (l as i64 - 1)
}

pub fn level(points: i64) -> Level {
    let p = points.max(0);
    let mut l = 1;
    while l < MAX_LEVEL && threshold(l + 1) <= p {
        l += 1;
    }
    let rank = match l {
        1..=4 => "Apprentice",
        5..=9 => "Journeyman",
        10..=19 => "Adept",
        20..=34 => "Expert",
        35..=49 => "Master",
        _ => "Grandmaster",
    };
    Level {
        level: l,
        rank,
        floor: threshold(l),
        next: (l < MAX_LEVEL).then(|| threshold(l + 1)),
    }
}

/// XP points shown to players: whole points, rounded down.
pub fn points(xp_milli: i64) -> i64 {
    xp_milli.div_euclid(1000)
}

/// Shop icons: 12 rows of 12 characters from this palette alphabet (R16).
pub const ICON_SIZE: usize = 12;
pub const ICON_ALPHABET: &str = ".0123456789ab";

pub fn validate_icon(rows: &[String]) -> Result<(), crate::error::ApiError> {
    let ok = rows.len() == ICON_SIZE
        && rows.iter().all(|r| {
            r.chars().count() == ICON_SIZE && r.chars().all(|c| ICON_ALPHABET.contains(c))
        });
    if ok {
        Ok(())
    } else {
        Err(crate::error::ApiError::bad_request(
            "icons are 12 rows of 12 characters from .0123456789ab",
        ))
    }
}

/// GitLab's closing keywords (R1).
const KEYWORDS: [&str; 16] = [
    "close",
    "closes",
    "closed",
    "closing",
    "fix",
    "fixes",
    "fixed",
    "fixing",
    "resolve",
    "resolves",
    "resolved",
    "resolving",
    "implement",
    "implements",
    "implemented",
    "implementing",
];

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Issue numbers a merge request text closes: a closing keyword (optionally followed by
/// `:`) and then `#N` references separated by spaces, commas, `&` or `and`.
pub fn closing_refs(text: &str) -> BTreeSet<i64> {
    let lower = text.to_ascii_lowercase();
    let b = lower.as_bytes();
    let at_word_end = |j: usize| !b.get(j).copied().is_some_and(is_word);
    let skip_ws = |mut j: usize| {
        while j < b.len() && b[j].is_ascii_whitespace() {
            j += 1;
        }
        j
    };
    let mut out = BTreeSet::new();
    let mut i = 0;
    while i < b.len() {
        let kw = (i == 0 || !is_word(b[i - 1]))
            .then(|| {
                KEYWORDS
                    .iter()
                    .find(|k| b[i..].starts_with(k.as_bytes()) && at_word_end(i + k.len()))
            })
            .flatten();
        let Some(kw) = kw else {
            i += 1;
            continue;
        };
        let mut j = skip_ws(i + kw.len());
        if b.get(j) == Some(&b':') {
            j += 1;
        }
        loop {
            j = skip_ws(j);
            if b.get(j) != Some(&b'#') {
                break;
            }
            let start = j + 1;
            let mut end = start;
            while end < b.len() && b[end].is_ascii_digit() {
                end += 1;
            }
            if end == start || !at_word_end(end) {
                break;
            }
            if let Ok(n) = lower[start..end].parse::<u64>()
                && (1..=i32::MAX as u64).contains(&n)
            {
                out.insert(n as i64);
            }
            j = skip_ws(end);
            if b.get(j) == Some(&b',') || b.get(j) == Some(&b'&') {
                j += 1;
            } else if b[j..].starts_with(b"and") && at_word_end(j + 3) {
                j += 3;
            }
        }
        i = j.max(i + 1);
    }
    out
}

/// Re-links `mr` to the quests its title and description close (R1).
pub async fn refresh_mr_links(
    st: &crate::state::AppState,
    project_id: i64,
    mr: &gg_store::MergeRequest,
) -> Result<(), gg_store::StoreError> {
    let refs: Vec<i64> = closing_refs(&format!("{}\n{}", mr.title, mr.description))
        .into_iter()
        .collect();
    st.store.set_mr_links(mr.id, project_id, &refs).await
}

/// Why a merge request by `author_id` would not resolve `issue` (R2); `None` if it would.
/// `funders` are the users whose bounty contributions are in place.
pub fn quest_ineligibility(issue: &Issue, author_id: i64, funders: &[i64]) -> Option<&'static str> {
    if issue.state != IssueState::Open {
        Some("closed")
    } else if issue.assignee_id.is_some_and(|a| a != author_id) {
        Some("claimed_by_other")
    } else if funders.contains(&author_id) {
        Some("funded_by_author")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refs(t: &str) -> Vec<i64> {
        closing_refs(t).into_iter().collect()
    }

    #[test]
    fn level_thresholds() {
        let l = |p| {
            let v = level(p);
            (v.level, v.rank)
        };
        assert_eq!(l(0), (1, "Apprentice"));
        assert_eq!(l(99), (1, "Apprentice"));
        assert_eq!(l(100), (2, "Apprentice"));
        assert_eq!(l(300), (3, "Apprentice"));
        assert_eq!(l(1000), (5, "Journeyman"));
        assert_eq!(l(-50), (1, "Apprentice"));
        assert_eq!(l(i64::MAX), (99, "Grandmaster"));
        let v = level(340);
        assert_eq!((v.floor, v.next), (300, Some(600)));
        assert_eq!(level(i64::MAX).next, None);
    }

    #[test]
    fn closing_refs_keywords_and_lists() {
        assert_eq!(refs("Closes #12"), [12]);
        assert_eq!(refs("fixes: #1, #2 and #3"), [1, 2, 3]);
        assert_eq!(refs("Implemented #4 & #5."), [4, 5]);
        assert_eq!(refs("RESOLVING #6\nand later closes #7 #8"), [6, 7, 8]);
        assert_eq!(refs("(closes #9)"), [9]);
        assert_eq!(refs("Fix #10, see #11"), [10]);
    }

    #[test]
    fn closing_refs_ignores_non_keywords() {
        assert!(refs("see #3").is_empty());
        assert!(refs("disclose #3").is_empty());
        assert!(refs("closesx #3").is_empty());
        assert!(refs("closes #0").is_empty());
        assert!(refs("closes #99999999999").is_empty());
        assert!(refs("closes #12abc").is_empty());
        assert!(refs("closes 12").is_empty());
        assert!(refs("closes").is_empty());
    }
}
