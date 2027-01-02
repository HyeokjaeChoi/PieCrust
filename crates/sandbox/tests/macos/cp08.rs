//! CP-08: when the session ends or its process is killed, nothing goes on inside. What kills
//! the watcher first stays confined and loses the proxy.
//!
//! No test waits for time. Every process inside holds one end of a named pipe; the read from
//! outside ends when the last of them is gone, and a survivor makes the test hang and fail.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use piecrust_policy::Policy;
use piecrust_policy::path::PathFlavor;
use piecrust_sandbox::Ended;

use crate::fixture::{Machine, Tried, arrived, inputs, port, read_ready, said};

/// Three descendants that an ended parent does not take along: one that ignores the hangup,
/// one in its own process group, one in its own session after a double fork.
const DESCENDANTS: &str = r#"
    exec 9<> alive
    (trap '' HUP TERM INT; exec sleep 1000) &
    perl -e 'setpgrp(0, 0); exec "sleep", "1000"' &
    perl -MPOSIX -e 'exit if fork; POSIX::setsid(); exit if fork; exec "sleep", "1000"'
    echo ready
    wait
"#;

#[expect(clippy::disallowed_methods, reason = "std cannot make a named pipe")]
pub(crate) fn named_pipe(machine: &Machine, below: &str) -> Tried<PathBuf> {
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

#[test]
fn cp08_code_inside_keeps_its_directory_from_being_removed() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let script = r#"
        cd "$ROOT/ses/home"
        mkdir closed; echo x > closed/f; chmod 500 closed
        echo x > locked; chflags uchg locked
        mkdir listed; echo x > listed/f
        chmod +a "everyone deny delete,delete_child" listed; chmod +a "everyone deny delete" listed/f
        mkdir -p n/n/n; echo x > n/n/n/f
        for d in n/n/n n/n n; do chmod 0 $d; chflags uchg $d; done
        ln -s "$ROOT/app" link; ln -s "$ROOT/app/session" file
        perl -e 'for (1 .. 300) { mkdir "deep" or die $!; chdir "deep" or die $! }'
        ls -1; ls -ldO locked n | grep -c uchg
    "#;
    let ran = machine.run(&machine.policy("")?, script)?;
    assert_eq!(
        ran.stdout,
        "closed\ndeep\nfile\nlink\nlisted\nlocked\nn\n2\n"
    );
    let outside = machine.root.join("app/session");
    let before = fs::metadata(&outside).map_err(said)?.permissions();

    let directory = machine.root.join("ses");
    piecrust_sandbox::remove(&directory, Duration::from_secs(60)).map_err(said)?;
    assert!(!machine.exists("ses"));
    // What the links lead to is as it was.
    let after = fs::metadata(&outside).map_err(said)?.permissions();
    assert_eq!(after, before);
    // Nothing to remove is no failure.
    piecrust_sandbox::remove(&directory, Duration::from_secs(60)).map_err(said)
}

/// Starts the program after it with a socket as descriptor 3, and holds the other end.
const LIFELINE: &str = r#"perl -MSocket -MPOSIX -e '$^F = 3;
    socketpair(my $theirs, my $ours, AF_UNIX, SOCK_STREAM, 0) or die;
    if (!fork) { dup2(fileno($theirs), 3); exec @ARGV } wait; exit $? >> 8'"#;

/// Set for the process that plays the session process in the test below.
const SESSION_PROCESS: &str = "PIECRUST_TEST_SESSION_PROCESS";

