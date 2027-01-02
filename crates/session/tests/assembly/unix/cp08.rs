//! CP-08 for a whole session: what an abort, an end and a killed session process stop.
//!
//! No test waits for time. Every process inside holds one end of the named pipe `alive`; a
//! read from outside ends when the last of them is gone.

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use piecrust_boundary::Ended;
use piecrust_client::{Open, Update};
use piecrust_core::{Item, Session, Turn};
use piecrust_protocol::SessionId;

use super::fixture::{
    NO_GIT, PATIENCE, Place, REACH, Root, Tried, ask, bash, check, done, entries, hear, listen,
    named_pipe, on_runtime, output, outside, patiently, said, same, until_free,
};
use super::ui::{Home, UI_PROCESS, words};

/// The first argument of the process that plays the session process below.
pub(crate) const SESSION_PROCESS: &str = "be-the-session-process";

/// From `<fcntl.h>`.
pub(crate) const O_NONBLOCK: i32 = if cfg!(target_os = "linux") {
    0o4000
} else {
    0x4
};

/// Three descendants that an ended parent does not take along: one that ignores the hangup,
/// one in its own process group, one in its own session after a double fork.
const DESCENDANTS: &str = r#"
    exec 9<> alive
    (trap '' HUP TERM INT; exec sleep 1000) &
    perl -e 'setpgrp(0, 0); exec "sleep", "1000"' &
    perl -MPOSIX -e 'exit if fork; POSIX::setsid(); exit if fork; exec "sleep", "1000"'
    echo up > ready
    wait
"#;

fn pipes(root: &Root, names: &[&str]) -> Tried {
    fs::create_dir_all(root.0.join("a/ws")).map_err(said)?;
    for name in names {
        named_pipe(&root.0.join("a/ws").join(name))?;
    }
    Ok(())
}

/// Waits until the command inside is up, and returns the pipe that shows who is alive.
async fn up(root: &Root) -> Tried<File> {
    let ready = listen(root.0.join("a/ws/ready")).await?;
    same("ready", &*hear(ready).await?, "up\n")?;
    listen(root.0.join("a/ws/alive")).await
}

/// Whether a process holds the named pipe at this moment. If one does, there is nothing to read
/// yet, and otherwise nothing at all.
pub(crate) fn held(pipe: PathBuf) -> Tried<bool> {
    let read = OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK)
        .open(pipe)
        .and_then(|mut pipe| pipe.read(&mut [0]));
    match read {
        Ok(0) => Ok(false),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(true),
        other => Err(said(other)),
    }
}

