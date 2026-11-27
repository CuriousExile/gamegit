//! Deterministic scoring of code changes by the functionality they add.
//!
//! Pure library: output depends only on the [`ScoreInput`] and the [`ScoringProfile`].

pub mod classify;
pub mod model;
pub mod profile;
pub mod revert;

pub use classify::{FileClass, Language, analysable_path, classify};
pub use model::*;
pub use profile::{SCORER_VERSION, ScoringProfile, curve};
pub mod engine;
pub mod fallback;
pub mod features;
pub mod lang;
pub mod matching;
pub mod tree;
pub mod units;

pub use engine::{
    Assessment, Assessor, DeterministicAssessor, Scorer, UnitChange, known_shapes, score,
};
pub use revert::is_revert_of;