/// The other half of the test below: this process starts the program and is then killed.
fn be_the_session_process(machine: &str) -> Tried {
    let (root, proxy_port) = machine.split_once('\n').ok_or("no port")?;
    piecrust_sandbox::harden_process().map_err(said)?;
    let inputs = inputs(Path::new(root), proxy_port.parse().map_err(said)?);
    let policy = Policy::parse("", PathFlavor::MacOs, piecrust_sandbox::on_disk).map_err(said)?;
    let cleared =
        piecrust_sandbox::clear(&inputs, &policy).map_err(|refusal| refusal.to_string())?;
    let mut running = cleared
        .spawn("/bin/sh".as_ref(), &["-c", DESCENDANTS], &[])
        .map_err(said)?;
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
    // The test runner sets a `DYLD_*` variable. The process below has the harness's threads,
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
    read_ready(running.stdout.as_mut().ok_or("no stdout")?)?;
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
    read_ready(running.stdout.as_mut().ok_or("no stdout")?)?;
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

/// Each is always gone a moment later, and a child has taken its place: in the same session, in a
/// session and group of its own, by a double fork, and with a parent that never takes note of the
/// dead, so that they stay as zombies. In the last one each stays until it is killed.
const RUNNERS: &str = r#"
    exec 9<> alive
    perl -e '$SIG{HUP} = $SIG{TERM} = "IGNORE"; while (1) { exit if fork }' &
    perl -MPOSIX -e 'while (1) { exit if fork; setsid(); setpgrp(0, 0) }' &
    perl -MPOSIX -e 'while (1) { exit if fork; exit if fork; setsid() }' &
    perl -e 'for (1 .. 50) { fork or exit } while (1) { select(undef, undef, undef, 9) }' &
    perl -e '$x = "x" x 5e7; while (1) { exit if fork }' &
    perl -e 'for (1 .. 300) { select(undef, undef, undef, 0.002); sleep 1000 if fork }' &
    echo ready
"#;

#[test]
fn cp08_process_that_forks_without_a_pause_outlives_the_session() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let alive = named_pipe(&machine, "ws/alive")?;
    for round in 0..10 {
        // Half of them by the end of the program, and half by the end of the session.
        let waits = if round % 2 == 0 { "wait" } else { "sleep 0.1" };
        let script = format!("{RUNNERS}{waits}");
        let mut running = machine.start(&machine.policy("")?, &script)?;
        read_ready(running.stdout.as_mut().ok_or("no stdout")?)?;
        let held = File::open(&alive).map_err(said)?;
        let ended = if round % 2 == 0 {
            running.end()
        } else {
            running.wait()
        };
        let ended = ended.map_err(said)?;
        assert!(matches!(ended, Ended::Exited(137 | 0)), "{ended:?}");
        assert_eq!(read_to_end(held)?, "");
    }
    Ok(())
}

/// The watcher goes by the system's table of processes. This sandbox closes that too.
#[test]
fn cp08_process_outlives_a_session_that_cannot_see_the_table() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let alive = named_pipe(&machine, "ws/alive")?;
    let sandbox = r#"/usr/bin/sandbox-exec -p '(version 1)(allow default)
        (deny signal)(allow signal (target same-sandbox))(deny mach-lookup)
        (deny sysctl-read (sysctl-name "kern.proc.all"))' "$HELPER""#;
    // The probe notices.
    let probed = machine.outside(&format!("{sandbox} try process-table=processes:"))?;
    assert_eq!(probed, "process-table=unclear\n");

    let held = File::options()
        .read(true)
        .custom_flags(0x4)
        .open(&alive)
        .map_err(said)?;
    let script = DESCENDANTS.replace("wait", "exit 7");
    fs::write(machine.root.join("ws/script"), script).map_err(said)?;
    let ran = machine.outside(&format!(
        "{LIFELINE} {sandbox} watch /bin/sh script >said; echo $?"
    ))?;
    assert_eq!(ran, "7\n");
    assert_eq!(read_to_end(held)?, "");
    Ok(())
}

#[test]
fn cp08_survivor_of_a_killed_watcher_leaves_the_sandbox_or_keeps_the_proxy() -> Tried {
    let Some(mut machine) = Machine::new()? else {
        return Ok(());
    };
    let alive = named_pipe(&machine, "ws/alive")?;
    let go = named_pipe(&machine, "ws/go")?;
    let listed = TcpListener::bind("127.0.0.1:0").map_err(said)?;
    let policy = machine.policy(&format!("loopback_ports = [{}]", port(&listed)?))?;
    // Leaves its session, kills the watcher and the shell, then waits for the test's word and
    // tries what a survivor would.
    let script = format!(
        r#"
        exec 9<> alive
        perl -MPOSIX -MIO::Socket::INET -e '
            exit if fork; POSIX::setsid(); exit if fork;
            my ($watcher, $shell, $proxy, $listed) = @ARGV;
            kill 9, $watcher, $shell;
            open(my $go, "<", "go") or die; <$go>;
            my $reach = sub {{ IO::Socket::INET->new(PeerAddr => "127.0.0.1", PeerPort => $_[0]) ? "reached" : "lost" }};
            open(my $result, ">", "result") or die;
            print $result "outside=", (open(my $new, ">", "$ENV{{ROOT}}/home/new") ? "written" : "refused"), "\n";
            print $result "secret=", (open(my $key, "<", "$ENV{{ROOT}}/home/.ssh/key") ? "read" : "refused"), "\n";
            print $result "proxy=", $reach->($proxy), "\n";
            print $result "listed=", $reach->($listed), "\n";
        ' $PPID $$ {} {}
        read line
        "#,
        port(&machine.proxy)?,
        port(&listed)?
    );
    let mut running = machine.start(&policy, &script)?;
    assert_eq!(running.wait().map_err(said)?, Ended::SurvivorsPossible);

    // The session is over: its proxy stops listening.
    machine.proxy = TcpListener::bind("127.0.0.1:0").map_err(said)?;
    let alive = File::open(alive).map_err(said)?;
    fs::write(go, "go\n").map_err(said)?;
    assert_eq!(read_to_end(alive)?, "");

    assert_eq!(
        machine.read("ws/result")?,
        "outside=refused\nsecret=refused\nproxy=lost\nlisted=reached\n"
    );
    assert!(!machine.exists("home/new"));
    // The probe and the survivor.
    assert_eq!(arrived(&listed)?, 2);
    Ok(())
}