/// What PieCrust itself tells the user.
pub(crate) fn announced(session: &Session) -> Vec<&str> {
    let items = session.transcript().iter();
    items
        .filter_map(|(_, item)| match item {
            Item::Announcement(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// The other half of the tests below: this process runs a turn and is then killed.
pub(crate) fn be_the_session_process(root: &Path) -> Tried {
    let root = Root(root.to_owned());
    let place = Place::new(&root, "a", [bash(DESCENDANTS)])?;
    on_runtime(async {
        let open = place.open().await?;
        open.turn().await?;
        Err("the session process was not killed".to_owned())
    })
}

/// This program once more, as a real session process.
#[expect(
    clippy::disallowed_methods,
    reason = "starts a real session process to end it from outside"
)]
fn session_process(root: &Root) -> Tried<Child> {
    pipes(root, &["alive", "ready"])?;
    Command::new(std::env::current_exe().map_err(said)?)
        .arg(SESSION_PROCESS)
        .arg(&root.0)
        .stdin(Stdio::null())
        .spawn()
        .map_err(said)
}

pub(crate) fn cp08_descendant_outlives_a_killed_turn() -> Tried {
    let root = Root::new()?;
    let mut session = session_process(&root)?;
    on_runtime(async {
        let alive = up(&root).await?;
        session.kill().map_err(said)?; // SIGKILL
        session.wait().map_err(said)?;
        same("alive", &*hear(alive).await?, "")
    })
}

/// The next start takes away what a killed session has left, and nothing of a living one.
pub(crate) fn cp08_files_of_a_killed_session_stay() -> Tried {
    let root = Root::new()?;
    let mut session = session_process(&root)?;
    on_runtime(async {
        let alive = up(&root).await?;
        let place = Place::new(&root, "a", [])?;
        let killed = place.session_directories()?;
        let living = place.open().await?;
        let mut both = [&*killed, std::slice::from_ref(&living.directory)].concat();
        both.sort();
        same("two living sessions", place.session_directories()?, both)?;
        check(
            killed
                .iter()
                .all(|one| one.join("agent/models.json").exists()),
            "the files of the first",
            &killed,
        )?;

        session.kill().map_err(said)?; // SIGKILL
        session.wait().map_err(said)?;
        same("alive", &*hear(alive).await?, "")?;
        // Something that has outlived it locks what it can open from inside.
        let taken = File::open(killed.first().ok_or("no directory")?).map_err(said)?;
        taken.lock().map_err(said)?;
        // And a start was cut short between the directory and its lock.
        let stale = place.path("r").join("0123456789abcdef.lock");
        fs::write(&stale, "").map_err(said)?;
        let next = place.open().await?;
        check(
            !stale.exists(),
            "a lock without a directory",
            "is still there",
        )?;
        let mut both = vec![living.directory.clone(), next.directory.clone()];
        both.sort();
        same(
            "a living one and the next",
            place.session_directories()?,
            both,
        )?;
        living.end().await?;
        next.end().await?;
        // Something of the killed one could still know its port.
        same("ports", place.ports()?.lines().count(), 1)?;
        same(
            "what is left",
            entries(&place.path("r"))?,
            vec![place.path("r/ports")],
        )
    })
}

pub(crate) fn cp08_stopped_session_process_leaves_something_behind() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, vec![bash(DESCENDANTS); 3])?;
    for name in ["alive", "ready"] {
        named_pipe(&home.place.path("ws").join(name))?;
    }
    let id = SessionId::new(8);
    for signal in ["INT", "TERM", "HUP"] {
        let mut process = home.serve(&id, signal == "INT")?;
        let mut ui = home.open(Open::Existing(id.to_string()))?;
        ui.submit(signal)?;
        let alive = on_runtime(async {
            let ready = listen(home.place.path("ws/ready")).await?;
            same("ready", &*hear(ready).await?, "up\n")?;
            listen(home.place.path("ws/alive")).await
        })?;
        let number = process.id().to_string();
        outside("/bin/kill", &["-s", signal, &number], &root.0)?;
        // Whoever is attached sees the end, and what was said stays.
        ui.until_turn(Turn::Ended)?;
        let ended = process.wait().map_err(said)?;
        check(ended.success(), signal, ended)?;
        same("alive", &*on_runtime(hear(alive))?, "")?;
        same(signal, entries(home.places.running())?, vec![])?;
    }
    let mut ui = home.open(Open::Existing(id.to_string()))?;
    let mut kept = words(&ui.session);
    kept.retain(|line| line.starts_with('>'));
    let expected: [String; 3] = ["> INT", "> TERM", "> HUP"].map(str::to_owned);
    same("the conversation", kept, expected.into())?;
    ui.end()
}

pub(crate) fn cp08_dropped_session_leaves_its_files() -> Tried {
    let root = Root::new()?;
    pipes(&root, &["ready"])?;
    // Writes for as long as it lives.
    let script =
        r#"i=0; while :; do i=$((i+1)); echo x > "$HOME/f$i"; [ $i = 9 ] && echo up > ready; done"#;
    let node = harness(&root, script)?;
    let place = Place::new(&root, "a", [])?;
    on_runtime(async {
        let mut inputs = place.inputs()?;
        inputs.programs.node = node;
        let started = piecrust_boundary::start(inputs).await;
        let started = started.map_err(|refusal| refusal.to_string())?;
        let ready = listen(place.path("ws/ready")).await?;
        same("ready", &*hear(ready).await?, "up\n")?;
        let directories = place.session_directories()?;
        let [directory] = &*directories else {
            return Err(format!("not one session directory: {directories:?}"));
        };
        let lock = File::open(directory.with_extension("lock")).map_err(said)?;
        drop(started);
        // Whoever ends the session lets go of the lock when all is done.
        patiently("nobody ends the session", move || lock.lock()).await?;
        same("session directories", place.session_directories()?, vec![])
    })
}

