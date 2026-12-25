//! Explorers of the agent in a whole session: real pi with our extension starts a second pi in the
//! sandbox, which asks the same fake model.
//!
//! A tool of an explorer that runs is its read of a named pipe that nobody writes to: it waits in
//! opening it. A probe for a reader lets it go on, so the test looks only after the end, and then
//! keeps a writing end: whoever is left goes on to read, and stays a reader.

use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use piecrust_client::Command;
use piecrust_client::jobs::{self, Explorers, State};
use piecrust_core::{Item, Session, Turn};
use piecrust_protocol::SessionId;
use piecrust_testkit::{Block, Reply};

use super::cp08::O_NONBLOCK;
use super::fixture::{
    PATIENCE, Place, Root, Tried, bash, check, done, named_pipe, on_runtime, outputs, processes,
    random, said, same, until_free,
};
use super::ui::{Home, Ui};

/// What an explorer's system prompt says of itself.
const EXPLORER: &str = "You are an explorer";

fn explore(tasks: &[&str]) -> Reply {
    let tasks: Vec<String> = tasks
        .iter()
        .map(|task| format!(r#"{{"task":"{task}"}}"#))
        .collect();
    let input = format!(r#"{{"tasks":[{}]}}"#, tasks.join(","));
    Reply::Message(vec![Block::tool("explore", input)])
}

/// The explorer reads this file of the workspace.
fn reads(path: &str) -> Reply {
    Reply::Message(vec![Block::tool("read", format!(r#"{{"path":"{path}"}}"#))])
}

fn found(words: &'static str) -> Reply {
    Reply::Message(vec![Block::Text(words)])
}

fn states(session: &Session) -> Vec<(u32, State)> {
    let explorers = Explorers::read(session).unwrap_or_default();
    let each = explorers.each.iter();
    each.map(|(id, one)| (*id, one.job.state)).collect()
}

/// How many explorers say that they read a file.
fn reading(session: &Session) -> usize {
    let explorers = Explorers::read(session).unwrap_or_default();
    let each = explorers.each.iter();
    each.filter(|(_, one)| one.job.runs() && one.job.output.as_str().starts_with("read "))
        .count()
}

/// Returns once so many explorers have a tool that runs.
#[expect(
    clippy::disallowed_methods,
    reason = "nothing says that a pipe is being opened"
)]
fn waiting(ui: &mut Ui, explorers: usize) -> Tried {
    ui.until(|session| reading(session) == explorers)?;
    // From the word that it reads to the opening of the pipe.
    thread::sleep(Duration::from_millis(500));
    Ok(())
}

/// Until no process is left that was given the task with this mark, and then none reads the pipe.
/// The first is our watcher. Pi gives itself another name, so only the second sees it.
#[expect(
    clippy::disallowed_methods,
    reason = "nothing says when a process leaves"
)]
fn gone(pipe: PathBuf, mark: &str) -> Tried {
    let start = Instant::now();
    let end = start + PATIENCE;
    while processes()?.contains(mark) {
        check(
            Instant::now() < end,
            "a process of the explorer is left",
            mark,
        )?;
        thread::sleep(Duration::from_millis(20));
    }
    // Without it a reader that is left would hear the end of the pipe and leave it.
    // One is enough, and more would use up what a process may open.
    let mut kept = None;
    let mut busy = 0;
    let what = format!("something inside still reads {}", pipe.display());
    let free = until_free(end, &what, || {
        let opened = OpenOptions::new()
            .write(true)
            .custom_flags(O_NONBLOCK)
            .open(&pipe);
        match opened {
            Ok(writer) => {
                kept.get_or_insert(writer);
                // The first look wakes a reader that waits in open(); it has the pipe at the next.
                busy += 1;
                if busy % 25 == 2 {
                    let at = start.elapsed().as_millis();
                    let who = holders(&pipe);
                    writeln!(std::io::stderr(), "PIPE_BUSY_MS {at} {who}").map_err(said)?;
                }
                Ok(false)
            }
            // ENXIO: a pipe without a reader.
            Err(error) if error.raw_os_error() == Some(6) => Ok(true),
            Err(error) => Err(said(error)),
        }
    });
    let took = start.elapsed().as_millis();
    if free.is_err() {
        writeln!(std::io::stderr(), "PIPE_HELD {}", holders(&pipe)).map_err(said)?;
    }
    writeln!(std::io::stderr(), "PIPE_FREE_MS {took} {}", pipe.display()).map_err(said)?;
    free
}

/// THROWAWAY: the other processes that have this pipe open, from /proc.
fn holders(pipe: &Path) -> String {
    let Ok(of) = std::fs::metadata(pipe) else {
        return String::new();
    };
    let own = std::process::id().to_string();
    let mut found = Vec::new();
    for process in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let pid = process.file_name().to_string_lossy().into_owned();
        let directory = process.path();
        let open = std::fs::read_dir(directory.join("fd"));
        let holds = open
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|one| std::fs::metadata(one.path()).ok())
            .any(|at| at.dev() == of.dev() && at.ino() == of.ino());
        if pid == own || !holds {
            continue;
        }
        let read = |name: &str| std::fs::read_to_string(directory.join(name)).unwrap_or_default();
        // "pid (name) state parent ...", and the name may hold spaces.
        let stat = read("stat");
        let mut after = stat
            .rsplit_once(')')
            .map_or("", |(_, rest)| rest)
            .split_whitespace();
        let (state, parent) = (after.next(), after.next());
        found.push(format!(
            "pid {pid} parent {parent:?} state {state:?} wchan {} name {} command {}",
            read("wchan"),
            read("comm").trim(),
            read("cmdline").replace('\0', " "),
        ));
    }
    found.join(" | ")
}

fn pipes(place: &Place, names: &[&str]) -> Tried {
    let make = |name: &&str| named_pipe(&place.path("ws").join(name));
    names.iter().try_for_each(make)
}

/// What the explorers asked the model, and what it was asked by the agent itself.
fn requests(place: &Place) -> (Vec<String>, Vec<String>) {
    let all = place.model.requests().into_iter();
    all.map(|request| request.body.to_string())
        .partition(|body| body.contains(EXPLORER))
}

/// Depth one, no tool that changes or asks, and nothing fetched for a tool that is not there.
pub(crate) fn cp19_explorer_gets_a_tool_that_changes_a_file_or_asks() -> Tried {
    let root = Root::new()?;
    let script = [
        bash("command -v rg fd fdfind; true"),
        explore(&["find it"]),
        found("it is in src/lib.rs"),
        done(),
    ];
    let place = Place::new(&root, "a", script)?;
    on_runtime(async {
        let open = place.open().await?;
        let session = open.turn().await?;
        let outputs = outputs(&session);
        let [there, explored] = &outputs[..] else {
            return Err(format!("not two tools: {outputs:#?}"));
        };
        check(
            explored.contains("it is in src/lib.rs"),
            "the answer",
            explored,
        )?;
        let (explorer, _) = requests(&place);
        let [asked] = &explorer[..] else {
            return Err(format!("not one explorer's request: {explorer:#?}"));
        };
        // What the sandbox itself finds on its PATH.
        let has = |name: &str| {
            there
                .lines()
                .any(|line| line.ends_with(&format!("/{name}")))
        };
        let mut expected = vec!["read", "ls"];
        expected.extend(has("rg").then_some("grep"));
        expected.extend((has("fd") || has("fdfind")).then_some("find"));
        let asked: serde_json::Value = serde_json::from_str(asked).map_err(said)?;
        let tools = asked.get("tools").and_then(|tools| tools.as_array());
        let mut tools: Vec<&str> = tools
            .into_iter()
            .flatten()
            .filter_map(|tool| tool.get("name")?.as_str())
            // Pi sends this to every Anthropic model, which cannot see or call it.
            .filter(|name| *name != "__pi_deferred_placeholder__")
            .collect();
        tools.sort_unstable();
        expected.sort_unstable();
        same("the tools of the explorer", tools, expected)?;
        for program in ["rg", "fd"] {
            let fetched = open.directory.join("agent/bin").join(program);
            check(!fetched.exists(), "something was fetched", &fetched)?;
        }
        // The user sees from the start which program is missing, and the model of each.
        let explorers = Explorers::read(&session).map_err(said)?;
        let missing = !has("rg") || !has("fd") && !has("fdfind");
        same("limited", explorers.limited().is_some(), missing)?;
        let [(1, one)] = &explorers.each[..] else {
            return Err(format!("not one explorer: {:#?}", explorers.each));
        };
        same("how it went", one.job.state, State::Done)?;
        check(
            one.model.as_str().starts_with("\"anthropic/"),
            "model",
            &one.model,
        )?;
        open.end().await.map(drop)
    })
}

/// The user stops one explorer while its tool runs, which ends it, and the agent sends another.
/// What both used until then counts to the session.
pub(crate) fn cp16_cost_of_explorers_is_left_out() -> Tried {
    let root = Root::new()?;
    let mark = random();
    let script = [
        explore(&[&format!("one {mark}")]),
        reads("held"),
        explore(&["two"]),
        found("two is done"),
        done(),
    ];
    let home = Home::new(&root, script)?;
    let place = &home.place;
    pipes(place, &["held"])?;
    let mut ui = home.open(home.new_session())?;
    ui.submit("go on")?;
    waiting(&mut ui, 1)?;
    check(
        processes()?.contains(&mark),
        "no explorer to be seen",
        &mark,
    )?;
    ui.send(Command::Submit(jobs::stop_explorer(1)))?;
    ui.until_turn(Turn::Idle)?;
    gone(place.path("ws/held"), &mark)?;
    ui.until(|session| states(session) == [(2, State::Done), (1, State::Stopped)])?;
    // Three answers to the agent and two to its explorers, each of 20 tokens.
    let usage = |session: &Session| session.status().usage.clone().unwrap_or_default();
    ui.until(|session| usage(session).output == 100)?;
    ui.until(|session| session.cost().spent > 0 && session.cost().held == 0)?;
    check(
        ui.session.cost().spent > 0,
        "cost",
        ui.session.cost().clone(),
    )?;
    check(
        !ui.session.transcript().iter().any(
            |(_, item)| matches!(item, Item::User(text) if text.as_str().contains("piecrust")),
        ),
        "the stop is no word of the user",
        ui.session.transcript().iter().count(),
    )?;
    ui.end()
}

/// The stop of the run ends the explorers while their tools run.
pub(crate) fn cp08_explorer_outlives_a_stop_of_the_user_or_of_its_run() -> Tried {
    let root = Root::new()?;
    let mark = random();
    let tasks = [format!("one {mark}"), format!("two {mark}")];
    let script = [
        explore(&[&tasks[0], &tasks[1]]),
        reads("one"),
        reads("two"),
        done(),
    ];
    let home = Home::new(&root, script)?;
    let place = &home.place;
    pipes(place, &["one", "two"])?;
    let mut ui = home.open(home.new_session())?;
    ui.submit("go on")?;
    waiting(&mut ui, 2)?;
    check(
        processes()?.contains(&mark),
        "no explorer to be seen",
        &mark,
    )?;
    ui.send(Command::Abort(ui.session.run()))?;
    ui.until_turn(Turn::Idle)?;
    gone(place.path("ws/one"), &mark)?;
    gone(place.path("ws/two"), &mark)?;
    ui.until(|session| states(session) == [(2, State::Stopped), (1, State::Stopped)])?;
    ui.end()
}

/// The end of the session, and the death of its process, end an explorer whose tool runs.
pub(crate) fn cp08_explorer_outlives_its_session() -> Tried {
    let root = Root::new()?;
    let (ended, killed) = (random(), random());
    let first = format!("first {ended}");
    let second = format!("second {killed}");
    let script = [
        explore(&[&first]),
        reads("one"),
        explore(&[&second]),
        reads("two"),
    ];
    let home = Home::new(&root, script)?;
    let place = &home.place;
    pipes(place, &["one", "two"])?;

    let mut ui = home.open(home.new_session())?;
    ui.submit("go on")?;
    waiting(&mut ui, 1)?;
    check(
        processes()?.contains(&ended),
        "no explorer to be seen",
        &ended,
    )?;
    ui.end()?;
    gone(place.path("ws/one"), &ended)?;

    let id = SessionId::new(8);
    let mut process = home.serve(&id, true)?;
    let mut ui: Ui = home.open(piecrust_client::Open::Existing(id.to_string()))?;
    ui.submit("go on")?;
    waiting(&mut ui, 1)?;
    check(
        processes()?.contains(&killed),
        "no explorer to be seen",
        &killed,
    )?;
    process.kill().map_err(said)?; // SIGKILL
    process.wait().map_err(said)?;
    gone(place.path("ws/two"), &killed)?;
    Ok(())
}
