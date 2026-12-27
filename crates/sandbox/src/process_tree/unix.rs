//! Both sides of the socket between the session process and the watcher of one command.
//!
//! The session process never writes to it. The watcher takes its end for the order to stop. It
//! writes [`BEGUN`] when the command has its own session, and one line when nothing of the command
//! is left.

use std::ffi::OsStr;
use std::io::{self, PipeReader, Read, Write};
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use piecrust_policy::host_command::HostCommand;

use super::{End, Finished, OUTPUT_LIMIT, Surroundings};
use crate::os;

#[cfg(target_os = "linux")]
#[path = "watch_linux.rs"]
mod watch;
#[cfg(target_os = "macos")]
#[path = "watch_macos.rs"]
mod watch;

#[cfg(target_os = "linux")]
pub(crate) use watch::WATCHER;
#[cfg(target_os = "linux")]
pub use watch::end_leftovers;

/// A process that left the command's session can hold its output open for ever.
const LAST_WORDS: Duration = Duration::from_secs(1);
/// Jobs inside the sandbox wait for it: whoever looks at the sessions afterwards finds the job.
const BEGUN: &str = "started\n";
/// No report of a watcher is longer.
const REPORT: usize = 64;

/// A command that has started. Letting go of it stops it, like its [`Stop`].
#[derive(Debug)]
pub struct Running {
    watcher: Child,
    line: UnixStream,
    output: PipeReader,
}

/// Ends the command when it is dropped. Holding it does nothing.
#[derive(Debug)]
#[must_use]
pub struct Stop(UnixStream);

impl Drop for Stop {
    fn drop(&mut self) {
        // It fails only if the watcher is gone.
        drop(self.0.shutdown(Shutdown::Write));
    }
}

pub(super) fn run(
    command: &HostCommand,
    surroundings: &Surroundings<'_>,
) -> io::Result<(Running, Stop)> {
    let (line, theirs) = UnixStream::pair()?;
    // `detach` copies it onto descriptor 3. One that is 3 already would stay close-on-exec.
    #[cfg(target_os = "macos")]
    let theirs = if theirs.as_raw_fd() == 3 {
        theirs.try_clone()?
    } else {
        theirs
    };
    let stop = Stop(line.try_clone()?);
    let (output, writer) = io::pipe()?;
    #[expect(
        clippy::disallowed_methods,
        reason = "the one place that starts something outside the sandbox"
    )]
    let mut watcher = Command::new(surroundings.helper);
    watcher.arg("host");
    #[cfg(target_os = "linux")]
    watcher.arg(theirs.as_raw_fd().to_string());
    watcher
        .args([command.real(), command.program()])
        .args(command.arguments())
        .env_clear()
        .env("PATH", surroundings.path)
        .env("HOME", surroundings.home)
        .current_dir(surroundings.directory)
        .stdin(Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer);
    if let Some(language) = surroundings.language {
        watcher.env("LANG", language);
    }
    #[cfg(target_os = "macos")]
    os::detach(&mut watcher, &theirs);
    #[cfg(target_os = "linux")]
    os::hand_over(&mut watcher, vec![theirs.as_raw_fd()]);
    let watcher = watcher.spawn()?;
    Ok((
        Running {
            watcher,
            line,
            output,
        },
        stop,
    ))
}

impl Running {
    /// Blocks until nothing of the command is left, and reads its output meanwhile. A command
    /// that nobody waits for stops when its output is full.
    pub fn wait(mut self) -> Finished {
        let mut output = Tail::default();
        let mut report = Vec::new();
        let (mut writing, mut watched) = (true, true);
        // From when the watcher is gone.
        let mut last = None;
        while writing || watched {
            let limit = last.map(|last: Instant| last.saturating_duration_since(Instant::now()));
            if limit == Some(Duration::ZERO) {
                break;
            }
            let pair: [Option<&dyn AsRawFd>; 2] = [
                writing.then_some(&self.output as &dyn AsRawFd),
                watched.then_some(&self.line as &dyn AsRawFd),
            ];
            let Ok([wrote, said]) = os::readable(pair, limit) else {
                break;
            };
            if wrote {
                writing = output.read(&mut self.output);
            }
            if said {
                let mut bytes = [0; REPORT];
                let count = self.line.read(&mut bytes).unwrap_or(0);
                report.extend(bytes.iter().take(count));
                watched = count > 0 && report.len() <= REPORT;
                if !watched {
                    last = Some(Instant::now() + LAST_WORDS);
                }
            }
        }
        // It said its last word, or it is dead: it closes the socket in no other way.
        let gone = !watched && self.watcher.wait().is_ok();
        let end = if gone { read(&report) } else { End::Unknown };
        // Nobody else looks after what a dead watcher has left.
        #[cfg(target_os = "linux")]
        if end == End::Unknown {
            end_leftovers();
        }
        Finished {
            end,
            output: output.kept.split_off(0),
            left_out: output.left_out,
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        drop(self.line.shutdown(Shutdown::Write));
    }
}

/// The last bytes of a long text.
#[derive(Default)]
struct Tail {
    kept: Vec<u8>,
    left_out: u64,
}

impl Tail {
    /// Whether more can come.
    fn read(&mut self, from: &mut PipeReader) -> bool {
        let mut bytes = [0; 8192];
        let count = match from.read(&mut bytes) {
            Ok(count) => count,
            Err(error) => return error.kind() == io::ErrorKind::Interrupted,
        };
        self.kept.extend(bytes.iter().take(count));
        let over = self.kept.len().saturating_sub(OUTPUT_LIMIT);
        self.kept.drain(..over);
        self.left_out += over as u64;
        count > 0
    }
}

/// The command runs, in a session of its own.
fn begun(mut line: &UnixStream) {
    // If nobody listens, nobody has to know.
    drop(line.write_all(BEGUN.as_bytes()));
}

fn write(end: End) -> String {
    match end {
        End::Exited(code) => format!("exited {code}\n"),
        End::Killed(signal) => format!("killed {signal}\n"),
        End::Stopped => "stopped\n".to_owned(),
        End::NotStarted(error) => format!("failed {error}\n"),
        End::Unknown => String::new(),
    }
}

/// A watcher that was killed said nothing, or half a line.
fn read(report: &[u8]) -> End {
    let line = std::str::from_utf8(report).ok();
    let line = line.map(|line| line.strip_prefix(BEGUN).unwrap_or(line));
    let Some(line) = line.and_then(|line| line.strip_suffix('\n')) else {
        return End::Unknown;
    };
    if line == "stopped" {
        return End::Stopped;
    }
    let end = line.split_once(' ').and_then(|(word, number)| {
        let number = number.parse().ok()?;
        match word {
            "exited" => Some(End::Exited(number)),
            "killed" => Some(End::Killed(number)),
            "failed" => Some(End::NotStarted(number)),
            _ => None,
        }
    });
    end.unwrap_or(End::Unknown)
}

/// The watcher: `piecrust-inside host <program> <name> <argument>...`. On Linux the number of the
/// descriptor that is `line` comes before the program.
pub(crate) fn host(
    line: io::Result<UnixStream>,
    program: &OsStr,
    name: &OsStr,
    arguments: &[impl AsRef<OsStr>],
) -> ExitCode {
    let Ok(mut line) = line else {
        return ExitCode::from(78);
    };
    let end = watch::watch(&line, program, name, arguments);
    // If nobody listens, nobody has to know.
    drop(line.write_all(write(end).as_bytes()));
    ExitCode::SUCCESS
}
