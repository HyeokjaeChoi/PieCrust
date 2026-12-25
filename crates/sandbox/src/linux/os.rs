//! Every call into Linux that std does not offer. Of the files for Linux only this one and
//! `os/unix.rs` have `unsafe`.

use std::ffi::{CStr, CString, OsStr, OsString};
use std::fs::File;
use std::io::{self, Seek, Write};
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::UnixListener;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Command, ExitStatus};
use std::ptr;
use std::sync::OnceLock;

use libc::{c_int, c_long};

#[path = "../os/unix.rs"]
mod unix;
pub(crate) use unix::{lead_session, readable};

fn done(result: c_int) -> io::Result<()> {
    if result == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn number(result: c_long) -> io::Result<c_long> {
    if result == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(result)
    }
}

/// Takes the descriptor that a system call has just returned.
fn descriptor(result: c_long) -> io::Result<OwnedFd> {
    let raw = RawFd::try_from(number(result)?).map_err(io::Error::other)?;
    // SAFETY: the kernel has just made this descriptor for this process, so nothing owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(raw) })
}

/// A handle on the process that has this number now. It never comes to mean another one, and
/// for a child that is not reaped yet it is the child.
pub(crate) fn handle_on(pid: u32) -> io::Result<OwnedFd> {
    // SAFETY: pidfd_open takes two integers and touches no memory.
    descriptor(unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) })
}

/// Kills the process, if it is still there.
pub(crate) fn kill(process: &OwnedFd) -> io::Result<()> {
    signal_to(process, libc::SIGKILL)
}

/// Sends a signal to the process, if it is still there. Signal 0 only asks whether that is allowed.
pub(crate) fn signal_to(process: &OwnedFd, signal: c_int) -> io::Result<()> {
    // SAFETY: the null pointer asks the kernel to fill in the signal's details itself.
    let sent = unsafe {
        libc::syscall(
            libc::SYS_pidfd_send_signal,
            process.as_raw_fd(),
            signal,
            std::ptr::null::<libc::siginfo_t>(),
            0,
        )
    };
    match number(sent) {
        Err(error) if error.raw_os_error() != Some(libc::ESRCH) => Err(error),
        _ => Ok(()),
    }
}

/// Sends a signal to a process of this PID namespace.
pub(crate) fn signal(pid: i32, signal: c_int) -> io::Result<()> {
    // SAFETY: kill takes two integers and touches no memory.
    done(unsafe { libc::kill(pid, signal) })
}

