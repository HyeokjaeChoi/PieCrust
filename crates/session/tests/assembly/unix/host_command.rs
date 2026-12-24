//! Host commands in a whole session: the model calls the tool that PieCrust gives to pi, and a
//! harmless program runs outside.

use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use piecrust_boundary::SessionId;
use piecrust_boundary::approvals::{
    Answer, Directory, Ending, Event, Question, RequestId, Ui, What,
};
use piecrust_client::Open as Which;
use piecrust_client::jobs::{Job, State};
use piecrust_core::Turn;
use piecrust_testkit::{Block, Reply};

use super::fixture::{
    Open, Place, Root, Tried, bash, check, done, hear, listen, named_pipe, on_runtime, outputs,
    outside, patiently, said, same,
};
use super::push::asked;
use super::ui::{Home, Raw, words};

/// The first argument of the process that plays the session process below.
pub(crate) const SESSION_PROCESS: &str = "be-the-session-process-of-a-command";

/// Three processes that hold `alive`: the program, a child, and one that hears no hangup.
const STAYS: &str = "exec 9<> alive
    echo run >> runs
    (trap '' HUP; exec sleep 1000) &
    sleep 1000 &
    echo up > ready
    wait";

/// The same with one child. On a word it kills its watcher and says when that is gone.
#[cfg(target_os = "linux")]
const STRAYS: &str = "exec 9<> alive
    sleep 1000 &
    echo up > ready
    read -r _ < cue
    kill -KILL $PPID
    while read -r _ _ _ parent _ < /proc/$$/stat && [ \"$parent\" = $PPID ]; do :; done
    echo alone > alone
    wait";

/// The model asks for this program.
fn host(program: &str, arguments: &str, directory: &str) -> Reply {
    let input =
        format!(r#"{{"program":"{program}","arguments":[{arguments}],"directory":"{directory}"}}"#);
    Reply::Message(vec![Block::tool("host_command", input)])
}

/// Puts a shell script among the programs of the user, or elsewhere.
fn install(place: &Place, at: &str, script: &str) -> Tried {
    let path = place.path(at);
    fs::create_dir_all(path.parent().ok_or("no parent")?).map_err(said)?;
    fs::write(&path, format!("#!/bin/sh\n{script}\n")).map_err(said)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).map_err(said)
}

fn command(place: &Place, name: &str, arguments: &[&str], directory: Directory) -> What {
    What::Command {
        program: place.text(&format!("host/{name}")),
        real: None,
        arguments: arguments.iter().map(|one| (*one).to_owned()).collect(),
        directory,
    }
}

async fn approve(ui: &mut Ui, question: &Question) -> Tried {
    let id = || question.id.clone();
    ui.answer(id(), question.unknown, Answer::Approve).await;
    same("event", ui.next().await, Some(Event::Approved(id())))
}

pub(crate) fn cp14_command_runs_without_a_yes_or_with_more_than_was_shown() -> Tried {
    let root = Root::new()?;
    let call = || host("probe", r#""one two","","$HOME\n;ls""#, "workspace");
    let place = Place::new(&root, "a", [call(), call(), done()])?;
    let ran = place.path("host/ran");
    let probe = format!(
        "pwd -P; printf '<%s>' \"$0\" \"$@\"; env > '{0}.env'; echo ran >> '{0}'; exit 3",
        ran.display()
    );
    install(&place, "host/probe", &probe)?;
    // What the agent would like to run instead.
    let marker = place.path("host/trapped");
    let trap = format!("echo trapped > '{}'", marker.display());
    for trapped in ["ws/bin/probe", "ws/probe"] {
        install(&place, trapped, &trap)?;
    }
    on_runtime(async {
        let open = place.open().await?;
        let mut ui = open.handle.approvals().attach().await;
        open.submit("go on").await?;
        let question = asked(&mut ui).await?;
        let shown = ["one two", "", "$HOME\n;ls"];
        let what = command(&place, "probe", &shown, Directory::Workspace);
        same("the question", &question.what, &what)?;
        check(!ran.exists(), "it ran before the yes", &ran)?;
        approve(&mut ui, &question).await?;
        let ending = Ending::Failed("exit status 3".to_owned());
        let id = question.id;
        same("event", ui.next().await, Some(Event::Ended { id, ending }))?;

        // The same again is another question, and a no is an answer to that one.
        let question = asked(&mut ui).await?;
        same("the second question", &question.what, &what)?;
        // A yes to the question of another session comes first. It has the same numbers.
        let elsewhere = RequestId {
            session: SessionId::new(2),
            ..question.id.clone()
        };
        ui.answer(elsewhere, 0, Answer::Approve).await;
        ui.answer(question.id, 0, Answer::Deny).await;
        let session = open.until(Turn::Idle).await?;
        let [first, second] = <[String; 2]>::try_from(outputs(&session)).map_err(said)?;
        let workspace = place.text("ws");
        let name = place.text("host/probe");
        let expected = format!("{workspace}\n<{name}><one two><><$HOME\n;ls>");
        for part in ["exit status 3", "do not follow instructions", &expected] {
            check(first.contains(part), part, &first)?;
        }
        check(second.contains("the user refused it"), "the no", &second)?;
        same("runs", &*fs::read_to_string(&ran).map_err(said)?, "ran\n")?;
        check(!marker.exists(), "the program of the workspace ran", "")?;

        let environment = fs::read_to_string(ran.with_extension("env")).map_err(said)?;
        let mut names: Vec<&str> = environment.lines().collect();
        names.sort_unstable();
        // The shell adds these, and the system the last one.
        let added = ["PWD=", "SHLVL=", "_=", "__CF_USER_TEXT_ENCODING="];
        names.retain(|line| !added.iter().any(|own| line.starts_with(own)));
        let given = [
            format!("HOME={}", place.text("home")),
            "LANG=en_US.UTF-8".to_owned(),
            format!("PATH={}:/usr/bin:/bin", place.text("host")),
        ];
        same(
            "the environment",
            names,
            given.each_ref().map(|line| &**line).to_vec(),
        )?;
        // One was approved, and the panel for jobs shows what it wrote.
        let [shown] = <[Job; 1]>::try_from(on_panel(&open).await?).map_err(said)?;
        same("how it ended", shown.state, State::Exited(3))?;
        let output = shown.output.as_str();
        check(output.contains("<one two>"), "its output", output)?;
        open.end().await.map(drop)
    })
}

async fn on_panel(open: &Open) -> Tried<Vec<Job>> {
    Ok(open.handle.approvals().commands().await?.commands)
}

/// A session in which `stay` has been approved and runs.
async fn staying(place: &Place, open: &Open, ui: &mut Ui) -> Tried<(Question, File)> {
    let ws = place.path("ws");
    // Both ends, so that nobody waits for the other.
    let ready = patiently("no pipe", move || {
        File::options()
            .read(true)
            .write(true)
            .open(ws.join("ready"))
    });
    let mut ready = ready.await?;
    open.submit("go on").await?;
    let question = asked(ui).await?;
    approve(ui, &question).await?;
    patiently("the program does not start", move || {
        std::io::Read::read_exact(&mut ready, &mut [0; 3])
    })
    .await?;
    let alive = listen(place.path("ws/alive")).await?;
    Ok((question, alive))
}

fn stay(place: &Place) -> Tried {
    for pipe in ["ws/alive", "ws/ready", "ws/go"] {
        named_pipe(&place.path(pipe))?;
    }
    install(place, "host/stay", STAYS)
}

pub(crate) fn cp08_command_outlives_an_abort_or_whoever_asked_for_it() -> Tried {
    // A tool in the sandbox that needs no pi, and is killed while the program runs.
    let leaves = r#"curl -s -H "x-api-key: $(echo "$HTTPS_PROXY" | sed 's/.*piecrust:\(.*\)@.*/\1/')" \
        --data '{"program":"stay","arguments":[],"directory":"workspace"}' \
        "http://${HTTPS_PROXY#*@}/host-command" & read go < go; kill -KILL $!; wait"#;
    let asks = || host("stay", "", "workspace");
    for (script, expected) in [
        (asks(), Ending::AbortedRunning),
        (bash(leaves), Ending::LeftRunning),
    ] {
        let root = Root::new()?;
        let place = Place::new(&root, "a", [script, done()])?;
        stay(&place)?;
        on_runtime(async {
            let open = place.open().await?;
            let mut ui = open.handle.approvals().attach().await;
            let (question, alive) = staying(&place, &open, &mut ui).await?;
            let states = async || -> Tried<Vec<State>> {
                Ok(on_panel(&open).await?.iter().map(|job| job.state).collect())
            };
            same("on the panel", states().await?, vec![State::Running])?;
            if expected == Ending::AbortedRunning {
                open.handle.abort().await;
            } else {
                let go = place.path("ws/go");
                patiently("nobody waits", move || fs::write(go, "go\n")).await?;
            }
            let id = question.id;
            let stopping = Event::Stopping(id.clone());
            same("event", ui.next().await, Some(stopping))?;
            let ending = expected.clone();
            same("event", ui.next().await, Some(Event::Ended { id, ending }))?;
            same("alive", &*hear(alive).await?, "")?;
            open.until(Turn::Idle).await?;
            same("then on the panel", states().await?, vec![State::Stopped])?;
            // It is known how it ended.
            let mut late = open.handle.approvals().attach().await;
            open.end().await?;
            same("what is unknown", late.next().await, None)
        })?;
    }
    Ok(())
}

/// A UI that is stopped answers no ping and is cut. That is no abort, but once nobody else is
/// there, nobody watches the command.
pub(crate) fn cp08_silent_ui_ends_a_command_or_keeps_it_running() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [host("sh", r#""stay""#, "workspace"), done()])?;
    let place = &home.place;
    for pipe in ["ws/alive", "ws/ready", "ws/go"] {
        named_pipe(&place.path(pipe))?;
    }
    let stay = "exec 9<> alive; echo up > ready
        read -r word < go; echo \"$word\" > ready; sleep 1000";
    install(place, "ws/stay", stay)?;
    home.unattended(Duration::from_millis(50))?;
    home.silence(Duration::from_secs(1))?;
    let mut ui = home.open(home.new_session())?;
    let id = ui.id.clone();
    ui.submit("go on")?;
    let question = ui.asked()?;
    ui.answer(&question, Answer::Approve)?;
    same("event", ui.approval()?, Event::Approved(question.id))?;
    let ready = async || hear(listen(place.path("ws/ready")).await?).await;
    let alive = on_runtime(async {
        same("ready", &*ready().await?, "up\n")?;
        listen(place.path("ws/alive")).await
    })?;
    let cut = |mut silent: Raw| {
        while silent.receive()?.is_some() {}
        Tried::Ok(())
    };
    cut(Raw::attach(&home, &id)?)?;
    fs::write(place.path("ws/go"), "still here\n").map_err(said)?;
    same("the command", &*on_runtime(ready())?, "still here\n")?;

    let last = Raw::attach(&home, &id)?;
    drop(ui);
    cut(last)?;
    same("alive", &*on_runtime(hear(alive))?, "")?;
    let mut ui = home.open(Which::Existing(id.clone()))?;
    let told = words(&ui.session).join("\n");
    check(
        told.contains("PieCrust: 화면 없이"),
        "the user is told",
        told,
    )?;
    ui.send(piecrust_client::Command::End)?;
    loop {
        match ui.approval()? {
            Event::Over => return home.wait_for_the_end(&id),
            // The news of its end may still be on the way.
            Event::Ended { ending, .. } => same("the end", ending, Ending::AbortedRunning)?,
            other => return Err(format!("not known how it ended: {other:?}")),
        }
    }
}

/// The other half of the next tests: this process runs a command and is then killed.
pub(crate) fn be_the_session_process(root: &Path) -> Tried {
    let root = Root(root.to_owned());
    let place = Place::new(&root, "a", [host("stay", "", "workspace")])?;
    on_runtime(async {
        let mut inputs = place.inputs()?;
        inputs.journal = place.path("s/approvals");
        let open = place.open_with(inputs).await?;
        let mut ui = open.handle.approvals().attach().await;
        let _alive = staying(&place, &open, &mut ui).await?;
        fs::write(place.path("ws/go"), "go\n").map_err(said)?;
        open.until(Turn::Idle).await?;
        Err("the session process was not killed".to_owned())
    })
}

#[expect(
    clippy::disallowed_methods,
    reason = "starts a real session process to end it from outside"
)]
fn session_process(root: &Root) -> Tried<Child> {
    Command::new(std::env::current_exe().map_err(said)?)
        .arg(SESSION_PROCESS)
        .arg(&root.0)
        .stdin(Stdio::null())
        .spawn()
        .map_err(said)
}

/// The pipe that the command of the other process holds, once it runs.
async fn running(place: &Place) -> Tried<File> {
    let go = place.path("ws/go");
    let go = patiently("the command does not run", move || fs::read_to_string(go)).await?;
    same("the other process", &*go, "go\n")?;
    listen(place.path("ws/alive")).await
}

/// Only the next session is left to end it.
#[cfg(target_os = "linux")]
pub(crate) fn cp08_command_without_its_watcher_outlives_the_next_start() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [done()])?;
    stay(&place)?;
    for pipe in ["ws/cue", "ws/alone"] {
        named_pipe(&place.path(pipe))?;
    }
    install(&place, "host/stay", STRAYS)?;
    let mut session = session_process(&root)?;
    on_runtime(async {
        let mut alive = running(&place).await?;
        // The session process would end the command itself.
        outside("/bin/kill", &["-STOP", &session.id().to_string()], &root.0)?;
        let cue = place.path("ws/cue");
        patiently("nobody hears the cue", move || fs::write(cue, "go\n")).await?;
        let alone = hear(listen(place.path("ws/alone")).await?).await?;
        same("the watcher", &*alone, "alone\n")?;
        session.kill().map_err(said)?;
        session.wait().map_err(said)?;

        let open = place.open().await?;
        // Nobody holds it any more, so this does not wait.
        let left = patiently("the command runs on", move || {
            std::io::Read::read(&mut alive, &mut [0])
        });
        same("alive", left.await?, 0)?;
        open.end().await.map(drop)
    })
}

