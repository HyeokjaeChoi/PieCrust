//! CP-07: deny wins, and no other spelling of a path or host gets around it.
//!
//! Expected values are constants or stated properties, never output of the crate.
//! Each name says what is broken when the test fails.

mod collisions;
mod file;
mod hello;
mod host;
mod path;
mod properties;
mod tunnel;

use piecrust_policy::path::PathFlavor;
use piecrust_policy::{Policy, PolicyError};

/// A broken fixture fails the test through `?`.
type Fixture = Result<(), String>;

/// Reads a policy file on a disk where every path is stored as the file spells it and
/// nothing is a symlink.
fn parse(text: &str, flavor: PathFlavor) -> Result<Policy, PolicyError> {
    Policy::parse(text, flavor, |path| Some(path.to_owned()))
}

fn policy(flavor: PathFlavor, text: &str) -> Result<Policy, String> {
    parse(text, flavor).map_err(|error| format!("fixture policy: {error:?}"))
}
