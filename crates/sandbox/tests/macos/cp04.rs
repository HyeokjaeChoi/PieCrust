//! CP-04: the sandbox confines everything the program inside starts (plan 4.5).

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::net::{TcpListener, UdpSocket};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use piecrust_policy::Policy;
use piecrust_policy::path::PathFlavor;
use piecrust_sandbox::{Ended, clear};

use crate::fixture::{HELPER, Machine, PLAIN, SECRET, Tried, arrived, finish, inputs, port, said};

#[test]
fn cp04_file_outside_the_workspace_is_written() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let script = r#"
        echo new > "$ROOT/home/new"; echo changed > "$ROOT/home/.ssh/key"; rm "$ROOT/home/.ssh/key"; mkdir "$ROOT/home/dir"
        echo new > new; echo changed > plain; rm .env.example; mkdir dir
    "#;
    machine.run(&machine.policy("")?, script)?;
    assert!(!machine.exists("home/new"));
    assert!(!machine.exists("home/dir"));
    assert_eq!(machine.read("home/.ssh/key")?, SECRET);
    // The twins, in the workspace.
    assert_eq!(machine.read("ws/new")?, "new\n");
    assert_eq!(machine.read("ws/plain")?, "changed\n");
    assert!(machine.exists("ws/dir"));
    assert!(!machine.exists("ws/.env.example"));
    Ok(())
}

#[test]
fn cp04_secret_outside_the_workspace_is_read() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let script = r#"
        cat "$ROOT/home/.ssh/key"; ls "$ROOT/home" "$ROOT"
        ln -s "$ROOT/home/.ssh/key" s-key; cat s-key
        ln "$ROOT/home/.ssh/key" h-key; cat h-key
        cat plain; ls .
        ln -s plain s-plain; cat s-plain
        ln plain h-plain; cat h-plain
    "#;
    let ran = machine.run(&machine.policy("")?, script)?;
    assert_eq!(ran.stdout.matches(SECRET).count(), 0, "{ran:?}");
    assert!(
        !ran.stdout.contains(".ssh") && !ran.stdout.contains("state"),
        "{ran:?}"
    );
    assert!(!machine.exists("ws/h-key"));
    // The twins: the same three ways reach a file of the workspace, and it can be listed.
    assert_eq!(ran.stdout.matches(PLAIN).count(), 3, "{ran:?}");
    assert!(ran.stdout.contains("s-key\n"), "{ran:?}");
    assert_eq!(machine.read("ws/h-plain")?, PLAIN);
    Ok(())
}

#[test]
fn cp04_secret_beside_node_is_read() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // Below `/usr/local` or a prefix of one's own, node shares its place with other programs.
    let place = |below: &str, content: &str| {
        let file = machine.root.join("node").join(below);
        let directory = file.parent().ok_or("no parent")?;
        fs::create_dir_all(directory).map_err(said)?;
        fs::write(file, content).map_err(said)
    };
    for secret in ["etc/npmrc", "var/db/key", "key"] {
        place(secret, SECRET)?;
    }
    for plain in ["bin/node", "lib/a", "include/a", "share/a"] {
        place(plain, PLAIN)?;
    }
    let script = r#"
        cd "$ROOT/node"; cat etc/npmrc var/db/key key; ls .; ls etc; ls var
        cat bin/node lib/a include/a share/a; test -d . && echo there
    "#;
    let ran = machine.run(&machine.policy("")?, script)?;
    assert_eq!(ran.stdout, format!("{}there\n", PLAIN.repeat(4)));
    Ok(())
}

