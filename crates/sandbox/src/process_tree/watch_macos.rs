//! The watcher of one command on macOS: it ends the operating system session of the command.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::io::{self, Read};
use std::os::unix::net::UnixStream;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::Command;
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::time::{Duration, Instant};

use crate::inside::{PIDS, ROUNDS};
use crate::os;
use crate::process_tree::{End, GRACE};

/// Between two looks at who is still there.
const LOOK: Duration = Duration::from_millis(20);

pub(super) fn watch(
    line: &UnixStream,
    program: &OsStr,
    name: &OsStr,
    arguments: &[impl AsRef<OsStr>],
) -> End {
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
    super::begun(line);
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
