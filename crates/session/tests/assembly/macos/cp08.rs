//! CP-08 for a whole session: what an abort, an end and a killed session process stop.
//!
//! No test waits for time. Every process inside holds one end of the named pipe `alive`; a
//! read from outside ends when the last of them is gone.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use piecrust_boundary::Ended;
use piecrust_core::{Item, Session, Turn};

use super::fixture::{
    NO_GIT, Place, REACH, Root, Tried, ask, bash, check, done, entries, hear, listen, named_pipe,
    on_runtime, said, same,
};

/// The first argument of the process that plays the session process below.
pub(crate) const SESSION_PROCESS: &str = "be-the-session-process";

/// From `<sys/fcntl.h>`.
const O_NONBLOCK: i32 = 0x4;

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

/// What PieCrust itself tells the user.
fn announced(session: &Session) -> Vec<&str> {
    let items = session.transcript().iter();
    items
        .filter_map(|(_, item)| match item {
            Item::Announcement(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// The other half of the test below: this process runs a turn and is then killed.
pub(crate) fn be_the_session_process(root: &Path) -> Tried {
    let root = Root(root.to_owned());
    let place = Place::new(&root, "a", [bash(DESCENDANTS)])?;
    on_runtime(async {
        let open = place.open().await?;
        open.turn().await?;
        Err("the session process was not killed".to_owned())
    })
}

/// The program starts itself a second time to have a real session process to kill.
#[expect(
    clippy::disallowed_methods,
    reason = "starts and kills a real session process"
)]
pub(crate) fn cp08_descendant_outlives_a_killed_turn() -> Tried {
    let root = Root::new()?;
    pipes(&root, &["alive", "ready"])?;
    let mut session = Command::new(std::env::current_exe().map_err(said)?)
        .arg(SESSION_PROCESS)
        .arg(&root.0)
        .stdin(Stdio::null())
        .spawn()
        .map_err(said)?;
    on_runtime(async {
        let alive = up(&root).await?;
        session.kill().map_err(said)?; // SIGKILL
        session.wait().map_err(said)?;
        same("alive", &*hear(alive).await?, "")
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
        let (session, token) = (open.handle.session(), open.token.clone());
        open.submit("go on").await?;
        // Nobody asked for the end: the session noticed it.
        same("ended", open.over().await?, Ended::SurvivorsPossible)?;
        let told = announced(&session.borrow()).join("\n");
        check(
            told.contains("Something may still run"),
            "what the user is told",
            &told,
        )?;
        same("session directories", entries(&place.path("r"))?, vec![])?;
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
        echo '{"type":"response","command":"prompt","success":true,"data":{"disposition":"started"}}'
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
        let held = OpenOptions::new()
            .read(true)
            .custom_flags(O_NONBLOCK)
            .open(place.path("ws/earlier"))
            .and_then(|mut pipe| pipe.read(&mut [0]));
        same(
            "a read from the pipe of the server",
            held.map_err(|error| error.kind()),
            Err(io::ErrorKind::WouldBlock),
        )?;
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
        let session = open.until(Turn::Ended).await?;
        let told = announced(&session).join("\n");
        check(
            told.contains("watches the sandbox"),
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
            vec![
                NO_GIT,
                "pi did not stop in time, so PieCrust ended the session.",
            ],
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

/// A harness of the test's own in place of node, as hostile as the test needs.
pub(crate) fn harness(root: &Root, script: &str) -> Tried<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let node = root.0.join("node");
    fs::create_dir_all(node.join("bin")).map_err(said)?;
    fs::write(node.join("bin/node"), format!("#!/bin/sh\n{script}\n")).map_err(said)?;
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
        echo '{"type":"response","command":"prompt","success":true,"data":{"disposition":"started"}}'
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
