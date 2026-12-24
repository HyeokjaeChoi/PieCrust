//! One approved host command: started outside the sandbox, and ended with all that it started.
//!
//! ```no_run
//! # use piecrust_policy::{approval::Approved, host_command::HostCommand};
//! # fn example(approved: Approved<HostCommand>) -> std::io::Result<()> {
//! use piecrust_sandbox::process_tree::{Surroundings, run};
//! let (running, stop) = run(approved, &Surroundings {
//!     helper: "/path/to/piecrust-inside".as_ref(),
//!     directory: "/work/project".as_ref(),
//!     path: "/usr/bin:/bin".as_ref(),
//!     home: "/Users/me".as_ref(),
//!     language: None,
//! })?;
//! // Whoever holds `stop` ends the command by letting go of it. Meanwhile, off the runtime:
//! let finished = running.wait();
//! # drop(stop);
//! # Ok(()) }
//! ```
//!
//! The approval is the only way in, and it is used up:
//!
//! ```compile_fail,E0308
//! # use piecrust_policy::host_command::HostCommand;
//! # use piecrust_sandbox::process_tree::{Surroundings, run};
//! # fn example(command: HostCommand, surroundings: &Surroundings<'_>) {
//! let _ = run(command, surroundings);
//! # }
//! ```
//!
//! ```compile_fail,E0382
//! # use piecrust_policy::{approval::Approved, host_command::HostCommand};
//! # use piecrust_sandbox::process_tree::{Surroundings, run};
//! # fn example(approved: Approved<HostCommand>, surroundings: &Surroundings<'_>) {
//! let _ = run(approved, surroundings);
//! let _ = run(approved, surroundings);
//! # }
//! ```
//!
//! # How it ends
//!
//! `piecrust-inside host` stands between the session process and the command. The command leads
//! an operating system session of its own. When the program exits, when its [`Stop`] is let go,
//! and when the session process dies, even by SIGKILL, the watcher sends SIGTERM to every process
//! of the command, waits [`GRACE`], and kills what is left. Only then does it report.
//!
//! - macOS: the processes of a command are those in its session. One that calls `setsid` itself
//!   gets away, and so does everything if the watcher is killed.
//! - Linux: they are all that descend from the program, also those that call `setsid` and lose
//!   their parents. So a server that the command leaves in the background, like Gradle's, ends
//!   with it. If the watcher is killed, `end_leftovers` finds them: this process calls it once it
//!   notices, and the next session before it starts. What gets away is a process of another user,
//!   as `sudo` starts them, and if the watcher is killed also one that changes the
//!   `RLIMIT_MSGQUEUE` it was given.
//!
//! What the command asked a daemon to do, like a container or a simulator, never was part of it.

use std::ffi::OsStr;
use std::io;
use std::path::Path;
use std::time::Duration;

use piecrust_policy::approval::Approved;
use piecrust_policy::host_command::HostCommand;

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[path = "process_tree/unix.rs"]
pub(crate) mod system;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
#[path = "process_tree/unsupported.rs"]
mod system;

/// The bytes of output that are kept, from the end: what went wrong is said last. pi's own shell
/// tool gives a model as much.
pub const OUTPUT_LIMIT: usize = 50 * 1024;
/// Between SIGTERM and SIGKILL. `docker compose` takes ten seconds to stop its containers.
pub const GRACE: Duration = Duration::from_secs(15);

/// All that a command gets besides what was approved. Its environment is `PATH`, `HOME` and
/// `LANG` from here and nothing else.
#[derive(Debug, Clone, Copy)]
pub struct Surroundings<'a> {
    /// `piecrust-inside`, or a program that acts as it.
    pub helper: &'a Path,
    /// The directory that was approved, looked at just now.
    pub directory: &'a Path,
    /// The search path without the directories that the sandbox can write.
    pub path: &'a OsStr,
    pub home: &'a Path,
    pub language: Option<&'a OsStr>,
}

/// How a command ended, and what it wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
    pub end: End,
    /// Stdout and stderr in the order in which they came, at most the last [`OUTPUT_LIMIT`]
    /// bytes. Nothing in it can be believed.
    pub output: Vec<u8>,
    /// The bytes before `output` that were thrown away.
    pub left_out: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// The program exited with this code. Nothing of the command is left, and so for every
    /// other end but [`Unknown`](Self::Unknown).
    Exited(i32),
    /// A signal ended the program, and it was not ours.
    Killed(i32),
    /// Its [`Stop`] was let go before the program was done.
    Stopped,
    /// The system did not start the program, with this error number. Nothing ran.
    NotStarted(i32),
    /// It ran, or may have. Something of it may be left.
    Unknown,
}

/// Starts the program of an approved command, once.
///
/// The file that runs is the real one that was approved, under the name that was found. It has
/// the approved arguments, an empty stdin, no controlling terminal and no other descriptor of
/// this process. An error means that nothing ran.
pub fn run(
    approved: Approved<HostCommand>,
    surroundings: &Surroundings<'_>,
) -> io::Result<(Running, Stop)> {
    let (_, command) = approved.into_parts();
    system::run(&command, surroundings)
}

#[cfg(target_os = "linux")]
pub use system::end_leftovers;
pub use system::{Running, Stop};
