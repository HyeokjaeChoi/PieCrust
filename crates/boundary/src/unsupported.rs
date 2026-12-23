//! Linux and Windows until their sandboxes exist: the same names, and every start refuses.

use std::convert::Infallible;
use std::io;
use std::process::{ChildStderr, ChildStdin, ChildStdout};
#[cfg(not(unix))]
use std::time::Duration;

use piecrust_sandbox::{Ended, Settle};
use secrecy::SecretString;
use tokio::sync::mpsc;

#[cfg(unix)]
use crate::Commits;
use crate::approvals::Approvals;
use crate::{Brought, Left, NotBrought, NotStarted, Refusal, Start, Surroundings, WithoutGit};

/// Never made on this system.
#[cfg(not(unix))]
#[derive(Debug, Clone)]
pub struct Commits(Infallible);

#[cfg(not(unix))]
impl Commits {
    pub fn bring_out(&self) -> Result<Vec<Brought>, NotBrought> {
        match self.0 {}
    }

    pub fn changes(&self, _patience: Duration) -> Result<piecrust_protocol::Changes, String> {
        match self.0 {}
    }

    pub fn git(
        &self,
        _pushes: Vec<piecrust_protocol::git::Push>,
        _patience: Duration,
    ) -> Result<piecrust_protocol::git::Git, String> {
        match self.0 {}
    }

    pub fn bring_all_out(&self) -> Result<Vec<Brought>, NotBrought> {
        match self.0 {}
    }
}

/// Never made on this system.
#[derive(Debug)]
pub struct Started {
    pub stdin: Option<ChildStdin>,
    pub stdout: Option<ChildStdout>,
    pub stderr: Option<ChildStderr>,
    pub approvals: Approvals,
    pub brought: mpsc::Receiver<Result<Vec<Brought>, NotBrought>>,
    pub uses_lfs: bool,
    pub earlier: Vec<Left>,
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

/// Refuses: this system has no sandbox yet, so nothing needs the token.
pub fn git_token() -> Result<Option<SecretString>, String> {
    Err(unsupported().to_string())
}

/// Refuses: this system has no sandbox yet.
pub async fn start(_start: Start) -> Result<Started, NotStarted> {
    Err(unsupported().into())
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

    pub fn surroundings(&self) -> Surroundings {
        match self.never {}
    }

    pub fn commits(&self) -> Option<Commits> {
        match self.never {}
    }

    pub fn end(self) -> (Ended, Left) {
        match self.never {}
    }
}
