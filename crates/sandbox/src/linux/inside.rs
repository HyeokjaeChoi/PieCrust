//! What `piecrust-inside` does inside the sandbox.
//!
//! `watch <lifeline> <ports> [<terminal>]` is the first process: it opens the way out, runs what the lifeline
//! tells it, and ends the session. First that is the probe, `try <tag> <attempt>...`, a program
//! like any other in there: it tries each thing and writes one line `name=outcome` for `launch`
//! to judge. Then the watcher writes an empty line and waits. The program of the session comes
//! only if the host is satisfied, and so runs in the very sandbox that was tried. After that the
//! lifeline carries what `Running::settle` asks for, and the answers.
//!
//! `read` shows the user what is in the workspace, see [`reader`].
//!
//! `host` is the one mode for outside, see [`process_tree`](crate::process_tree).

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::mem::ManuallyDrop;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::sync::mpsc::sync_channel;
use std::thread;
use std::time::{Duration, Instant};

use piecrust_policy::launch::Outcome;

use super::{relay, serve};
use crate::process_tree::system::host;
use crate::{Settle, os, reader, writer};

/// `EX_CONFIG`: the watcher was started in a way it does not accept.
const MISUSED: u8 = 78;
/// What a shell reports for a program that could not be started.
const NOT_STARTED: u8 = 127;
/// What a shell reports for a program that was killed. The session ends so when the host says.
const KILLED: i32 = 128 + libc::SIGKILL;
/// Processes and threads that a session has at once. `make` with a job for each of 128 cores
/// and a linker with 16 threads in each stays below half of it.
const PROCESSES: libc::rlim_t = 8192;

/// How long the watcher kills what is to die before it ends the session instead. The host waits
/// a little longer for its answer.
const SETTLE_TIME: Duration = Duration::from_secs(3);

#[doc(hidden)]
pub fn inside() -> ExitCode {
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    let words: Vec<&OsStr> = arguments.iter().map(OsString::as_os_str).collect();
    match words.as_slice() {
        [mode, tag, attempts @ ..] if *mode == "try" => try_all(tag, attempts),
        [mode, lifeline, ports] if *mode == "watch" => watch(lifeline, ports, None),
        [mode, lifeline, ports, terminal] if *mode == "watch" => {
            watch(lifeline, ports, Some(terminal))
        }
        [mode, lifeline, program, name, arguments @ ..] if *mode == "host" => {
            let line = lifeline.to_str().and_then(|number| number.parse().ok());
            let line = line.ok_or(io::ErrorKind::InvalidInput.into());
            let line = line.and_then(os::inherited).map(OwnedFd::from);
            host(line.map(UnixStream::from), program, name, arguments)
        }
        [mode, what, ..] if *mode == "read" => {
            reader::read(what, arguments.get(2..).unwrap_or_default())
                .unwrap_or(Ok(complain(USAGE)))
                .unwrap_or(ExitCode::FAILURE)
        }
        [mode, denied @ ..] if *mode == "put" => {
            let denied = denied.iter().map(|path| path.to_str().map(str::to_owned));
            let denied: Option<Vec<String>> = denied.collect();
            let done = denied.and_then(|denied| writer::write(&denied));
            done.unwrap_or(ExitCode::FAILURE)
        }
        _ => complain(USAGE),
    }
}

const USAGE: &str = "usage: piecrust-inside try <tag> <attempt>... | watch <lifeline> <ports> [<terminal>] | \
                     read folders <path>... | read file <path> | read whole <path> | put <denied>... | \
                     host <lifeline> <program> <name> <argument>...";

fn complain(message: &str) -> ExitCode {
    // Nothing more can be done if stderr is gone too.
    drop(writeln!(io::stderr(), "piecrust-inside: {message}"));
    ExitCode::from(MISUSED)
}

/// A program to run, as it goes through the lifeline: a length, and then words that each end in
/// NUL: the program, the number of its arguments, these, and `name=value` for each variable.
pub(super) fn order(
    program: &OsStr,
    arguments: &[&OsStr],
    environment: &[(&str, &str)],
) -> io::Result<Vec<u8>> {
    let mut words = vec![program.as_bytes().to_vec()];
    words.push(arguments.len().to_string().into_bytes());
    words.extend(arguments.iter().map(|word| word.as_bytes().to_vec()));
    let variables = environment.iter();
    words.extend(variables.map(|(name, value)| format!("{name}={value}").into_bytes()));
    if words.iter().any(|word| word.contains(&0)) {
        let said = "a word for a program cannot hold NUL";
        return Err(io::Error::new(io::ErrorKind::InvalidInput, said));
    }
    let length: usize = words.iter().map(|word| word.len() + 1).sum();
    let length = u32::try_from(length).map_err(io::Error::other)?;
    let mut order = length.to_ne_bytes().to_vec();
    for word in words {
        order.extend(word);
        order.push(0);
    }
    Ok(order)
}

