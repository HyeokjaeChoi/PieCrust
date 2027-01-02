//! Every safety decision in PieCrust. Pure: no files, network, processes or clock.
#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing, clippy::wildcard_enum_match_arm)]

pub mod agent;
pub mod approval;
pub mod browser;
pub mod cost;
pub mod display;
pub mod domain;
mod file;
pub mod git;
pub mod hooks;
pub mod host_command;
pub mod images;
pub mod launch;
pub mod llm;
pub mod makers;
pub mod mcp;
pub mod memory;
pub mod path;
pub mod plugin;
pub mod points;
pub mod pull;
pub mod push;
pub mod recovery;
pub mod search;
pub mod switched;
pub mod tls;
pub mod tunnel;
pub mod usage;

pub use file::{Policy, PolicyError, Repository};
