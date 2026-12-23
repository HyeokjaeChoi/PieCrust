//! Every safety decision in PieCrust. Pure: no files, network, processes or clock.
#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing, clippy::wildcard_enum_match_arm)]

pub mod approval;
pub mod display;
pub mod domain;
mod file;
pub mod launch;
pub mod llm;
pub mod path;
pub mod recovery;

pub use file::{Policy, PolicyError, Repository};
