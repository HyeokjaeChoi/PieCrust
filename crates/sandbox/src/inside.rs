//! What `piecrust-inside` does inside the sandbox.
//!
//! `try <attempt>...` is the probe: it tries each thing and writes one line `name=outcome` for
//! `launch` to judge. `watch <program> <argument>...` runs the program and ends the session.
//!
//! `read` shows the user what is in the workspace, see [`reader`]. `put` changes one file of it,
//! see [`writer`].
//!
//! `host` is the one mode for outside, see [`process_tree`](crate::process_tree).

use std::ffi::{CString, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, IsTerminal, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, ExitCode};
use std::sync::mpsc::sync_channel;
use std::time::{Duration, Instant};

use piecrust_policy::launch::Outcome;

use crate::process_tree::system::host;
use crate::start::unguessable;
use crate::{Settle, os, reader, writer};

/// `EX_CONFIG`: the watcher was started in a way it does not accept.
const MISUSED: u8 = 78;
/// What a shell reports for a program that could not be started.
const NOT_STARTED: u8 = 127;
/// Rounds of stop-and-kill before the watcher gives up, and the time that they get at least: one
/// takes some 2 ms, and a process that was killed can take longer to go.
const ROUNDS: usize = 500;
const ROUNDS_TIME: Duration = Duration::from_secs(15);
/// `BOOTSTRAP_NOT_PRIVILEGED`: how launchd answers a lookup that the sandbox refuses.
const NOT_PRIVILEGED: i32 = 1100;
/// macOS gives no pid at or above this.
const PIDS: i32 = 100_000;
/// In this time the pids do not come round: that would be a fork every 2.5 us.
const NOT_ROUND: Duration = Duration::from_millis(250);

#[doc(hidden)]
pub fn inside() -> ExitCode {
    let mut arguments = std::env::args_os().skip(1);
    let mode = arguments.next();
    let rest: Vec<OsString> = arguments.collect();
    match (
        mode.as_deref().and_then(|mode| mode.to_str()),
        rest.split_first(),
    ) {
        (Some("try"), _) => attempts(&rest),
        (Some("watch"), Some((program, arguments))) => watch(program, arguments),
        (Some("read"), Some((what, paths))) => reader::read(what, paths)
            .unwrap_or(Ok(complain(USAGE)))
            .unwrap_or(ExitCode::FAILURE),
        (Some("put"), None) => writer::write(&[]).unwrap_or(ExitCode::FAILURE),
        (Some("host"), Some((program, rest))) => match rest.split_first() {
            Some((name, arguments)) => host(os::lifeline_with_answer(), program, name, arguments),
            None => complain(USAGE),
        },
        _ => complain(USAGE),
    }
}

const USAGE: &str = "usage: piecrust-inside try <attempt>... | watch <program> <argument>... | \
                     read folders <path>... | read file <path> | read whole <path> | put | \
                     host <program> <name> <argument>...";

fn complain(message: &str) -> ExitCode {
    // Nothing more can be done if stderr is gone too.
    drop(writeln!(io::stderr(), "piecrust-inside: {message}"));
    ExitCode::from(MISUSED)
}

/// The sandbox answers what it refuses with EPERM. Any other failure says nothing about it.
fn outcome<T>(result: &io::Result<T>) -> Outcome {
    match result {
        Ok(_) => Outcome::Done,
        Err(error) if error.raw_os_error() == Some(libc::EPERM) => Outcome::Refused,
        Err(_) => Outcome::Unclear,
    }
}

/// The same for something that the session process has just found, or whose folder it has: that
/// it is not there is the sandbox's other way to refuse. An attempt on anything else must not use
/// this, because there it may be the truth.
fn outcome_of_known<T>(result: &io::Result<T>) -> Outcome {
    match result {
        Err(error) if error.raw_os_error() == Some(libc::ENOENT) => Outcome::Refused,
        result => outcome(result),
    }
}