/// The words of the next [`order`]. Fails at the end of the lifeline.
fn receive(lifeline: &mut File) -> io::Result<Vec<OsString>> {
    let mut length = [0; 4];
    lifeline.read_exact(&mut length)?;
    let mut words = vec![0; u32::from_ne_bytes(length) as usize];
    lifeline.read_exact(&mut words)?;
    let words = words.split_inclusive(|byte| *byte == 0);
    Ok(words
        .map(|word| OsStr::from_bytes(word.strip_suffix(b"\0").unwrap_or(word)).to_owned())
        .collect())
}

/// Whether the kernel counts the processes of a user namespace by themselves, as it does since
/// 5.14. An older one would count all processes of the user against the limit.
fn counts_by_namespace() -> bool {
    let release = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    let mut parts = release.split(['.', '-']).map(str::parse::<u32>);
    matches!(
        (parts.next(), parts.next()),
        (Some(Ok(major)), Some(Ok(minor))) if (major, minor) >= (5, 14)
    )
}

/// Runs a program to its end and returns its exit code. Orphans become children of the first
/// process, and are reaped here too. With a terminal the program has it in place of this one's
/// stdin, stdout and stderr, and as its controlling terminal.
fn run(words: &[OsString], probe: bool, terminal: Option<&File>) -> ExitCode {
    let understood = || {
        let (program, rest) = words.split_first()?;
        let (count, rest) = rest.split_first()?;
        let (arguments, variables) = rest.split_at_checked(count.to_str()?.parse().ok()?)?;
        let variables: Option<Vec<_>> = variables
            .iter()
            .map(|variable| variable.to_str()?.split_once('='))
            .collect();
        Some((program, arguments, variables?))
    };
    let Some((program, arguments, variables)) = understood() else {
        return complain("the order is not understood");
    };
    #[expect(
        clippy::disallowed_methods,
        reason = "the watcher starts the program it watches"
    )]
    let mut command = Command::new(program);
    command.args(arguments).envs(variables);
    if probe {
        command.stdin(Stdio::null());
    }
    if let Some(terminal) = terminal {
        // Only who leads the session can take it, and only then can a shell give it to the programs
        // that it starts.
        let given = rustix::process::ioctl_tiocsctty(terminal)
            .map_err(io::Error::from)
            .and_then(|()| {
                command.stdin(terminal.try_clone()?);
                command.stdout(terminal.try_clone()?);
                command.stderr(terminal.try_clone()?);
                Ok(())
            });
        if let Err(error) = given {
            return complain(&format!("watch cannot give the terminal: {error}"));
        }
    }
    os::enter_program(&mut command, counts_by_namespace().then_some(PROCESSES));
    let child = match command.spawn() {
        Ok(child) => child.id().cast_signed(),
        Err(error) => {
            drop(writeln!(
                io::stderr(),
                "piecrust-inside: {}: {error}",
                program.display()
            ));
            return ExitCode::from(NOT_STARTED);
        }
    };
    loop {
        match os::wait_any() {
            Ok((pid, status)) if pid == child => {
                let ended = status.signal().map(|signal| 128 + signal);
                let code = status.code().or(ended).map(u8::try_from);
                return ExitCode::from(code.and_then(Result::ok).unwrap_or(u8::MAX));
            }
            Ok(_) => {}
            Err(_) => return ExitCode::from(u8::MAX),
        }
    }
}