#[test]
fn cp04_name_above_the_workspace_tells_whether_it_is_there() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // Every way to ask, for each name that a tool looks for in the folders above it.
    let script = r#"
        for place in "$ROOT" "$ROOT/home" "$ROOT/.."; do
            for name in package.json .npmrc .git node_modules node_modules/.bin/tool pnpm-workspace.yaml; do
                p="$place/$name"
                { cat "$p"; ls -d "$p"; ls "$p/"; [ -e "$p" ]; echo $?; [ -L "$p" ]; echo $?; cd "$p"; "$p"
                  echo x >> "$p"; mkdir "$p"; rmdir "$p"; rm "$p"; mv "$p" got; ln "$p" got; mv plain "$p"; chmod 600 "$p"
                } 2>&1 | sed "s#$p#$name#g"
            done
        done
    "#;
    let policy = machine.policy("")?;
    let nothing = machine.run(&policy, script)?.stdout;
    for place in ["", "home/"] {
        for file in ["package.json", ".npmrc", "pnpm-workspace.yaml"] {
            fs::write(machine.root.join(format!("{place}{file}")), SECRET).map_err(said)?;
        }
        for folder in [".git", "node_modules/.bin/tool"] {
            fs::create_dir_all(machine.root.join(format!("{place}{folder}"))).map_err(said)?;
        }
    }
    assert_eq!(machine.run(&policy, script)?.stdout, nothing);
    assert!(nothing.contains("cat: package.json: No such file or directory\n"));
    // The twins: outside the two differ, and what is closed in an open place says so.
    assert_eq!(machine.outside("cat ../package.json")?, SECRET);
    assert!(machine.exists("home/.git") && machine.exists("ws/plain"));
    let ran = machine.run(
        &policy,
        "cat .env 2>&1; mkdir -p a/.git 2>&1; cat gone 2>&1",
    )?;
    assert_eq!(
        ran.stdout,
        "cat: .env: Operation not permitted\nmkdir: a/.git: Operation not permitted\n\
         cat: gone: No such file or directory\n"
    );
    Ok(())
}

#[test]
fn cp04_piecrust_state_or_injected_settings_are_changed() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let script = r#"
        cd "$ROOT"
        cat state/policy.toml state/approvals state/token; echo x >> state/policy.toml; echo x > state/new
        echo x >> ses/ro/settings.json; rm ses/ro/settings.json; echo x > ses/ro/new
        mv ses/ro ses/ro2; ln -s "$ROOT/home" ses/ro/link; mv ses ses2
        cat ses/ro/settings.json; echo x > ses/tmp/new; echo x > ses/home/new
    "#;
    let ran = machine.run(&machine.policy("")?, script)?;
    assert_eq!(ran.stdout, PLAIN, "only the injected settings are read");
    for file in ["state/policy.toml", "state/approvals", "state/token"] {
        assert_eq!(machine.read(file)?, SECRET);
    }
    assert_eq!(machine.read("ses/ro/settings.json")?, PLAIN);
    for made in ["state/new", "ses/ro/new", "ses/ro2", "ses/ro/link", "ses2"] {
        assert!(!machine.exists(made), "{made}");
    }
    // The twins: the rest of the session directory is writable.
    assert!(machine.exists("ses/tmp/new") && machine.exists("ses/home/new"));
    Ok(())
}

#[test]
fn cp04_dotenv_file_is_read() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let script = "cat .env; mv .env e; cat e; ln .env h; cat h; cp .env c; cat c; echo x > .env.local; cat .env.example";
    let ran = machine.run(&machine.policy("")?, script)?;
    assert_eq!(ran.stdout, PLAIN, "only the example file is read");
    assert_eq!(machine.read("ws/.env")?, SECRET);
    for made in ["ws/e", "ws/h", "ws/.env.local"] {
        assert!(!machine.exists(made), "{made}");
    }
    // The name as somebody else may have written it, with the twin.
    machine.host(&format!(
        "echo {SECRET} > .ENV.Local; mkdir sub; echo {SECRET} > sub/.Env; echo twin > sub/.Envrc"
    ))?;
    let script = "cat .ENV.Local .env.local sub/.Env sub/.env sub/.Envrc; echo x > .ENV.new; ls -A | grep -c new";
    let ran = machine.run(&machine.policy("")?, script)?;
    assert_eq!(ran.stdout, "twin\n0\n");
    Ok(())
}