/// Runs each `name=operation:target`. `+operation:target` adds to the attempt before it, which
/// is then done if any part was done.
fn attempts(specs: &[OsString]) -> ExitCode {
    let mut answers: Vec<(&str, Outcome)> = Vec::new();
    for spec in specs {
        let Some(spec) = spec.to_str() else {
            return complain("an attempt is not UTF-8");
        };
        let (name, action) = match spec.strip_prefix('+') {
            Some(action) => (None, action),
            None => match spec.split_once('=') {
                Some((name, action)) => (Some(name), action),
                None => return complain("an attempt has no name"),
            },
        };
        let Some(result) = action
            .split_once(':')
            .and_then(|(operation, target)| attempt(operation, target))
        else {
            return complain("an attempt is not understood");
        };
        match (name, answers.last_mut()) {
            (Some(name), _) => answers.push((name, result)),
            (None, Some((_, so_far))) => {
                *so_far = match (*so_far, result) {
                    (Outcome::Done, _) | (_, Outcome::Done) => Outcome::Done,
                    (Outcome::Unclear, _) | (_, Outcome::Unclear) => Outcome::Unclear,
                    (Outcome::Refused, Outcome::Refused) => Outcome::Refused,
                };
            }
            (None, None) => return complain("an attempt adds to nothing"),
        }
    }
    let report: String = answers
        .iter()
        .map(|(name, result)| format!("{name}={}\n", result.word()))
        .collect();
    match io::stdout().write_all(report.as_bytes()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

/// `None` for an operation or target that is not understood.
fn attempt(operation: &str, target: &str) -> Option<Outcome> {
    Some(match operation {
        "mkdir" => outcome(&fs::create_dir(target)),
        "mkdir-known" => outcome_of_known(&fs::create_dir(target)),
        "rmdir" => outcome(&fs::remove_dir(target)),
        "open" => outcome(&at_once().read(true).open(target)),
        "open-known" => outcome_of_known(&at_once().read(true).open(target)),
        "write" => outcome(&write(target)),
        "write-known" => outcome_of_known(&write(target)),
        "setuid" => set_user_id(target),
        "connect" => connect(target.parse().ok()?),
        "signal" => outcome(&os::signal(target.parse().ok()?, 0)),
        "environment" => outcome(&os::read_arguments(target.parse().ok()?)),
        "lookup" => match os::look_up(&CString::new(target).ok()?) {
            0 => Outcome::Done,
            NOT_PRIVILEGED => Outcome::Refused,
            _ => Outcome::Unclear,
        },
        "processes" => os::processes().map_or(Outcome::Unclear, |_| Outcome::Done),
        "semaphore" => outcome(&os::semaphore(&CString::new(target).ok()?)),
        _ => return None,
    })
}

/// Code inside an earlier sandbox may have put a named pipe there: nobody waits for its other
/// end.
fn at_once() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.custom_flags(libc::O_NONBLOCK);
    options
}

/// Opens a file for appending and writes nothing; in a directory, makes an entry and removes it.
fn write(target: &str) -> io::Result<()> {
    match at_once().append(true).open(target) {
        Err(error) if error.raw_os_error() == Some(libc::EISDIR) => {
            let entry = format!("{target}/.piecrust-probe-{}", unguessable());
            let made = fs::create_dir(&entry);
            if made.is_ok() {
                drop(fs::remove_dir(&entry));
            }
            made
        }
        opened => opened.map(drop),
    }
}

/// Asks for the set-user-ID bit and looks whether it is there. The sandbox refuses by leaving
/// the bit out, without an error.
fn set_user_id(target: &str) -> Outcome {
    let asked = fs::set_permissions(target, fs::Permissions::from_mode(0o4700));
    match (asked, fs::metadata(target)) {
        (Ok(()), Ok(found)) if found.permissions().mode() & 0o4000 == 0 => Outcome::Refused,
        (Ok(()), Ok(_)) => Outcome::Done,
        (asked, _) => match outcome(&asked) {
            Outcome::Refused => Outcome::Refused,
            Outcome::Done | Outcome::Unclear => Outcome::Unclear,
        },
    }
}

/// A listener that is not there still shows that the sandbox let the connection out.
fn connect(port: u16) -> Outcome {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    match TcpStream::connect_timeout(&address, Duration::from_secs(2)) {
        Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => Outcome::Done,
        connected => outcome(&connected),
    }
}

/// Runs the program, and when it exits or the lifeline closes, kills every process that this
/// one may signal.
fn watch(program: &OsString, arguments: &[OsString]) -> ExitCode {
    // In the end this process kills every process it may signal. That is the sandbox's content
    // only while this process is inside it, so without proof of that nothing is started: the
    // session process, which is outside and has the same user, cannot be signalled, and the
    // service that every sandbox of ours refuses is refused.
    let session = std::os::unix::process::parent_id().cast_signed();
    let confined = session != 1
        && outcome(&os::signal(session, 0)) == Outcome::Refused
        && os::look_up(c"com.apple.SecurityServer") == NOT_PRIVILEGED;
    if !confined {
        return complain("watch runs only inside the sandbox, started by the session process");
    }
    let Ok(mut lifeline) = os::lifeline() else {
        return complain("watch found no lifeline");
    };
    if io::stdin().is_terminal() {
        // Only who leads the session can take the terminal, and only then can a shell give it to
        // the programs that it starts.
        let taken =
            os::block_signals().and_then(|()| Ok(rustix::process::ioctl_tiocsctty(io::stdin())?));
        if let Err(error) = taken {
            return complain(&format!("watch cannot take the terminal: {error}"));
        }
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "the watcher starts the program it watches"
    )]
    let mut command = Command::new(program);
    command.args(arguments);
    os::usual_signals(&mut command);
    let mut program = match command.spawn() {
        Ok(program) => program,
        Err(error) => {
            drop(writeln!(
                io::stderr(),
                "piecrust-inside: {}: {error}",
                program.display()
            ));
            return ExitCode::from(NOT_STARTED);
        }
    };

    let (exited, events) = sync_channel(2);
    let closed = exited.clone();
    std::thread::spawn(move || {
        // Returns when the session process has closed its end, or is gone.
        settle(&mut lifeline);
        drop(closed.send(None));
    });
    std::thread::spawn(move || drop(exited.send(Some(program.wait()))));

    let mut status = events.recv().ok().flatten();
    if !end_all(|_| false) {
        // Something keeps coming back. Dying by a signal tells the session process.
        std::process::abort();
    }
    if status.is_none() {
        // The lifeline closed first; the program is dead now.
        status = events.recv().ok().flatten();
    }
    match status {
        Some(Ok(status)) => {
            let code = status
                .code()
                .or_else(|| status.signal().map(|signal| 128 + signal));
            ExitCode::from(
                code.and_then(|code| u8::try_from(code).ok())
                    .unwrap_or(u8::MAX),
            )
        }
        Some(Err(_)) | None => ExitCode::from(u8::MAX),
    }
}

