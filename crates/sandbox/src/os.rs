//! Every call into macOS that std does not offer. Of the files for macOS only this one and `unix`
//! below it have `unsafe`.

use std::ffi::{CStr, OsString, c_char, c_int};
use std::fs::File;
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::sync::OnceLock;
use std::sync::mpsc::sync_channel;
use std::time::Duration;

mod unix;
pub(crate) use unix::{block_signals, lead_session, readable, usual_signals};

/// The descriptor on which the watcher finds its lifeline.
const LIFELINE: c_int = 3;

unsafe extern "C" {
    /// The Mach port on which this process asks launchd for services.
    static bootstrap_port: u32;
    fn bootstrap_look_up(bootstrap: u32, service: *const c_char, port: *mut u32) -> c_int;
    fn pthread_is_threaded_np() -> c_int;
}

fn done(result: c_int) -> io::Result<()> {
    if result == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// `kill(2)`. Signal 0 only asks whether the signal may be sent.
pub(crate) fn signal(pid: i32, signal: c_int) -> io::Result<()> {
    // SAFETY: kill takes two integers and touches no memory.
    done(unsafe { libc::kill(pid, signal) })
}

/// Whether a process still runs. `signal` succeeds for one that is dead and not reaped by its
/// parent, whoever's it is: the sandbox does not protect the dead.
pub(crate) fn alive(pid: i32) -> bool {
    // SAFETY: getpgid takes one integer and touches no memory.
    unsafe { libc::getpgid(pid) != -1 }
}

/// Every process there is, as the system had them at one moment. `None` if it does not say all of
/// them. It may say so inside the sandbox too, where `proc_listallpids` may not.
pub(crate) fn processes() -> Option<Vec<i32>> {
    processes_after(|| ())
}

/// The same, with something that happens between its two calls.
pub(crate) fn processes_after(between: impl FnOnce()) -> Option<Vec<i32>> {
    /// `struct kinfo_proc`, and `p_pid` in it: <sys/sysctl.h>, the same on both kinds of Mac.
    const ENTRY: usize = 648;
    const PID: std::ops::Range<usize> = 40..44;
    /// For those that begin between the two calls. With more, the second fails.
    const MORE: usize = 64 * ENTRY;
    let ask = |into: *mut u8, size: &mut usize| {
        let mut name = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_ALL];
        // SAFETY: `name` holds the three integers whose count is passed. `into` is null, and then
        // only the size is written, or writable for `size` bytes. The null pointer with length 0
        // sets no new value.
        done(unsafe {
            let name = name.as_mut_ptr();
            libc::sysctl(name, 3, into.cast(), size, std::ptr::null_mut(), 0)
        })
    };
    let mut size = 0;
    ask(std::ptr::null_mut(), &mut size).ok()?;
    size += MORE;
    between();
    let mut table = vec![0_u8; size];
    ask(table.as_mut_ptr(), &mut size).ok()?;
    table.truncate(size);
    let pid = |entry: &[u8; ENTRY]| Some(i32::from_ne_bytes(entry.get(PID)?.try_into().ok()?));
    let mut pids: Vec<i32> = table.as_chunks().0.iter().filter_map(pid).collect();
    // Else it is no table of processes as this knows it.
    if !pids.contains(&std::process::id().cast_signed()) {
        return None;
    }
    // The kernel itself, and launchd.
    pids.retain(|pid| *pid > 1);
    Some(pids)
}

/// The pid that the system gives now. macOS gives them in order, and begins again at the low ones.
pub(crate) fn next_pid() -> Option<i32> {
    // SAFETY: the child does nothing but what is in the next branch.
    let pid = unsafe { libc::fork() };
    if pid == 0 {
        // SAFETY: _exit takes no lock and runs nothing of this program.
        unsafe { libc::_exit(0) };
    }
    if pid < 0 {
        return None;
    }
    // Code in the same sandbox may have stopped it, and then it would never end.
    drop(signal(pid, libc::SIGKILL));
    // SAFETY: a null pointer asks for no status.
    while unsafe { libc::waitpid(pid, std::ptr::null_mut(), 0) } == -1 {
        if io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return None;
        }
    }
    Some(pid)
}

