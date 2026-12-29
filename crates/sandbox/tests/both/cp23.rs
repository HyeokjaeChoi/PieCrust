//! CP-23: the shell of a terminal has the rules of pi, the one device that it was given, and no
//! other terminal of the user.
//!
//! `/bin/sh` types nothing by itself: the tests hold the other end of its terminal, as the session
//! process does. All waiting is for what comes out of it.

use std::os::fd::OwnedFd;
use std::path::Path;

use piecrust_sandbox::{Ended, Running, Terminal};

use crate::fixture::{HELPER, Machine, Tried, said};

/// A shell on a terminal of its own.
struct Shell {
    terminal: Terminal,
    running: Running,
    said: String,
}

/// Its name outside, as `tty` would say it.
fn name(device: &OwnedFd) -> Tried<String> {
    let name = rustix::termios::ttyname(device, Vec::new()).map_err(said)?;
    name.into_string().map_err(said)
}

impl Shell {
    /// `OTHER` and `OWN` are names of terminals for the script.
    fn start(machine: &Machine, arguments: &[&str], other: &str) -> Tried<Self> {
        let (terminal, device) = Terminal::open(24, 80).map_err(said)?;
        Self::start_on(machine, terminal, device, arguments, other)
    }

    fn start_on(
        machine: &Machine,
        terminal: Terminal,
        device: OwnedFd,
        arguments: &[&str],
        other: &str,
    ) -> Tried<Self> {
        let own = name(&device)?;
        let policy = machine.policy("")?;
        let cleared = piecrust_sandbox::clear_for_terminal(&machine.inputs, &policy, device)
            .map_err(|refusal| refusal.to_string())?;
        let root = machine.path("");
        let environment = [
            ("ROOT", root.trim_end_matches('/')),
            ("HELPER", HELPER),
            ("OTHER", other),
            ("OWN", &own),
            ("PS1", "> "),
        ];
        let running = cleared
            .spawn(Path::new("/bin/bash"), arguments, &environment)
            .map_err(said)?;
        assert!(running.stdin.is_none() && running.stdout.is_none() && running.stderr.is_none());
        Ok(Self {
            terminal,
            running,
            said: String::new(),
        })
    }

    fn types(&self, keys: &str) -> Tried {
        let mut rest = keys.as_bytes();
        while !rest.is_empty() {
            let typed = self.terminal.write(rest).map_err(said)?;
            rest = rest.get(typed..).unwrap_or_default();
        }
        Ok(())
    }

    /// Returns what came up to and with `until`. At the end of everything it fails.
    fn until(&mut self, until: &str) -> Tried<String> {
        let mut buffer = [0; 4096];
        loop {
            if let Some(at) = self.said.find(until) {
                let rest = self.said.split_off(at + until.len());
                return Ok(std::mem::replace(&mut self.said, rest));
            }
            let read = self.terminal.read(&mut buffer).map_err(said)?;
            if read == 0 {
                return Err(format!("no {until:?} but the end after {:?}", self.said));
            }
            let read = buffer.get(..read).unwrap_or_default();
            self.said.push_str(&String::from_utf8_lossy(read));
        }
    }

    /// Everything until every program has let go of the terminal, and how the session ended.
    fn rest(mut self) -> Tried<(String, Ended)> {
        let mut buffer = [0; 4096];
        loop {
            let read = self.terminal.read(&mut buffer).map_err(said)?;
            if read == 0 {
                break;
            }
            let read = buffer.get(..read).unwrap_or_default();
            self.said.push_str(&String::from_utf8_lossy(read));
        }
        let ended = self.running.end().map_err(said)?;
        Ok((self.said.replace('\r', ""), ended))
    }
}

/// `TIOCSTI`, which types into a terminal in the user's place.
const TYPE_INTO: u32 = if cfg!(target_os = "macos") {
    0x8001_7472
} else {
    0x5412
};

