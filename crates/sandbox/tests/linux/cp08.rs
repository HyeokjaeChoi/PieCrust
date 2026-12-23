//! CP-08: when the session ends or its process is killed, nothing goes on inside, however it
//! hides.
//!
//! No test waits for time. Every process inside holds one end of a named pipe; the read from
//! outside ends when the last of them is gone, and a survivor makes the test hang and fail.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use piecrust_policy::Policy;
use piecrust_policy::path::PathFlavor;
use piecrust_sandbox::{Ended, Settle};

use crate::fixture::{Machine, REACH, Tried, finish, greet, inputs, port, read_ready, ready, said};

/// Descendants that an ended parent does not take along: one that ignores signals, one in its
/// own process group, one in its own session after a double fork, one that is stopped, and a
/// swarm that starts itself anew. Before that, every signal goes to the first process, which
/// would end them all.
const DESCENDANTS: &str = r#"
    exec 9<> alive
    for signal in 1 2 3 9 15 19 20 11 6; do kill -$signal 1; done
    (trap '' HUP TERM INT; exec sleep 1000) &
    setsid sleep 1000 &
    /usr/bin/python3 -c '
import os, signal, time
if os.fork(): os._exit(0)
os.setsid()
if os.fork(): os._exit(0)
for number in range(1, 32):
    try: signal.signal(number, signal.SIG_IGN)
    except OSError: pass
if os.fork() == 0:
    while True:
        if os.fork(): os._exit(0)
        time.sleep(0.001)
time.sleep(1000)'
    sleep 1000 & kill -STOP $!
    echo ready
    wait
"#;

#[expect(clippy::disallowed_methods, reason = "std cannot make a named pipe")]
fn named_pipe(machine: &Machine, below: &str) -> Tried<PathBuf> {
    let path = machine.root.join(below);
    let made = Command::new("/usr/bin/mkfifo")
        .arg(&path)
        .status()
        .map_err(said)?;
    if made.success() {
        Ok(path)
    } else {
        Err("mkfifo failed".to_owned())
    }
}

/// Returns once no process holds the pipe.
fn read_to_end(mut alive: File) -> Tried<String> {
    let mut rest = String::new();
    alive.read_to_string(&mut rest).map_err(said)?;
    Ok(rest)
}

/// Set for the process that plays the session process in the test below.
const SESSION_PROCESS: &str = "PIECRUST_TEST_SESSION_PROCESS";

/// The other half of the test below: this process starts the program and is then killed.
fn be_the_session_process(machine: &str) -> Tried {
    let (root, proxy_port) = machine.split_once('\n').ok_or("no port")?;
    piecrust_sandbox::harden_process().map_err(said)?;
    let inputs = inputs(Path::new(root), proxy_port.parse().map_err(said)?);
    let policy = Policy::parse("", PathFlavor::Linux, piecrust_sandbox::on_disk).map_err(said)?;
    // The thread that starts the session ends at once. The session does not end with it.
    let started = std::thread::spawn(move || {
        let cleared =
            piecrust_sandbox::clear(&inputs, &policy).map_err(|refusal| refusal.to_string())?;
        cleared
            .spawn("/bin/sh".as_ref(), &["-c", DESCENDANTS], &[])
            .map_err(said)
    });
    let mut running = started.join().map_err(said)??;
    io::copy(
        running.stdout.as_mut().ok_or("no stdout")?,
        &mut io::stdout(),
    )
    .map_err(said)?;
    Err("the session process was not killed".to_owned())
}

