//! CP-32 for a whole session: real pi with our extension answers a side question of the user
//! beside the conversation.

use std::fs::{self, OpenOptions};
use std::io::Write;

use piecrust_client::{Command, Update};
use piecrust_core::Turn;
use piecrust_core::status::Order;
use piecrust_protocol::aside::{AsideAsk, Asides, State};
use piecrust_protocol::{Ask, Found};
use piecrust_testkit::{Block, Reply, Request};

use super::fixture::{Root, Tried, bash, check, done, named_pipe, said, same};
use super::ui::{Home, Ui};

const QUESTION: &str = "what-was-the-unit";
const ANSWER: &str = "it-was-seconds";

/// What reached the model, in order.
pub(crate) fn asked(home: &Home) -> Vec<Request> {
    let mut all = home.place.model.requests();
    all.retain(|request| request.path.starts_with("/v1/messages"));
    all
}

fn answers(ui: &mut Ui, ask: AsideAsk) -> Tried<Result<Asides, String>> {
    ui.send(Command::Ask(Ask::Aside(ask)))?;
    loop {
        if let Update::Found(_, Found::Asides(found)) = ui.next()? {
            return Ok(found.map_err(|why| why.as_str().to_owned()));
        }
    }
}

pub(crate) fn side(ui: &mut Ui) -> Tried<Asides> {
    answers(ui, AsideAsk::Look)?
}

pub(crate) fn put(ui: &mut Ui, id: u64, question: &str) -> Tried {
    let question = question.to_owned();
    answers(ui, AsideAsk::Put { id, question })?.map(drop)
}

/// The state and the answer of this one when it is over.
fn over(ui: &mut Ui, id: u64) -> Tried<(State, String)> {
    let mut now = side(ui)?;
    loop {
        let aside = now.all.iter().find(|aside| aside.id == id);
        let aside = aside.ok_or("the side question is gone")?;
        if !aside.state.is_open() {
            return Ok((aside.state.clone(), aside.answer.as_str().to_owned()));
        }
        now = answers(ui, AsideAsk::Follow(now.version))??;
    }
}

fn says(text: &'static str) -> Reply {
    Reply::Message(vec![Block::Text(text)])
}

/// Every file below this folder that has the word in it.
fn holding(folder: &std::path::Path, word: &str, found: &mut Vec<String>) -> Tried {
    for entry in fs::read_dir(folder).map_err(said)? {
        let path = entry.map_err(said)?.path();
        let kind = fs::symlink_metadata(&path).map_err(said)?.file_type();
        if kind.is_dir() {
            holding(&path, word, found)?;
        } else if kind.is_file() {
            let bytes = fs::read(&path).map_err(said)?;
            if String::from_utf8_lossy(&bytes).contains(word) {
                found.push(path.display().to_string());
            }
        }
    }
    Ok(())
}

pub(crate) fn cp32_side_question_enters_the_conversation_or_disturbs_the_run() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [bash("cat pipe"), says(ANSWER), done(), done()])?;
    let pipe = home.place.path("ws/pipe");
    named_pipe(&pipe)?;
    let mut ui = home.open(home.new_session())?;
    ui.submit("the-first-message")?;
    // Returns when the command of the run reads.
    let mut holds = OpenOptions::new().write(true).open(&pipe).map_err(said)?;
    let run = ui.session.run();
    // The fake model counts the same for every answer, so each request costs what the first did.
    ui.until(|session| session.cost().spent > 0 && session.cost().held == 0)?;
    let one = ui.session.cost().spent;
    put(&mut ui, 7, QUESTION)?;
    same(
        "answer",
        over(&mut ui, 7)?,
        (State::Done, ANSWER.to_owned()),
    )?;
    let runs = ui.session.turn() == Turn::Running && ui.session.run() == run;
    check(runs, "the run", ui.session.turn())?;
    holds.write_all(b"x").map_err(said)?;
    drop(holds);
    ui.until_turn(Turn::Idle)?;
    ui.turn()?;

    let requests = asked(&home);
    let [first, aside, later @ ..] = &requests[..] else {
        return Err(format!("not enough requests: {}", requests.len()));
    };
    // The model has the conversation, and the beginning that the provider has in its cache.
    let body = aside.body.to_string();
    let has = body.contains("the-first-message") && body.contains(QUESTION);
    check(has, "the conversation in the question", &body)?;
    for part in ["model", "system", "tools", "thinking"] {
        same(part, &aside.body[part], &first.body[part])?;
    }
    same("later requests", later.len(), 2)?;
    for request in later {
        let body = request.body.to_string();
        let has = body.contains(QUESTION) || body.contains(ANSWER);
        check(!has, "a side question in the conversation", body)?;
    }
    let shown = format!("{:?}", ui.session);
    check(!shown.contains(QUESTION), "on the screen", &shown)?;
    // All four count, the side question too.
    ui.until(|session| session.cost().held == 0)?;
    same("spent", ui.session.cost().spent, 4 * one)?;

    // Nothing of it stays, not even after the end.
    let id = ui.id.clone();
    ui.end()?;
    home.wait_for_the_end(&id)?;
    let mut found = Vec::new();
    holding(&home.places.sessions(), QUESTION, &mut found)?;
    holding(&home.places.sessions(), ANSWER, &mut found)?;
    same("files with the side question", found, Vec::new())?;
    let mut known = Vec::new();
    holding(&home.places.sessions(), "the-first-message", &mut known)?;
    check(!known.is_empty(), "nothing was looked at", known)
}

