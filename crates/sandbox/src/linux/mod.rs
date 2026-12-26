//! Linux, and so WSL2: `bwrap` with an empty root, a system call filter, and a relay as the way
//! out.

use std::io::{self, Read, Write};
use std::process::{ChildStderr, ChildStdout};
use std::sync::mpsc::sync_channel;
use std::thread;
use std::time::Duration;

mod git;
mod inside;
mod mounts;
mod options;
mod relay;
mod remove;
mod scan;
mod seccomp;
mod serve;
mod start;

pub use crate::os::user_id;
pub use git::{HOST_OBJECTS, read_files, read_repository, record_repository, write_files};
pub use inside::inside;
pub(crate) use inside::{State, state};
pub use remove::remove;
pub(crate) use start::unguessable;
pub use start::{
    Cleared, Running, check, clear, clear_for_terminal, harden_process, refusal_without,
};

/// One part of the sandbox. The probe must notice the loss of each.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleGroup {
    PrivateRoot,
    Processes,
    Network,
    Ipc,
    Privileges,
    NewSession,
    Seccomp,
    PolicyRead,
    ReadOnly,
    Writable,
    PolicyWrite,
    Injected,
    Git,
    NestedGit,
    DotEnv,
    Proxy,
    LoopbackPorts,
    PolicyDenied,
}

/// Reads both pipes of a process to their ends: stdout into `sink`, of stderr the start. Fails
/// if stdout holds more than `limit` bytes or the ends do not come in time. The process may
/// then still run, and the caller ends it.
fn read_all<S: Write + Send + 'static>(
    stdout: Option<ChildStdout>,
    stderr: Option<ChildStderr>,
    mut sink: S,
    limit: u64,
    time: Duration,
) -> io::Result<(S, String)> {
    let (tell, told) = sync_channel(1);
    let read = move || {
        thread::scope(|scope| {
            let listening = scope.spawn(move || {
                let mut said = Vec::new();
                if let Some(mut stderr) = stderr {
                    stderr.by_ref().take(4096).read_to_end(&mut said)?;
                    // The rest is thrown away, but a program that is not read would wait.
                    io::copy(&mut stderr, &mut io::sink())?;
                }
                io::Result::Ok(String::from_utf8_lossy(&said).into_owned())
            });
            if let Some(stdout) = stdout
                && io::copy(&mut stdout.take(limit + 1), &mut sink)? > limit
            {
                return Err(io::Error::other(format!(
                    "it wrote more than {limit} bytes"
                )));
            }
            let said = listening
                .join()
                .map_err(|_| io::Error::other("the reader of stderr is gone"))??;
            Ok((sink, said))
        })
    };
    // The receiver is gone if the time was up.
    thread::Builder::new().spawn(move || drop(tell.send(read())))?;
    told.recv_timeout(time)
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "it did not end in time"))?
}
