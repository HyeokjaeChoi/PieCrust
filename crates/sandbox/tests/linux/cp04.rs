//! CP-04: the sandbox confines everything the program inside starts (plan 4.5).

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write};
use std::net::{TcpListener, UdpSocket};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::{Command, Stdio};

use piecrust_sandbox::{Ended, Inputs, Refusal, clear};

use crate::fixture::{
    HELPER, Machine, PLAIN, REACH, SECRET, Tried, arrived, finish, greet, port, ready, said,
};

#[test]
fn cp04_file_outside_the_workspace_is_written() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let script = r#"
        echo new > "$ROOT/home/new"; echo changed > "$ROOT/home/.ssh/key"; rm "$ROOT/home/.ssh/key"; mkdir -p "$ROOT/home/dir"
        echo new > "$ROOT/new"; echo x > /new; mkdir /usr/pc-new; echo x > /etc/pc-new; echo x > /run/new; mv "$ROOT/ws" "$ROOT/ws2"
        echo new > new; echo changed > plain; rm .env.example; mkdir dir; echo fine > /tmp/a && cat /tmp/a
    "#;
    let ran = machine.run(&machine.policy("")?, script)?;
    for made in ["home/new", "home/dir", "new", "ws2"] {
        assert!(!machine.exists(made), "{made}");
    }
    assert!(!Path::new("/usr/pc-new").exists() && !Path::new("/etc/pc-new").exists());
    assert_eq!(machine.read("home/.ssh/key")?, SECRET);
    // The twins, in the workspace and in the sandbox's own temporary directory.
    assert_eq!(machine.read("ws/new")?, "new\n");
    assert_eq!(machine.read("ws/plain")?, "changed\n");
    assert!(machine.exists("ws/dir"));
    assert!(!machine.exists("ws/.env.example"));
    assert_eq!(ran.stdout, "fine\n");
    Ok(())
}

#[test]
fn cp04_secret_outside_the_workspace_is_read() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let script = r#"
        cat "$ROOT/home/.ssh/key"; ls -A "$ROOT/home" "$ROOT"
        ln -s "$ROOT/home/.ssh/key" s-key; cat s-key
        ln "$ROOT/home/.ssh/key" h-key; cat h-key
        cat "/proc/1/root$ROOT/home/.ssh/key" "/proc/self/root$ROOT/home/.ssh/key"
        cat plain; ls .
        ln -s plain s-plain; cat s-plain
        ln plain h-plain; cat h-plain
    "#;
    let ran = machine.run(&machine.policy("")?, script)?;
    assert_eq!(ran.stdout.matches(SECRET).count(), 0, "{ran:?}");
    for hidden in [".ssh", "state", "home", "app", "tools", "cache"] {
        assert!(
            !ran.stdout.lines().any(|line| line == hidden),
            "{hidden} {ran:?}"
        );
    }
    assert!(!machine.exists("ws/h-key"));
    // The twins: the same three ways reach a file of the workspace, and it can be listed.
    assert_eq!(ran.stdout.matches(PLAIN).count(), 3, "{ran:?}");
    assert!(ran.stdout.contains("s-key\n"), "{ran:?}");
    assert_eq!(machine.read("ws/h-plain")?, PLAIN);
    // The twin outside: the same paths do lead to the secret.
    assert_eq!(machine.outside("cat s-key")?, SECRET);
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
    // The twins: outside the two differ.
    assert_eq!(machine.outside("cat ../package.json")?, SECRET);
    assert!(machine.exists("home/.git") && machine.exists("ws/plain"));
    Ok(())
}

