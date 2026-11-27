//! Native git implementation in git's own on-disk layout.

pub mod loose;
pub mod object;
pub mod odb;
pub mod pack;
#[cfg(test)]
pub(crate) mod testutil;

pub use gg_backend::{GitError, ObjectId};