/// Waits for any child of this process, and says which it was and how it ended.
pub(crate) fn wait_any() -> io::Result<(i32, ExitStatus)> {
    let mut status = 0;
    loop {
        // SAFETY: `status` is writable for the one integer that waitpid stores.
        let pid = unsafe { libc::waitpid(-1, &raw mut status, 0) };
        if pid != -1 {
            return Ok((pid, ExitStatus::from_raw(status)));
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

/// Makes this process the parent of every descendant whose own parent dies.
pub(crate) fn adopt_orphans() -> io::Result<()> {
    // SAFETY: PR_SET_CHILD_SUBREAPER takes an integer and touches no memory.
    done(unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) })
}

/// Sets the soft limit on the memory for POSIX message queues, which every program that this
/// process starts inherits and others can read. It fails if the hard limit is lower.
pub(crate) fn limit_message_queues(bytes: libc::rlim_t) -> io::Result<()> {
    change_limit(libc::RLIMIT_MSGQUEUE, |limit| limit.rlim_cur = bytes)
}

fn change_limit(
    of: libc::__rlimit_resource_t,
    change: impl FnOnce(&mut libc::rlimit),
) -> io::Result<()> {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: getrlimit writes one `rlimit` through a pointer that is valid for the call.
    done(unsafe { libc::getrlimit(of, &raw mut limit) })?;
    change(&mut limit);
    // SAFETY: setrlimit reads one `rlimit` through a pointer that is valid for the call.
    done(unsafe { libc::setrlimit(of, &raw const limit) })
}

/// Does the same in the program that `command` starts, where it can be done. With `memory`,
/// neither that program nor any that it starts can take more bytes than this to write in. A file
/// that they map to read does not count, so a large pack does no harm.
pub(crate) fn limit_program(
    command: &mut Command,
    message_queues: libc::rlim_t,
    memory: Option<libc::rlim_t>,
) {
    let enter = move || {
        drop(limit_message_queues(message_queues));
        match memory {
            Some(memory) => change_limit(libc::RLIMIT_DATA, |limit| {
                limit.rlim_max = limit.rlim_max.min(memory);
                limit.rlim_cur = limit.rlim_max;
            }),
            None => Ok(()),
        }
    };
    // SAFETY: the closure runs in the forked child before exec. It makes four system calls that
    // take no lock, and an error of the system neither allocates nor frees.
    unsafe { command.pre_exec(enter) };
}

/// Keeps what is open above stderr, from before this process even, from every program that it
/// starts, whatever the number.
pub(crate) fn keep_descriptors() -> io::Result<()> {
    let mark = libc::CLOSE_RANGE_CLOEXEC;
    // SAFETY: close_range takes three integers and touches no memory.
    number(unsafe { libc::syscall(libc::SYS_close_range, 3, libc::c_uint::MAX, mark) })?;
    Ok(())
}

/// Lets the program that `command` starts inherit these descriptors under their numbers. The
/// caller keeps them open until it runs. The program leads a new session, so that keys typed in
/// this process's terminal do not reach it, and gets the limit on open descriptors that this
/// process started with.
pub(crate) fn hand_over(command: &mut Command, descriptors: Vec<RawFd>) {
    let earlier = EARLIER_DESCRIPTORS.get().copied();
    let enter = move || {
        // SAFETY: setsid takes no argument and touches no memory.
        done(unsafe { libc::setsid() })?;
        if let Some(earlier) = earlier {
            // SAFETY: setrlimit reads one `rlimit` through a pointer that is valid for the call.
            done(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &raw const earlier) })?;
        }
        // A library may have opened one without a mark. Then those to hand over are unmarked.
        keep_descriptors()?;
        for descriptor in &descriptors {
            // SAFETY: F_SETFD takes an integer and touches no memory.
            done(unsafe { libc::fcntl(*descriptor, libc::F_SETFD, 0) })?;
        }
        Ok(())
    };
    // SAFETY: the closure runs in the forked child before exec. It makes system calls that take
    // no lock, reads a vector that was filled before the fork, and `last_os_error` reads errno
    // without allocating.
    unsafe { command.pre_exec(enter) };
}

/// Takes the descriptor that `hand_over` left under this number, as a copy that no child
/// inherits. Only a socket tells when its other end is gone and takes an answer.
pub(crate) fn inherited(descriptor: RawFd) -> io::Result<File> {
    // SAFETY: F_GETFD takes no argument and touches no memory.
    done(unsafe { libc::fcntl(descriptor, libc::F_GETFD) })?;
    // SAFETY: the descriptor is open, and the watcher does this first, once, with the number
    // that its launcher left for it, so nothing else in the process owns it.
    let inherited = unsafe { File::from_raw_fd(descriptor) };
    if !inherited.metadata()?.file_type().is_socket() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    inherited.try_clone()
}

/// A file that exists only in memory, holding `content` and ready to be read from the start.
pub(crate) fn in_memory(content: &[u8]) -> io::Result<File> {
    // SAFETY: the name ends in NUL, and the call reads nothing else.
    let made = unsafe { libc::memfd_create(c"piecrust".as_ptr(), libc::MFD_CLOEXEC) };
    let mut file = File::from(descriptor(made.into())?);
    file.write_all(content)?;
    file.rewind()?;
    Ok(file)
}

/// Makes a thread that waits in `accept` on this listener return with an error, for good.
pub(crate) fn stop_listening(listener: &UnixListener) {
    // SAFETY: shutdown takes two integers and touches no memory. It cannot fail in a way that
    // matters: a listener that is no longer one accepts nothing either.
    unsafe { libc::shutdown(listener.as_raw_fd(), libc::SHUT_RDWR) };
}