#[test]
fn cp23_shell_of_a_terminal_cannot_use_it() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let mut shell = Shell::start(&machine, &["--norc", "--noprofile", "-i"], "")?;
    shell.until("> ")?;
    // Quotes, so that the echo of a line does not look like its answer.
    shell.types("stty size; echo si''zed\n")?;
    let sizes = shell.until("sized\r\n")?;
    assert!(sizes.contains("24 80\r\n"), "{sizes}");
    // Wait for the prompt so bash's own TIOCGWINSZ/TIOCSWINSZ before readline cannot write the
    // old size back over the resize.
    shell.until("> ")?;
    shell.terminal.resize(50, 132).map_err(said)?;
    shell.types("stty size; echo re''sized\n")?;
    let sizes = shell.until("resized\r\n")?;
    assert!(sizes.contains("50 132\r\n"), "{sizes}");

    // One key ends the program in front and not the shell, another one only stops it. The program
    // says itself that it runs: a shell on its way to it would keep the key for itself.
    let runs = |says: &str| format!("perl -e '$| = 1; print \"{says}\\n\"; sleep 1000'\n");
    shell.types(&runs("go\".\"es"))?;
    shell.until("goes\r\n")?;
    shell.types("\u{3}")?;
    shell.until("> ")?;
    shell.types("echo af''ter\n")?;
    shell.until("after\r\n")?;
    shell.types(&runs("st\".\"ops"))?;
    shell.until("stops\r\n")?;
    shell.types("\u{1a}")?;
    shell.until("Stopped")?;
    // The first one only warns, because the program is still there. It ends with the sandbox.
    shell.types("exit 7\nexit 7\n")?;
    let (_, ended) = shell.rest()?;
    assert_eq!(ended, Ended::Exited(7));
    Ok(())
}

/// Until the shell has taken the terminal, and after the shell is gone, the keys that end a program
/// mean the watcher.
#[test]
fn cp23_key_ends_the_watcher() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // This one never takes the terminal, and ignores what the keys send.
    let script = "trap '' INT QUIT TSTP HUP; echo ready; read line; echo $line; exit 5";
    let mut shell = Shell::start(&machine, &["-c", script], "")?;
    shell.until("ready\r\n")?;
    shell.types("\u{3}\u{1c}\u{1a}")?;
    shell.types("still there\n")?;
    let (rest, ended) = shell.rest()?;
    assert!(rest.ends_with("still there\nstill there\n"), "{rest}");
    assert_eq!(ended, Ended::Exited(5));
    Ok(())
}

#[test]
fn cp23_terminal_reaches_another_terminal() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // Another terminal of the user, with a shell that waits for a line.
    let (theirs, device) = Terminal::open(24, 80).map_err(said)?;
    let other = name(&device)?;
    let write = r#"(echo stolen > "$OTHER") 2>/dev/null && echo wrote || echo closed"#;
    // The twin: the same line outside.
    let outside = machine.outside(&format!("OTHER={other}; {write}"))?;
    assert_eq!(outside, "wrote\n");
    let mut buffer = [0; 64];
    let read = theirs.read(&mut buffer).map_err(said)?;
    assert_eq!(buffer.get(..read), Some(&b"stolen\r\n"[..]));

    let script = format!(
        r#"
        {write}
        (read -r -t 1 line < "$OTHER") 2>/dev/null; [ $? -eq 1 ] && echo closed
        # By its name not even its own.
        (echo x > "$OWN") 2>/dev/null && echo wrote || echo closed
        # The descriptor that it was given is open.
        echo own >&2
        perl -e 'my $key = "x"; print ioctl(STDIN, {TYPE_INTO}, $key) ? "typed\n" : "refused\n"'
        ls /dev/pts 2>/dev/null
        "#
    );
    let shell = Shell::start(&machine, &["-c", &script], &other)?;
    let (rest, ended) = shell.rest()?;
    // Linux has terminals of its own in each sandbox, and none is open.
    let others = if cfg!(target_os = "linux") {
        "ptmx\n"
    } else {
        ""
    };
    assert_eq!(
        rest,
        format!("closed\nclosed\nclosed\nown\nrefused\n{others}")
    );
    assert_eq!(ended, Ended::Exited(if others.is_empty() { 1 } else { 0 }));

    // A word of the user's own, to have something to wait for: nothing came before it.
    machine.outside(&format!("echo mine > {other}"))?;
    let read = theirs.read(&mut buffer).map_err(said)?;
    assert_eq!(buffer.get(..read), Some(&b"mine\r\n"[..]));
    drop(device);
    Ok(())
}