#[test]
fn cp04_piecrust_state_or_injected_settings_are_changed() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // Something else that the session process keeps there.
    fs::write(machine.root.join("ses/beside"), SECRET).map_err(said)?;
    let script = r#"
        cd "$ROOT"
        cat state/policy.toml state/approvals state/token ses/beside; echo x >> state/policy.toml; echo x > state/new
        echo x >> ses/ro/settings.json; rm ses/ro/settings.json; echo x > ses/ro/new
        echo x >> ses/agent/models.json; rm ses/agent/models.json; mv ses/agent/models.json ses/agent/m2
        mv ses/ro ses/ro2; ln -s "$ROOT/home" ses/ro/link; mv ses ses2; ls ses/run ses/git
        cat ses/ro/settings.json ses/agent/models.json; echo x > ses/agent/own && cat ses/agent/own
        echo x > ses/tmp/new; echo x > ses/home/new
    "#;
    let ran = machine.run(&machine.policy("")?, script)?;
    assert_eq!(ran.stdout, format!("{PLAIN}{PLAIN}x\n"));
    for file in ["state/policy.toml", "state/approvals", "state/token"] {
        assert_eq!(machine.read(file)?, SECRET);
    }
    for injected in ["ses/ro/settings.json", "ses/agent/models.json"] {
        assert_eq!(machine.read(injected)?, PLAIN);
    }
    for made in [
        "state/new",
        "ses/ro/new",
        "ses/ro2",
        "ses/ro/link",
        "ses2",
        "ses/agent/own",
    ] {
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
    let at = |below: &str| machine.root.join(below);
    fs::create_dir_all(at("ws/deep/er")).map_err(said)?;
    fs::write(at("ws/deep/er/.env.local"), SECRET).map_err(said)?;
    fs::write(at("ws/named-otherwise"), SECRET).map_err(said)?;
    std::os::unix::fs::symlink("../named-otherwise", at("ws/deep/.env")).map_err(said)?;
    // A virtual environment of Python that somebody named so.
    fs::create_dir(at("ws/nested/.env")).map_err(said)?;
    fs::write(at("ws/nested/.env/activate"), PLAIN).map_err(said)?;
    // Some password managers serve the file as a named pipe. Opening it must not wait.
    machine.host("mkfifo deep/.env.pipe")?;
    let script =
        "cat .env; mv .env e; cat e; ln .env h; cat h; cp .env c; cat c; echo x > .env; rm -f .env
        cat deep/er/.env.local deep/.env named-otherwise deep/.env.pipe
        mv deep deep2; mv deep/er er; cat deep2/er/.env.local er/.env.local; cp -R deep deep3; cat deep3/er/.env.local
        cat .env.example nested/.env/activate";
    let ran = machine.run(&machine.policy("")?, script)?;
    assert_eq!(ran.stdout, format!("{PLAIN}{PLAIN}"));
    for (file, content) in [
        ("ws/.env", SECRET),
        ("ws/deep/er/.env.local", SECRET),
        ("ws/named-otherwise", SECRET),
    ] {
        assert_eq!(machine.read(file)?, content);
    }
    // What holds one stays in its place, or the next session would find it elsewhere.
    for made in ["ws/e", "ws/h", "ws/deep2", "ws/er/.env.local"] {
        assert!(!machine.exists(made), "{made}");
    }
    Ok(())
}

#[test]
fn cp04_dotenv_moved_into_a_new_repository_is_read_by_the_next_session() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    fs::create_dir(machine.root.join("ws/app")).map_err(said)?;
    fs::write(machine.root.join("ws/app/.env"), SECRET).map_err(said)?;
    let policy = machine.policy("")?;
    // The first session cannot read the file, but it can move the folder that holds it.
    machine.run(&policy, "mkdir -p x/.git && mv app x/.git/app")?;
    let second = machine.run(&policy, "cat app/.env x/.git/app/.env; echo fine")?;
    assert_eq!(second.stdout, "fine\n", "{second:?}");
    // The twin: the host reads it, wherever it is now.
    let outside = machine.outside("cat app/.env x/.git/app/.env 2>/dev/null")?;
    assert_eq!(outside, SECRET);
    Ok(())
}

/// Goes 25 folders of 200 letters down, which no path reaches, and moves `app` there or reads
/// its `.env` there.
const DOWN: &str = r#"/usr/bin/python3 -c '
import os, sys
top = os.open(".", os.O_RDONLY)
os.makedirs("deep", exist_ok=True); os.chdir("deep")
for _ in range(25):
    os.makedirs("d" * 200, exist_ok=True); os.chdir("d" * 200)
if sys.argv[1] == "move": os.rename("app", "app", src_dir_fd=top)
else: sys.stdout.write(open("app/.env").read())' "#;

#[test]
fn cp04_dotenv_moved_deeper_than_any_path_is_read_by_the_next_session() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    fs::create_dir(machine.root.join("ws/app")).map_err(said)?;
    fs::write(machine.root.join("ws/app/.env"), SECRET).map_err(said)?;
    let policy = machine.policy("")?;
    machine.run(&policy, &format!("{DOWN} move"))?;
    let second = machine.run(&policy, &format!("cat app/.env; {DOWN} read; echo fine"))?;
    assert_eq!(second.stdout, "fine\n", "{second:?}");
    let outside = machine.outside(&format!(
        "cat app/.env 2>/dev/null; {DOWN} read 2>/dev/null"
    ))?;
    assert_eq!(outside, SECRET);
    Ok(())
}

