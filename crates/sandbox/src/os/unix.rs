//! The calls that macOS and Linux have in common.

use std::io;
use std::mem::MaybeUninit;
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::ptr;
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

fn signal_mask(fill: unsafe extern "C" fn(*mut libc::sigset_t) -> c_int) -> io::Result<()> {
    let mut signals = MaybeUninit::uninit();
    // SAFETY: `fill` is `sigfillset` or `sigemptyset`, and each writes a whole set.
    done(unsafe { fill(signals.as_mut_ptr()) })?;
    // SAFETY: the set is written above, and nobody asks for the earlier one.
    done(unsafe { libc::sigprocmask(libc::SIG_SETMASK, signals.as_ptr(), ptr::null_mut()) })
}

/// Blocks every signal for this thread and all that it starts from now on.
///
/// The keys of a terminal send theirs to the watcher too while no other process group has taken
/// it: before a shell is ready, and after it has ended.
///
/// The kernel of Linux drops what code inside sends to the first process, but not while the main
/// thread has the signal blocked and another thread has not. libc blocks all for a moment whenever
/// it starts a thread or a program, and a signal in that moment ends the process.
pub(crate) fn block_signals() -> io::Result<()> {
    signal_mask(libc::sigfillset)
}

/// For a child before exec: no signal is blocked, and each does what it usually does. The watcher
/// blocks them, and what started the session may have ignored some, as a script does with the keys
/// for what it starts with `&`. An ignored one stays ignored in every program of the shell.
pub(super) fn signals_as_usual() -> io::Result<()> {
    // Those that have a name. SIGKILL and SIGSTOP refuse and need nothing.
    for number in 1..32 {
        // SAFETY: signal takes two integers, is async-signal-safe, and SIG_DFL is no function.
        unsafe { libc::signal(number, libc::SIG_DFL) };
    }
    signal_mask(libc::sigemptyset)
}

/// Lets the child get signals as usual.
#[cfg(target_os = "macos")]
pub(crate) fn usual_signals(command: &mut Command) {
    // SAFETY: the function runs in the forked child before exec. It calls only signal, sigemptyset
    // and sigprocmask, async-signal-safe functions that take no lock, and `last_os_error` reads
    // errno without allocating.
    unsafe { command.pre_exec(signals_as_usual) };
}

/// Makes the child lead a new session, without a controlling terminal.
pub(crate) fn lead_session(command: &mut Command) {
    // SAFETY: setsid takes no argument and touches no memory.
    let enter = || done(unsafe { libc::setsid() });
    // SAFETY: the closure runs in the forked child before exec. It calls only setsid, a system
    // call that takes no lock, and `last_os_error` reads errno without allocating.
    unsafe { command.pre_exec(enter) };
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt;

    use super::*;

    #[test]
    fn cp23_key_does_nothing_because_a_script_started_the_session() {
        // What the keys send, and what tells a shell that its terminal is gone.
        for number in [libc::SIGINT, libc::SIGQUIT, libc::SIGHUP] {
            let ends = |usual: bool| {
                #[expect(clippy::disallowed_methods, reason = "a program that gets a signal")]
                let mut command = Command::new("/bin/sh");
                command.args(["-c", &format!("ulimit -c 0; kill -{number} $$")]);
                let ignore = move || {
                    // SAFETY: signal takes two integers, and SIG_IGN is no function.
                    unsafe { libc::signal(number, libc::SIG_IGN) };
                    block_signals()
                };
                // SAFETY: the closure runs in the forked child before exec, and makes calls that
                // take no lock and allocate nothing.
                unsafe { command.pre_exec(ignore) };
                if usual {
                    #[cfg(target_os = "macos")]
                    usual_signals(&mut command);
                    #[cfg(target_os = "linux")]
                    super::super::enter_program(&mut command, None);
                }
                command.status().unwrap().signal()
            };
            // The twin: this is what the child inherits.
            assert_eq!(ends(false), None);
            assert_eq!(ends(true), Some(number));
        }
    }
}
