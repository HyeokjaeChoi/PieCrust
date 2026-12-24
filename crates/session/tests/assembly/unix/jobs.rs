//! Jobs of the agent in a whole session: real pi with our extension starts them in the sandbox.
//!
//! No test waits for time. Everything of a job holds a named pipe; a read from outside ends when
//! the last of it is gone.

use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;

use piecrust_client::jobs::{self, Inside, Job, State};
use piecrust_client::{Command, Open as Which};
use piecrust_core::{Item, Session, Turn};
use piecrust_protocol::SessionId;
use piecrust_testkit::{Block, Reply};

use super::cp08::O_NONBLOCK;
use super::fixture::{
    Place, Root, Tried, bash, check, done, hear, listen, named_pipe, on_runtime, outputs, said,
    same,
};
use super::ui::Home;

/// The model starts this shell command as a job.
fn start(command: &str) -> Reply {
    let command = command.replace('"', "\\\"");
    let input = format!(r#"{{"command":"{command}"}}"#);
    Reply::Message(vec![Block::tool("job_start", input)])
}

/// A job that holds this pipe with three processes: its shell, one that hears no hangup, and one
/// in a process group of its own.
fn stays(pipe: &str) -> String {
    format!(
        r#"exec 9<> {pipe}; echo run >> runs; (trap '' HUP; exec sleep 1000) & perl -e 'setpgrp(0, 0); exec "sleep", "1000"' & echo up; wait"#
    )
}

fn pipes(place: &Place, names: &[&str]) -> Tried {
    let make = |name: &&str| named_pipe(&place.path("ws").join(name));
    names.iter().try_for_each(make)
}

/// Whether somebody inside still holds the pipe.
fn held(place: &Place, pipe: &str) -> Tried<bool> {
    let pipe = OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK)
        .open(place.path("ws").join(pipe));
    match pipe.and_then(|mut pipe| pipe.read(&mut [0])) {
        Ok(_) => Ok(false),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(true),
        Err(error) => Err(said(error)),
    }
}

/// How each job inside goes, as a UI reads it.
fn states(session: &Session) -> Vec<(u32, State)> {
    let inside = Inside::read(session).unwrap_or_default();
    let state = |(id, job): &(u32, Job)| (*id, job.state);
    inside.0.iter().map(state).collect()
}

/// What the model got with its last request.
fn heard(place: &Place) -> Tried<String> {
    let last = place.model.requests().pop().ok_or("no request")?;
    Ok(last.body.to_string())
}

pub(crate) fn cp12_output_or_exit_status_of_a_job_is_lost() -> Tried {
    let root = Root::new()?;
    let look = r#"{"id":1,"wait":60}"#;
    let script = [
        start("echo one; echo two >&2; exit 3"),
        Reply::Message(vec![Block::tool("job_output", look)]),
        done(),
    ];
    let place = Place::new(&root, "a", script)?;
    on_runtime(async {
        let open = place.open().await?;
        let session = open.turn().await?;
        let outputs = outputs(&session);
        let output = outputs.last().ok_or("no output")?;
        for part in ["Job 1 ended with exit status 3", "one\n", "two"] {
            check(output.contains(part), part, output)?;
        }
        let mut shown = open.handle.session();
        let ended = |session: &Session| states(session) == [(1, State::Exited(3))];
        shown.wait_for(ended).await.map_err(said)?;
        open.end().await.map(drop)
    })
}