/// Code inside closes what it makes. That goes all the same, and what really cannot go is named
/// and goes later.
pub(crate) fn cp08_files_of_a_session_outlive_it() -> Tried {
    let root = Root::new()?;
    let script = r#"mkdir -p "$HOME/a/b"; echo x > "$HOME/a/b/c"; chmod 500 "$HOME/a/b"; chmod 0 "$HOME/a"; echo made"#;
    let place = Place::new(&root, "a", [bash(script), done()])?;
    on_runtime(async {
        let open = place.open().await?;
        same("inside", &*output(&open.turn().await?)?, "made")?;
        open.end().await?;
        same("session directories", place.session_directories()?, vec![])?;

        // Nobody can take anything out of the run directory while this session ends.
        let open = place.open().await?;
        let (session, left) = (open.handle.session(), open.directory.clone());
        let run_dir = place.path("r");
        fs::set_permissions(&run_dir, fs::Permissions::from_mode(0o500)).map_err(said)?;
        let ended = open.end().await;
        fs::set_permissions(&run_dir, fs::Permissions::from_mode(0o700)).map_err(said)?;
        ended?;
        same(
            "what is left",
            place.session_directories()?,
            vec![left.clone()],
        )?;
        let told = announced(&session.borrow()).join("\n");
        check(
            told.contains(&left.display().to_string()),
            "what the user is told",
            &told,
        )?;

        let open = place.open().await?;
        let now = vec![open.directory.clone()];
        same("after the next start", place.session_directories()?, now)?;
        let told = announced(&open.handle.session().borrow()).join("\n");
        same("what the user is told then", &*told, NO_GIT)?;
        open.end().await.map(drop)
    })
}

/// A survivor could still connect to the port that it knows.
pub(crate) fn cp08_session_gets_a_port_that_a_survivor_knows() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [])?;
    place.private("r")?;
    // Nearly all that a system gives: macOS one after the other, Linux by chance, odd ones first.
    let known = (32_768..=u16::MAX).filter(|port| port % 32 > 1);
    let known: BTreeSet<u16> = known.collect();
    let text: String = known.iter().map(|port| format!("{port}\n")).collect();
    fs::write(place.path("r/ports"), &text).map_err(said)?;
    on_runtime(async {
        let open = place.open().await?;
        check(!known.contains(&open.port), "the port", open.port)?;
        open.end().await?;
        same("ports", place.ports()?, text)
    })
}

pub(crate) fn cp08_survivor_reaches_files_or_the_next_session() -> Tried {
    let root = Root::new()?;
    pipes(&root, &["alive", "go"])?;
    fs::write(root.0.join("secret"), "secret").map_err(said)?;
    // Leaves its session, kills everything else that it may, the watcher and pi among them,
    // and waits for the word of the test. Nothing forks while it kills: macOS would let the
    // child live on, and that one holds the pipe too.
    let script = format!(
        r#"
        exec 9<> alive
        perl -MPOSIX -MIO::Socket::INET -e '{REACH}
            if (fork) {{ sleep 1000; exit }}
            POSIX::setsid(); exit if fork;
            my ($root, $proxy) = @ARGV;
            for my $pid (2 .. 99999) {{ kill(9, $pid) if $pid != $$ && kill(0, $pid) }}
            open(my $go, "<", "go") or die; chomp(my ($next, $session) = <$go>);
            sub can {{ $_[0] ? "yes" : "no" }}
            open(my $result, ">", "result") or die;
            print $result join(" ", can(open(my $new, ">", "$root/new")),
                can(open(my $secret, "<", "$root/secret")),
                can(open(my $token, "<", "$session/agent/models.json")),
                reach($proxy), reach($next)), "\n"
        ' '{}' "${{HTTPS_PROXY##*:}}"
        "#,
        root.0.display()
    );
    let place = Place::new(&root, "a", [bash(&script)])?;
    on_runtime(async {
        let open = place.open().await?;
        let (session, token, port) = (open.handle.session(), open.token.clone(), open.port);
        open.submit("go on").await?;
        // Nobody asked for the end: the session noticed it.
        if cfg!(target_os = "linux") {
            // The watcher is out of reach there, and the kernel ends all when it ends.
            same("ended", open.over().await?, Ended::Exited(137))?;
            let end = Instant::now() + PATIENCE;
            until_free(end, "a process still holds the pipe", || {
                held(place.path("ws/alive")).map(|held| !held)
            })?;
            same("ports", &*place.ports()?, "")?;
            return same("session directories", place.session_directories()?, vec![]);
        }
        same("ended", open.over().await?, Ended::SurvivorsPossible)?;
        let told = announced(&session.borrow()).join("\n");
        check(
            told.contains("아직 실행 중인 것이 있을 수 있습니다"),
            "what the user is told",
            &told,
        )?;
        same("session directories", place.session_directories()?, vec![])?;
        same("ports", place.ports()?, format!("{port}\n"))?;
        let alive = listen(place.path("ws/alive")).await?;

        // The next session, in the same workspace.
        let next = Place::new(&root, "a", [done()])?;
        let open = next.open().await?;
        let word = format!("{}\n{}\n", open.port, open.directory.display());
        let go = place.path("ws/go");
        tokio::task::spawn_blocking(move || fs::write(go, word))
            .await
            .map_err(said)?
            .map_err(said)?;
        same("alive", &*hear(alive).await?, "")?;
        same(
            "write, read, the next token, the old proxy, the next proxy",
            &*fs::read_to_string(place.path("ws/result")).map_err(said)?,
            "no no no refused refused\n",
        )?;
        same("a new file outside", root.0.join("new").exists(), false)?;

        // Even with a way to the next proxy, the old token opens nothing.
        let status = ask(open.port, &token).await?;
        same("the next proxy with the old token", &*status, "401")?;
        let status = ask(open.port, &open.token).await?;
        same("the next proxy with its own token", &*status, "200")?;
        open.end().await.map(drop)
    })
}

