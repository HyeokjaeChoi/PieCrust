//! The watcher of one command on Linux: every process that loses its parent falls to it, so
//! nothing of the command gets away from it. And the search for what a killed watcher has left.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read};
use std::os::unix::net::UnixStream;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, ExitStatus};
use std::sync::mpsc::sync_channel;
use std::thread;
use std::time::{Duration, Instant};

use crate::linux::{State, state};
use crate::os;
use crate::process_tree::{End, GRACE};

/// Between two looks at who is still there.
const LOOK: Duration = Duration::from_millis(20);
/// How long the killing goes on. A process that waits for a disk dies only after that.
const KILLING: Duration = Duration::from_secs(5);

/// The soft limit on the memory for POSIX message queues that every process of a command inherits.
/// It is the mark by which a later session finds what is left when the watcher was killed: neither
/// `setsid` nor a new parent takes it away. The usual limit is 819 200 bytes, so no program
/// misses anything.
const COMMAND: u64 = 819_117;
/// The same for a watcher, and for a sandbox, where code could take the mark of a command. What is
/// below a living one of either is looked after.
pub(crate) const WATCHER: u64 = 819_118;

/// A number and when the process with it started.
type Process = (i32, u64);

/// What the watcher waits for.
enum Over {
    /// The program is dead.
    Died(ExitStatus),
    /// Nothing of the command is left.
    Empty,
    /// The session process let go, or is dead.
    Ordered,
}

pub(super) fn watch(
    line: &UnixStream,
    program: &OsStr,
    name: &OsStr,
    arguments: &[impl AsRef<OsStr>],
) -> End {
    let not_started =
        |error: &io::Error| End::NotStarted(error.raw_os_error().unwrap_or(libc::EIO));
    let (tell, events) = sync_channel(3);
    let (begin, begun) = sync_channel(1);
    let ready = || {
        // Only SIGKILL ends this process before it is done.
        os::block_signals()?;
        os::adopt_orphans()?;
        let mut orders = line.try_clone()?;
        let ordered = tell.clone();
        thread::Builder::new().spawn(move || {
            // Nothing is ever written: this returns when the session process lets go or is dead.
            while orders
                .read(&mut [0])
                .is_err_and(|error| error.kind() == io::ErrorKind::Interrupted)
            {}
            drop(ordered.send(Over::Ordered));
        })?;
        thread::Builder::new().spawn(move || {
            let Ok(program) = begun.recv() else { return };
            while let Ok((pid, status)) = os::wait_any() {
                if pid == program {
                    drop(tell.send(Over::Died(status)));
                }
            }
            // It has no child any more. Whoever dies leaves its own children to it first.
            drop(tell.send(Over::Empty));
        })
    };
    if let Err(error) = ready() {
        return not_started(&error);
    }
    // Without the mark all is as it should be until somebody kills this process.
    drop(os::limit_message_queues(WATCHER));

    #[expect(
        clippy::disallowed_methods,
        reason = "the watcher starts the program it watches"
    )]
    let mut command = Command::new(program);
    command.arg0(name).args(arguments);
    os::lead_session(&mut command);
    os::limit_program(&mut command, COMMAND, None);
    os::enter_program(&mut command, None);
    match command.spawn() {
        Ok(program) => drop(begin.send(program.id().cast_signed())),
        Err(error) => return not_started(&error),
    }
    super::begun(line);

    let end = match events.recv() {
        Ok(Over::Ordered) => End::Stopped,
        Ok(Over::Died(status)) => match (status.code(), status.signal()) {
            (Some(code), _) => End::Exited(code),
            (None, Some(signal)) => End::Killed(signal),
            (None, None) => End::Unknown,
        },
        Ok(Over::Empty) | Err(_) => End::Unknown,
    };
    let empty = |_| matches!(events.recv_timeout(LOOK), Ok(Over::Empty));
    if end_all(descendants, empty) {
        end
    } else {
        End::Unknown
    }
}

/// Ends what is left of host commands whose watcher was killed, in whichever session they ran.
///
/// Call it off the runtime. It takes some milliseconds, and up to twenty seconds if something is
/// there that does not end when it is asked to.
pub fn end_leftovers() {
    // Nothing is ever sent: this is a clock.
    let (_clock, tick) = sync_channel::<()>(0);
    let mut found = false;
    end_all(leftovers, |none| {
        // While they die, one look can miss one of them.
        let over = none && !found;
        found = !none;
        over || tick.recv_timeout(LOOK).is_ok()
    });
}

