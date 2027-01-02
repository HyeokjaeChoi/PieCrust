//! Windows outside WSL2: the same names, and every start refuses.

use std::convert::Infallible;
use std::io;
use std::path::Path;
use std::process::{ChildStderr, ChildStdin, ChildStdout, ExitCode};
use std::time::Duration;

use piecrust_policy::Policy;

use crate::{Ended, Inputs, Reading, Refusal, RuleGroup, Settle, UNSUPPORTED, Work};

/// Never made on this system.
#[derive(Debug)]
pub struct Cleared(Infallible);

/// Never made on this system.
#[derive(Debug)]
pub struct Running {
    pub stdin: Option<ChildStdin>,
    pub stdout: Option<ChildStdout>,
    pub stderr: Option<ChildStderr>,
    never: Infallible,
}

/// Refuses: this system has no sandbox.
pub fn check(_inputs: &Inputs, _policy: &Policy) -> Result<(), Refusal> {
    Err(Refusal::Unsupported)
}

/// Refuses: this system has no sandbox.
pub fn clear(_inputs: &Inputs, _policy: &Policy) -> Result<Cleared, Refusal> {
    Err(Refusal::Unsupported)
}

/// Fails: no session has run on this system.
pub fn remove(_directory: &Path, _patience: Duration) -> io::Result<()> {
    Err(io::Error::new(io::ErrorKind::Unsupported, UNSUPPORTED))
}

#[doc(hidden)]
pub fn refusal_without(_inputs: &Inputs, _policy: &Policy, _group: RuleGroup) -> Option<Refusal> {
    Some(Refusal::Unsupported)
}

/// Fails: this system has no sandbox.
pub fn read_repository(_reading: &Reading<'_>, _arguments: &[&str]) -> io::Result<Running> {
    Err(io::Error::new(io::ErrorKind::Unsupported, UNSUPPORTED))
}

/// Fails: this system has no sandbox.
pub fn record_repository(_reading: &Reading<'_>, _arguments: &[&str]) -> io::Result<Running> {
    Err(io::Error::new(io::ErrorKind::Unsupported, UNSUPPORTED))
}

/// Fails: this system has no sandbox.
pub fn read_files(
    _work: &Work<'_>,
    _developer_dir: &Path,
    _helper: &Path,
    _arguments: &[&str],
) -> io::Result<Running> {
    Err(io::Error::new(io::ErrorKind::Unsupported, UNSUPPORTED))
}

/// Fails: this system has no sandbox.
pub fn write_files(_work: &Work<'_>, _developer_dir: &Path, _helper: &Path) -> io::Result<Running> {
    Err(io::Error::new(io::ErrorKind::Unsupported, UNSUPPORTED))
}

/// Refuses: this system has no sandbox.
pub fn harden_process() -> io::Result<()> {
    Err(io::Error::new(io::ErrorKind::Unsupported, UNSUPPORTED))
}

#[doc(hidden)]
pub fn inside() -> ExitCode {
    ExitCode::FAILURE
}

impl Cleared {
    pub fn slow_end(&self) -> bool {
        match self.0 {}
    }

    pub fn spawn(
        self,
        _program: &Path,
        _arguments: &[&str],
        _environment: &[(&str, &str)],
    ) -> io::Result<Running> {
        match self.0 {}
    }
}

impl Running {
    pub fn wait(&mut self) -> io::Result<Ended> {
        match self.never {}
    }

    pub fn settle(&self, _ends: Settle) -> fn() -> io::Result<()> {
        match self.never {}
    }

    pub fn end(self) -> io::Result<Ended> {
        match self.never {}
    }
}
