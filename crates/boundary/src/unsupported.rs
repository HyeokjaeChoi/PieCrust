//! Linux and Windows until their sandboxes exist: the same names, and every start refuses.

use std::convert::Infallible;
use std::fmt;
use std::io;
use std::process::{ChildStderr, ChildStdin, ChildStdout};

use piecrust_sandbox::{Ended, Settle};
use secrecy::SecretString;

use crate::{Refusal, Start};

/// Never made on this system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotRemoved {
    never: Infallible,
}

impl fmt::Display for NotRemoved {
    fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.never {}
    }
}

/// Never made on this system.
#[derive(Debug)]
pub struct Started {
    pub stdin: Option<ChildStdin>,
    pub stdout: Option<ChildStdout>,
    pub stderr: Option<ChildStderr>,
    pub not_removed: Vec<NotRemoved>,
    never: Infallible,
}

fn unsupported() -> Refusal {
    Refusal::Sandbox(piecrust_sandbox::Refusal::Unsupported)
}

/// Refuses: this system has no sandbox yet.
pub fn harden() -> Result<(), Refusal> {
    piecrust_sandbox::harden_process().map_err(|error| Refusal::Process(error.to_string()))
}

/// Refuses: this system has no sandbox yet, so nothing needs the key.
pub fn llm_key() -> Result<SecretString, Refusal> {
    Err(unsupported())
}

/// Refuses: this system has no sandbox yet.
pub async fn start(_start: Start) -> Result<Started, Refusal> {
    Err(unsupported())
}

impl Started {
    pub async fn way_out_lost(&self) {
        match self.never {}
    }

    pub async fn settle(&self, _ends: Settle) -> io::Result<()> {
        match self.never {}
    }

    pub fn end(self) -> (Ended, Option<NotRemoved>) {
        match self.never {}
    }
}
