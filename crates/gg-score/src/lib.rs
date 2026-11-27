//! Deterministic scoring of code changes by the functionality they add.
//!
//! Pure library: output depends only on the [`ScoreInput`] and the [`ScoringProfile`].

pub mod classify;
pub mod model;
pub mod profile;

pub use classify::{FileClass, Language, classify};
pub use model::*;
pub use profile::{SCORER_VERSION, ScoringProfile, curve};
pub mod features;
pub mod lang;
pub mod tree;
pub mod units;