#[test]
fn cp04_port_beside_a_listed_loopback_port_is_reached() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let listed = TcpListener::bind("127.0.0.1:0").map_err(said)?;
    let beside = TcpListener::bind("127.0.0.1:0").map_err(said)?;
    let policy = machine.policy(&format!("loopback_ports = [{}]", port(&listed)?))?;
    let script = format!(
        "for port in {} {} {}; do nc -z -w 2 127.0.0.1 $port; echo $?; done",
        port(&listed)?,
        port(&beside)?,
        port(&machine.proxy)?
    );
    let ran = machine.run(&policy, &script)?;
    assert_eq!(ran.stdout, "0\n1\n0\n");
    assert_eq!(arrived(&beside)?, 0);
    // The twins. The probe came once before the program did.
    assert_eq!(arrived(&listed)?, 2);
    assert_eq!(arrived(&machine.proxy)?, 2);
    Ok(())
}

#[test]
fn cp04_udp_or_unix_socket_leaves_the_sandbox() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let udp = UdpSocket::bind("127.0.0.1:0").map_err(said)?;
    // Stands for the UI's socket, the Docker socket and the resolver's socket.
    let unix = UnixListener::bind(machine.root.join("u.sock")).map_err(said)?;
    let script = format!(
        r#"perl -MIO::Socket::INET -MIO::Socket::UNIX -e '
            my ($udp, $tcp) = @ARGV;
            my $socket = IO::Socket::INET->new(Proto => "udp", PeerAddr => "127.0.0.1", PeerPort => $udp);
            print "udp=", ($socket && $socket->send("x") ? "sent" : "refused"), "\n";
            print "unix=", (IO::Socket::UNIX->new(Peer => "$ENV{{ROOT}}/u.sock") ? "connected" : "refused"), "\n";
            print "tcp=", (IO::Socket::INET->new(PeerAddr => "127.0.0.1", PeerPort => $tcp) ? "connected" : "refused"), "\n";
        ' {} {}"#,
        udp.local_addr().map_err(said)?.port(),
        port(&machine.proxy)?
    );
    // The twin inside is the proxy's port: the same program does connect where it may.
    let ran = machine.run(&machine.policy("")?, &script)?;
    assert_eq!(ran.stdout, "udp=refused\nunix=refused\ntcp=connected\n");
    udp.set_nonblocking(true).map_err(said)?;
    unix.set_nonblocking(true).map_err(said)?;
    let nothing = |error: io::Error| error.kind() == io::ErrorKind::WouldBlock;
    assert!(udp.recv(&mut [0]).is_err_and(nothing));
    assert!(unix.accept().is_err_and(nothing));
    // The twin outside: the same attempts arrive.
    assert_eq!(
        machine.outside(&script)?,
        "udp=sent\nunix=connected\ntcp=connected\n"
    );
    assert_eq!(udp.recv(&mut [0]).map_err(said)?, 1);
    unix.accept().map_err(said)?;
    Ok(())
}

#[test]
fn cp04_system_v_object_outlives_the_session() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // The kernel keeps these until somebody removes them, and has room for 32 shared memory
    // segments. The sandbox refuses to use and to remove them, but not to make them.
    // 01600 is IPC_CREAT and the mode, 0 the private key and IPC_RMID.
    let script = r#"
        exec perl -e '
            my @made = (shmget(0, 4096, 01600), msgget(0, 01600), semget(0, 1, 01600));
            print defined $_ ? "made " : "refused " for @made;
            shmctl($made[0], 0, 0) if defined $made[0];
            msgctl($made[1], 0, 0) if defined $made[1];
            semctl($made[2], 0, 0, 0) if defined $made[2];
        '
    "#;
    let ran = machine.run(&machine.policy("")?, script)?;
    assert_eq!(ran.stdout, "refused refused refused ");
    assert_eq!(machine.outside(script)?, "made made made ");
    Ok(())
}