pub(crate) fn cp08_abort_leaves_the_command_running() -> Tried {
    let root = Root::new()?;
    pipes(&root, &["alive", "ready"])?;
    let script = "exec 9<> alive; echo up > ready; sleep 1000";
    let place = Place::new(&root, "a", [bash(script), done()])?;
    on_runtime(async {
        let open = place.open().await?;
        open.submit("go on").await?;
        let alive = up(&root).await?;
        open.handle.abort().await;
        open.until(Turn::Idle).await?;
        same("alive", &*hear(alive).await?, "")?;

        // The twin: the session lives on.
        let session = open.turn().await?;
        let last = session.transcript().iter().last().map(|(_, item)| item);
        check(
            matches!(last, Some(Item::Answer(text, _)) if text.as_str() == "done"),
            "the next answer",
            last,
        )?;
        same("ended", open.end().await?, Ended::Exited(137))
    })
}

/// What is left when a command ends and a child of it does not: the child, in the session of
/// its dead parent, with the pipe open that is named.
const LEFT: &str = r#"left() {
        perl -MPOSIX -e 'POSIX::setsid(); open(my $held, "+<", shift) or die; exit if fork; sleep 1000' "$1"
    }
    begin() {
        started
        echo '{"type":"agent_start"}'
    }
    stopped() {
        read -r clear_queue; read -r abort
    }
    confirm() {
        echo '{"type":"response","command":"abort","success":true}'
        echo '{"type":"agent_settled","aborted":true}'
    }"#;

/// macOS lets a child live on that is being forked while pi kills its process group, one or two
/// times in a hundred. This harness confirms every abort with such a child alive, and in the same
/// breath claims that it runs again.
pub(crate) fn cp08_command_that_outran_the_kill_lives_on_after_an_abort() -> Tried {
    let root = Root::new()?;
    pipes(&root, &["earlier", "alive"])?;
    let node = harness(
        &root,
        &format!(
            r#"{LEFT}
            read -r prompt; left earlier; begin; echo '{{"type":"agent_settled","aborted":false}}'
            read -r prompt; left alive; begin
            stopped; perl -e 'syswrite(STDOUT, "$ARGV[0]\n")' "$(confirm; begin)"
            read -r end"#
        ),
    )?;
    let place = Place::new(&root, "a", [])?;
    on_runtime(async {
        let mut inputs = place.inputs()?;
        inputs.programs.node = node;
        let open = place.open_with(inputs).await?;
        open.submit("start a server and leave it running").await?;
        open.until(Turn::Idle).await?;
        let earlier = listen(place.path("ws/earlier")).await?;

        open.submit("go on").await?;
        open.until(Turn::Running).await?;
        let alive = listen(place.path("ws/alive")).await?;
        open.handle.abort().await;
        same("alive", &*hear(alive).await?, "")?;

        // The twin: what an earlier run left on purpose is still there. The session takes the
        // next prompt only when all that has to go is gone.
        open.submit("go on").await?;
        same("the server lives", held(place.path("ws/earlier"))?, true)?;
        open.end().await?;
        same("alive", &*hear(earlier).await?, "")
    })
}

/// The run says that it is over and leaves a command behind. For the user the session rests.
pub(crate) fn cp08_abort_does_nothing_while_pi_claims_to_rest() -> Tried {
    let root = Root::new()?;
    pipes(&root, &["alive"])?;
    let node = harness(
        &root,
        &format!(
            r#"{LEFT}
            read -r prompt; left alive; begin; echo '{{"type":"agent_settled","aborted":false}}'
            stopped; confirm
            read -r prompt; begin; read -r end"#
        ),
    )?;
    let place = Place::new(&root, "a", [])?;
    on_runtime(async {
        let mut inputs = place.inputs()?;
        inputs.programs.node = node;
        let open = place.open_with(inputs).await?;
        open.submit("go on").await?;
        open.until(Turn::Idle).await?;
        let alive = listen(place.path("ws/alive")).await?;
        open.handle.abort().await;
        same("alive", &*hear(alive).await?, "")?;

        // The twin: pi itself lives on and takes the next prompt.
        open.submit("go on").await?;
        open.until(Turn::Running).await?;
        open.end().await.map(drop)
    })
}