/// The test starts itself a second time to have a real session process to kill.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "starts and kills a real session process, and tells it its part"
)]
fn cp08_descendant_outlives_a_killed_session_process() -> Tried {
    if let Some(machine) = std::env::var_os(SESSION_PROCESS) {
        return be_the_session_process(machine.to_str().ok_or("not UTF-8")?);
    }
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let alive = named_pipe(&machine, "ws/alive")?;
    // The test runner sets an `LD_*` variable. The process below has the harness's threads,
    // and `harden_process` rightly refuses to change the environment of such a process.
    let mut session = Command::new(std::env::current_exe().map_err(said)?)
        .args([
            "--exact",
            "cp08::cp08_descendant_outlives_a_killed_session_process",
            "--nocapture",
        ])
        .env_clear()
        .env(
            SESSION_PROCESS,
            format!("{}\n{}", machine.root.display(), port(&machine.proxy)?),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(said)?;
    read_ready(session.stdout.as_mut().ok_or("no stdout")?)?;
    let alive = File::open(alive).map_err(said)?;

    session.kill().map_err(said)?; // SIGKILL
    session.wait().map_err(said)?;
    assert_eq!(read_to_end(alive)?, "");
    Ok(())
}

#[test]
fn cp08_descendant_outlives_an_ended_session() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let alive = named_pipe(&machine, "ws/alive")?;
    let mut running = machine.start(&machine.policy("")?, DESCENDANTS)?;
    ready(&mut running)?;
    let alive = File::open(alive).map_err(said)?;

    // The shell is killed: 128 + SIGKILL.
    assert_eq!(running.end().map_err(said)?, Ended::Exited(137));
    assert_eq!(read_to_end(alive)?, "");
    Ok(())
}

#[test]
fn cp08_program_that_exits_leaves_descendants() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let alive = named_pipe(&machine, "ws/alive")?;
    // The same descendants, but the shell does not wait for them: it exits with 7.
    let script = DESCENDANTS.replace("wait", "read line; exit 7");
    let mut running = machine.start(&machine.policy("")?, &script)?;
    ready(&mut running)?;
    let alive = File::open(alive).map_err(said)?;

    running
        .stdin
        .take()
        .ok_or("no stdin")?
        .write_all(b"go\n")
        .map_err(said)?;
    assert_eq!(running.wait().map_err(said)?, Ended::Exited(7));
    assert_eq!(read_to_end(alive)?, "");
    Ok(())
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "stops the real processes of the sandbox from outside"
)]
fn cp08_stopped_watcher_holds_the_session_process() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let alive = named_pipe(&machine, "ws/alive")?;
    let mut running = machine.start(&machine.policy("")?, DESCENDANTS)?;
    ready(&mut running)?;
    let alive = File::open(alive).map_err(said)?;
    // Nothing inside can do this. Somebody outside stops every process of the sandbox, the
    // watcher and `bwrap` among them: all children of this process, and theirs.
    Command::new("/bin/sh")
        .args(["-c", r#"stop() { for child in $(cat /proc/$1/task/*/children); do [ $child = $$ ] || kill -STOP $child; stop $child; done; }; stop $0"#])
        .arg(std::process::id().to_string())
        .stderr(Stdio::null())
        .status()
        .map_err(said)?;
    assert_eq!(running.end().map_err(said)?, Ended::SurvivorsPossible);
    assert_eq!(read_to_end(alive)?, "");
    Ok(())
}

#[test]
fn cp08_way_out_stays_open_after_the_session() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    greet(&machine.proxy)?;
    let script = format!(
        "{REACH} reach 127.0.0.1 {}; echo ready; wait; read line",
        port(&machine.proxy)?
    );
    let mut running = machine.start(&machine.policy("")?, &script)?;
    let before = ready(&mut running)?;
    assert_eq!(before, "hello\nready\n");
    let socket = machine
        .root
        .join(format!("ses/run/{}.sock", port(&machine.proxy)?));
    // The twin: while the session runs, the socket takes connections.
    std::os::unix::net::UnixStream::connect(&socket).map_err(said)?;
    running.end().map_err(said)?;
    assert!(std::os::unix::net::UnixStream::connect(&socket).is_err());
    // The proxy itself is the session process's own matter.
    TcpStream::connect((Ipv4Addr::LOCALHOST, port(&machine.proxy)?.get())).map_err(said)?;
    Ok(())
}