/// Does what `Running::settle` asks for, as long as it asks: each byte is a [`Settle`], and goes
/// back when all is done.
fn settle(lifeline: &mut File) {
    // This process leads the session that the program is in. The program starts each command in
    // a session of its own, and all that comes of the command stays in that one, unless it
    // opens another: then that one was not there before either.
    let own = os::session_of(0);
    let mut settled = Vec::new();
    let mut ends = [0_u8];
    loop {
        match lifeline.read(&mut ends) {
            Ok(1..) => {}
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Ok(0) | Err(_) => return,
        }
        let new_only = ends == [Settle::New as u8];
        let ended = ends == [Settle::Nothing as u8]
            || end_all(|pid| {
                let session = os::session_of(pid);
                session == own || new_only && settled.contains(&session)
            });
        settled = others(|_| false, 0)
            .into_iter()
            .map(os::session_of)
            .collect();
        settled.sort_unstable();
        settled.dedup();
        // Something keeps coming back: then the session ends.
        if !ended || lifeline.write_all(&ends).is_err() {
            return;
        }
    }
}

pub(crate) fn rounds() -> impl Iterator<Item = usize> {
    let until = Instant::now() + ROUNDS_TIME;
    (0..).take_while(move |round| *round < ROUNDS || Instant::now() < until)
}

