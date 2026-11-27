//! Native git implementation in git's own on-disk layout.

pub mod index_pack;
pub mod loose;
pub mod object;
pub mod odb;
pub mod pack;
pub mod pktline;
pub mod receive_pack;
pub mod refs;
pub mod repo;
#[cfg(test)]
pub(crate) mod testutil;
pub mod upload_pack;
pub mod walk;

pub use gg_backend::{GitError, ObjectId};