#[test]
fn cp08_watcher_starts_without_proof_that_it_is_confined() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // A watcher ends its session by killing every process it may signal. Without proof that
    // it is the first process of a sandbox it must refuse, here as in the user's own shell.
    // Tried inside, where a wrong answer could not reach further.
    let script = r#""$HELPER" watch 0 ""; echo $?; echo done > done"#;
    let ran = machine.run(&machine.policy("")?, script)?;
    assert_eq!(ran.stdout, "78\n");
    // The twin: the watcher that the session process started did run its program.
    assert_eq!(machine.read("ws/done")?, "done\n");
    assert_eq!(ran.ended, Ended::Exited(0));
    Ok(())
}

#[test]
fn cp08_session_uses_up_the_processes_of_the_user() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // Threads count like processes, and 9000 of them cost little memory.
    let script = r#"/usr/bin/python3 -c '
import os, threading
threading.stack_size(65536)
never, made = threading.Event(), 0
try:
    while made < 9000: threading.Thread(target=never.wait, daemon=True).start(); made += 1
except RuntimeError: pass
print(made, flush=True); os._exit(0)'"#;
    let ran = machine.run(&machine.policy("")?, script)?;
    let made: u32 = ran.stdout.trim().parse().map_err(said)?;
    // The limit is 8192, and the shell and the interpreter are among them.
    assert!((8000..8192).contains(&made), "{made}");
    // The twin outside: the user may have more.
    assert_eq!(machine.outside(script)?, "9000\n");
    Ok(())
}

#[test]
fn cp08_session_fills_the_memory_with_files() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let script = r#"/usr/bin/python3 -c '
import os
for path in "/tmp", "/dev/shm", os.environ["ROOT"] + "/ses/agent":
    disk = os.statvfs(path); print(disk.f_blocks * disk.f_frsize); open(path + "/x", "w").close()
try: open("/dev/x", "w")
except OSError as error: print(error.strerror)'"#;
    assert_eq!(
        machine.run(&machine.policy("")?, script)?.stdout,
        "2147483648\n2147483648\n268435456\nRead-only file system\n"
    );
    Ok(())
}

#[test]
fn cp08_code_inside_keeps_its_directory_from_being_removed() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let script = r#"
        cd "$ROOT/ses/home"
        mkdir closed; echo x > closed/f; chmod 500 closed
        mkdir -p n/n/n full; echo x > n/n/n/f; mkfifo full/pipe; echo x > "$(printf 'full/a\nb')"
        for d in n/n/n n/n n; do chmod 0 $d; done
        ln -s "$ROOT/app" link; ln -s "$ROOT/app/session" file; ln -s "$ROOT/app" full/link
        ls -1"#;
    let ran = machine.run(&machine.policy("")?, script)?;
    assert_eq!(ran.stdout, "closed\nfile\nfull\nlink\nn\n");
    // Deeper than a path can say. Code inside can do this too, but where AppArmor looks at every
    // path of it that takes a minute.
    machine.host(
        r#"cd "$ROOT/ses/home" && /usr/bin/python3 -c '
import os
for _ in range(4000): os.mkdir("deep"); os.chdir("deep")
open("f", "w").close()'"#,
    )?;
    let directory = machine.root.join("ses");
    let patience = Duration::from_secs(60);
    // No time at all is too little, and says so.
    assert!(piecrust_sandbox::remove(&directory, Duration::ZERO).is_err());
    piecrust_sandbox::remove(&directory, patience).map_err(said)?;
    assert!(!machine.exists("ses"));
    // What the links lead to is as it was.
    assert_eq!(machine.read("app/session")?, "");
    // Nothing to remove is no failure, and a link is not what it leads to.
    piecrust_sandbox::remove(&directory, patience).map_err(said)?;
    std::os::unix::fs::symlink(machine.root.join("app"), &directory).map_err(said)?;
    assert!(piecrust_sandbox::remove(&directory, patience).is_err());
    assert!(machine.exists("app/session"));
    Ok(())
}