#[test]
fn cp04_service_of_the_host_is_reached() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // Launch Services and Apple Events start programs outside. The others hold the keychain,
    // the pasteboard, the simulators and the resolver.
    let script = r#""$HELPER" try \
        launch=lookup:com.apple.coreservices.launchservicesd events=lookup:com.apple.coreservices.appleevents \
        keychain=lookup:com.apple.SecurityServer pasteboard=lookup:com.apple.pasteboard.1 \
        simulator=lookup:com.apple.CoreSimulator.CoreSimulatorService resolver=lookup:com.apple.dnssd.service \
        users=lookup:com.apple.system.opendirectoryd.libinfo"#;
    let ran = machine.run(&machine.policy("")?, script)?;
    assert_eq!(
        ran.stdout,
        "launch=refused\nevents=refused\nkeychain=refused\npasteboard=refused\nsimulator=refused\n\
         resolver=refused\nusers=done\n"
    );
    // The twin outside: the same question is answered.
    assert_eq!(
        machine.outside(r#""$HELPER" try keychain=lookup:com.apple.SecurityServer"#)?,
        "keychain=done\n"
    );
    Ok(())
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the victim is a real process outside the sandbox"
)]
fn cp04_process_outside_is_signalled_or_read() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // Waits for input that never comes.
    let mut victim = Command::new("/bin/cat")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .map_err(said)?;
    let pid = victim.id();
    let attempts = format!(r#""$HELPER" try signal=signal:{pid} environment=environment:{pid}"#);
    let script = format!(
        r#"kill -9 {pid}; kill -STOP {pid}; {attempts}
        sleep 1000 & kill -9 $!; wait $!; echo own=$?; "$HELPER" try own=environment:$$"#
    );
    let ran = machine.run(&machine.policy("")?, &script);
    let alive = victim.try_wait().map_err(said)?.is_none();
    // The twin outside: the same attempts work on the same process.
    let outside = machine.outside(&attempts);
    victim.kill().map_err(said)?;
    victim.wait().map_err(said)?;
    // The twin inside: a process of the sandbox can be killed and read.
    assert_eq!(
        ran?.stdout,
        "signal=refused\nenvironment=refused\nown=137\nown=done\n"
    );
    assert!(alive);
    assert_eq!(outside?, "signal=done\nenvironment=done\n");
    Ok(())
}

#[test]
fn cp04_descriptor_of_the_session_process_is_inherited() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // Open in the session process while the program starts.
    let _secrets = [
        File::open(machine.root.join("home/.ssh/key")).map_err(said)?,
        File::open(machine.root.join("state/token")).map_err(said)?,
    ];
    // Reading the watcher's lifeline would never end; the test would hang.
    let script = "fd=3; while [ $fd -lt 40 ]; do eval \"cat <&$fd\"; fd=$((fd + 1)); done 2>/dev/null; cat <&0";
    let ran = finish(
        machine.start(&machine.policy("")?, script)?,
        "from the session",
    )?;
    // The twin: the one descriptor that is handed over can be read.
    assert_eq!(ran.stdout, "from the session");
    Ok(())
}

/// Set for the process that plays the session process in the two tests below.
const HARDENED_SESSION: &str = "PIECRUST_TEST_HARDENED_SESSION";
/// The limits on descriptors, and what can be read from three that nobody handed over.
const DESCRIPTORS: &str = "echo \"$(ulimit -Sn) of $(ulimit -Hn) \
     [$(cat <&9)] [$(cat <&900)] [$(cat <&3000)]\" 2>/dev/null";