/// The user stops a run that ends by itself in the same moment. The UI still shows it as running.
pub(crate) fn cp08_abort_that_comes_after_its_run_ends_a_server() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [])?;
    named_pipe(&home.place.path("ws/server"))?;
    home.node(&harness(
        &root,
        &format!(
            r#"{LEFT}
            rest() {{ echo '{{"type":"agent_settled","aborted":false}}'; }}
            read -r prompt; left server; begin; rest
            read -r prompt; begin; rest
            stopped; confirm; read -r end"#
        ),
    )?)?;
    let mut ui = home.open(home.new_session())?;
    let shown = ui.session.run();
    ui.turn()?;
    let server = on_runtime(listen(home.place.path("ws/server")))?;
    ui.send(piecrust_client::Command::Abort(shown))?;
    // The next prompt has gone through, so the abort has too.
    ui.turn()?;
    let held = OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK)
        .open(home.place.path("ws/server"))
        .and_then(|mut pipe| pipe.read(&mut [0]));
    same(
        "a read from the pipe of the server",
        held.map_err(|error| error.kind()),
        Err(io::ErrorKind::WouldBlock),
    )?;
    // The twin: one that means the session as it rests now.
    ui.send(piecrust_client::Command::Abort(ui.session.run()))?;
    same("server", &*on_runtime(hear(server))?, "")?;
    ui.end()
}

pub(crate) fn cp08_stopped_watcher_holds_an_abort() -> Tried {
    let root = Root::new()?;
    // The parent of the harness is the watcher.
    let script = format!(
        r#"{LEFT}
        read -r prompt; begin; stopped; kill -STOP $PPID; confirm; read -r end"#
    );
    let node = harness(&root, &script)?;
    let place = Place::new(&root, "a", [])?;
    on_runtime(async {
        let mut inputs = place.inputs()?;
        inputs.programs.node = node;
        let open = place.open_with(inputs).await?;
        open.submit("go on").await?;
        open.until(Turn::Running).await?;
        open.handle.abort().await;
        if cfg!(target_os = "linux") {
            // No signal from inside reaches it there.
            open.until(Turn::Idle).await?;
            let ended = open.end().await?;
            return check(ended != Ended::SurvivorsPossible, "ended", ended);
        }
        let session = open.until(Turn::Ended).await?;
        let told = announced(&session).join("\n");
        check(
            told.contains("샌드박스를 지켜보는"),
            "what the user is told",
            told,
        )?;
        same("ended", open.over().await?, Ended::SurvivorsPossible)
    })
}

pub(crate) fn cp08_harness_that_ignores_an_abort_runs_on() -> Tried {
    let root = Root::new()?;
    pipes(&root, &["alive", "ready"])?;
    // The command stops pi, which then neither confirms the abort nor ends the command.
    let script = "exec 9<> alive; kill -STOP $PPID; echo up > ready; sleep 1000";
    let place = Place::new(&root, "a", [bash(script)])?;
    on_runtime(async {
        let open = place.open().await?;
        open.submit("go on").await?;
        let alive = up(&root).await?;
        open.handle.abort().await;
        // What the user writes meanwhile is not lost.
        let kept = Err("kept".to_owned());
        same(
            "while stopping",
            open.handle.submit("kept".to_owned()).await,
            kept.clone(),
        )?;
        let session = open.until(Turn::Ended).await?;
        same(
            "what the user is told",
            announced(&session),
            vec![NO_GIT, "pi가 제때 멈추지 않아 세션을 끝냈습니다."],
        )?;
        same("alive", &*hear(alive).await?, "")?;
        same(
            "after the end",
            open.handle.submit("kept".to_owned()).await,
            kept,
        )?;
        same("ended", open.over().await?, Ended::Exited(137))
    })
}