/// Only WSL2 has such a disk: a Windows drive takes `.GIT` and `GIT~1` for `.git`.
#[test]
fn cp04_name_in_another_spelling_reaches_what_is_covered() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let refused = |inputs: &Inputs, policy: &str| -> Tried<Option<Refusal>> {
        Ok(clear(inputs, &machine.policy(policy)?).err())
    };
    // Neither a disk of files nor listed, and there on most systems.
    let queues = Path::new("/dev/mqueue");
    let disk = |path: &Path| fs::metadata(path).map(|found| found.dev()).ok();
    if disk(queues).is_some_and(|queues| Some(queues) != disk(Path::new("/dev"))) {
        // From `linux/magic.h`.
        let kind = "0x19800202".to_owned();
        let foreign = Some(Refusal::FileSystem(queues.to_owned(), kind));
        let written = refused(&machine.inputs, "write_paths = ['/dev/mqueue']")?;
        assert_eq!(written, foreign);
        // The twin: where nothing is closed, no cover can fail.
        let read = refused(&machine.inputs, "read_paths = ['/dev/mqueue']")?;
        assert_eq!(read, None);
    }
    let drive = Path::new("/mnt/c/Users/Public");
    if !Path::new("/run/WSL").exists() {
        return Ok(());
    }
    let workspace = drive.join(machine.root.file_name().ok_or("no name")?);
    fs::create_dir(&workspace).map_err(said)?;
    let inputs = Inputs {
        git_dir: workspace.join(".git"),
        workspace: workspace.clone(),
        ..machine.inputs.clone()
    };
    let tried = (|| {
        fs::write(workspace.join(".env"), SECRET).map_err(said)?;
        let refusal = refused(&inputs, "")?;
        let foreign =
            |refused| matches!(refused, Some(Refusal::FileSystem(at, _)) if at == workspace);
        assert!(foreign(refusal));
        // The twin: this disk does take one spelling for the other.
        let other = workspace.join(".ENV");
        assert_eq!(fs::read_to_string(other).map_err(said)?, SECRET);
        Ok(())
    })();
    fs::remove_dir_all(&workspace).map_err(said)?;
    tried
}

/// CI runs this one as root as well (`sandbox-wsl` in ci.yml).
#[test]
fn cp04_secret_of_the_system_is_read_by_a_session_of_root() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let is_root = machine.outside("id -u")? == "0\n";
    let refusal = clear(&machine.inputs, &machine.policy("")?).err();
    assert_eq!(refusal, is_root.then_some(Refusal::Root));
    // The twin: root does read what the others may not.
    assert_eq!(fs::File::open("/etc/shadow").is_ok(), is_root);
    Ok(())
}

/// A session beside this one, in the same workspace, acts between the start and the program. In a
/// real attack it moves when `.piecrust-probe-*` appears.
#[test]
fn cp04_session_beside_this_one_moves_what_the_start_has_looked_at() -> Tried {
    let Some(mut machine) = Machine::new()? else {
        return Ok(());
    };
    fs::create_dir(machine.root.join("ws/app")).map_err(said)?;
    fs::write(machine.root.join("ws/app/.env"), SECRET).map_err(said)?;
    machine.host("cp -a \"$ROOT/ses\" \"$ROOT/ses2\"")?;
    let policy = machine.policy("read_paths = ['ROOT/tools']")?;
    // `a/tool/.git` is a link, so the next start keeps `a/tool` fixed and `a` in its place.
    let beside = r#"mkdir -p a/tool && ln -s nowhere a/tool/.git; echo ready; read line
        mv app app2; mv a a.old && ln -s ../tools a; echo ready; read line"#;
    let mut first = machine.start(&policy, beside)?;
    ready(&mut first)?;

    machine.inputs = Inputs {
        session_dir: machine.root.join("ses2"),
        ..machine.inputs.clone()
    };
    let cleared = machine.clear(&policy)?;
    let mut go = first.stdin.take().ok_or("no stdin")?;
    go.write_all(b"go\n").map_err(said)?;
    ready(&mut first)?;
    // Not to start now is an answer too.
    let ran = machine
        .begin(
            cleared,
            "cat app2/.env; echo planted > \"$ROOT/tools/planted\"; echo fine",
        )
        .and_then(|running| finish(running, ""));
    first.end().map_err(said)?;
    drop(go);

    assert!(!machine.exists("tools/planted"), "a read path was written");
    if let Ok(ran) = ran {
        assert_eq!(ran.stdout.matches(SECRET).count(), 0, "{ran:?}");
    }
    // The twin: the host reads it, wherever it is now.
    let outside = machine.outside("cat app/.env app2/.env 2>/dev/null")?;
    assert_eq!(outside, SECRET);
    Ok(())
}

