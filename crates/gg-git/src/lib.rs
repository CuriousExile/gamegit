//! Native git implementation in git's own on-disk layout.

pub mod loose;
pub mod object;
pub mod odb;
pub mod pack;
pub mod refs;
pub mod repo;
#[cfg(test)]
pub(crate) mod testutil;

pub use gg_backend::{GitError, ObjectId};
