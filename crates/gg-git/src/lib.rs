//! Native git implementation in git's own on-disk layout.

pub mod loose;
pub mod object;
#[cfg(test)]
pub(crate) mod testutil;

pub use gg_backend::{GitError, ObjectId};