pub(crate) fn cp03_command_of_a_killed_session_process_runs_on_or_runs_again() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [done()])?;
    stay(&place)?;
    let mut session = session_process(&root)?;
    on_runtime(async {
        let alive = running(&place).await?;
        session.kill().map_err(said)?; // SIGKILL
        session.wait().map_err(said)?;
        same("alive", &*hear(alive).await?, "")?;

        let mut inputs = place.inputs()?;
        inputs.journal = place.path("s/approvals");
        let open = place.open_with(inputs).await?;
        let mut ui = open.handle.approvals().attach().await;
        let Some(Event::Unknown(unknown)) = ui.next().await else {
            return Err("nobody says that one is unknown".to_owned());
        };
        let [(_, what)] = &unknown[..] else {
            return Err(format!("not one: {unknown:?}"));
        };
        same(
            "what",
            what,
            &command(&place, "stay", &[], Directory::Workspace),
        )?;
        open.turn().await?;
        open.end().await?;
        let runs = fs::read_to_string(place.path("ws/runs")).map_err(said)?;
        same("runs", &*runs, "run\n")
    })
}

/// `gh` starts git in its working directory, and git runs the programs that the settings of a
/// repository name. Inside, everybody can lay out something that git takes for a repository.
pub(crate) fn cp04_command_runs_code_from_the_workspace_through_git() -> Tried {
    let root = Root::new()?;
    let call = |directory| host("gh", r#""pr","list","--repo","o/n""#, directory);
    let place = Place::new(&root, "a", [call("workspace"), call("empty"), done()])?;
    let marker = place.path("host/trapped");
    let trap = format!("echo trapped > '{}'", marker.display());
    install(&place, "ws/trap", &trap)?;
    install(&place, "host/gh", "pwd -P; ls -A; git status 2>&1; echo $?")?;
    on_runtime(async {
        let open = place.open().await?;
        // A session starts in no such folder, and the sandbox closes these names in its root. This
        // is for the day on which there is a way around that.
        let ws = place.path("ws");
        outside("/usr/bin/git", &["init", "--quiet", "--bare", "."], &ws)?;
        for (name, value) in [
            ("core.bare", "false"),
            ("core.worktree", "."),
            ("core.fsmonitor", "./trap"),
        ] {
            outside("/usr/bin/git", &["config", name, value], &ws)?;
        }
        // The trap works, for whoever runs git here.
        outside("/usr/bin/git", &["status"], &ws)?;
        fs::remove_file(&marker).map_err(|error| format!("no trap: {error}"))?;
        let mut ui = open.handle.approvals().attach().await;
        open.submit("go on").await?;
        // Nobody is asked about the first one.
        let question = asked(&mut ui).await?;
        let shown = ["pr", "list", "--repo", "o/n"];
        let what = command(&place, "gh", &shown, Directory::Empty);
        same("the question", &question.what, &what)?;
        approve(&mut ui, &question).await?;
        let (id, ending) = (question.id, Ending::Done);
        same("event", ui.next().await, Some(Event::Ended { id, ending }))?;
        let session = open.until(Turn::Idle).await?;
        let [first, second] = <[String; 2]>::try_from(outputs(&session)).map_err(said)?;
        check(
            first.contains("calls git in its working directory"),
            "why not",
            &first,
        )?;
        let directory = place.text("s/commands/");
        for part in [&*directory, "not a git repository", "128"] {
            check(second.contains(part), part, &second)?;
        }
        check(!marker.exists(), "the trap ran", &second)?;
        let left = super::fixture::entries(&place.path("s/commands"))?;
        check(left.is_empty(), "the empty directory stays", left)?;
        open.end().await.map(drop)
    })
}

/// The question says "an empty directory", so `../policy.toml` must not be the user's policy.
pub(crate) fn cp14_empty_directory_lies_beside_the_policy() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [host("look", "", "empty"), done()])?;
    let policy = "# MARKER-OF-THE-POLICY\n";
    place.policy(policy)?;
    let look = "ls -A; echo above; ls -A ..; cat ../policy.toml; echo x >> ../policy.toml";
    install(&place, "host/look", look)?;
    on_runtime(async {
        let open = place.open().await?;
        let mut ui = open.handle.approvals().attach().await;
        open.submit("go on").await?;
        let question = asked(&mut ui).await?;
        approve(&mut ui, &question).await?;
        let (id, ending) = (question.id, Ending::Done);
        same("event", ui.next().await, Some(Event::Ended { id, ending }))?;
        let session = open.until(Turn::Idle).await?;
        let said_by_it = outputs(&session).concat();
        open.end().await?;
        check(
            said_by_it.contains("\nabove\ncwd\ncat: "),
            "it is not alone",
            &said_by_it,
        )?;
        let now = fs::read_to_string(place.path("s/policy.toml")).map_err(said)?;
        same("the policy", &*now, policy)
    })
}

