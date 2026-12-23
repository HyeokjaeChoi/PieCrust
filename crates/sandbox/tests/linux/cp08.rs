//! CP-08: when the session ends or its process is killed, nothing goes on inside, however it
//! hides.
//!
//! No test waits for time. Every process inside holds one end of a named pipe; the read from
//! outside ends when the last of them is gone, and a survivor makes the test hang and fail.

use std::fs::File;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use piecrust_policy::Policy;
use piecrust_policy::path::PathFlavor;
use piecrust_sandbox::Ended;

use crate::fixture::{Machine, REACH, Tried, greet, inputs, port, read_ready, ready, said};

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