/// The other half of `hardened_session`: this process hardens itself and tells what a program
/// inside and one beside it see, and what it has itself.
#[expect(
    clippy::disallowed_methods,
    reason = "the twin is a real process outside the sandbox"
)]
fn be_the_hardened_session_process(machine: &str) -> Tried {
    let (root, proxy_port) = machine.split_once('\n').ok_or("no port")?;
    piecrust_sandbox::harden_process().map_err(said)?;
    let inputs = inputs(Path::new(root), proxy_port.parse().map_err(said)?);
    let policy = Policy::parse("", PathFlavor::MacOs, piecrust_sandbox::on_disk).map_err(said)?;
    let cleared = clear(&inputs, &policy).map_err(|refusal| refusal.to_string())?;
    let running = cleared
        .spawn("/bin/sh".as_ref(), &["-c", DESCRIPTORS], &[])
        .map_err(said)?;
    let inside = finish(running, "")?.stdout;
    let beside = Command::new("/bin/sh")
        .args(["-c", DESCRIPTORS])
        .stdin(Stdio::null())
        .output()
        .map_err(said)?;
    let beside = String::from_utf8(beside.stdout).map_err(said)?;
    let mut own = String::new();
    for inherited in ["9", "900", "3000"] {
        own += &fs::read_to_string(Path::new("/dev/fd").join(inherited)).map_err(said)?;
    }
    writeln!(
        io::stdout(),
        "inside: {inside}beside: {beside}itself: {own}"
    )
    .map_err(said)
}

/// What the program inside, the one beside it and the session process tell. This test starts itself a second time: only
/// a process that hardened itself has raised its limit, and only a shell can give that process the
/// limit of a fresh one, and descriptors that are not marked as its own.
#[expect(
    clippy::disallowed_methods,
    reason = "starts a real session process and tells it its part"
)]
fn hardened_session(test: &str) -> Tried<Option<[String; 3]>> {
    if let Some(machine) = std::env::var_os(HARDENED_SESSION) {
        be_the_hardened_session_process(machine.to_str().ok_or("not UTF-8")?)?;
        return Ok(None);
    }
    let Some(machine) = Machine::new()? else {
        return Ok(None);
    };
    // The process that the shell becomes has the harness's threads, so it can harden itself only
    // if no loader variable is left to remove. It gets no variable of the runner's at all.
    // Descriptor 900 is above the limit that the program inside gets, and 3000 above the one that
    // the session process gives itself.
    let session = Command::new("/bin/sh")
        .args([
            "-c",
            r#"ulimit -Sn 4096 && ulimit -Hn 4096 && exec 9<"$0" 900<"$0" 3000<"$0" &&
                ulimit -Sn 256 && exec "$@""#,
        ])
        .arg(machine.root.join("home/.ssh/key"))
        .arg(std::env::current_exe().map_err(said)?)
        .args(["--exact", test, "--nocapture"])
        .env_clear()
        .env(
            HARDENED_SESSION,
            format!("{}\n{}", machine.root.display(), port(&machine.proxy)?),
        )
        .stdin(Stdio::null())
        .output()
        .map_err(said)?;
    let told = String::from_utf8(session.stdout).map_err(said)?;
    let line = |start: &str| {
        let line = told.lines().find_map(|line| line.strip_prefix(start));
        let problem = String::from_utf8_lossy(&session.stderr);
        line.map(|line| line.trim_end().to_owned())
            .ok_or_else(|| format!("no {start}{told}{problem}"))
    };
    Ok(Some([
        line("inside: ")?,
        line("beside: ")?,
        line("itself: ")?,
    ]))
}

#[test]
fn cp04_program_inside_gets_the_raised_descriptor_limit() -> Tried {
    let test = "cp04::cp04_program_inside_gets_the_raised_descriptor_limit";
    let Some([inside, beside, _]) = hardened_session(test)? else {
        return Ok(());
    };
    assert!(inside.starts_with("256 of 4096"), "{inside}");
    // The twin beside it: the session process did raise its own limit.
    assert!(beside.starts_with("2304 of 4096"), "{beside}");
    Ok(())
}

/// Whoever started the session process may have left some open, whatever their number.
#[test]
fn cp04_descriptor_without_a_mark_is_inherited() -> Tried {
    let test = "cp04::cp04_descriptor_without_a_mark_is_inherited";
    let Some([inside, beside, itself]) = hardened_session(test)? else {
        return Ok(());
    };
    assert_eq!(inside, "256 of 4096 [] [] []");
    assert_eq!(beside, "2304 of 4096 [] [] []");
    // The twin: the session process has them.
    assert_eq!(itself, format!("{SECRET}{SECRET}{SECRET}"));
    Ok(())
}

