//! Versioned scoring constants.

use serde::{Deserialize, Serialize};

/// Bump whenever a constant or behaviour change alters any score.
pub const SCORER_VERSION: u32 = 1;

/// All scoring constants. Points are milli-points; fields ending in `_permille` are ‰.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScoringProfile {
    pub outcome: u64,
    pub surface: u64,
    pub integration: u64,
    pub data: u64,
    pub statement: u64,
    pub statement_cap_per_unit: u64,
    pub removal_per_unit: u64,
    pub removal_cap: u64,
    pub refactor_permille: u64,
    pub moved_permille: u64,
    pub duplicate_permille: u64,
    pub test_permille: u64,
    pub markup_permille: u64,
    pub fallback_permille: u64,
    pub fallback_cap_per_file: u64,
    pub reach_step_permille: u64,
    pub reach_cap_permille: u64,
    /// Minimum production-code points (milli) a module needs to count toward reach.
    pub reach_min_module: u64,
    /// Segments `(upper bound in raw milli, slope ‰)`, ascending; last bound is `u64::MAX`.
    pub curve: Vec<(u64, u64)>,
    pub history_window_days: u32,
    pub duplicate_min_nodes: u32,
    pub similarity_permille: u64,
    /// Budget of unit-pair similarity comparisons per change.
    pub max_similarity_pairs: u64,
    pub max_file_bytes: usize,
    pub max_depth: usize,
    /// Ceiling for one file's cumulative value (milli), history included.
    pub max_points_per_file: u64,
}

impl Default for ScoringProfile {
    fn default() -> Self {
        ScoringProfile {
            outcome: 3000,
            surface: 2000,
            integration: 2000,
            data: 1000,
            statement: 250,
            statement_cap_per_unit: 5_000,
            removal_per_unit: 1000,
            removal_cap: 5000,
            refactor_permille: 400,
            moved_permille: 0,
            duplicate_permille: 100,
            test_permille: 150,
            markup_permille: 500,
            fallback_permille: 200,
            fallback_cap_per_file: 10_000,
            reach_step_permille: 100,
            reach_cap_permille: 1500,
            reach_min_module: 3000,
            curve: vec![
                (15_000, 1000),
                (60_000, 600),
                (150_000, 350),
                (u64::MAX, 200),
            ],
            history_window_days: 14,
            duplicate_min_nodes: 12,
            similarity_permille: 600,
            max_similarity_pairs: 200_000,
            max_file_bytes: 1_000_000,
            max_depth: 400,
            max_points_per_file: 100_000,
        }
    }
}

/// Piecewise-linear concave value of `raw` milli-points (diminishing returns),
/// never above `max_points_per_file`.
pub fn curve(profile: &ScoringProfile, raw: u64) -> u64 {
    let mut out: u128 = 0;
    let mut lower: u64 = 0;
    for &(upper, slope) in &profile.curve {
        if raw <= lower {
            break;
        }
        let span = raw.min(upper) - lower;
        out += span as u128 * slope as u128 / 1000;
        lower = upper;
    }
    // A file's cumulative value is capped (history included), so no single file can dominate.
    out.min(profile.max_points_per_file as u128) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_is_concave_and_exact() {
        let p = ScoringProfile::default();
        assert_eq!(curve(&p, 0), 0);
        assert_eq!(curve(&p, 15_000), 15_000);
        assert_eq!(curve(&p, 30_000), 24_000);
        assert_eq!(curve(&p, 60_000), 42_000);
        let grid: Vec<u64> = (0..40).map(|i| i * 7_919).collect();
        for w in grid.windows(2) {
            assert!(curve(&p, w[0]) <= curve(&p, w[1]));
        }
        for &a in &grid {
            for &b in &grid {
                assert!(curve(&p, a + b) <= curve(&p, a) + curve(&p, b), "{a} {b}");
            }
        }
        assert!(curve(&p, u64::MAX / 2) > 0);
    }
}
