//! Linux and Windows until M4: no host command starts.

use std::convert::Infallible;
use std::io;

use piecrust_policy::host_command::HostCommand;

use super::{Finished, Surroundings};

/// Never made on this system.
#[derive(Debug)]
pub struct Running(Infallible);

/// Never made on this system.
#[derive(Debug)]
pub struct Stop {
    never: Infallible,
}

impl Drop for Stop {
    fn drop(&mut self) {
        match self.never {}
    }
}

pub(super) fn run(
    _command: &HostCommand,
    _surroundings: &Surroundings<'_>,
) -> io::Result<(Running, Stop)> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "PieCrust runs no host command on this operating system yet",
    ))
}

impl Running {
    pub fn wait(self) -> Finished {
        match self.0 {}
    }
}
