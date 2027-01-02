//! Windows until its sandbox exists: the same names, and every start refuses.

use std::convert::Infallible;
use std::io;
use std::process::{ChildStderr, ChildStdin, ChildStdout};
#[cfg(not(unix))]
use std::time::Duration;

#[cfg(not(unix))]
use piecrust_core::{FilePath, Text};
use piecrust_policy::images::By as Painter;
use piecrust_policy::makers::Maker;
use piecrust_policy::search::By;
#[cfg(not(unix))]
use piecrust_protocol::files;
#[cfg(not(unix))]
use piecrust_protocol::instructions::Instructions;
#[cfg(not(unix))]
use piecrust_protocol::review::{Discarded, Review};
use piecrust_sandbox::{Ended, Settle};
use secrecy::SecretString;
use tokio::sync::mpsc;

use crate::approvals::{Approvals, Unasked};
use crate::{
    Brought, Costs, Left, NotBrought, NotStarted, Refusal, Start, Surroundings, WithoutGit,
};
#[cfg(unix)]
use crate::{Commits, Files, Hooks, Notes, Panel, Servers, Terminal};

/// Never made on this system.
#[derive(Debug, Clone)]
pub struct Commits(Infallible);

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
#[cfg(not(unix))]
#[derive(Debug, Clone)]
pub struct Files(Infallible);

#[cfg(not(unix))]
impl Files {
    pub fn names(&self, _patience: Duration) -> Result<files::Files, String> {
        match self.0 {}
    }

    pub fn folders(
        &self,
        _paths: &[FilePath],
        _patience: Duration,
    ) -> Result<files::Folders, String> {
        match self.0 {}
    }

    pub fn file(&self, _path: &FilePath, _patience: Duration) -> Result<files::File, String> {
        match self.0 {}
    }

    pub fn review(&self, _asked: &Review, _patience: Duration) -> Result<Vec<Discarded>, String> {
        match self.0 {}
    }

    pub fn marked(&self, _shown: Instructions) -> Instructions {
        match self.0 {}
    }

    pub fn confirm(&self, _shown: &Instructions, _name: &Text, _on: bool) -> Result<(), String> {
        match self.0 {}
    }
}

/// Never made without a sandbox.
#[cfg(not(unix))]
#[derive(Debug, Clone)]
pub struct Attachments {
    never: Infallible,
}

#[cfg(not(unix))]
impl Attachments {
    pub fn keep(&self, _name: &str, _bytes: &[u8]) -> std::io::Result<std::path::PathBuf> {
        match self.never {}
    }
}

/// Never made on this system.
#[cfg(not(unix))]
#[derive(Debug, Clone)]
pub struct Notes(Infallible);

#[cfg(not(unix))]
impl Notes {
    pub fn answer(
        &self,
        _asked: &piecrust_protocol::memory::Remember,
    ) -> Result<piecrust_protocol::memory::Memory, String> {
        match self.0 {}
    }
}

/// Never made on this system.
#[cfg(not(unix))]
#[derive(Debug, Clone)]
pub struct Terminal(Infallible);

#[cfg(not(unix))]
impl Terminal {
    pub async fn answer(
        &self,
        _ask: &piecrust_protocol::terminal::TerminalAsk,
    ) -> Result<piecrust_protocol::terminal::Screen, String> {
        match self.0 {}
    }
}

/// Never made on this system.
#[cfg(not(unix))]
#[derive(Debug, Clone)]
pub struct Servers(Infallible);

#[cfg(not(unix))]
impl Servers {
    pub fn offer(&self, _port: u16) -> Result<String, String> {
        match self.0 {}
    }

    pub fn withdraw(&self, _port: u16) {
        match self.0 {}
    }
}

/// Never made on this system.
#[cfg(not(unix))]
#[derive(Debug, Clone)]
pub struct Panel(Infallible);

/// Never made on this system.
#[cfg(not(unix))]
#[derive(Debug, Clone)]
pub struct Hooks(Infallible);

#[cfg(not(unix))]
impl Hooks {
    pub fn at_start(&self) -> Option<&str> {
        match self.0 {}
    }

    pub fn secret(&self) -> Option<&str> {
        match self.0 {}
    }

    pub fn answer(
        &self,
        _asked: &piecrust_protocol::plugins::Manage,
    ) -> Result<piecrust_protocol::plugins::Plugins, String> {
        match self.0 {}
    }

    pub fn folder(&self, _path: &str) -> Result<piecrust_protocol::plugins::Candidate, String> {
        match self.0 {}
    }

    pub fn file(&self, _hash: &Text, _path: &Text) -> Result<Text, String> {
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
    pub unasked: mpsc::Receiver<Unasked>,
    pub costs: Option<Costs>,
    pub uses_lfs: bool,
    pub no_memory: Option<String>,
    pub model: Result<String, String>,
    pub chosen: bool,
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
pub fn llm_key(_kept: &std::path::Path, _maker: &'static Maker) -> Result<SecretString, Refusal> {
    Err(unsupported())
}

/// Refuses: this system has no sandbox yet, so nothing needs the token.
pub fn git_token(_kept: &std::path::Path) -> Result<Option<SecretString>, String> {
    Err(unsupported().to_string())
}

/// Refuses: this system has no sandbox yet, so nothing needs the token.
pub fn mcp_token(
    _kept: &std::path::Path,
    _address: &piecrust_policy::mcp::Address,
) -> Result<Option<SecretString>, String> {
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

    pub async fn plan(&self, _plans: bool) -> io::Result<()> {
        match self.never {}
    }

    pub async fn advice(&self, _on: bool) -> io::Result<()> {
        match self.never {}
    }

    pub fn opening(&self, _model: &str) -> Option<std::future::Ready<Result<(), Refusal>>> {
        match self.never {}
    }

    pub fn choose(&self, _model: Option<&str>) {
        match self.never {}
    }

    pub fn opening_search(
        &self,
        _by: &'static By,
    ) -> Option<std::future::Ready<Result<(), Refusal>>> {
        match self.never {}
    }

    pub fn search(&self, _by: Option<&'static By>) {
        match self.never {}
    }

    pub fn opening_images(
        &self,
        _by: &'static Painter,
    ) -> Option<std::future::Ready<Result<(), Refusal>>> {
        match self.never {}
    }

    pub fn images(&self, _by: Option<&'static Painter>) {
        match self.never {}
    }

    pub fn instructions(&self) -> &piecrust_protocol::instructions::Instructions {
        match self.never {}
    }

    pub fn slow_end(&self) -> bool {
        match self.never {}
    }

    pub fn without_git(&self) -> Option<&WithoutGit> {
        match self.never {}
    }

    pub fn surroundings(&self) -> Surroundings {
        match self.never {}
    }

    pub fn attachments(&self) -> crate::Attachments {
        match self.never {}
    }

    pub fn files(&self) -> Files {
        match self.never {}
    }

    pub fn notes(&self) -> Notes {
        match self.never {}
    }

    pub fn terminal(&self) -> crate::Terminal {
        match self.never {}
    }

    pub fn servers(&self) -> Servers {
        match self.never {}
    }

    pub fn panel(&self) -> Panel {
        match self.never {}
    }

    pub fn hooks(&self) -> Hooks {
        match self.never {}
    }

    pub fn commits(&self) -> Option<Commits> {
        match self.never {}
    }

    pub fn end(self) -> (Ended, Left) {
        match self.never {}
    }
}