/// Asks all that `find` names to end, and kills what has not after [`GRACE`]. After each look
/// `over` hears whether nobody was found, waits a little and says whether this is over.
fn end_all(find: impl Fn() -> Vec<Process>, mut over: impl FnMut(bool) -> bool) -> bool {
    let start = Instant::now();
    let mut asked = BTreeSet::new();
    while start.elapsed() < GRACE + KILLING {
        let there = find();
        if start.elapsed() < GRACE {
            for &process in &there {
                if asked.insert(process) {
                    // One that is gone needs no signal, and one that may not be sent one is found
                    // again.
                    drop(send(process, libc::SIGTERM));
                    // A stopped one would hear it only when it goes on.
                    drop(send(process, libc::SIGCONT));
                }
            }
        } else {
            // A stopped process cannot fork, so nothing outruns the killing.
            there
                .iter()
                .for_each(|&process| drop(send(process, libc::SIGSTOP)));
            find()
                .iter()
                .for_each(|&process| drop(send(process, libc::SIGKILL)));
        }
        if over(there.is_empty()) {
            return true;
        }
    }
    false
}

/// Sends a signal, if the number still means the same process.
fn send((pid, start): Process, signal: i32) -> io::Result<()> {
    let handle = os::handle_on(pid.cast_unsigned())?;
    if state(&pid.to_string())?.start != start {
        return Err(io::ErrorKind::NotFound.into());
    }
    os::signal_to(&handle, signal)
}

/// Every process that this user may look at.
fn processes() -> BTreeMap<i32, State> {
    let entries = fs::read_dir("/proc").into_iter().flatten().flatten();
    entries
        .filter_map(|entry| {
            let name = entry.file_name();
            let name = name.to_str()?;
            Some((name.parse().ok()?, state(name).ok()?))
        })
        .collect()
}

/// All that has come from this process.
fn descendants() -> Vec<Process> {
    let own = std::process::id().cast_signed();
    let mut all = processes();
    all.remove(&own);
    let mut parents = vec![own];
    let mut found = Vec::new();
    while let Some(parent) = parents.pop() {
        for (&pid, state) in all.iter().filter(|(_, state)| state.parent == parent) {
            parents.push(pid);
            found.push((pid, state.start));
        }
    }
    found
}

/// All that has the mark of a command, has no watcher above it, and may be sent a signal.
fn leftovers() -> Vec<Process> {
    let all = processes();
    all.iter()
        .filter(|&(&pid, state)| {
            state.lives && matches!(mark(pid), Ok(Some(COMMAND))) && is_lost(&all, *state)
        })
        .map(|(&pid, state)| (pid, state.start))
        .filter(|&process| send(process, 0).is_ok())
        .collect()
}

/// Whether the first process above this one that is no part of a command is no watcher. The
/// watcher takes in whatever loses its parent, so without it they fall to the system. `false`
/// if it cannot be said: a process above it may have died since the list was made.
fn is_lost(all: &BTreeMap<i32, State>, mut child: State) -> bool {
    for _ in 0..all.len() {
        // The first process, or one that this PID namespace does not show.
        if child.parent <= 1 {
            return true;
        }
        let Some(parent) = all.get(&child.parent) else {
            return false;
        };
        // Then the number has been given to another one.
        if parent.start > child.start {
            return false;
        }
        match mark(child.parent) {
            Ok(Some(COMMAND)) => child = *parent,
            Ok(Some(WATCHER)) | Err(_) => return false,
            Ok(_) => return true,
        }
    }
    false
}

/// The soft limit that [`COMMAND`] and [`WATCHER`] are values of, or `None` if there is none.
fn mark(pid: i32) -> io::Result<Option<u64>> {
    let limits = fs::read_to_string(format!("/proc/{pid}/limits"))?;
    let limit = limits
        .lines()
        .find_map(|line| line.strip_prefix("Max msgqueue size"));
    Ok(limit.and_then(|limit| limit.split_whitespace().next()?.parse().ok()))
}