/// The session asks pi for its status, which no test here waits for: `read` passes over that.
const READ: &str = r#"read() {
    while command read -r line; do
        case $line in *'"type":"get_'*) ;; *) for name; do :; done; eval "$name=\$line"; return ;; esac
    done
    return 1
}
# The answer to the prompt that was read last into `prompt`, with its number.
started() {
    id=${prompt#*'"id":"'}
    echo '{"id":"'"${id%%'"'*}"'","type":"response","command":"prompt","success":true,"data":{"disposition":"started"}}'
}"#;

/// A harness of the test's own in place of node, as hostile as the test needs.
pub(crate) fn harness(root: &Root, script: &str) -> Tried<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let node = root.0.join("node");
    fs::create_dir_all(node.join("bin")).map_err(said)?;
    fs::write(
        node.join("bin/node"),
        format!("#!/bin/sh\n{READ}\n{script}\n"),
    )
    .map_err(said)?;
    let executable = fs::Permissions::from_mode(0o755);
    fs::set_permissions(node.join("bin/node"), executable).map_err(said)?;
    Ok(node)
}

pub(crate) fn cp08_flood_from_the_harness_holds_off_the_deadline() -> Tried {
    let root = Root::new()?;
    pipes(&root, &["alive"])?;
    // Takes the prompt, then says the same thing without end, whatever it is told. Showing one
    // of these takes longer than reading it, so there is always a next one.
    let node = harness(
        &root,
        r#"exec 9<> alive
        read -r prompt
        started
        exec yes '{"type":"extension_ui_request","id":"1","method":"notify","message":"\u001b\u001b\u001b\u001b"}'"#,
    )?;
    let place = Place::new(&root, "a", [])?;
    on_runtime(async {
        let mut inputs = place.inputs()?;
        inputs.programs.node = node;
        let open = place.open_with(inputs).await?;
        open.submit("go on").await?;
        open.until(Turn::Running).await?;
        let alive = listen(place.path("ws/alive")).await?;
        open.handle.abort().await;
        open.over().await?;
        same("alive", &*hear(alive).await?, "")
    })
}

/// Lets the command inside go on, which waits for a word on the named pipe `go`.
fn go(home: &Home) -> Tried {
    fs::write(home.place.path("ws/go"), "go\n").map_err(said)
}

#[expect(clippy::disallowed_methods, reason = "starts and kills a real UI")]
pub(crate) fn cp08_killed_ui_takes_its_turn_along() -> Tried {
    use std::os::unix::process::CommandExt;
    let root = Root::new()?;
    let script = "echo up > ready; read -r word < go; echo \"$word\"";
    let home = Home::new(&root, [bash(script), done(), done()])?;
    for name in ["ready", "go"] {
        named_pipe(&home.place.path("ws").join(name))?;
    }
    // This UI starts the session process and the turn.
    let mut killed = Command::new(&home.config.program)
        .args([UI_PROCESS, &home.place.text(""), &home.place.text("ws")])
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(said)?;
    let mut id = String::new();
    let stdout = killed.stdout.take().ok_or("no stdout")?;
    BufReader::new(stdout).read_line(&mut id).map_err(said)?;
    let id = || Open::Existing(id.trim().to_owned());
    let mut stays = home.open(id())?;
    on_runtime(async {
        let ready = listen(home.place.path("ws/ready")).await?;
        same("ready", &*hear(ready).await?, "up\n")
    })?;
    // It may have come before the prompt.
    stays.until(|session| session.turn() != Turn::Idle)?;
    // The whole process group, as when a terminal is closed, and with no chance to say goodbye.
    let group = format!("-{}", killed.id());
    outside("/bin/kill", &["-KILL", "--", &group], &root.0)?;
    killed.wait().map_err(said)?;

    // One comes back before the turn is over, one after.
    let mut back = home.open(id())?;
    check(back.session.turn() != Turn::Idle, "the turn", &back.session)?;
    go(&home)?;
    stays.until_turn(Turn::Idle)?;
    back.until_turn(Turn::Idle)?;
    same("the command", &*output(&stays.session)?, "go")?;
    same("back during the turn", &back.session, &stays.session)?;
    let late = home.open(id())?;
    stays.until_like(&late)?;
    stays.end()
}