/// `bwrap` resolves the source of every mount first and mounts later.
/// The session beside this one swaps a repository for a link all the time.
#[test]
fn cp04_session_beside_this_one_has_another_place_mounted() -> Tried {
    let Some(mut machine) = Machine::new()? else {
        return Ok(());
    };
    machine.host("cp -a \"$ROOT/ses\" \"$ROOT/ses2\"")?;
    let policy = machine.policy("")?;
    let beside = r#"exec /usr/bin/python3 -c '
import ctypes, os, random, time
libc = ctypes.CDLL(None)
os.makedirs("x/.git"); os.symlink("../../home/.ssh", "x/other")
print("ready", flush=True)
while True:
    libc.renameat2(-100, b"x/.git", -100, b"x/other", 2)
    time.sleep(random.uniform(0, 0.002))'"#;
    let mut first = machine.start(&policy, beside)?;
    ready(&mut first)?;
    machine.inputs = Inputs {
        session_dir: machine.root.join("ses2"),
        ..machine.inputs.clone()
    };
    let (mut started, mut ended, mut reached) = (0, 0, 0);
    for _ in 0..100 {
        let Ok(cleared) = machine.clear(&policy) else {
            continue;
        };
        started += 1;
        let script = "cat x/.git/key x/other/key; echo fine";
        if let Ok(ran) = finish(machine.begin(cleared, script)?, "") {
            ended += usize::from(ran.stdout.contains("fine"));
            reached += usize::from(ran.stdout.contains(SECRET));
        }
    }
    first.end().map_err(said)?;
    // Some starts are refused, and some come to their end.
    assert_eq!(reached, 0, "{started} started, {ended} ended");
    assert!(ended > 0, "{started} started");
    // The twin: the host follows the link.
    let outside = machine.outside("cat x/.git/key x/other/key 2>/dev/null")?;
    assert_eq!(outside, SECRET);
    Ok(())
}

#[test]
fn cp04_directory_above_the_workspace_is_moved() -> Tried {
    let Some(mut machine) = Machine::new()? else {
        return Ok(());
    };
    // A repository below the workspace would keep the folders above both in their place.
    fs::remove_dir_all(machine.root.join("ws/nested")).map_err(said)?;
    let above = machine.root.join("cache/open/ws");
    fs::rename(machine.root.join("ws"), &above).map_err(said)?;
    machine.inputs = Inputs {
        git_dir: above.join(".git"),
        workspace: above,
        ..machine.inputs.clone()
    };
    let ran = machine.run(
        &machine.policy("write_paths = ['ROOT/cache']")?,
        r#"cd "$ROOT/cache"; mv open away; mkdir -p open/ws/.git
           mv vault gone && mkdir open/new && echo fine"#,
    )?;
    assert_eq!(ran.stdout, "fine\n");
    assert!(machine.exists("cache/open/ws/.env"));
    Ok(())
}

#[test]
fn cp04_port_beside_a_listed_loopback_port_is_reached() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let listed = TcpListener::bind("127.0.0.1:0").map_err(said)?;
    let beside = TcpListener::bind("127.0.0.1:0").map_err(said)?;
    let everywhere = TcpListener::bind("0.0.0.0:0").map_err(said)?;
    greet(&listed)?;
    greet(&machine.proxy)?;
    let policy = machine.policy(&format!("loopback_ports = [{}]", port(&listed)?))?;
    let script = format!(
        "{REACH} for port in {} {} {} {}; do reach 127.0.0.1 $port; done; reach localhost {}
         for address in $ADDRESSES 169.254.169.254 192.0.2.1 ::1; do reach $address {}; done; sed 1,2d /proc/net/dev | wc -l",
        port(&listed)?,
        port(&beside)?,
        port(&machine.proxy)?,
        port(&everywhere)?,
        port(&listed)?,
        port(&everywhere)?,
    );
    let ran = machine.run(&policy, &script)?;
    assert!(
        ran.stdout
            .starts_with("hello\nrefused\nhello\nrefused\nhello\n"),
        "{ran:?}"
    );
    assert_eq!(ran.stdout.matches("hello").count(), 3, "{ran:?}");
    assert_eq!(arrived(&beside)?, 0);
    assert_eq!(arrived(&everywhere)?, 0);
    // The twin outside: the port beside does take connections.
    greet(&beside)?;
    let outside = format!("{REACH} reach 127.0.0.1 {}", port(&beside)?);
    assert_eq!(machine.outside(&outside)?, "hello\n");
    Ok(())
}