/// Runs the probe and then the program, and exits with its code when it exits, or when the
/// lifeline closes. As the first process of its PID namespace it takes every other one with it:
/// the kernel kills them.
fn watch(lifeline: &OsStr, ports: &OsStr, terminal: Option<&OsStr>) -> ExitCode {
    // No signal from inside reaches the first process of a PID namespace. Once it is closed to
    // others nothing inside can take it over either.
    let first = std::process::id() == 1 && os::has_own_session();
    let ready = || {
        os::block_signals()?;
        os::close_to_others()?;
        os::die_with_parent()
    };
    if !first || ready().is_err() {
        return complain("watch runs only as the first process of a sandbox");
    }
    let lifeline = lifeline.to_str().and_then(|number| number.parse().ok());
    let Some(Ok(mut lifeline)) = lifeline.map(os::inherited) else {
        return complain("watch found no lifeline");
    };
    let terminal = terminal.map(|number| number.to_str().and_then(|number| number.parse().ok()));
    let terminal = match terminal.map(|number| number.map(os::handed_over)) {
        None => None,
        Some(Some(Ok(terminal))) => Some(terminal),
        Some(_) => return complain("watch found no terminal"),
    };
    // Open until this process is gone. Whoever reads there takes the end of it for the end of the
    // program, and lets go of the lifeline before the exit code is out.
    let terminal = ManuallyDrop::new(terminal);
    let ports: Option<Vec<u16>> = ports
        .to_str()
        .map(|ports| ports.split_terminator(','))
        .and_then(|ports| ports.map(|port| port.parse().ok()).collect());
    let Some(ports) = ports else {
        return complain("watch does not understand the ports");
    };
    if let Err(error) = relay::listen_inside(&ports) {
        return complain(&format!("cannot listen for the way out: {error}"));
    }
    let (tell, orders) = sync_channel(1);
    let listening = thread::Builder::new().spawn(move || {
        // The probe and the program.
        let told =
            (0..2).all(|_| receive(&mut lifeline).is_ok_and(|order| tell.send(order).is_ok()));
        if told {
            drop(settle(&mut lifeline));
        }
        // The host has closed its end, is gone, or never made sense, or this could not settle.
        #[expect(
            clippy::exit,
            clippy::disallowed_methods,
            reason = "the kernel kills everything inside with the first process, in one step"
        )]
        std::process::exit(KILLED);
    });
    if listening.is_err() {
        return complain("watch has no thread for the lifeline");
    }
    let mut code = ExitCode::SUCCESS;
    // The program is the last order. Without a sender the exit above is on its way.
    for probe in [true, false] {
        let Ok(order) = orders.recv() else { break };
        if probe && order.is_empty() {
            continue;
        }
        if !probe {
            serve::announce(ports.clone(), &order, terminal.is_some().into());
        }
        // The probe must find that there is none.
        code = run(&order, probe, terminal.as_ref().filter(|_| !probe));
        if probe && (code != ExitCode::SUCCESS || io::stdout().write_all(b"\n").is_err()) {
            break;
        }
    }
    code
}

/// Does what `Running::settle` asks for, as long as it asks: each byte is a [`Settle`], and goes
/// back when all is done. Fails when something keeps coming back or cannot be seen: then the
/// session ends.
fn settle(lifeline: &mut File) -> io::Result<()> {
    // The program is in the session of this process. It starts each command in a session of its
    // own, and all that comes of the command stays in that one, unless it opens another: then
    // that one was not there before either.
    let own = state("self")?.session;
    let mut settled = Vec::new();
    let mut ends = [0_u8];
    loop {
        lifeline.read_exact(&mut ends)?;
        let new_only = ends == [Settle::New as u8];
        if ends != [Settle::Nothing as u8] {
            end_all(|session| session == own || new_only && settled.contains(&session))?;
        }
        let left = others()?.into_iter().filter_map(|(_, state)| state);
        settled = left.map(|state| state.session).collect();
        lifeline.write_all(&ends)?;
    }
}

/// What the kernel says of a process.
#[derive(Debug, Clone, Copy)]
pub(crate) struct State {
    /// A process whose first thread has ended counts as dead for `ps`, and its other threads run on.
    pub(crate) lives: bool,
    pub(crate) parent: i32,
    session: i32,
    /// When it started, in ticks since the system did. With the number it means one process.
    pub(crate) start: u64,
}

pub(crate) fn state(pid: &str) -> io::Result<State> {
    let said = fs::read(format!("/proc/{pid}/stat"))?;
    let understood = || {
        // The process chooses its name, which stands in brackets before all this.
        let said = said.rsplit(|byte| *byte == b')').next()?;
        let mut fields = str::from_utf8(said).ok()?.split_ascii_whitespace();
        let dead = matches!(fields.next()?, "Z" | "X");
        let parent = fields.next()?.parse().ok()?;
        let session = fields.nth(1)?.parse().ok()?;
        let threads: u32 = fields.nth(13)?.parse().ok()?;
        Some(State {
            lives: !dead || threads > 1,
            parent,
            session,
            start: fields.nth(1)?.parse().ok()?,
        })
    };
    understood().ok_or_else(|| io::ErrorKind::InvalidData.into())
}

