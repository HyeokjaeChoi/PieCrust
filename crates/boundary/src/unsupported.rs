//! Linux and Windows until their sandboxes exist: the same names, and every start refuses.

use std::convert::Infallible;
use std::io;
use std::path::PathBuf;
use std::process::{ChildStderr, ChildStdin, ChildStdout};

use piecrust_sandbox::{Ended, Settle};
use secrecy::SecretString;

#[cfg(unix)]
use crate::Commits;
use crate::{Brought, NotRemoved, Refusal, Start, WithoutGit};

/// Never made on this system.
#[cfg(not(unix))]
#[derive(Debug, Clone)]
pub struct Commits(Infallible);

#[cfg(not(unix))]
impl Commits {
    pub fn bring_out(&self) -> Result<Vec<Brought>, crate::NotBrought> {
        match self.0 {}
    }

    pub fn bring_all_out(&self) -> Result<Vec<Brought>, crate::NotBrought> {
        match self.0 {}
    }
}

/// Never made on this system.
#[derive(Debug)]
pub struct Started {
    pub stdin: Option<ChildStdin>,
    pub stdout: Option<ChildStdout>,
    pub stderr: Option<ChildStderr>,
    pub recovered: Vec<(PathBuf, Brought)>,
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

    pub fn without_git(&self) -> Option<&WithoutGit> {
        match self.never {}
    }

    pub fn commits(&self) -> Option<Commits> {
        match self.never {}
    }

    pub fn end(self) -> (Ended, Vec<Brought>, Option<NotRemoved>) {
        match self.never {}
    }
}