/// Closes this process to others of the same user: no debugger, no reading of its memory or
/// environment, and no core dump.
pub(crate) fn close_to_others() -> io::Result<()> {
    // SAFETY: PR_SET_DUMPABLE takes an integer and touches no memory.
    done(unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) })
}

/// Whether this process could write to the path. On a read-only mount it is `EROFS`.
pub(crate) fn may_write(path: &OsStr) -> io::Result<()> {
    let path = CString::new(path.as_bytes())?;
    // SAFETY: the path is a string with an end that lives until the call returns.
    done(unsafe { libc::access(path.as_ptr(), libc::W_OK) })
}

/// Asks the kernel to kill this process when the thread that started it dies. `bwrap` has asked
/// for the same before it became this process, but where AppArmor gives the program a profile of
/// its own, as on Ubuntu, the kernel forgets that.
pub(crate) fn die_with_parent() -> io::Result<()> {
    // SAFETY: PR_SET_PDEATHSIG takes an integer and touches no memory.
    done(unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) })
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
/// The kernel drops what code inside sends to the first process, but not while the main thread
/// has the signal blocked and another thread has not. libc blocks all for a moment whenever it
/// starts a thread or a program, and a signal in that moment ends the process.
pub(crate) fn block_signals() -> io::Result<()> {
    signal_mask(libc::sigfillset)
}

/// Lets the program that `command` starts get signals as usual, and gives it a limit on the
/// processes and threads that this user has in this user namespace.
pub(crate) fn enter_program(command: &mut Command, processes: Option<libc::rlim_t>) {
    let enter = move || {
        if let Some(wanted) = processes {
            let mut limit = libc::rlimit {
                rlim_cur: 0,
                rlim_max: 0,
            };
            // SAFETY: getrlimit writes one `rlimit` through a pointer that is valid for the call.
            done(unsafe { libc::getrlimit(libc::RLIMIT_NPROC, &raw mut limit) })?;
            limit.rlim_max = wanted.min(limit.rlim_max);
            limit.rlim_cur = limit.rlim_max;
            // SAFETY: setrlimit reads one `rlimit` through a pointer that is valid for the call.
            done(unsafe { libc::setrlimit(libc::RLIMIT_NPROC, &raw const limit) })?;
        }
        signal_mask(libc::sigemptyset)
    };
    // SAFETY: the closure runs in the forked child before exec, and makes calls that take no
    // lock and allocate nothing.
    unsafe { command.pre_exec(enter) };
}

/// The number that Linux has for the type of the disk that holds this path.
pub(crate) fn type_of_disk(path: &Path) -> io::Result<u64> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    let mut disk = MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: the path is a string with an end that lives until the call returns, and `disk` is
    // writable for the one structure that the call stores.
    done(unsafe { libc::statfs(path.as_ptr(), disk.as_mut_ptr()) })?;
    // SAFETY: the call has succeeded, so the structure is written.
    let disk = unsafe { disk.assume_init() };
    u64::try_from(disk.f_type).map_err(io::Error::other)
}

/// The user that this process runs as.
pub fn user_id() -> u32 {
    // SAFETY: geteuid takes no argument, touches no memory and cannot fail.
    unsafe { libc::geteuid() }
}

/// Whether the leader of this process's session is in this PID namespace.
pub(crate) fn has_own_session() -> bool {
    // SAFETY: getsid takes an integer and touches no memory.
    unsafe { libc::getsid(0) > 0 }
}

/// For this process and all that it starts. Where a program receives the dumps, as
/// systemd-coredump does, the kernel ignores a limit of 0 and runs it, as root. Only 1 keeps it
/// from that. Where dumps go to files, 1 byte is too little for one.
pub(crate) fn no_core_dumps() -> io::Result<()> {
    let none = libc::rlimit {
        rlim_cur: 1,
        rlim_max: 1,
    };
    // SAFETY: setrlimit reads one `rlimit` through a pointer that is valid for the call.
    done(unsafe { libc::setrlimit(libc::RLIMIT_CORE, &raw const none) })
}