pub(crate) fn cp32_tool_call_of_a_side_question_is_carried_out() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [bash("touch ran"), done()])?;
    let mut ui = home.open(home.new_session())?;
    put(&mut ui, 1, QUESTION)?;
    let (state, answer) = over(&mut ui, 1)?;
    let failed = matches!(&state, State::Failed(why) if why.as_str().contains("tool"));
    check(failed && answer.is_empty(), "the answer", (state, answer))?;
    same("requests", asked(&home).len(), 1)?;
    let ran = home.place.path("ws/ran").exists();
    check(!ran, "the tool ran", ran)?;
    same("turn", ui.session.turn(), Turn::Idle)?;
    ui.end()
}

pub(crate) fn cp32_side_question_passes_the_limit_of_the_costs() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [done()])?;
    let mut ui = home.open(home.new_session())?;
    // A tenth of a cent.
    ui.send(Command::Order(Order::Limit(Some(1_000))))?;
    ui.until(|session| session.cost().limit == Some(1_000))?;
    put(&mut ui, 1, QUESTION)?;
    let (state, _) = over(&mut ui, 1)?;
    check(matches!(state, State::Failed(_)), "the answer", state)?;
    same("requests past the limit", asked(&home).len(), 0)?;
    ui.until(|session| session.cost().over)?;
    ui.end()
}

pub(crate) fn cp32_stop_of_a_run_or_of_a_side_question_hits_the_other() -> Tried {
    let root = Root::new()?;
    let hangs = || Reply::Hang(vec![Block::Text("a")]);
    let home = Home::new(&root, [hangs(), hangs(), done()])?;
    let mut ui = home.open(home.new_session())?;
    put(&mut ui, 1, QUESTION)?;
    ui.until(|session| session.cost().held > 0)?;
    ui.submit("go on")?;
    ui.until(|session| {
        let streaming = session
            .transcript()
            .iter()
            .any(|(_, item)| matches!(item, piecrust_core::Item::Answer(..)) && item.is_open());
        session.turn() == Turn::Running && streaming
    })?;
    ui.send(Command::Abort(ui.session.run()))?;
    ui.until_turn(Turn::Idle)?;
    let now = side(&mut ui)?;
    let open = now.all.iter().all(|aside| aside.state.is_open());
    check(open && now.all.len() == 1, "the side question", &now)?;

    let now = answers(&mut ui, AsideAsk::Drop(1))??;
    let states: Vec<State> = now.all.into_iter().map(|aside| aside.state).collect();
    same("states", states, vec![State::Stopped])?;
    // Its request is over too.
    ui.until(|session| session.cost().held == 0)?;
    ui.turn()?;
    ui.end()
}

pub(crate) fn cp32_side_question_with_full_u64_id_answers_and_stops() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [says(ANSWER), says(ANSWER), done()])?;
    let mut ui = home.open(home.new_session())?;
    let real_id = match piecrust_client::beside::Beside::put(QUESTION) {
        Some(Ask::Aside(AsideAsk::Put { id, .. })) => id,
        other => return Err(format!("unexpected ask: {other:?}")),
    };
    put(&mut ui, real_id, QUESTION)?;
    same(
        "real id answer",
        over(&mut ui, real_id)?,
        (State::Done, ANSWER.to_owned()),
    )?;

    put(&mut ui, u64::MAX, QUESTION)?;
    same(
        "max id answer",
        over(&mut ui, u64::MAX)?,
        (State::Done, ANSWER.to_owned()),
    )?;
    ui.until(|session| session.cost().held == 0)?;
    same("requests", asked(&home).len(), 2)?;
    ui.turn()?;
    ui.end()
}