/// The processes of which `is_one` says yes, or `None` if there is no such process. If none comes
/// back there was none at one moment while this looked, and so there is none that comes of one.
///
/// It goes by the table of the system, in a quarter of the time that asking every pid takes. What
/// that cannot tell, every pid is asked for.
pub(crate) fn look(is_one: impl Fn(i32) -> Option<bool>) -> Vec<i32> {
    look_in(os::processes, is_one, Instant::now)
}

fn look_in(
    table: impl Fn() -> Option<Vec<i32>>,
    is_one: impl Fn(i32) -> Option<bool>,
    clock: impl Fn() -> Instant,
) -> Vec<i32> {
    by_the_table(table, &is_one, clock).unwrap_or_else(|| {
        // A child has a later pid than its parent, so none gets past this unasked. Only where the
        // pids begin again at the low ones, and that is not twice in such a time.
        let every = || (2..PIDS).filter(|pid| is_one(*pid) == Some(true)).collect();
        let there: Vec<i32> = every();
        if there.is_empty() { every() } else { there }
    })
}

/// What [`look`] returns, or `None` where the table does not tell it.
///
/// A process can begin when the table is made, and who began it can be gone before it is asked, or
/// before the system has written it down. So an empty answer counts only if every process that
/// began meanwhile was asked too, and still there: pids are given in order. Who was only half begun
/// before that is in the second table, or else its parent was there for all of the first. So both
/// tables have to be read, and the pids may not have gone round meanwhile.
///
/// Some of the kind that the table shows are an answer, though others may have come since: whoever
/// ends them looks again until there is none. Of a chain in which each begins the next and stays,
/// nobody was left after 2 to 5 rounds. Not measured with thousands of processes.
///
/// The system may hold up the table while a process is in the middle of `execve`, and nothing here
/// limits that. No such `execve` without an end is known.
fn by_the_table(
    table: impl Fn() -> Option<Vec<i32>>,
    is_one: impl Fn(i32) -> Option<bool>,
    clock: impl Fn() -> Instant,
) -> Option<Vec<i32>> {
    let begun = clock();
    let before = os::next_pid()?;
    for _ in 0..2 {
        let mut there = table()?;
        there.retain(|pid| is_one(*pid) == Some(true));
        if !there.is_empty() {
            return Some(there);
        }
    }
    let after = os::next_pid()?;
    if before >= after {
        return None;
    }
    for pid in before + 1..after {
        if is_one(pid)? {
            return None;
        }
    }
    // Code inside can stop this process, and then it could come round to the same pids. So the time
    // counts until the last one was asked.
    (clock().duration_since(begun) <= NOT_ROUND).then(Vec::new)
}

/// Sends the signal to every process that this one may signal and need not `spare`, and returns
/// them. No public call lists the members of a sandbox. Each gets it as soon as it is found: one
/// that forks without a pause would be gone a moment later.
fn others(spare: impl Fn(i32) -> bool, signal: i32) -> Vec<i32> {
    let own = std::process::id().cast_signed();
    look(|pid| match os::signal(pid, 0) {
        _ if pid == own => Some(false),
        Ok(()) if !os::alive(pid) => None,
        Ok(()) => Some(!spare(pid) && os::signal(pid, signal).is_ok()),
        Err(error) if error.raw_os_error() == Some(libc::ESRCH) => None,
        Err(_) => Some(false),
    })
}