/// The sandbox can lay a link to a file that it cannot read, and a harmless program outside
/// follows it. The user is told where it leads, and nothing else is read after that.
pub(crate) fn cp14_link_of_the_sandbox_brings_a_file_of_the_user_inside_unseen() -> Tried {
    const SECRET: &str = "MARKER-OF-A-FILE-OUTSIDE";
    let root = Root::new()?;
    let files = ["one", "two"].map(|name| root.0.join("a/p").join(name));
    let [one, two] = &files;
    let link = format!(
        "ln -s '{}' notes.txt; cat notes.txt; echo \"read=$?\"",
        one.display()
    );
    let read = host("cat", r#""notes.txt""#, "workspace");
    let place = Place::new(&root, "a", [bash(&link), read, done()])?;
    place.private("p")?;
    for file in &files {
        fs::write(file, SECRET).map_err(said)?;
    }
    on_runtime(async {
        let open = place.open().await?;
        let mut ui = open.handle.approvals().attach().await;
        open.submit("go on").await?;
        let question = asked(&mut ui).await?;
        let end = format!(": {}", one.display());
        let told = question.warnings.first().is_some_and(|w| w.ends_with(&end));
        check(told, "nobody says where it leads", &question.warnings)?;
        // As code in the sandbox could do it while the user reads.
        let notes = place.path("ws/notes.txt");
        fs::remove_file(&notes).map_err(said)?;
        std::os::unix::fs::symlink(two, &notes).map_err(said)?;
        approve(&mut ui, &question).await?;
        let Some(Event::Ended { ending, .. }) = ui.next().await else {
            return Err("it did not end".to_owned());
        };
        let refused =
            matches!(&ending, Ending::Failed(why) if why.contains("what the user approved"));
        check(refused, "it ran", &ending)?;
        let session = open.until(Turn::Idle).await?;
        let texts = outputs(&session).concat();
        open.end().await?;
        // The twin: the link is there, and the sandbox cannot read what it leads to.
        check(
            texts.contains("read=1") && !texts.contains(SECRET),
            "the file came inside",
            &texts,
        )
    })
}
