//! The calls that macOS and Linux have in common.

use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::time::Duration;

use libc::c_int;

use super::done;

/// Waits until one of the two can be read or has no writer left, and says which. One that is
/// `None` is not waited for. Both answers are `false` when the time is over.
pub(crate) fn readable(
    pair: [Option<&dyn AsRawFd>; 2],
    limit: Option<Duration>,
) -> io::Result<[bool; 2]> {
    let mut asked = pair.map(|one| libc::pollfd {
        // poll passes over a negative descriptor.
        fd: one.map_or(-1, AsRawFd::as_raw_fd),
        events: libc::POLLIN,
        revents: 0,
    });
    // One more, so that a rest below a millisecond does not become a busy loop.
    let limit = limit.map_or(-1, |limit| {
        c_int::try_from(limit.as_millis() + 1).unwrap_or(c_int::MAX)
    });
    // SAFETY: `asked` is an array of the two `pollfd` whose count is passed.
    let answer = unsafe { libc::poll(asked.as_mut_ptr(), 2, limit) };
    if answer == -1 {
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
        return Ok([false; 2]);
    }
    Ok(asked.map(|one| one.revents != 0))
}

/// Makes the child lead a new session, without a controlling terminal.
pub(crate) fn lead_session(command: &mut Command) {
    // SAFETY: setsid takes no argument and touches no memory.
    let enter = || done(unsafe { libc::setsid() });
    // SAFETY: the closure runs in the forked child before exec. It calls only setsid, a system
    // call that takes no lock, and `last_os_error` reads errno without allocating.
    unsafe { command.pre_exec(enter) };
}