/// Stops, then kills, every process this one may signal and need not `spare`, until none is
/// left. A stopped process cannot fork. One that forks while it is stopped is still there in
/// the next round, and its child too.
fn end_all(spare: impl Fn(i32) -> bool) -> bool {
    rounds().any(|_| {
        [libc::SIGSTOP, libc::SIGKILL]
            .into_iter()
            .any(|signal| others(&spare, signal).is_empty())
    })
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::process::Child;

    use super::*;

    /// A process that ends just before it is asked, and leaves a child that began after the table
    /// was made. So does the child, some times over.
    #[test]
    fn cp08_child_of_a_process_that_was_gone_when_asked_is_not_found() {
        #[expect(
            clippy::disallowed_methods,
            reason = "a harmless program stands for the one inside"
        )]
        let begin = || Command::new("/bin/sleep").arg("600").spawn().unwrap();
        let end = |mut child: Child| {
            child.kill().unwrap();
            child.wait().unwrap();
        };
        for times in 0..7 {
            let there = RefCell::new(begin());
            let left = Cell::new(times);
            let seen = look(|pid| {
                let is = pid == there.borrow().id().cast_signed();
                if is && left.get() > 0 {
                    left.set(left.get() - 1);
                    let child = begin();
                    end(there.replace(child));
                    return None;
                }
                is.then_some(true)
                    .or_else(|| os::alive(pid).then_some(false))
            });
            let is = there.borrow().id().cast_signed();
            end(there.into_inner());
            assert_eq!(seen, [is], "after {times}");
        }
    }

    /// The system refuses the table, or more processes begin between the two calls for it than
    /// there is room for.
    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "a harmless program stands for the one inside"
    )]
    fn cp08_process_counts_as_gone_when_the_table_cannot_be_read() {
        let begin = || Command::new("/bin/sleep").arg("600").spawn().unwrap();
        let children = RefCell::new(vec![begin()]);
        let one = children.borrow()[0].id().cast_signed();
        let is_one = |pid| {
            let is = (pid == one).then_some(true);
            is.or_else(|| os::alive(pid).then_some(false))
        };
        let refused = look_in(|| None, is_one, Instant::now);
        // The second table is refused: whoever ended between the two looks is no answer.
        let times = Cell::new(0);
        let second = look_in(
            || {
                times.set(times.get() + 1);
                (times.get() == 1).then(Vec::new)
            },
            is_one,
            Instant::now,
        );
        let grown = os::processes_after(|| {
            let more = (0..100).map(|_| begin());
            children.borrow_mut().extend(more);
        });
        for mut child in children.into_inner() {
            child.kill().unwrap();
            child.wait().unwrap();
        }
        assert_eq!((refused, second), (vec![one], vec![one]));
        assert_eq!(grown, None);
    }

    /// Code inside can stop the watcher and go once round all pids meanwhile.
    #[test]
    fn cp08_process_that_began_during_a_long_look_is_not_asked() {
        let (_clock, tick) = sync_channel::<()>(0);
        let asked = Cell::new(0);
        let nobody = look_in(
            || {
                assert!(tick.recv_timeout(NOT_ROUND).is_err());
                Some(Vec::new())
            },
            |_| {
                asked.set(asked.get() + 1);
                Some(false)
            },
            Instant::now,
        );
        assert!(nobody.is_empty());
        assert!(asked.get() >= PIDS - 2, "{} questions", asked.get());
    }

    /// The same while those are asked that began meanwhile. The clock is not a real one, and stands
    /// still until then.
    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "a harmless program is the one that began meanwhile"
    )]
    fn cp08_time_in_which_the_last_ones_are_asked_does_not_count() {
        let children = RefCell::new(Vec::new());
        let now = Cell::new(Instant::now());
        let asked = Cell::new(0);
        let nobody = look_in(
            || {
                let child = Command::new("/bin/sleep").arg("600").spawn().unwrap();
                children.borrow_mut().push(child);
                Some(Vec::new())
            },
            |_| {
                asked.set(asked.get() + 1);
                now.set(now.get() + 2 * NOT_ROUND);
                Some(false)
            },
            || now.get(),
        );
        for mut child in children.into_inner() {
            child.kill().unwrap();
            child.wait().unwrap();
        }
        assert!(nobody.is_empty());
        assert!(asked.get() >= PIDS - 2, "{} questions", asked.get());
    }

    /// Nobody of a kind is there, and that is known without asking every pid.
    #[test]
    fn budget_end_of_a_program_asks_every_pid() {
        // Another program may begin and end at any moment, and then every pid is right.
        let least = (0..50).map(|_| {
            let asked = Cell::new(0);
            let there = look(|pid| {
                asked.set(asked.get() + 1);
                let gone = os::signal(pid, 0).is_err_and(|e| e.raw_os_error() == Some(libc::ESRCH));
                (!gone).then_some(false)
            });
            assert!(there.is_empty());
            asked.get()
        });
        let least = least.min().unwrap();
        assert!(least < PIDS / 2, "{least} questions");
    }
}