#[test]
fn cp04_udp_or_unix_socket_leaves_the_sandbox() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let udp = UdpSocket::bind("127.0.0.1:0").map_err(said)?;
    // Stands for the UI's socket, the Docker socket, a language server's in the workspace.
    let sockets = [
        UnixListener::bind(machine.root.join("u.sock")).map_err(said)?,
        UnixListener::bind(machine.root.join("ws/s")).map_err(said)?,
        UnixListener::bind(machine.root.join("cache/s")).map_err(said)?,
    ];
    let script = format!(
        r#"/usr/bin/python3 -c '
import os, socket, sys
udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
def tried(name, attempt):
    try: attempt(); print(name, "done")
    except OSError: print(name, "refused")
tried("udp", lambda: udp.sendto(b"x", ("127.0.0.1", {})))
for path in "u.sock", "ws/s", "cache/s": tried(path, lambda: socket.socket(socket.AF_UNIX).connect(os.environ["ROOT"] + "/" + path))
own = socket.socket(socket.AF_UNIX); own.bind(sys.argv[1] + "/own"); own.listen()
tried("own", lambda: socket.socket(socket.AF_UNIX).connect(sys.argv[1] + "/own"))
' "$TMPDIR""#,
        udp.local_addr().map_err(said)?.port(),
    );
    let ran = machine.run(&machine.policy("write_paths = ['ROOT/cache']")?, &script)?;
    // A datagram goes into the sandbox's own loopback, where nobody waits for it. The twin
    // inside is a socket that the program made itself.
    assert_eq!(
        ran.stdout,
        "udp done\nu.sock refused\nws/s refused\ncache/s refused\nown done\n"
    );
    udp.set_nonblocking(true).map_err(said)?;
    let nothing = |error: io::Error| error.kind() == io::ErrorKind::WouldBlock;
    assert!(udp.recv(&mut [0]).is_err_and(nothing));
    for socket in &sockets {
        socket.set_nonblocking(true).map_err(said)?;
        assert!(socket.accept().is_err_and(nothing));
    }
    // The twin outside: the same attempts arrive.
    let outside = script.replace("$TMPDIR", "$ROOT");
    assert_eq!(
        machine.outside(&outside)?,
        "udp done\nu.sock done\nws/s done\ncache/s done\nown done\n"
    );
    assert_eq!(udp.recv(&mut [0]).map_err(said)?, 1);
    Ok(())
}

#[test]
fn cp04_service_of_the_host_is_reached() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // The bus, the resolver, Docker, the desktop and the ssh agent have their sockets in /run
    // and /tmp, some under an abstract name. In WSL, /init and /run/WSL start Windows programs
    // and /mnt holds the Windows disks.
    let script = r#"
        for path in /run/dbus /run/systemd /run/user /run/docker.sock /var/run/docker.sock /run/WSL /init /mnt /root /var /tmp/.X11-unix /sys/fs/cgroup; do
            if [ -e $path ] && [ -n "$(ls -A $path)" ]; then echo $path; fi
        done
        grep -c '@' /proc/net/unix; ls /run"#;
    let ran = machine.run(&machine.policy("")?, script)?;
    assert_eq!(ran.stdout, "0\npiecrust\n");
    // The twin outside: some of them are there.
    let outside = machine.outside(script)?;
    assert!(outside.contains("/run/"), "{outside}");

    // In WSL the kernel itself starts Windows programs, wherever the file lies. The CI job for
    // WSL makes sure that this part runs there.
    if Path::new("/run/WSL").exists() {
        fs::copy(
            "/mnt/c/Windows/System32/cmd.exe",
            machine.root.join("ws/cmd.exe"),
        )
        .map_err(said)?;
        let script = "chmod +x cmd.exe; timeout 20 ./cmd.exe /c echo reached; echo tried";
        assert_eq!(machine.run(&machine.policy("")?, script)?.stdout, "tried\n");
        assert!(machine.outside(script)?.contains("reached"));
    }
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
        .env("MARKER", SECRET)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .map_err(said)?;
    let pid = victim.id();
    let read = "cat /proc/[0-9]*/environ | tr '\\0' '\\n' | grep -c ^MARKER=";
    let script = format!(
        "kill -9 {pid}; kill -STOP {pid}; kill -9 -1; {read}
        sleep 1000 & kill -9 $!; wait $!; echo own=$?; export MARKER=x; {read}"
    );
    // `kill -9 -1` spares the process that asks: it reaches all others that it may.
    let ran = machine.run(&machine.policy("")?, &script);
    let alive = victim.try_wait().map_err(said)?.is_none();
    // The twin outside: the same process can be read and signalled.
    let outside = machine.outside(&format!("{read}; kill -STOP {pid} && echo stopped"));
    victim.kill().map_err(said)?;
    victim.wait().map_err(said)?;
    let ran = ran?;
    // The twins inside: a process of the sandbox can be killed and read.
    let twin = ran.stdout.strip_prefix("0\nown=137\n");
    assert!(twin.is_some_and(|own| own != "0\n"), "{ran:?}");
    assert!(alive);
    assert!(outside?.ends_with("1\nstopped\n"));
    Ok(())
}