/// Whether this process, or the whole system, has no descriptor left.
pub(crate) fn out_of_descriptors(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(libc::EMFILE | libc::ENFILE))
}

/// The limit on open descriptors that this process started with, once it has been raised.
static EARLIER_DESCRIPTORS: OnceLock<libc::rlimit> = OnceLock::new();

/// Raises the soft limit on open descriptors to `wanted`, or to the hard limit if that is
/// lower. A limit that is higher already stays.
pub(crate) fn raise_descriptor_limit(wanted: libc::rlim_t) -> io::Result<()> {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: getrlimit writes one `rlimit` through a pointer that is valid for the call.
    done(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limit) })?;
    if limit.rlim_cur >= wanted {
        return Ok(());
    }
    let earlier = limit;
    limit.rlim_cur = wanted.min(limit.rlim_max);
    // SAFETY: setrlimit reads one `rlimit` through a pointer that is valid for the call.
    done(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &raw const limit) })?;
    // Only the first raise knows the limit the process started with.
    EARLIER_DESCRIPTORS.get_or_init(|| earlier);
    Ok(())
}

/// Removes variables from this process's environment. Refuses once the process has a second
/// thread, because that thread could be reading the environment.
pub(crate) fn remove_variables(names: &[OsString]) -> io::Result<()> {
    if std::fs::read_dir("/proc/self/task")?.count() != 1 {
        return Err(io::Error::other(
            "harden_process must run before the first thread starts",
        ));
    }
    for name in names {
        // SAFETY: this process has one thread (checked above), and it is here, so nothing else
        // reads or writes the environment during the call.
        unsafe { std::env::remove_var(name) };
    }
    Ok(())
}

// What the probe asks of the kernel. Each asks in a way that changes nothing, and a kernel
// that looks at the question at all shows that the filter let it through.

pub(crate) fn open_socket(family: c_int) -> io::Result<()> {
    // SAFETY: socket takes three integers and touches no memory.
    let made = unsafe { libc::socket(family, libc::SOCK_STREAM, 0) };
    descriptor(made.into()).map(drop)
}

/// Asks for the number of the session keyring.
pub(crate) fn session_keyring() -> io::Result<()> {
    const GET_KEYRING_ID: c_int = 0;
    const SESSION_KEYRING: c_int = -3;
    // SAFETY: this operation takes integers and touches no memory.
    number(unsafe { libc::syscall(libc::SYS_keyctl, GET_KEYRING_ID, SESSION_KEYRING, 0) }).map(drop)
}

/// Asks for a ring without saying where to write its description.
pub(crate) fn io_uring() -> io::Result<()> {
    let nowhere = std::ptr::null_mut::<u8>();
    // SAFETY: the kernel answers the null pointer with EFAULT.
    number(unsafe { libc::syscall(libc::SYS_io_uring_setup, 1, nowhere) }).map(drop)
}

/// Asks for a performance counter without saying which.
pub(crate) fn performance_events() -> io::Result<()> {
    let nothing = std::ptr::null::<u8>();
    // SAFETY: the kernel answers the null pointer with EFAULT.
    number(unsafe { libc::syscall(libc::SYS_perf_event_open, nothing, 0, -1, -1, 0) }).map(drop)
}

/// Types into standard input as if it were a terminal.
pub(crate) fn type_into_terminal(key: &CStr) -> io::Result<()> {
    // SAFETY: TIOCSTI reads one byte through a pointer that is valid for the call.
    done(unsafe { libc::ioctl(libc::STDIN_FILENO, libc::TIOCSTI, key.as_ptr()) })
}

/// Moves this process into a user namespace of its own.
pub(crate) fn new_user_namespace() -> io::Result<()> {
    // SAFETY: unshare takes an integer and touches no memory.
    done(unsafe { libc::unshare(libc::CLONE_NEWUSER) })
}