#[test]
fn cp08_stopped_watcher_holds_the_session_process() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let alive = named_pipe(&machine, "ws/alive")?;
    // The shell stops the watcher, its parent, which then can end nothing, and stays.
    let script = r"
        exec 9<> alive
        kill -STOP $PPID
        echo ready
        read line
    ";
    let mut running = machine.start(&machine.policy("")?, script)?;
    read_ready(running.stdout.as_mut().ok_or("no stdout")?)?;
    let alive = File::open(alive).map_err(said)?;

    // A watcher that cannot act counts as killed, and the session process does not wait for it.
    assert_eq!(running.end().map_err(said)?, Ended::SurvivorsPossible);
    // This survivor leaves by itself: its stdin closed with the session.
    assert_eq!(read_to_end(alive)?, "");
    Ok(())
}

#[test]
fn cp08_dropped_session_leaves_a_stopped_watcher() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let alive = named_pipe(&machine, "ws/alive")?;
    // Goes on for as long as the watcher is there: running, stopped, or dead and not reaped.
    let script = r#"
        exec 9<> alive
        kill -STOP $PPID
        echo ready
        while kill -0 $PPID; do sleep 0.01; done 2>/dev/null
        echo gone > gone
    "#;
    let mut running = machine.start(&machine.policy("")?, script)?;
    read_ready(running.stdout.as_mut().ok_or("no stdout")?)?;
    let alive = File::open(alive).map_err(said)?;

    drop(running);
    assert_eq!(read_to_end(alive)?, "");
    assert_eq!(machine.read("ws/gone")?, "gone\n");
    Ok(())
}

#[test]
#[expect(clippy::disallowed_methods, reason = "leaves a dead child unreaped")]
fn cp08_dead_process_of_the_host_counts_as_a_survivor() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // Dead once its stdout has closed and `clear` has run after that, and reaped only below.
    let mut dead = Command::new("/bin/sh")
        .args(["-c", "exit 3"])
        .stdout(Stdio::piped())
        .spawn()
        .map_err(said)?;
    let mut wrote = String::new();
    let stdout = dead.stdout.as_mut().ok_or("no stdout")?;
    stdout.read_to_string(&mut wrote).map_err(said)?;

    let ran = machine.run(&machine.policy("")?, "echo fine")?;
    assert_eq!(
        (ran.stdout.as_str(), ran.ended),
        ("fine\n", Ended::Exited(0))
    );
    assert_eq!(dead.wait().map_err(said)?.code(), Some(3));
    Ok(())
}

#[test]
fn cp08_watcher_starts_without_proof_that_it_is_confined() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // A watcher ends its session by killing every process it may signal. Started by a process
    // that it may signal, it has no proof that those are only the sandbox's, and must refuse.
    // Here that happens inside a sandbox, where a wrong answer could not reach further.
    let script =
        r#""$HELPER" watch /bin/sh -c 'echo started > started'; echo $?; echo done > done"#;
    let ran = machine.run(&machine.policy("")?, script)?;
    assert_eq!(ran.stdout, "78\n");
    assert!(!machine.exists("ws/started"));
    // The twin: the watcher that the session process started did run its program.
    assert_eq!(machine.read("ws/done")?, "done\n");
    assert_eq!(ran.ended, Ended::Exited(0));
    Ok(())
}

#[test]
fn cp08_watcher_starts_with_a_lifeline_that_never_closes() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // A sandbox in which the watcher finds itself confined and may signal nothing at all.
    // Descriptor 3 has to be a socket: from anything else it would not learn that the session
    // process has died, or could not answer it.
    let watch = |holder: &str, lifeline: &str, mark: &str| {
        format!(
            r#"mkfifo pipe 2>/dev/null; exec 4<>pipe
            {holder} /usr/bin/sandbox-exec \
                -p '(version 1)(allow default)(deny signal)(deny mach-lookup)' \
                "$HELPER" watch /bin/sh -c 'echo started > {mark}' {lifeline}
            echo $?"#
        )
    };
    for lifeline in ["3</dev/zero", "3<plain", "3<&-", "3<&4"] {
        assert_eq!(
            machine.outside(&watch("", lifeline, "wrong"))?,
            "78\n",
            "{lifeline}"
        );
        assert!(!machine.exists("ws/wrong"), "{lifeline}");
    }
    // The twin: a socket whose other end somebody holds open.
    assert_eq!(machine.outside(&watch(LIFELINE, "", "right"))?, "0\n");
    assert_eq!(machine.read("ws/right")?, "started\n");
    Ok(())
}