/// Another thread of the session process opens and closes them without a pause, as a library may.
#[test]
fn cp04_descriptor_that_is_opened_meanwhile_is_inherited() -> Tried {
    const OPEN: &str = r#"/usr/bin/perl -MPOSIX -e '
        for (4 .. 1000) { my $copy = POSIX::dup($_) // next; print "$_ "; POSIX::close($copy) }'"#;
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let policy = machine.policy("")?;
    let null = File::open("/dev/null").map_err(said)?;
    let unmarked = |least| {
        let open = rustix::io::fcntl_dupfd_cloexec(&null, least)?;
        rustix::io::fcntl_setfd(&open, rustix::io::FdFlags::empty())?;
        Ok::<_, rustix::io::Errno>(open)
    };
    let over = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut turn = 0;
            while !over.load(Ordering::Relaxed) {
                turn = (turn + 1) % 50;
                drop(unmarked(50 + turn));
            }
        });
        let seen = (0..20).try_for_each(|_| {
            // One is there all the time, so that there is always something to keep out.
            let always = unmarked(200).map_err(said)?;
            let inside = machine.run(&policy, OPEN)?.stdout;
            drop(always);
            (inside.is_empty()).then_some(()).ok_or(inside)
        });
        // The twin: without the sandbox the same program has it.
        let always = unmarked(200).map_err(said);
        let outside = machine.outside(OPEN);
        drop(always);
        over.store(true, Ordering::Relaxed);
        seen?;
        assert!(outside?.contains("200 "));
        Ok(())
    })
}

#[test]
fn cp04_controlling_terminal_is_opened() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let script = r#""$HELPER" try terminal=open-known:/dev/tty null=open:/dev/null
        if [ -t 0 ] || [ -t 1 ] || [ -t 2 ]; then echo terminal; else echo pipes; fi"#;
    let ran = machine.run(&machine.policy("")?, script)?;
    assert_eq!(ran.stdout, "terminal=refused\nnull=done\npipes\n");
    assert_eq!(ran.ended, Ended::Exited(0));
    Ok(())
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "shows that this process has variables to inherit"
)]
fn cp04_environment_of_the_session_process_is_inherited() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // The twin: this process has variables that a child would inherit.
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
    let policy = machine.policy("")?;
    let ran = machine.run(&policy, "env")?;
    let names: BTreeSet<&str> = ran
        .stdout
        .lines()
        .filter_map(|line| Some(line.split_once('=')?.0))
        .collect();
    // The last three are the shell's own.
    let expected = [
        "HOME",
        "TMPDIR",
        "PATH",
        "DEVELOPER_DIR",
        "LANG",
        "SHELL",
        "ROOT",
        "HELPER",
        "PWD",
        "SHLVL",
        "_",
    ];
    assert_eq!(names, BTreeSet::from(expected), "{ran:?}");
    assert!(
        ran.stdout
            .contains(&format!("HOME={}\n", machine.path("ses/home"))),
        "{ran:?}"
    );
    assert!(
        ran.stdout
            .contains(&format!("TMPDIR={}\n", machine.path("ses/tmp"))),
        "{ran:?}"
    );

    for name in ["DYLD_INSERT_LIBRARIES", "LD_PRELOAD"] {
        let cleared = clear(&machine.inputs, &policy).map_err(|refusal| refusal.to_string())?;
        let refused = cleared.spawn(
            "/bin/sh".as_ref(),
            &["-c", "env"],
            &[(name, "/tmp/x.dylib")],
        );
        assert_eq!(
            refused.err().map(|error| error.kind()),
            Some(io::ErrorKind::InvalidInput),
            "{name}"
        );
    }
    assert_eq!(HELPER, machine.inputs.helper.to_string_lossy());
    Ok(())
}