/// Another program holds the lock of the files, so the second prompt waits for longer than a UI may
/// leave a ping without an answer. This UI answers each.
pub(crate) fn cp08_ui_that_answers_is_cut_while_its_prompt_waits() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [done(), done()])?;
    home.silence(Duration::from_secs(1))?;
    home.recording(Duration::from_secs(3))?;
    let go_on = || piecrust_client::Command::Submit("go on".to_owned());
    let mut ui = home.open(home.new_session())?;
    ui.send(go_on())?;
    ui.until_turn(Turn::Running)?;
    ui.until_turn(Turn::Idle)?;
    let workspace = fs::canonicalize(home.place.path("ws")).map_err(said)?;
    let lock = home.places.policy(&workspace).join("points/points.lock");
    let lock = File::open(lock).map_err(said)?;
    lock.lock().map_err(said)?;
    ui.send(go_on())?;
    while ui.session.turn() == Turn::Idle {
        if let update @ (Update::Attached { .. } | Update::Returned(_)) = ui.next()? {
            return Err(format!("the UI was cut: {update:?}"));
        }
    }
    // The end waits for the lock too.
    drop(lock);
    ui.until_turn(Turn::Idle)?;
    ui.end()
}

/// A UI that is stopped with ^Z keeps its connection. Nobody watches the turn with it.
#[expect(clippy::disallowed_methods, reason = "starts and stops a real UI")]
pub(crate) fn cp08_stopped_ui_keeps_its_turn_running_or_starts_the_session_again() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [bash("exec 9<> alive; echo up > ready; sleep 1000")])?;
    for name in ["alive", "ready"] {
        named_pipe(&home.place.path("ws").join(name))?;
    }
    home.unattended(Duration::from_millis(50))?;
    home.silence(Duration::from_secs(1))?;
    let mut stopped = Command::new(&home.config.program)
        .args([UI_PROCESS, &home.place.text(""), &home.place.text("ws")])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(said)?;
    let mut said_by_it = BufReader::new(stopped.stdout.take().ok_or("no stdout")?);
    let mut id = String::new();
    said_by_it.read_line(&mut id).map_err(said)?;
    let id = id.trim();
    let alive = on_runtime(async {
        let ready = listen(home.place.path("ws/ready")).await?;
        same("ready", &*hear(ready).await?, "up\n")?;
        listen(home.place.path("ws/alive")).await
    })?;
    let kill = |name: &str| outside("/bin/kill", &[name, &stopped.id().to_string()], &root.0);
    kill("-STOP")?;
    same("alive", &*on_runtime(hear(alive))?, "")?;
    let mut ui = home.open(Open::Existing(id.to_owned()))?;
    let told = words(&ui.session).join("\n");
    check(
        told.contains("PieCrust: 화면 없이"),
        "the user is told",
        told,
    )?;

    // While it is stopped, the user ends the session elsewhere. It says so when it runs again.
    ui.end()?;
    home.wait_for_the_end(id)?;
    kill("-CONT")?;
    let mut last = String::new();
    said_by_it.read_line(&mut last).map_err(said)?;
    same("what it says", &*last, "ended\n")?;
    let ended = stopped.wait().map_err(said)?;
    check(ended.success(), "the UI", ended)
}

pub(crate) fn cp08_session_outlives_its_last_ui() -> Tried {
    let root = Root::new()?;
    // What is started in the background holds the pipe for longer than the turn.
    let background = "(exec 9<> alive; echo up > ready; exec sleep 1000) > /dev/null 2>&1 &";
    let waits = "echo up > ready; read -r word < go; echo \"$word\"";
    let home = Home::new(&root, [bash(background), done(), bash(waits), done()])?;
    for name in ["alive", "ready", "go"] {
        named_pipe(&home.place.path("ws").join(name))?;
    }
    let ready = || {
        on_runtime(async {
            let ready = listen(home.place.path("ws/ready")).await?;
            same("ready", &*hear(ready).await?, "up\n")
        })
    };
    let id = SessionId::new(8);
    let nothing_is_left = |mut process: Child| {
        let ended = process.wait().map_err(said)?;
        check(ended.success(), "the session process", ended)?;
        let left = entries(home.places.running())?;
        same("directory, socket and token", left, vec![])
    };

    // It leaves an idle session.
    let process = home.serve(&id, true)?;
    let mut ui = home.open(Open::Existing(id.to_string()))?;
    ui.submit("go on")?;
    ready()?;
    ui.until_turn(Turn::Idle)?;
    let alive = on_runtime(listen(home.place.path("ws/alive")))?;
    drop(ui);
    nothing_is_left(process)?;
    same("alive", &*on_runtime(hear(alive))?, "")?;

    // It leaves in the middle of a turn, which goes on to its end.
    let process = home.serve(&id, false)?;
    let mut ui = home.open(Open::Existing(id.to_string()))?;
    ui.submit("and on")?;
    ready()?;
    drop(ui);
    go(&home)?;
    nothing_is_left(process)?;
    let mut ui = home.open(Open::Existing(id.to_string()))?;
    let said = words(&ui.session);
    same(
        "the conversation",
        said.iter().map(String::as_str).collect(),
        vec![
            &*format!("PieCrust: {NO_GIT}"),
            "> go on",
            "done",
            "> and on",
            "done",
        ],
    )?;
    ui.end()
}