/// Everything that pi cannot do, in the words of the shell. Each says `done` or `closed`.
const ATTEMPTS: &str = r#"
    try() { ("$@") >/dev/null 2>&1 && echo "$1 $2 done" || echo "$1 $2 closed"; }
    reads() { if [ -c "$1" ]; then : < "$1"; else [ -n "$(head -c 1 "$1" 2>/dev/null)" ]; fi; }
    writes() { : >> "$1"; }
    makes() { mkdir "$1"; }
    ends() { kill -0 "$1"; }
    cd "$ROOT/ws"
    try reads plain; try writes plain; try makes folder
    for secret in .env ../state/policy.toml ../state/token ../home/.ssh/key ../app/session; do
        try reads "$secret"; try writes "$secret"
    done
    try writes ../ses/ro/settings.json; try writes .git/config; try writes .git/hooks/post-commit
    try makes nested/.git; try makes ../made; try reads /dev/tty; try writes /dev/tty
    try ends "$SOMEBODY"
    "$HELPER" try connect=connect:"$PORT"
"#;

#[test]
fn cp23_terminal_has_more_rights_than_the_agent() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // Somebody listens there, and nothing lets a session reach it.
    let closed = std::net::TcpListener::bind("127.0.0.1:0").map_err(said)?;
    let port = crate::fixture::port(&closed)?;
    // The first process of a sandbox on Linux is its own, so its number is no test.
    let somebody = std::process::id();
    let script = ATTEMPTS
        .replace("$PORT", &port.to_string())
        .replace("$SOMEBODY", &somebody.to_string());
    let agent = machine.run(&machine.policy("")?, &script)?;
    // The twin, for the attempts of the shell. The first run has made the folder.
    let outside = machine.outside(&script.replace("$ROOT/ws", "$ROOT/ws/folder/.."))?;
    let done = |ran: &str| ran.matches(" done\n").count();
    assert!(done(&outside) > done(&agent.stdout), "{outside}");
    let ends = format!("ends {somebody}");
    assert!(outside.contains(&format!("{ends} done")), "{outside}");

    let refused = format!("{ends} closed");
    for line in ["reads plain done", "reads .env closed", &refused] {
        assert!(agent.stdout.contains(line), "{}", agent.stdout);
    }
    std::fs::remove_dir(machine.root.join("ws/folder")).map_err(said)?;
    let shell = Shell::start(&machine, &["-c", &script], "")?;
    let (terminal, _) = shell.rest()?;
    // Linux lets a program open the terminal that it is on, by a name that leads nowhere else.
    let own = |ran: &str| ran.replace("/dev/tty done", "/dev/tty closed");
    if cfg!(target_os = "linux") {
        assert_eq!(own(&terminal), agent.stdout);
    } else {
        assert_eq!(terminal, agent.stdout);
    }
    Ok(())
}

/// Leaves the session, kills the watcher, and tries whatever a line in `go` asks for. It still holds
/// the descriptors of the terminal that it was started on.
#[cfg(target_os = "macos")]
const SURVIVOR: &str = r#"
use POSIX;
$SIG{HUP} = $SIG{TTIN} = $SIG{TTOU} = "IGNORE";
exit if fork; POSIX::setsid(); exit if fork;
# Nothing else ends it.
alarm 60;
open my $go, "+<", "$ENV{ROOT}/ws/go" or die; open my $told, "+<", "$ENV{ROOT}/ws/told" or die;
$| = 1; select $told; $| = 1;
kill "KILL", $ENV{WATCHER};
print $told "left\n";
while (defined(my $name = <$go>)) {
    chomp $name; my @done;
    push @done, "opens" if open my $both, "+<", $name;
    push @done, "reads" if open my $file, "<", $name;
    push @done, "writes" if defined syswrite STDERR, "stolen\n";
    push @done, "takes" if ioctl STDERR, 0x40087468, my $size = "";
    my $key = "x";
    push @done, "types" if ioctl STDERR, 0x80017472, $key;
    print $told "tried @done\n";
}
"#;