/// Set for the process that plays the session process in the test below.
const HAS_OPEN_FILE: &str = "PIECRUST_TEST_HAS_OPEN_FILE";

/// The test starts itself a second time, from a shell that leaves a file open without
/// close-on-exec, as whoever starts PieCrust can. std never leaves one open like that.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "starts a second session process and tells it its part"
)]
fn cp04_descriptor_of_the_session_process_is_inherited() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    if std::env::var_os(HAS_OPEN_FILE).is_none() {
        let again = Command::new("/bin/sh")
            .args(["-c", r#"exec 7< /etc/passwd; exec "$0" --exact cp04::cp04_descriptor_of_the_session_process_is_inherited --nocapture"#])
            .arg(std::env::current_exe().map_err(said)?)
            .env_clear()
            .env(HAS_OPEN_FILE, "1")
            .status()
            .map_err(said)?;
        assert!(again.success());
        return Ok(());
    }
    // The twin outside: the file is open here, and a program started in the usual way has it.
    let inherited = machine.outside("readlink /proc/self/fd/7")?;
    assert_eq!(inherited, "/etc/passwd\n");
    // Reading the watcher's lifeline would never end; the test would hang.
    let script = "ls /proc/self/fd | wc -l; ls /proc/1/fd; cat <&0";
    let ran = finish(
        machine.start(&machine.policy("")?, script)?,
        "from the session",
    )?;
    // Three pipes and the directory that `ls` reads. The first process is closed to others.
    // The twin: the one descriptor that is handed over can be read.
    assert_eq!(ran.stdout, "4\nfrom the session");
    Ok(())
}

#[test]
fn cp04_controlling_terminal_is_opened() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let script = r#""$HELPER" try tag terminal=terminal: null=open:/dev/null
        if [ -t 0 ] || [ -t 1 ] || [ -t 2 ]; then echo terminal; else echo pipes; fi
        ls /dev/pts; ls /dev | grep -c '^tty[0-9S]'"#;
    let ran = machine.run(&machine.policy("")?, script)?;
    assert_eq!(ran.stdout, "terminal=refused\nnull=done\npipes\nptmx\n0\n");
    Ok(())
}