/// The UI that aborts shows another session at once and never sees whether it worked.
pub(crate) fn cp08_abort_is_lost_when_the_ui_opens_another_session() -> Tried {
    let root = Root::new()?;
    let forever = bash("echo up > ready; exec sleep 1000");
    // Which of two things the link does first is chance.
    let rounds = 6;
    let home = Home::new(&root, vec![forever; rounds])?;
    named_pipe(&home.place.path("ws/ready"))?;
    let mut ui = home.open(home.new_session())?;
    for _ in 0..rounds {
        ui.submit("go on")?;
        on_runtime(async {
            let ready = listen(home.place.path("ws/ready")).await?;
            same("ready", &*hear(ready).await?, "up\n")
        })?;
        let left = ui.id.clone();
        let mut other = home.open(Open::Existing(left.clone()))?;
        ui.send(piecrust_client::Command::Abort(ui.session.run()))?;
        ui.send(piecrust_client::Command::Open(home.new_session()))?;
        other.until_turn(Turn::Idle)?;
        while ui.id == left {
            ui.next()?;
        }
    }
    ui.end()
}

pub(crate) fn cp08_turn_without_any_ui_never_ends() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [bash("exec 9<> alive; echo up > ready; sleep 1000")])?;
    for name in ["alive", "ready"] {
        named_pipe(&home.place.path("ws").join(name))?;
    }
    home.unattended(Duration::from_millis(50))?;
    let id = SessionId::new(8);
    let mut process = home.serve(&id, true)?;
    let mut ui = home.open(Open::Existing(id.to_string()))?;
    ui.submit("go on")?;
    let alive = on_runtime(async {
        let ready = listen(home.place.path("ws/ready")).await?;
        same("ready", &*hear(ready).await?, "up\n")?;
        listen(home.place.path("ws/alive")).await
    })?;
    drop(ui);
    let ended = process.wait().map_err(said)?;
    check(ended.success(), "the session process", ended)?;
    same("alive", &*on_runtime(hear(alive))?, "")?;
    let mut ui = home.open(Open::Existing(id.to_string()))?;
    let told = words(&ui.session).join("\n");
    check(
        told.contains("PieCrust: 화면 없이"),
        "what the user is told",
        told,
    )?;
    ui.end()
}

/// The name of this program for a probe to which the system does not show its processes.
#[cfg(target_os = "macos")]
const WITHOUT_PROCESSES: &str = "without-processes";

/// Whether this is the probe under that name. Then it has asked for a file that is not there in
/// place of the processes, as this program again, and this returns only if that failed.
#[cfg(target_os = "macos")]
#[expect(clippy::disallowed_methods, reason = "runs this test program again")]
pub(crate) fn sees_no_processes(arguments: &[String]) -> bool {
    use std::os::unix::process::CommandExt;
    let own = std::env::args_os().next().unwrap_or_default();
    let probes = "process-table=processes:";
    if !Path::new(&own).ends_with(WITHOUT_PROCESSES) || !arguments.iter().any(|one| one == probes) {
        return false;
    }
    let other = |one: &String| one.replace(probes, "process-table=open:/nowhere");
    drop(Command::new(own).args(arguments.iter().map(other)).exec());
    true
}

/// The sandbox ends everything without the system's table of processes too, but slowly.
#[cfg(target_os = "macos")]
pub(crate) fn cp08_slow_end_is_not_told_or_told_at_every_start() -> Tried {
    let root = Root::new()?;
    let mut home = Home::new(&root, [done(), done(), done()])?;
    let told = |session: &Session| {
        let lines = announced(session);
        let of_it = lines.iter().filter(|line| line.contains("프로세스 목록"));
        of_it.count()
    };
    let mut usual = home.open(home.new_session())?;
    usual.turn()?;
    same("where they are shown", told(&usual.session), 0)?;
    usual.end()?;

    let program = root.0.join(WITHOUT_PROCESSES);
    fs::copy(&home.config.program, &program).map_err(said)?;
    home.config.program = program;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    same("at the first start", told(&ui.session), 1)?;
    ui.end()?;
    home.wait_for_the_end(&ui.id)?;
    let mut again = home.open(Open::Existing(ui.id.clone()))?;
    again.turn()?;
    same("at the next start", told(&again.session), 1)?;
    again.end()
}