/// The user stops one of two jobs while the session rests, and then the session as a whole.
pub(crate) fn cp08_stop_of_a_job_leaves_a_process_or_ends_another_job() -> Tried {
    let root = Root::new()?;
    let script = [
        start(&stays("one")),
        start(&stays("two")),
        done(),
        done(),
        done(),
    ];
    let home = Home::new(&root, script)?;
    let place = &home.place;
    pipes(place, &["one", "two"])?;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    let one = on_runtime(listen(place.path("ws/one")))?;
    let two = on_runtime(listen(place.path("ws/two")))?;
    let (requests, items) = (
        place.model.requests().len(),
        ui.session.transcript().iter().count(),
    );

    ui.send(Command::Submit(jobs::stop(1)))?;
    same("the first", &*on_runtime(hear(one))?, "")?;
    ui.until(|session| states(session) == [(2, State::Running), (1, State::Stopped)])?;
    ui.until_turn(Turn::Idle)?;
    check(held(place, "two")?, "the second job", "is gone")?;
    // It wakes nobody, and is no word of the user.
    same("requests", place.model.requests().len(), requests)?;
    same(
        "the conversation",
        ui.session.transcript().iter().count(),
        items,
    )?;

    ui.turn()?;
    let told = heard(place)?;
    check(told.contains("Job 1 was stopped after"), "the model", &told)?;
    check(
        !told.contains("Job 2 was"),
        "the model of the second",
        &told,
    )?;
    check(held(place, "two")?, "the second job after a run", "is gone")?;

    ui.send(Command::Abort(ui.session.run()))?;
    same("the second", &*on_runtime(hear(two))?, "")?;
    // Seen on each system: the job hears a SIGTERM first on macOS, and on Linux it is killed.
    let by = if cfg!(target_os = "macos") { 15 } else { 9 };
    ui.until(|session| states(session) == [(2, State::Killed(by)), (1, State::Stopped)])?;
    ui.turn()?;
    let told = heard(place)?;
    check(
        told.contains(&format!("Job 2 was ended by signal {by}")),
        "the model",
        &told,
    )?;
    ui.end()
}

pub(crate) fn cp08_abort_ends_a_job_of_an_earlier_run_or_spares_its_own() -> Tried {
    let root = Root::new()?;
    let script = [
        start(&stays("earlier")),
        done(),
        start(&stays("own")),
        bash("echo up > ready; sleep 1000"),
        done(),
    ];
    let place = Place::new(&root, "a", script)?;
    pipes(&place, &["earlier", "own", "ready"])?;
    on_runtime(async {
        let open = place.open().await?;
        open.turn().await?;
        let earlier = listen(place.path("ws/earlier")).await?;
        open.submit("go on").await?;
        let own = listen(place.path("ws/own")).await?;
        hear(listen(place.path("ws/ready")).await?).await?;
        open.handle.abort().await;
        hear(own).await?;
        open.until(Turn::Idle).await?;
        check(
            held(&place, "earlier")?,
            "the job of the earlier run",
            "is gone",
        )?;
        // And the end of the session ends that one too.
        open.end().await?;
        hear(earlier).await.map(drop)
    })
}

pub(crate) fn cp08_job_outlives_a_killed_session_process_or_starts_again() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [start(&stays("alive")), done(), done()])?;
    let place = &home.place;
    pipes(place, &["alive"])?;
    let id = SessionId::new(8);
    let mut process = home.serve(&id, true)?;
    let mut ui = home.open(Which::Existing(id.to_string()))?;
    ui.turn()?;
    let alive = on_runtime(listen(place.path("ws/alive")))?;
    process.kill().map_err(said)?; // SIGKILL
    process.wait().map_err(said)?;
    on_runtime(hear(alive))?;

    let mut ui = home.open(Which::Existing(id.to_string()))?;
    same("the jobs", states(&ui.session), vec![])?;
    ui.turn()?;
    let told = heard(place)?;
    check(told.contains("All its jobs are gone"), "the model", &told)?;
    let runs = fs::read_to_string(place.path("ws/runs")).map_err(said)?;
    same("runs", &*runs, "run\n")?;
    check(
        !ui.session.transcript().iter().any(
            |(_, item)| matches!(item, Item::User(text) if text.as_str().contains("PieCrust")),
        ),
        "the user said",
        "what PieCrust told the model",
    )?;
    ui.end()
}