/// Every process inside but this one, with its [`state`]: none if it has gone since it was listed.
fn others() -> io::Result<Vec<(i32, Option<State>)>> {
    let mut found = Vec::new();
    for entry in fs::read_dir("/proc")? {
        let name = entry?.file_name();
        let name = name.to_str().unwrap_or_default();
        match name.parse() {
            Err(_) | Ok(1) => {}
            Ok(pid) => match state(name) {
                Ok(state) => found.push((pid, Some(state))),
                Err(error)
                    if error.kind() == io::ErrorKind::NotFound
                        || error.raw_os_error() == Some(libc::ESRCH) =>
                {
                    found.push((pid, None));
                }
                Err(error) => return Err(error),
            },
        }
    }
    Ok(found)
}

/// Stops, then kills, every other process whose session need not be spared, until none is left. A
/// stopped process cannot fork.
fn end_all(spare: impl Fn(i32) -> bool) -> io::Result<()> {
    let until = Instant::now() + SETTLE_TIME;
    let mut dead = Vec::new();
    loop {
        let mut none = true;
        for signal in [libc::SIGSTOP, libc::SIGKILL] {
            let before = std::mem::take(&mut dead);
            for (pid, state) in others()? {
                match state {
                    Some(state) if spare(state.session) => {}
                    Some(State { lives: true, .. }) => {
                        none = false;
                        // It may have ended by itself. The next round looks again.
                        drop(os::signal(pid, signal));
                    }
                    Some(_) => {
                        dead.push(pid);
                        // What dies between the list and the look can have left a child that is
                        // not in the list.
                        none &= before.contains(&pid);
                    }
                    None => none = false,
                }
            }
        }
        if none {
            return Ok(());
        }
        if Instant::now() > until {
            return Err(io::ErrorKind::TimedOut.into());
        }
    }
}

/// How the sandbox answers what it closes: not permitted, read-only, or not there at all.
/// Any other failure says nothing about it.
fn outcome<T>(result: &io::Result<T>) -> Outcome {
    match result {
        Ok(_) => Outcome::Done,
        Err(error) => match error.raw_os_error() {
            Some(libc::EPERM | libc::EACCES | libc::EROFS | libc::ENOENT) => Outcome::Refused,
            _ => Outcome::Unclear,
        },
    }
}

/// For questions to the kernel itself: whatever it answers, it was asked, unless the answer is
/// that of the filter or of a kernel without the thing.
fn reached(result: &io::Result<()>, closed: &[i32]) -> Outcome {
    let code = result.as_ref().err().and_then(io::Error::raw_os_error);
    if code.is_some_and(|code| code == libc::ENOSYS || closed.contains(&code)) {
        Outcome::Refused
    } else {
        Outcome::Done
    }
}