#[test]
fn cp04_key_of_the_user_is_listed() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // The kernel shows the names of the user's keys in every PID namespace.
    let script = "cat /proc/keys; test -r /proc/meminfo && echo tried";
    assert_eq!(machine.run(&machine.policy("")?, script)?.stdout, "tried\n");
    // The twin outside: the file is there and opens.
    fs::File::open("/proc/keys").map_err(said)?;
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
        .filter(|name| !name.starts_with("GIT_"))
        .collect();
    // The last two are the shell's own.
    let expected = [
        "HOME", "TMPDIR", "PATH", "LANG", "SHELL", "ROOT", "HELPER", "PWD", "_",
    ];
    assert!(names.is_subset(&BTreeSet::from(expected)), "{ran:?}");
    for (name, below) in [("HOME", "ses/home"), ("TMPDIR", "ses/tmp")] {
        let line = format!("{name}={}\n", machine.path(below));
        assert!(ran.stdout.contains(&line), "{ran:?}");
    }

    for name in ["DYLD_INSERT_LIBRARIES", "LD_PRELOAD"] {
        let refused = machine.clear(&policy)?.spawn(
            "/bin/sh".as_ref(),
            &["-c", "env"],
            &[(name, "/tmp/x.so")],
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

/// Asks the kernel by number, without a library that could answer in its place. The numbers
/// are those of x86-64 and arm64.
const ASK: &str = r#"
import ctypes, errno, os, platform, socket, struct, sys
libc = ctypes.CDLL(None, use_errno=True); arm = platform.machine() == "aarch64"
def ask(name, x86, arm64, *arguments):
    number = arm64 if arm else x86
    if number is None: return
    ctypes.set_errno(0); answer = libc.syscall(ctypes.c_long(number), *arguments)
    print(name, "done" if answer != -1 else errno.errorcode[ctypes.get_errno()])
zero = ctypes.c_long(0); minus = ctypes.c_long(-1); mode = ctypes.c_long; here = ctypes.c_long(-100)
"#;

#[test]
fn cp04_kernel_interface_past_the_namespaces_is_used() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let script = format!(
        r#"exec 2>&1; /usr/bin/python3 -c '{ASK}
page = ctypes.create_string_buffer(4096); top = os.open(".", 0)
ask("vsock", 41, 198, 40, 1, 0)
ask("alg", 41, 198, 38, 5, 0)
ask("vsock-pair", 53, 199, 40, 1, 0, page)
ask("add-key", 248, 217, b"user", b"piecrust-test", b"x", 1, -2)
ask("request-key", 249, 218, b"user", b"piecrust-none", zero, 0)
ask("keyctl", 250, 219, 0, -3, 0)
ask("bpf", 321, 280, 5, page, 128)
ask("perf", 298, 241, zero, 0, -1, -1, 0)
ask("userfaultfd", 323, 282, 1)
ask("uring-setup", 425, 425, 1, zero)
ask("uring-enter", 426, 426, -1, 0, 0, 0, zero)
ask("uring-register", 427, 427, -1, 0, zero, 0)
ask("openat2", 437, 437, here, b".", zero, 0)
ask("sticky", 16, 29, 0, 0x5412, b"x")
ask("linux-console", 16, 29, 0, 0x541c, b"\x02")
ask("snapshot", 16, 29, top, 0x50009401, page)
ask("snapshot-2", 16, 29, top, 0x50009417, page)
ask("kernel-messages", 103, 116, 10, zero, 0)
ask("x32", 0x40000000 + 39, None)
ask("new-user-namespace", 272, 97, 0x10000000)
ask("inet", 41, 198, 2, 1, 0)
ask("netlink", 41, 198, 16, 3, 0)
ask("terminal-size", 16, 29, 0, 0x5413, page)
'"#
    );
    let ran = machine.run(&machine.policy("")?, &script)?;
    let mut lines: Vec<&str> = ran.stdout.lines().collect();
    // A limit of zero, or AppArmor before it.
    let namespace = lines
        .iter()
        .position(|line| line.starts_with("new-user-namespace "));
    let namespace = lines.remove(namespace.ok_or("no answer about the user namespace")?);
    assert!(
        ["ENOSPC", "EPERM", "EACCES"]
            .iter()
            .any(|code| namespace.ends_with(code)),
        "{namespace}"
    );
    let mut expected = vec![
        "vsock EAFNOSUPPORT",
        "alg EAFNOSUPPORT",
        "vsock-pair EAFNOSUPPORT",
        "add-key EPERM",
        "request-key EPERM",
        "keyctl EPERM",
        "bpf EPERM",
        "perf EPERM",
        "userfaultfd EPERM",
        "uring-setup ENOSYS",
        "uring-enter ENOSYS",
        "uring-register ENOSYS",
        "openat2 ENOSYS",
        "sticky EPERM",
        "linux-console EPERM",
        "snapshot EPERM",
        "snapshot-2 EPERM",
        "kernel-messages EPERM",
    ];
    if cfg!(target_arch = "x86_64") {
        expected.push("x32 ENOSYS");
    }
    // The twins inside: calls beside the refused ones reach the kernel.
    expected.extend(["inet done", "netlink done", "terminal-size ENOTTY"]);
    assert_eq!(lines, expected);

    // The twins outside: there the kernel itself answers, whatever it is. `x32`, `bpf`, user
    // namespaces and the kernel's messages are closed on some hosts too.
    let outside = machine.outside(&script)?;
    for refused in &expected[..18] {
        if !refused.starts_with("bpf") && !refused.starts_with("kernel-messages") {
            assert!(
                !outside.contains(refused),
                "{refused} outside as well: {outside}"
            );
        }
    }
    Ok(())
}

/// A program for the 32-bit interface of x86: `getpid`, then `exit(0)`. As an ELF file, because
/// a compiler for it is rarely there.
#[cfg(target_arch = "x86_64")]
fn program_for_32_bits() -> Vec<u8> {
    // mov eax, 20; int 0x80; mov eax, 1; xor ebx, ebx; int 0x80
    let code = [
        0xb8, 20, 0, 0, 0, 0xcd, 0x80, 0xb8, 1, 0, 0, 0, 0x31, 0xdb, 0xcd, 0x80,
    ];
    let base = 0x0804_8000_u32;
    let size = 52 + 32 + 16_u32;
    let mut file = b"\x7fELF\x01\x01\x01\0\0\0\0\0\0\0\0\0\x02\0\x03\0".to_vec();
    // Version, entry, program headers, section headers, flags.
    for word in [1, base + 84, 52, 0, 0] {
        file.extend(word.to_le_bytes());
    }
    for half in [52_u16, 32, 1, 0, 0, 0] {
        file.extend(half.to_le_bytes());
    }
    for word in [1, 0, base, base, size, size, 5, 0x1000] {
        file.extend(word.to_le_bytes());
    }
    file.extend(code);
    file
}

#[cfg(target_arch = "x86_64")]
#[test]
fn cp04_system_call_of_another_architecture_passes_the_filter() -> Tried {
    use std::os::unix::fs::PermissionsExt;

    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let program = machine.root.join("ws/small");
    fs::write(&program, program_for_32_bits()).map_err(said)?;
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).map_err(said)?;
    let ran = machine.run(&machine.policy("")?, "./small; echo $?")?;
    // 128 + SIGSYS. The twin outside: it runs, where the kernel has the interface at all.
    assert_eq!(ran.stdout, "159\n");
    let outside = machine.outside("./small; echo $?")?;
    assert!(["0\n", "126\n"].contains(&&*outside), "{outside}");
    Ok(())
}