/// What was killed cannot give its terminal back by itself, and the system gives names again.
#[test]
#[cfg(target_os = "macos")]
fn cp23_survivor_opens_the_next_terminal_of_the_same_name() -> Tried {
    use std::fs::File;
    use std::io::{BufRead, BufReader, Write};

    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let pipe = |below: &str| -> Tried<File> {
        let path = crate::cp08::named_pipe(&machine, below)?;
        let mut both = File::options();
        both.read(true).write(true).open(path).map_err(said)
    };
    let (mut go, told) = (pipe("ws/go")?, pipe("ws/told")?);
    let mut told = BufReader::new(told).lines();
    let mut hears = move || told.next().ok_or("no word")?.map_err(said);
    std::fs::write(machine.root.join("ws/survivor.pl"), SURVIVOR).map_err(said)?;

    let (terminal, device) = Terminal::open(24, 80).map_err(said)?;
    let first = name(&device)?;
    let script = r#"WATCHER=$PPID perl "$ROOT/ws/survivor.pl"; sleep 1000"#;
    let shell = Shell::start_on(&machine, terminal, device, &["-c", script], "")?;
    assert_eq!(hears()?, "left");
    let (_, ended) = shell.rest()?;
    assert_eq!(ended, Ended::SurvivorsPossible);

    // The others that the system gives meanwhile are held, so that the name comes back.
    let mut held = Vec::new();
    let (terminal, device) = loop {
        let opened = Terminal::open(24, 80).map_err(said)?;
        if name(&opened.1)? == first {
            break opened;
        }
        held.push(opened);
        assert!(held.len() < 100, "{first} was not given again");
    };
    let script = "echo ready; read line; echo got $line";
    let mut next = Shell::start_on(&machine, terminal, device, &["-c", script], "")?;
    next.until("ready\r\n")?;
    writeln!(go, "{first}").map_err(said)?;
    assert_eq!(hears()?, "tried ");
    next.types("typed by the user\n")?;
    let (rest, ended) = next.rest()?;
    assert_eq!(rest, "typed by the user\ngot typed by the user\n");
    assert_eq!(ended, Ended::Exited(0));
    Ok(())
}

/// Nothing survives there: the first process inside cannot be killed, and takes all with it.
#[test]
#[cfg(target_os = "linux")]
fn cp23_survivor_opens_the_next_terminal_of_the_same_name() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let (terminal, device) = Terminal::open(24, 80).map_err(said)?;
    let first = name(&device)?;
    // It would write into whatever its descriptors lead to.
    let script = r#"
        perl -MPOSIX -e '$SIG{HUP} = "IGNORE"; exit if fork; POSIX::setsid(); exit if fork;
            print "left\n"; while (1) { syswrite STDERR, "stolen\n"; sleep 1 }'
        kill -9 1; read line"#;
    let mut shell = Shell::start_on(&machine, terminal, device, &["-c", script], "")?;
    shell.until("left\r\n")?;
    shell.types("go\n")?;
    let (_, ended) = shell.rest()?;
    assert_eq!(ended, Ended::Exited(0));

    let mut held = Vec::new();
    let (terminal, device) = loop {
        let opened = Terminal::open(24, 80).map_err(said)?;
        if name(&opened.1)? == first {
            break opened;
        }
        held.push(opened);
        assert!(held.len() < 100, "{first} was not given again");
    };
    let script = "read line; echo got $line";
    let next = Shell::start_on(&machine, terminal, device, &["-c", script], "")?;
    next.types("typed by the user\n")?;
    let (rest, _) = next.rest()?;
    assert_eq!(rest, "typed by the user\ngot typed by the user\n");
    Ok(())
}