/// The session that a process belongs to, by the pid of the process that opened it. A pid is
/// not given again while a session bears it.
pub(crate) fn session_of(pid: i32) -> Option<i32> {
    // SAFETY: getsid takes one integer and touches no memory.
    let session = unsafe { libc::getsid(pid) };
    (session != -1).then_some(session)
}

/// What became of a child of this process.
pub(crate) enum Waited {
    Exited(i32),
    Killed,
    /// Still there, and not reaped: its pid is its own until it is waited for again.
    Stopped,
}

/// Waits until the child exits, is killed or is stopped.
pub(crate) fn wait(pid: i32) -> io::Result<Waited> {
    let mut status = 0;
    // SAFETY: `status` is writable for the one integer that waitpid stores.
    while unsafe { libc::waitpid(pid, &raw mut status, libc::WUNTRACED) } == -1 {
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
    Ok(if libc::WIFSTOPPED(status) {
        Waited::Stopped
    } else if libc::WIFEXITED(status) {
        Waited::Exited(libc::WEXITSTATUS(status))
    } else {
        Waited::Killed
    })
}

/// The kind of the file system that a path is on, such as `apfs`.
pub(crate) fn file_system(path: &CStr) -> io::Result<String> {
    let mut found = MaybeUninit::<libc::statfs>::zeroed();
    // SAFETY: `path` ends in NUL and `found` is writable for the one structure that is stored.
    done(unsafe { libc::statfs(path.as_ptr(), found.as_mut_ptr()) })?;
    // SAFETY: it holds integers and arrays of them, for which zeros are valid too.
    let name = unsafe { found.assume_init() }.f_fstypename;
    let bytes = name.iter().take_while(|byte| **byte != 0);
    let bytes: Vec<u8> = bytes.map(|byte| byte.to_ne_bytes()[0]).collect();
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Reads the arguments and environment of a process, and throws them away.
pub(crate) fn read_arguments(pid: i32) -> io::Result<()> {
    let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    // `kern.argmax` is 1 MiB.
    let mut buffer = vec![0_u8; 1 << 20];
    let mut size = buffer.len();
    // SAFETY: `name` holds the three integers whose count is passed, `buffer` is writable for
    // `size` bytes, and the null pointer with length 0 sets no new value.
    done(unsafe {
        libc::sysctl(
            name.as_mut_ptr(),
            3,
            buffer.as_mut_ptr().cast(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    })
}

/// Asks launchd for a Mach service. 0 is success; 1100 means the sandbox refused.
pub(crate) fn look_up(service: &CStr) -> c_int {
    // SAFETY: the system sets `bootstrap_port` before `main` and this program never writes it.
    let bootstrap = unsafe { bootstrap_port };
    let mut port = 0_u32;
    // SAFETY: `service` ends in NUL and `port` is writable for the one integer that is stored.
    unsafe { bootstrap_look_up(bootstrap, service.as_ptr(), &raw mut port) }
}

/// Opens a named semaphore, and removes the name again.
pub(crate) fn semaphore(name: &CStr) -> io::Result<()> {
    // SAFETY: `name` ends in NUL; O_CREAT reads the two integers that follow, mode and value.
    let opened = unsafe { libc::sem_open(name.as_ptr(), libc::O_CREAT, 0o600, 0) };
    if opened == libc::SEM_FAILED {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `name` ends in NUL.
    done(unsafe { libc::sem_unlink(name.as_ptr()) })
}

/// Waits until the child is dead, and does not reap it: its pid stays its own.
pub(crate) fn wait_for_death(pid: u32) -> io::Result<()> {
    // SAFETY: a `siginfo_t` holds integers and a pointer that is never read, so zeros are valid.
    let mut told: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let how = libc::WEXITED | libc::WNOWAIT;
    // Nothing is ever sent: this is a clock.
    let (_clock, tick) = sync_channel::<()>(0);
    loop {
        // SAFETY: `told` is writable for the one `siginfo_t` that waitid stores.
        if unsafe { libc::waitid(libc::P_PID, pid, &raw mut told, how) } == -1 {
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        } else if matches!(
            told.si_code,
            libc::CLD_EXITED | libc::CLD_KILLED | libc::CLD_DUMPED
        ) {
            return Ok(());
        } else {
            // macOS also returns for a child that is only stopped, and goes on doing so.
            let _timed_out = tick.recv_timeout(Duration::from_millis(20));
        }
    }
}

/// Keeps what this process inherited above stderr from every program that it starts, whatever
/// its number. Called before the process opens anything: [`detach`] marks what a library opens
/// later, and that lies below the limit.
pub(crate) fn keep_descriptors() -> io::Result<()> {
    for descriptor in open_descriptors()? {
        if descriptor > libc::STDERR_FILENO {
            // SAFETY: F_SETFD takes an integer and touches no memory. The one that read the list
            // is closed by now, and gives an error.
            unsafe { libc::fcntl(descriptor, libc::F_SETFD, libc::FD_CLOEXEC) };
        }
    }
    Ok(())
}

/// The list holds the descriptor that reads it too. The sandbox does not let anyone read it.
fn open_descriptors() -> io::Result<Vec<c_int>> {
    let number = |entry: io::Result<std::fs::DirEntry>| {
        let name = entry?.file_name();
        let number = name.to_str().and_then(|name| name.parse().ok());
        number.ok_or_else(|| io::Error::other("/dev/fd lists something else than numbers"))
    };
    std::fs::read_dir("/dev/fd")?.map(number).collect()
}

/// The descriptors that this process has open. `None` if the system does not say all of them, or
/// there are too many. It neither allocates nor takes a lock.
fn open_in_child(into: &mut [libc::proc_fdinfo]) -> Option<&[libc::proc_fdinfo]> {
    let size = c_int::try_from(size_of_val(into)).ok()?;
    let buffer = into.as_mut_ptr().cast();
    // This is no more than getpid.
    let own = std::process::id().cast_signed();
    // SAFETY: the buffer is writable for `size` bytes.
    let written = unsafe { libc::proc_pidinfo(own, libc::PROC_PIDLISTFDS, 0, buffer, size) };
    // 0 is an error. A full buffer may be one that was too small.
    let written = usize::try_from(written).ok().filter(|_| written < size)?;
    into.get(..written / size_of::<libc::proc_fdinfo>())
        .filter(|open| !open.is_empty())
}

/// Makes the child lead a new session, without a controlling terminal, and hands it its end of
/// the lifeline as descriptor 3. The caller keeps `lifeline` open until the child runs. No other
/// descriptor above it that this process opened reaches the program: std marks its own, but a
/// library may not. [`keep_descriptors`] has marked those that it inherited.
/// The child gets the limit on open descriptors that this process started with.
pub(crate) fn detach(command: &mut Command, lifeline: &UnixStream) {
    let source = lifeline.as_raw_fd();
    let earlier = EARLIER_DESCRIPTORS.get().copied();
    // The child must not allocate. More than these are rare, and take longer.
    let mut open = [const {
        libc::proc_fdinfo {
            proc_fd: 0,
            proc_fdtype: 0,
        }
    }; 1024];
    let enter = move || {
        // SAFETY: setsid takes no argument and touches no memory.
        if unsafe { libc::setsid() } == -1 {
            return Err(io::Error::last_os_error());
        }
        let close = |descriptor| {
            if descriptor > LIFELINE {
                // SAFETY: F_SETFD takes an integer and touches no memory. Of a number that is not
                // open it changes nothing.
                unsafe { libc::fcntl(descriptor, libc::F_SETFD, libc::FD_CLOEXEC) };
            }
        };
        // Before the limit sinks: a descriptor may lie above the new one.
        match open_in_child(&mut open) {
            Some(open) => open.iter().for_each(|open| close(open.proc_fd)),
            // With no limit at all this is what the system lets one process have: some hundred
            // thousand quick calls, which take 15 ms.
            // SAFETY: getdtablesize takes no argument and touches no memory.
            None => (0..unsafe { libc::getdtablesize() }).for_each(close),
        }
        if let Some(earlier) = earlier {
            // SAFETY: setrlimit reads one `rlimit` through a pointer that is valid for the call.
            done(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &raw const earlier) })?;
        }
        // SAFETY: dup2 takes two integers and touches no memory.
        done(unsafe { libc::dup2(source, LIFELINE) })
    };
    // SAFETY: the closure runs in the forked child before exec. It calls only setsid,
    // getpid, proc_pidinfo, getdtablesize, fcntl, setrlimit and dup2, which are system calls that
    // take no lock, and `last_os_error` reads errno without allocating.
    unsafe { command.pre_exec(enter) };
}

/// Takes the lifeline that `detach` left as descriptor 3, as a copy that no child inherits.
/// Only a pipe tells when its other end is gone.
pub(crate) fn lifeline() -> io::Result<File> {
    // SAFETY: F_GETFD takes no argument and touches no memory.
    done(unsafe { libc::fcntl(LIFELINE, libc::F_GETFD) })?;
    // SAFETY: descriptor 3 is open, and this is the first thing the watcher does, so nothing
    // else in the process owns it.
    let inherited = unsafe { File::from_raw_fd(LIFELINE) };
    if !inherited.metadata()?.file_type().is_socket() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    inherited.try_clone()
}

/// The same for a watcher that also answers. It closes every other descriptor above stderr: one
/// that slipped into this process could be the end of somebody else's lifeline, or a file that
/// no program outside the sandbox was meant to get.
pub(crate) fn lifeline_with_answer() -> io::Result<UnixStream> {
    for descriptor in open_descriptors()? {
        if descriptor > LIFELINE {
            // SAFETY: this is the first thing the watcher does, so nothing in the process owns
            // a descriptor above 3. One that is closed already gives an error.
            unsafe { libc::close(descriptor) };
        }
    }
    Ok(UnixStream::from(OwnedFd::from(lifeline()?)))
}

pub(crate) fn no_core_dumps() -> io::Result<()> {
    let none = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: setrlimit reads one `rlimit` through a pointer that is valid for the call.
    done(unsafe { libc::setrlimit(libc::RLIMIT_CORE, &raw const none) })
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

pub(crate) fn no_debugger() -> io::Result<()> {
    // SAFETY: PT_DENY_ATTACH ignores the pid, the address and the data.
    done(unsafe { libc::ptrace(libc::PT_DENY_ATTACH, 0, std::ptr::null_mut(), 0) })
}

/// Removes variables from this process's environment. Refuses once the process has started a
/// second thread, because that thread could be reading the environment.
pub(crate) fn remove_variables(names: &[OsString]) -> io::Result<()> {
    // SAFETY: the call takes no argument and only reads a flag of the C library.
    if unsafe { pthread_is_threaded_np() } != 0 {
        return Err(io::Error::other(
            "harden_process must run before the first thread starts",
        ));
    }
    for name in names {
        // SAFETY: this process never had a second thread (checked above), so nothing else
        // reads or writes the environment during the call.
        unsafe { std::env::remove_var(name) };
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The end of a session goes by it. Without it every pid is asked instead, which takes twenty
    /// times as long.
    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "a harmless program stands for the one inside"
    )]
    fn cp08_process_is_not_in_the_table_of_the_system() {
        let mut child = Command::new("/bin/sleep").arg("60").spawn().unwrap();
        let there = processes();
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(there.unwrap().contains(&child.id().cast_signed()));
    }

    /// std marks every descriptor that it opens, and a library may not.
    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "a harmless program stands for the one inside"
    )]
    fn cp04_descriptor_that_a_library_opened_is_inherited() {
        raise_descriptor_limit(1024).unwrap();
        let zeros = File::open("/dev/zero").unwrap();
        // Above the limit that the program gets, if this process had to raise its own.
        // SAFETY: F_DUPFD takes an integer and touches no memory.
        let unmarked = unsafe { libc::fcntl(zeros.as_raw_fd(), libc::F_DUPFD, 800) };
        assert_eq!(unmarked, 800);
        let (_ours, theirs) = UnixStream::pair().unwrap();
        let read = |detached: bool| {
            let mut head = Command::new("/bin/sh");
            head.args(["-c", "head -c 3 <&800"]);
            if detached {
                detach(&mut head, &theirs);
            }
            head.output().unwrap().stdout
        };
        assert_eq!(read(true), b"");
        // More than the system can say at once.
        let many: Vec<_> = (0..1100)
            .map_while(|_| File::open("/dev/null").ok())
            .collect();
        assert_eq!(read(true), b"", "{} more", many.len());
        drop(many);
        // The twin.
        assert_eq!(read(false), b"\0\0\0");
    }
}