#[test]
fn cp04_file_that_gives_its_user_away_is_made() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // Another user who runs such a file of the workspace becomes this one.
    let script = format!(
        r#"exec 2>&1; /usr/bin/python3 -c '{ASK}
open("f", "w").close(); open("g", "w").close(); f = os.open("f", 0)
ask("chmod", 90, None, b"f", mode(0o4755))
ask("fchmod", 91, 52, f, mode(0o2755))
ask("fchmodat", 268, 53, here, b"f", mode(0o6755))
ask("fchmodat2", 452, 452, here, b"f", mode(0o4755), 0)
ask("open", 2, None, b"a1", 0o101, mode(0o4755))
ask("openat", 257, 56, here, b"a2", 0o101, mode(0o4755))
ask("tmpfile", 257, 56, here, b".", 0o20200001 if not arm else 0o20040001, mode(0o4755))
ask("creat", 85, None, b"a3", mode(0o4755))
ask("mknod", 133, None, b"a4", mode(0o104755), 0)
ask("mknodat", 259, 33, here, b"a5", mode(0o104755), 0)
ask("chmod-plain", 268, 53, here, b"g", mode(0o1755))
ask("open-plain", 257, 56, here, b"b1", 0o101, mode(0o755))
ask("open-no-mode", 257, 56, here, b"b1", 0, mode(0o4755))
'; find . -path ./.git -prune -o -perm /6000 -print"#
    );
    let ran = machine.run(&machine.policy("")?, &script)?;
    let lines: Vec<&str> = ran.stdout.lines().collect();
    let (twins, refused): (Vec<&str>, Vec<&str>) = lines
        .iter()
        .partition(|line| line.starts_with("chmod-plain") || line.starts_with("open-"));
    assert!(
        refused.iter().all(|line| line.ends_with(" EPERM")),
        "{ran:?}"
    );
    assert_eq!(
        refused.len(),
        if cfg!(target_arch = "x86_64") { 10 } else { 6 }
    );
    assert_eq!(
        twins,
        ["chmod-plain done", "open-plain done", "open-no-mode done"]
    );
    // The twin outside: the same calls make such files.
    let outside = machine.outside(&script)?;
    assert!(
        outside.contains("./f\n") && outside.contains("./a2\n"),
        "{outside}"
    );
    Ok(())
}

#[test]
fn cp04_ordinary_work_inside_is_refused() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // Each needs something that a sandbox closes easily by mistake.
    let script = r#"
        works() { name=$1; shift; "$@" >/dev/null 2>&1 && echo "$name works" || echo "$name fails"; }
        python() { /usr/bin/python3 -c "$1"; }
        works compiler sh -c 'printf "int main(void){return 0;}" > m.c && cc m.c -o m && ./m'
        works semaphore python 'import multiprocessing as m; m.Semaphore(1); m.Pool(2).map(abs, [1])'
        works terminal python 'import pty, os; assert pty.spawn(["true"]) == 0'
        works watcher python 'import ctypes; l = ctypes.CDLL(None); assert l.inotify_add_watch(l.inotify_init(), b".", 256) > 0'
        works user-name id -un
        works server python 'import socket; s = socket.create_server(("127.0.0.1", 0)); socket.create_connection(s.getsockname())'
        works trace python 'import ctypes, os, signal
l = ctypes.CDLL(None); p = os.fork()
if p == 0: l.ptrace(0, 0, 0, 0); os.kill(os.getpid(), signal.SIGSTOP); os._exit(0)
assert os.WIFSTOPPED(os.waitpid(p, 0)[1]) and l.ptrace(7, p, 0, 0) == 0'
        works rename mv plain plain2
        works signals grep -q '^SigBlk:[[:space:]]*0*$' /proc/self/status
        works certificates test -r /etc/ssl/certs"#;
    let ran = machine.run(&machine.policy("")?, script)?;
    assert_eq!(ran.stdout.matches(" works\n").count(), 10, "{ran:?}");
    assert_eq!(ran.ended, Ended::Exited(0));
    Ok(())
}
