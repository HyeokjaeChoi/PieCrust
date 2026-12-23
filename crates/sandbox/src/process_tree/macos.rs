//! Both sides of the socket between the session process and the watcher of one command.
//!
//! The session process never writes to it. The watcher takes its end for the order to stop, and
//! writes one line when nothing of the command is left.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::{self, PipeReader, Read, Write};
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::time::{Duration, Instant};

use piecrust_policy::host_command::HostCommand;

use super::{End, Finished, GRACE, OUTPUT_LIMIT, Surroundings};
use crate::inside::{PIDS, ROUNDS};
use crate::os;

/// A process that left the command's session can hold its output open for ever.
const LAST_WORDS: Duration = Duration::from_secs(1);
/// Between two looks at who is still there.
const LOOK: Duration = Duration::from_millis(20);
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
    watcher
        .arg("host")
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
    os::detach(&mut watcher, &theirs);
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
        Finished {
            end: if gone { read(&report) } else { End::Unknown },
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

/// The watcher: `piecrust-inside host <program> <name> <argument>...`.
pub(crate) fn host(program: &OsString, name: &OsString, arguments: &[OsString]) -> ExitCode {
    let Ok(mut line) = os::lifeline_with_answer() else {
        return ExitCode::from(78);
    };
    let end = watch(&line, program, name, arguments);
    // If nobody listens, nobody has to know.
    drop(line.write_all(write(end).as_bytes()));
    ExitCode::SUCCESS
}

fn watch(line: &UnixStream, program: &OsString, name: &OsString, arguments: &[OsString]) -> End {
    let Ok(mut orders) = line.try_clone() else {
        return End::NotStarted(libc::EMFILE);
    };
    #[expect(
        clippy::disallowed_methods,
        reason = "the watcher starts the program it watches"
    )]
    let mut command = Command::new(program);
    command.arg0(name).args(arguments);
    os::lead_session(&mut command);
    let mut program = match command.spawn() {
        Ok(program) => program,
        Err(error) => return End::NotStarted(error.raw_os_error().unwrap_or(libc::EIO)),
    };
    let leader = program.id();

    let (died, events) = sync_channel(2);
    let ordered = died.clone();
    std::thread::spawn(move || {
        // Nothing is ever written: this returns when the session process lets go or is dead.
        while orders
            .read(&mut [0])
            .is_err_and(|error| error.kind() == io::ErrorKind::Interrupted)
        {}
        drop(ordered.send(Over::Ordered));
    });
    std::thread::spawn(move || {
        // An error means that there is no such child, and then it is over as well.
        drop(os::wait_for_death(leader));
        drop(died.send(Over::Died));
    });

    let over = events.recv().unwrap_or(Over::Ordered);
    // The program is not reaped yet, so its pid is the name of its session alone.
    if !end_session(leader.cast_signed()) {
        return End::Unknown;
    }
    let Ok(status) = program.wait() else {
        return End::Unknown;
    };
    match (over, status.code(), status.signal()) {
        (Over::Ordered, _, _) => End::Stopped,
        (Over::Died, Some(code), _) => End::Exited(code),
        (Over::Died, None, Some(signal)) => End::Killed(signal),
        (Over::Died, None, None) => End::Unknown,
    }
}

/// What the watcher waits for.
enum Over {
    /// The program is dead.
    Died,
    /// The session process let go, or is dead.
    Ordered,
}

/// Who runs in a session.
// ponytail: asks every pid, some 15 ms. `KERN_PROC_SESSION` exists in the headers only.
fn members(session: i32) -> impl Iterator<Item = i32> {
    (2..PIDS).filter(move |&pid| os::session_of(pid) == Some(session))
}

/// Asks everything in the session to end, and kills what has not after [`GRACE`]. Says whether
/// it is empty.
fn end_session(session: i32) -> bool {
    // Nothing is ever sent: this is a clock.
    let (_clock, tick) = sync_channel::<()>(0);
    let patience = Instant::now() + GRACE;
    let mut asked = BTreeSet::new();
    loop {
        let there: Vec<i32> = members(session).collect();
        if there.is_empty() {
            return true;
        }
        if Instant::now() >= patience {
            break;
        }
        for pid in there {
            if asked.insert(pid) {
                // One that is gone needs no signal, and one that is not ours is found again.
                drop(os::signal(pid, libc::SIGTERM));
                // A stopped one would hear it only when it goes on.
                drop(os::signal(pid, libc::SIGCONT));
            }
        }
        if tick.recv_timeout(LOOK) != Err(RecvTimeoutError::Timeout) {
            break;
        }
    }
    // A stopped process cannot fork, so nothing outruns the killing.
    (0..ROUNDS).any(|_| {
        members(session).for_each(|pid| drop(os::signal(pid, libc::SIGSTOP)));
        members(session).for_each(|pid| drop(os::signal(pid, libc::SIGKILL)));
        members(session).next().is_none()
    })
}