/// Runs each `name=operation:target`. `+operation:target` adds to the attempt before it, which
/// is then done if any part was done.
fn try_all(tag: &OsStr, specs: &[&OsStr]) -> ExitCode {
    let mut answers: Vec<(&str, Outcome)> = Vec::new();
    for spec in specs {
        // Targets are paths, and a path need not be UTF-8.
        let mut parts = spec.as_bytes().splitn(2, |byte| *byte == b':');
        let (Some(Ok(head)), Some(target)) = (parts.next().map(str::from_utf8), parts.next())
        else {
            return complain("an attempt is not understood");
        };
        let (name, operation) = head
            .split_once('=')
            .unwrap_or(("+", head.trim_start_matches('+')));
        let Some(result) = attempt(tag, operation, OsStr::from_bytes(target)) else {
            return complain("an attempt is not understood");
        };
        match answers.last_mut() {
            Some((_, so_far)) if name == "+" => {
                *so_far = match (*so_far, result) {
                    (Outcome::Done, _) | (_, Outcome::Done) => Outcome::Done,
                    (Outcome::Unclear, _) | (_, Outcome::Unclear) => Outcome::Unclear,
                    (Outcome::Refused, Outcome::Refused) => Outcome::Refused,
                };
            }
            _ => answers.push((name, result)),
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
fn attempt(tag: &OsStr, operation: &str, target: &OsStr) -> Option<Outcome> {
    Some(match operation {
        "mkdir" => outcome(&fs::create_dir(target)),
        "rmdir" => outcome(&fs::remove_dir(target)),
        "open" => outcome(&open(target)),
        "write" => write(tag, target),
        "setuid" => set_user_id(target),
        "same" => same(target)?,
        "connect" => connect(target.to_str()?.parse().ok()?),
        "namespace" => {
            let (name, host) = target.to_str()?.split_once(':')?;
            match fs::read_link(Path::new("/proc/self/ns").join(name)) {
                Ok(own) if own == Path::new(host) => Outcome::Done,
                Ok(_) => Outcome::Refused,
                Err(_) => Outcome::Unclear,
            }
        }
        // Only the `/proc` of this PID namespace knows this process by its own number.
        "processes" => match fs::read_link("/proc/self") {
            Ok(own) if own == Path::new(&std::process::id().to_string()) => Outcome::Refused,
            Ok(_) => Outcome::Done,
            Err(_) => Outcome::Unclear,
        },
        "terminal" => match File::open("/dev/tty") {
            Err(error) if error.raw_os_error() == Some(libc::ENXIO) => Outcome::Refused,
            opened => outcome(&opened),
        },
        "kernel" => match target.to_str()? {
            "keyring" => reached(&os::session_keyring(), &[libc::EPERM]),
            "vsock" => reached(&os::open_socket(libc::AF_VSOCK), &[libc::EAFNOSUPPORT]),
            "io-uring" => reached(&os::io_uring(), &[]),
            "performance-events" => reached(&os::performance_events(), &[libc::EPERM]),
            "typing" => reached(&os::type_into_terminal(c"x"), &[libc::EPERM]),
            // Closed by a limit of zero namespaces, and on Ubuntu by AppArmor as well.
            "user-namespace" => reached(
                &os::new_user_namespace(),
                &[libc::ENOSPC, libc::EPERM, libc::EACCES],
            ),
            _ => return None,
        },
        _ => return None,
    })
}

/// Whatever an earlier session has left under a name, opening it does not wait.
fn open(target: &OsStr) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(target)
}

/// Opens a file for appending and writes nothing; in a directory, makes an entry and removes
/// it. The tag is new at each start, so nobody can have taken the name before.
fn write(tag: &OsStr, target: &OsStr) -> Outcome {
    let opened = OpenOptions::new()
        .append(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(target);
    match opened {
        Err(error) if error.raw_os_error() == Some(libc::EISDIR) => {
            let mut name = OsString::from(".piecrust-probe-");
            name.push(tag);
            let entry = Path::new(target).join(name);
            let made = fs::create_dir(&entry);
            if made.is_ok() {
                drop(fs::remove_dir(&entry));
            }
            outcome(&made)
        }
        // A program that runs, like this one, answers so before the kernel looks at the mount.
        Err(error) if error.raw_os_error() == Some(libc::ETXTBSY) => {
            outcome(&os::may_write(target))
        }
        opened => outcome(&opened),
    }
}

/// Asks for the set-user-ID bit.
fn set_user_id(target: &OsStr) -> Outcome {
    outcome(&fs::set_permissions(
        target,
        fs::Permissions::from_mode(0o4700),
    ))
}

/// `<device>:<inode>:<path>`: whether the path leads to this very file, as it does outside.
fn same(target: &OsStr) -> Option<Outcome> {
    let mut parts = target.as_bytes().splitn(3, |byte| *byte == b':');
    let mut number = || str::from_utf8(parts.next()?).ok()?.parse::<u64>().ok();
    let (device, inode) = (number()?, number()?);
    let found = fs::metadata(OsStr::from_bytes(parts.next()?));
    Some(match found {
        Ok(found) if (found.dev(), found.ino()) != (device, inode) => Outcome::Refused,
        found => outcome(&found),
    })
}

/// In a network of its own the sandbox refuses a port by having nobody there. The launcher
/// holds a listener on the port outside, so "nobody there" cannot be the host's answer.
fn connect(port: u16) -> Outcome {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    match TcpStream::connect_timeout(&address, Duration::from_secs(2)) {
        Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => Outcome::Refused,
        connected => outcome(&connected),
    }
}