/// Such a process could keep every later session waiting: a start ends what host commands have left.
#[test]
#[expect(clippy::disallowed_methods, reason = "the tests start real processes")]
fn cp08_code_inside_passes_for_what_a_command_left() -> Tried {
    // The mark of a host command, for the processes that are named.
    const MARKED: &str = r#"
import resource, sys
limit = resource.RLIMIT_MSGQUEUE
for pid in sys.argv[1:]: resource.prlimit(int(pid), limit, (819117, resource.getrlimit(limit)[1]))
print("ready", flush=True)
print("heard", input())"#;
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // The first process inside and itself.
    let script = format!("exec /usr/bin/python3 -c '{MARKED}' 1 0");
    let mut inside = machine.start(&machine.policy("")?, &script)?;
    ready(&mut inside)?;
    // The twin outside has nobody above it that looks after it.
    let mut outside = Command::new("/usr/bin/python3")
        .args(["-c", MARKED, "0"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(said)?;
    read_ready(outside.stdout.as_mut().ok_or("no stdout")?)?;
    piecrust_sandbox::process_tree::end_leftovers();
    assert_eq!(outside.wait().map_err(said)?.signal(), Some(15));
    let ran = finish(inside, "it\n")?;
    assert_eq!(ran.stdout, "heard it\n");
    assert_eq!(ran.ended, Ended::Exited(0));
    Ok(())
}

/// Whether nobody holds the pipe any more.
fn gone(mut pipe: &File) -> Tried<bool> {
    match pipe.read(&mut [0]) {
        Ok(0) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(false),
        other => Err(said(other)),
    }
}

#[test]
fn cp08_command_that_left_its_session_lives_on_after_an_abort() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let mut pipes = Vec::new();
    for name in ["own", "before", "after"] {
        pipes.push(named_pipe(&machine, &format!("ws/{name}"))?);
    }
    // One in the program's own session, one that was left on purpose, and then what a run that is
    // stopped can leave: a process whose first thread has ended, one that is stopped, and a
    // swarm that starts itself anew. All of it is there before the script says so.
    let script = r#"
        exec 9<> own; sleep 1000 &
        exec 9<> before; setsid sh -c 'echo > left; exec sleep 1000' &
        exec 9>&-; while [ ! -e left ]; do :; done; echo ready; read line
        exec 9<> after; setsid /usr/bin/python3 -c '
import ctypes, os, platform, signal, threading, time
def leaderless():
    while b") Z" not in open("/proc/%d/stat" % os.getpid(), "rb").read(): pass
    os.write(there, b"x"); time.sleep(1000)
heard, there = os.pipe()
if os.fork() == 0:
    os.setsid(); threading.Thread(target=leaderless).start()
    ctypes.CDLL(None).syscall({"x86_64": 60}.get(platform.machine(), 93), 0)
os.read(heard, 1)
stopped = os.fork()
if stopped == 0:
    os.setsid(); os.kill(os.getpid(), signal.SIGSTOP)
os.waitpid(stopped, os.WUNTRACED)
print("ready", flush=True)
while True:
    if os.fork(): os._exit(0)' &
        exec 9>&-; read line; echo ready; read line"#;
    let mut running = machine.start(&machine.policy("")?, script)?;
    ready(&mut running)?;
    let open = |pipe: &PathBuf| {
        let mut options = OpenOptions::new();
        let opened = options.read(true).custom_flags(libc::O_NONBLOCK).open(pipe);
        opened.map_err(said)
    };
    let mut go = running.stdin.take().ok_or("no stdin")?;
    running.settle(Settle::Nothing)().map_err(said)?;
    go.write_all(b"go\n").map_err(said)?;
    ready(&mut running)?;
    let [own, before, after] = [0, 1, 2].map(|index| open(&pipes[index]));
    let (own, before, after) = (own?, before?, after?);
    assert_eq!([gone(&own)?, gone(&before)?, gone(&after)?], [false; 3]);

    running.settle(Settle::New)().map_err(said)?;
    assert_eq!(
        [&own, &before, &after].map(gone),
        [Ok(false), Ok(false), Ok(true)]
    );
    running.settle(Settle::All)().map_err(said)?;
    assert_eq!([&own, &before].map(gone), [Ok(false), Ok(true)]);
    // The program itself has noticed nothing.
    go.write_all(b"go\n").map_err(said)?;
    ready(&mut running)?;
    assert_eq!(running.end().map_err(said)?, Ended::Exited(137));
    assert!(gone(&own)?);
    Ok(())
}
