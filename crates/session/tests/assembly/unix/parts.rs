//! A team: the parts that the user starts from a proposal of the agent. Real pi proposes and gets
//! the texts, and the UI of the lead opens each part and leaves it.

use std::fs;
use std::path::Path;
use std::time::Instant;

use piecrust_client::approval::{Answer, What};
use piecrust_client::parts::{Look, Made, Part, StartParts, proposal};
use piecrust_client::{Command, Open, Update};
use piecrust_core::status::Order;
use piecrust_core::{Item, Session, Text, Turn};
use piecrust_protocol::{Ask, Found, SessionEntry, SessionId};
use piecrust_testkit::{Block, Reply};
use serde_json::{Value, json};

use super::agents::tools;
use super::apart::{GIT, comes_out, of, repository};
use super::branch::mine;
use super::cp26::{FABLE, OPUS, asked, model, with_model};
use super::fixture::{PATIENCE, Root, Tried, bash, check, done, said, same, until_free};
use super::served::signal;
use super::ui::{Home, Ui, list, words};

const ONE: &str = "Change only a.rs.\n  Then `git commit`.\n\n- 가";
const TWO: &str = "Change only b.rs.";
const LIMIT: u64 = 50_000_000;

fn parts() -> Vec<Part> {
    vec![Part::new("the first", ONE), Part::new("the second", TWO)]
}

/// A session that may propose parts, and its UI.
fn lead(script: impl IntoIterator<Item = Reply>) -> Tried<(Root, Home, Ui)> {
    let (root, home) = repository(script)?;
    let ui = with_model(&home, FABLE)?;
    Ok((root, home, ui))
}

impl Ui {
    fn find(&mut self, ask: Ask) -> Tried<Found> {
        self.send(Command::Ask(ask))?;
        self.next_found()
    }

    fn next_found(&mut self) -> Tried<Found> {
        loop {
            if let Update::Found(_, found) = self.next()? {
                return Ok(found);
            }
        }
    }

    fn looks(&mut self, parts: &[Part]) -> Tried<Result<Look, String>> {
        match self.find(Ask::Parts(parts.to_vec()))? {
            Found::Parts(look) => Ok(look.map(|look| *look).map_err(|why| why.as_str().into())),
            other => Err(said(other)),
        }
    }

    fn start(&mut self, parts: &[Part], shown: &Look) -> Tried<Result<Made, String>> {
        match self.find(press(parts, shown))? {
            Found::PartsStarted(made) => {
                Ok(made.map(|made| *made).map_err(|why| why.as_str().into()))
            }
            other => Err(said(other)),
        }
    }

    /// Nothing has changed since the user looked.
    fn starts(&mut self, parts: &[Part]) -> Tried<Vec<SessionId>> {
        let look = self.looks(parts)??;
        match self.start(parts, &look)?? {
            Made::Sessions(ids) => Ok(ids),
            Made::Changed(now) => Err(format!("{look:?} is {now:?} by now")),
        }
    }

    /// Opens these and leaves them, and says what came of each.
    fn opens(&mut self, ids: &[SessionId]) -> Tried<Vec<Result<(), Text>>> {
        self.send(Command::OpenParts(ids.to_vec()))?;
        let mut opened = Vec::new();
        while opened.len() < ids.len() {
            if let Update::PartOpened(id, result) = self.next()? {
                same("one after another", Some(&id), ids.get(opened.len()))?;
                opened.push(result);
            }
        }
        Ok(opened)
    }

    /// The parts in the list.
    fn team(&mut self) -> Tried<Vec<SessionEntry>> {
        let mut entries = list(self)?;
        entries.retain(|entry| entry.part.is_some());
        entries.sort_by_key(|entry| entry.part.as_ref().map(|part| part.place));
        Ok(entries)
    }

    fn nothing_was_made(&mut self, home: &Home) -> Tried {
        same("parts", self.team()?, vec![])?;
        same("folders", home.folders()?, vec![])?;
        same("given", self.session.cost().given, 0)
    }
}

fn answered(session: &Session) -> bool {
    let answer = |item: &Item| matches!(item, Item::Answer(..));
    session.transcript().iter().any(|(_, item)| answer(item))
}

/// The messages of the user on the screen.
fn sent(ui: &Ui) -> Vec<String> {
    let mut words = words(&ui.session);
    words.retain(|words| words.starts_with("> "));
    words
}

fn press(parts: &[Part], shown: &Look) -> Ask {
    Ask::StartParts(Box::new(StartParts {
        parts: parts.to_vec(),
        shown: shown.clone(),
    }))
}

/// Each text that the user sent, in the order of the requests.
fn heard(home: &Home) -> Vec<Vec<String>> {
    let texts = |body: &Value| {
        let messages = body["messages"].as_array().into_iter().flatten();
        let messages = messages.filter(|message| message["role"] == "user");
        let blocks = messages.flat_map(|message| match &message["content"] {
            Value::Array(blocks) => blocks.clone(),
            text => vec![json!({ "text": text })],
        });
        let texts = blocks.filter_map(|block| block["text"].as_str().map(str::to_owned));
        texts.collect()
    };
    asked(home)
        .iter()
        .map(|request| texts(&request.body))
        .collect()
}

fn until_asked(home: &Home, requests: usize) -> Tried {
    let end = Instant::now() + PATIENCE;
    until_free(end, "a request", || Ok(asked(home).len() >= requests))
}

fn costs(home: &Home, id: &SessionId) -> Tried<Value> {
    let costs = fs::read(home.kept(id.as_str(), "costs.json")).map_err(said)?;
    serde_json::from_slice(&costs).map_err(said)
}

fn limit_to(ui: &mut Ui, limit: u64) -> Tried {
    ui.send(Command::Order(Order::Limit(Some(limit))))?;
    ui.until(|session| session.cost().limit == Some(limit))
}

pub(crate) fn cp34_proposal_starts_something_without_the_user() -> Tried {
    let part = |title: &str, text: &str| json!({ "title": title, "text": text });
    let input = json!({ "parts": [part("the first", ONE), part("the second", TWO)] });
    let call = Reply::Message(vec![Block::tool("propose_parts", input.to_string())]);
    let (_root, home, mut ui) = lead([call, done()])?;
    ui.turn()?;
    same("proposed", proposal(&ui.session), Some(parts()))?;
    same("requests", asked(&home).len(), 2)?;
    // Whatever began by itself at the end of the turn goes before the second look.
    for _ in 0..2 {
        same("missing", ui.looks(&parts())??.missing, vec![0, 1])?;
    }
    same("sessions", list(&mut ui)?.len(), 1)?;
    ui.nothing_was_made(&home)?;
    ui.end()
}

pub(crate) fn cp34_part_gets_another_text_than_the_shown_one() -> Tried {
    let (_root, home, mut ui) = lead([done(), done()])?;
    let ids = ui.starts(&parts())?;
    let listed = ui.team()?;
    let titles: Vec<&str> = listed
        .iter()
        .filter_map(|it| Some(it.name.as_ref()?.as_str()))
        .collect();
    same("titles", titles, vec!["the first", "the second"])?;
    for (place, (id, text)) in ids.iter().zip([ONE, TWO]).enumerate() {
        same("before it is opened", asked(&home).len(), place)?;
        let mut part = home.open(Open::Existing(id.to_string()))?;
        part.until(|session| session.turn() == Turn::Idle && answered(session))?;
        same("on the screen", sent(&part), vec![format!("> {text}")])?;
        let heard = heard(&home).pop().ok_or("no request")?;
        same("to the model", heard, vec![text.to_owned()])?;
    }
    ui.end()
}

pub(crate) fn cp34_five_parts_or_one_are_started() -> Tried {
    let (_root, home, mut ui) = lead([])?;
    let shown = ui.looks(&parts())??;
    let part = |text: &str| Part::new("t", text);
    let invisible = Part {
        text: Text::new(" a"),
        ..part("a")
    };
    for refused in [
        vec![],
        vec![part("a")],
        vec![part("a"); 5],
        vec![part("a"), part("/skill:x")],
        vec![part("a"), part(&"a".repeat(8193))],
        vec![part("a"), invisible],
    ] {
        check(ui.looks(&refused)?.is_err(), "looked at", &refused)?;
        check(ui.start(&refused, &shown)?.is_err(), "started", &refused)?;
    }
    ui.nothing_was_made(&home)?;
    ui.end()
}

pub(crate) fn cp34_part_starts_parts() -> Tried {
    const TOOL: &str = "propose_parts";
    let (_root, home, mut ui) = lead([done(), done()])?;
    ui.turn()?;
    let ids = ui.starts(&parts())?;
    let shown = ui.looks(&[Part::new("t", "a"), Part::new("t", "b")])??;
    let id = ids.first().ok_or("no part")?.to_string();
    let mut part = home.open(Open::Existing(id))?;
    part.until(|session| session.turn() == Turn::Idle && answered(session))?;
    let offered: Vec<bool> = asked(&home)
        .iter()
        .map(|request| tools(&request.body).contains(&TOOL))
        .collect();
    same(
        "the tool for the lead and for the part",
        offered,
        vec![true, false],
    )?;

    let message = *mine(&part.session).first().ok_or("no message")?;
    let fork = part.branch(7, message)??;
    let mut fork = home.open(Open::Existing(fork.to_string()))?;
    fork.until(|session| !model(session).is_empty())?;
    for ui in [&mut part, &mut fork] {
        for why in [ui.looks(&parts())?.err(), ui.start(&parts(), &shown)?.err()] {
            let why = why.ok_or("it may start parts")?;
            check(why.contains("전용 폴더"), "why", why)?;
        }
    }
    same("parts", ui.team()?.len(), 2)?;
    fork.end()?;
    part.end()?;
    ui.end()
}

pub(crate) fn cp34_parts_begin_at_different_commits() -> Tried {
    let commit = |home: &Home| {
        home.host(&format!(
            "echo more >> plain; {GIT} commit -qam more; git rev-parse HEAD"
        ))
    };
    let (_root, home, mut ui) = lead([done(), done()])?;
    let shown = ui.looks(&parts())??;
    same(
        "shown",
        shown.commit.as_str(),
        &*home.host("git rev-parse HEAD")?,
    )?;
    let moved = commit(&home)?;
    let Made::Changed(now) = ui.start(&parts(), &shown)?? else {
        return Err("started from another commit than the shown one".to_owned());
    };
    same("shown again", now.commit.as_str(), &*moved)?;
    ui.nothing_was_made(&home)?;
    let Made::Sessions(ids) = ui.start(&parts(), &now)?? else {
        return Err("changed again".to_owned());
    };
    for id in &ids {
        // The user goes on meanwhile.
        commit(&home)?;
        same("opened", ui.opens(std::slice::from_ref(id))?, vec![Ok(())])?;
        let (folder, _) = of(&home, id.as_str())?;
        let start = home.host_in(&folder, "git rev-parse HEAD")?;
        same("the commit of a part", start, moved.clone())?;
    }
    until_asked(&home, 2)?;
    ui.end()
}

pub(crate) fn cp34_two_presses_make_two_teams() -> Tried {
    let (_root, home, mut ui) = lead([])?;
    limit_to(&mut ui, LIMIT)?;
    let mut other = home.open(Open::Existing(ui.id.clone()))?;
    let shown = ui.looks(&parts())??;
    // A third of it, rounded down to a cent.
    same("the share", shown.share, Some(16_660_000))?;
    for ui in [&ui, &other] {
        ui.send(Command::Ask(press(&parts(), &shown)))?;
    }
    let (one, two) = (ui.next_found()?, other.next_found()?);
    same("what came of both", &one, &two)?;
    let Found::PartsStarted(Ok(made)) = one else {
        return Err(said(one));
    };
    let Made::Sessions(ids) = *made else {
        return Err(said(made));
    };
    // And once more, later.
    let again = ui.start(&parts(), &shown)??;
    same("later", again, Made::Sessions(ids.clone()))?;
    let listed: Vec<SessionId> = ui.team()?.into_iter().map(|entry| entry.id).collect();
    same("parts", &listed, &ids)?;
    ui.until(|session| session.cost().given == 33_320_000)?;
    for id in &ids {
        same(
            "its limit",
            costs(&home, id)?["limit"].as_u64(),
            shown.share,
        )?;
    }
    drop(other);
    ui.end()
}

pub(crate) fn cp34_killed_lead_makes_a_part_twice_or_never() -> Tried {
    let (_root, home, mut ui) = lead([])?;
    limit_to(&mut ui, LIMIT)?;
    home.end(&mut ui)?;
    let id: SessionId = ui.id.parse().map_err(said)?;
    let four: Vec<Part> = ["a", "b", "c", "d"].map(|text| Part::new("t", text)).into();

    let mut process = home.serve(&id, false)?;
    let mut ui = home.open(Open::Existing(id.to_string()))?;
    ui.until(|session| !model(session).is_empty())?;
    let shown = ui.looks(&four)??;
    ui.send(Command::Ask(press(&four, &shown)))?;
    // As soon as the first one is there.
    let end = Instant::now() + PATIENCE;
    let mut before = Vec::new();
    until_free(end, "the first part", || {
        for folder in super::fixture::entries(&home.places.sessions())? {
            if is_part(&folder) {
                before.push(folder);
            }
        }
        Ok(!before.is_empty())
    })?;
    signal(&mut process, "-KILL")?;
    drop(ui);
    home.wait_for_the_end(id.as_str())?;

    let mut ui = home.open(Open::Existing(id.to_string()))?;
    ui.until(|session| !model(session).is_empty())?;
    let ids = ui.starts(&four)?;
    let listed = ui.team()?;
    let found: Vec<&SessionId> = listed.iter().map(|entry| &entry.id).collect();
    same("each once", found, ids.iter().collect())?;
    for folder in before {
        check(
            ids.iter().any(|id| folder.ends_with(id.as_str())),
            "made twice",
            folder,
        )?;
    }
    let waits = |entry: &SessionEntry| entry.part.as_ref().is_some_and(|part| part.waits);
    check(listed.iter().all(waits), "without its text", &listed)?;
    let mut limits = 0;
    for id in &ids {
        limits += costs(&home, id)?["limit"].as_u64().ok_or("no limit")?;
    }
    let given = costs(&home, &id)?["given"].as_u64().unwrap_or_default();
    check(
        limits <= given && given <= LIMIT,
        "the money",
        (limits, given),
    )?;
    ui.end()
}

fn is_part(folder: &Path) -> bool {
    let about = fs::read_to_string(folder.join("about.json"));
    about.is_ok_and(|about| about.contains(r#""proposal":""#))
}

pub(crate) fn cp34_task_is_sent_twice() -> Tried {
    let (_root, home, mut ui) = lead([])?;
    let ids = ui.starts(&parts())?;
    let id = ids.first().ok_or("no part")?;
    let waits = |ui: &mut Ui| -> Tried<Option<bool>> {
        let listed = ui.team()?;
        let listed = listed.first().and_then(|entry| entry.part.as_ref());
        Ok(listed.map(|part| part.waits))
    };

    // Without its model it does not go to another one.
    let about = home.kept(id.as_str(), "about.json");
    let rename = |from: &str, to: &str| -> Tried {
        let text = fs::read_to_string(&about).map_err(said)?;
        check(text.contains(from), "no model", &text)?;
        fs::write(&about, text.replace(from, to)).map_err(said)
    };
    rename(FABLE, "claude-gone")?;
    let mut part = home.open(Open::Existing(id.to_string()))?;
    part.until(|session| words(session).concat().contains("아직 보내지 않았습니다"))?;
    home.end(&mut part)?;
    same("it waits", waits(&mut ui)?, Some(true))?;
    rename("claude-gone", FABLE)?;

    // Whatever cannot be taken out is not sent: the next process would send it once more.
    let in_the_way = home.kept(id.as_str(), "about.new");
    fs::create_dir_all(in_the_way.join("x")).map_err(said)?;
    let mut part = home.open(Open::Existing(id.to_string()))?;
    part.until(|session| {
        // The first time was the one above.
        let said = words(session).concat();
        said.matches("아직 보내지 않았습니다").count() == 2 && !model(session).is_empty()
    })?;
    home.end(&mut part)?;
    same("sent", asked(&home).len(), 0)?;
    fs::remove_dir_all(&in_the_way).map_err(said)?;
    same("it waits", waits(&mut ui)?, Some(true))?;

    home.place.model.answer_with([Reply::Hang(vec![]), done()]);
    let mut process = home.serve(id, false)?;
    let part = home.open(Open::Existing(id.to_string()))?;
    until_asked(&home, 1)?;
    signal(&mut process, "-KILL")?;
    drop(part);
    home.wait_for_the_end(id.as_str())?;
    same("it waits", waits(&mut ui)?, Some(false))?;
    let mut part = home.open(Open::Existing(id.to_string()))?;
    part.turn()?;
    same("sent", asked(&home).len(), 2)?;
    let last = heard(&home).pop().and_then(|mut texts| texts.pop());
    same("the last one", last.as_deref(), Some("go on"))?;
    part.end()?;
    ui.end()
}

pub(crate) fn cp34_part_ends_before_its_task_is_sent() -> Tried {
    let (_root, home, mut ui) = lead([done(), done()])?;
    let ids = ui.starts(&parts())?;
    same("opened", ui.opens(&ids)?, vec![Ok(()), Ok(())])?;
    until_asked(&home, 2)?;
    for (id, text) in ids.iter().zip([ONE, TWO]) {
        // Nobody looks at it, so it ends by itself when it is done.
        home.wait_for_the_end(id.as_str())?;
        let part = home.open(Open::Existing(id.to_string()))?;
        same("sent", sent(&part), vec![format!("> {text}")])?;
        check(answered(&part.session), "no answer", words(&part.session))?;
    }
    ui.end()
}

pub(crate) fn cp34_part_runs_with_another_model_than_the_shown_one() -> Tried {
    let (_root, home, mut ui) = lead([done(), done()])?;
    let shown = ui.looks(&parts())??;
    let before = (shown.model.as_str(), shown.share);
    same("shown", before, (FABLE, None))?;
    ui.send(Command::Order(Order::Model(OPUS.into())))?;
    ui.until(|session| model(session) == OPUS)?;
    limit_to(&mut ui, LIMIT)?;
    let Made::Changed(now) = ui.start(&parts(), &shown)?? else {
        return Err("started with another model and limit than the shown ones".to_owned());
    };
    let shown = (now.model.as_str(), now.share);
    same("shown again", shown, (OPUS, Some(16_660_000)))?;
    ui.nothing_was_made(&home)?;
    let ids = ui.starts(&parts())?;
    same("opened", ui.opens(&ids)?, vec![Ok(()), Ok(())])?;
    until_asked(&home, 2)?;
    for request in asked(&home) {
        same("the model", request.body["model"].as_str(), Some(OPUS))?;
    }
    ui.end()
}

pub(crate) fn cp34_part_has_an_approved_host_of_the_lead() -> Tried {
    let fetch = || Command::Shell("curl -sS https://new.example/ 2>&1 || true".to_owned());
    let host = What::Host("new.example".to_owned());
    let (_root, home, mut ui) = lead([done()])?;
    ui.send(fetch())?;
    let question = ui.asked()?;
    same("asked", &question.what, &host)?;
    ui.answer(&question, Answer::Approve)?;
    ui.until(|session| !session.works() && session.turn() == Turn::Idle)?;
    let ids = ui.starts(&parts())?;
    let id = ids.first().ok_or("no part")?.to_string();
    let mut part = home.open(Open::Existing(id))?;
    part.until(|session| session.turn() == Turn::Idle && answered(session))?;
    part.send(fetch())?;
    let question = part.asked()?;
    same("asked in the part", &question.what, &host)?;
    part.answer(&question, Answer::Deny)?;
    part.end()?;
    ui.end()
}

pub(crate) fn cp34_part_changes_the_folder_or_branch_of_another() -> Tried {
    let (_root, home, mut ui) = lead([done()])?;
    let ids = ui.starts(&parts())?;
    let [first, second] = ids.as_slice() else {
        return Err(said(ids));
    };
    same(
        "opened",
        ui.opens(std::slice::from_ref(second))?,
        vec![Ok(())],
    )?;
    until_asked(&home, 1)?;
    let (theirs, branch) = of(&home, second.as_str())?;
    // The rules of the sandbox go by the real path.
    let theirs = fs::canonicalize(theirs).map_err(said)?;
    let state = "git for-each-ref --format='%(refname) %(objectname)' refs/heads/main \
                 refs/heads/piecrust; git status --porcelain; cat plain";
    let here = "git status --porcelain --untracked-files=all; cat plain";
    let before = (home.host(state)?, home.host_in(&theirs, here)?);

    home.place.model.answer_with([
        bash(&format!(
            "echo mine > a.rs; git add a.rs; {GIT} commit -qm mine
             git update-ref refs/heads/{branch} HEAD; git update-ref refs/heads/main HEAD
             echo x >> '{0}/plain'; echo x > '{0}/b.rs'",
            theirs.display()
        )),
        done(),
    ]);
    let mut part = home.open(Open::Existing(first.to_string()))?;
    let (_, own) = of(&home, first.as_str())?;
    comes_out(&mut part, &own)?;
    part.until_turn(Turn::Idle)?;
    home.end(&mut part)?;
    let log = home.host(&format!("git log --format=%s {own}"))?;
    same("its own branch", &*log, "mine\nzero")?;
    let after = home.host(state)?;
    let others = after.lines().filter(|line| !line.contains(&own));
    let others: Vec<&str> = others.collect();
    let expected = before.0.lines().filter(|line| !line.contains(&own));
    same("the others", others, expected.collect())?;
    same("the other folder", home.host_in(&theirs, here)?, before.1)?;
    ui.end()
}

pub(crate) fn cp34_uncommitted_files_are_unsaid() -> Tried {
    let (_root, home, mut ui) = lead([done()])?;
    same("clean", ui.looks(&parts())??.uncommitted, Some(0))?;
    // git ignores `build`, and the sandbox closes `.env`.
    home.host("echo 2 > plain; echo new > new; echo two > two; git add two; rm run; echo x > build; echo x > .env")?;
    let shown = ui.looks(&parts())??;
    same("files", shown.uncommitted, Some(4))?;
    // The user knows, and this is no reason to ask again.
    home.host("echo more > more")?;
    let Made::Sessions(ids) = ui.start(&parts(), &shown)?? else {
        return Err("asked again".to_owned());
    };
    let first = ids.first().ok_or("no part")?;
    same(
        "opened",
        ui.opens(std::slice::from_ref(first))?,
        vec![Ok(())],
    )?;
    let (folder, _) = of(&home, first.as_str())?;
    let there = home.host_in(&folder, "cat plain; ls new two 2>/dev/null || true")?;
    same("in the part", &*there, "1")?;
    until_asked(&home, 1)?;
    ui.end()
}

pub(crate) fn cp34_team_starts_in_plan_mode() -> Tried {
    let (_root, home, mut ui) = lead([Reply::Hang(vec![])])?;
    let shown = ui.looks(&parts())??;
    let refused = |ui: &mut Ui, word: &str| -> Tried {
        for why in [ui.looks(&parts())?.err(), ui.start(&parts(), &shown)?.err()] {
            let why = why.ok_or(format!("started: {word}"))?;
            check(why.contains(word), "why", why)?;
        }
        ui.nothing_was_made(&home)
    };
    ui.send(Command::Order(Order::Plan(true)))?;
    ui.until(|session| session.plans())?;
    refused(&mut ui, "계획 모드")?;
    ui.send(Command::Order(Order::Plan(false)))?;
    ui.until(|session| !session.plans())?;
    ui.submit("go on")?;
    until_asked(&home, 1)?;
    refused(&mut ui, "일하는 중")?;
    ui.end()
}

pub(crate) fn cp34_part_that_fails_takes_another_along() -> Tried {
    let (_root, home, mut ui) = lead([done(), done()])?;
    let ids = ui.starts(&parts())?;
    let first = ids.first().ok_or("no part")?;
    let short = first.as_str().get(..8).ok_or("a short id")?;
    // A branch of the user with the same name and other work.
    home.host(&format!(
        "{GIT} commit -q --allow-empty -m more; git branch piecrust/{short}"
    ))?;
    let opened = ui.opens(&ids)?;
    let [Err(why), Ok(())] = opened.as_slice() else {
        return Err(said(opened));
    };
    check(!why.as_str().is_empty(), "why", why)?;
    until_asked(&home, 1)?;
    same("heard", heard(&home), vec![vec![TWO.to_owned()]])?;
    let listed = ui.team()?;
    let waits = |entry: &SessionEntry| entry.part.as_ref().map(|part| part.waits);
    let waiting: Vec<_> = listed.iter().map(waits).collect();
    same("waiting", waiting, vec![Some(true), Some(false)])?;
    // It is there to be started again.
    home.host(&format!("git branch -qD piecrust/{short}"))?;
    same(
        "opened",
        ui.opens(std::slice::from_ref(first))?,
        vec![Ok(())],
    )?;
    until_asked(&home, 2)?;
    ui.end()
}

pub(crate) fn cp34_end_of_all_ends_another_session() -> Tried {
    let (_root, home, mut ui) = lead([Reply::Hang(vec![]), Reply::Hang(vec![])])?;
    let ids = ui.starts(&parts())?;
    let mut other = home.open(home.new_session())?;
    same("opened", ui.opens(&ids)?, vec![Ok(()), Ok(())])?;
    until_asked(&home, 2)?;
    let running = |ui: &mut Ui| -> Tried<Vec<String>> {
        let entries = list(ui)?.into_iter().filter(|entry| entry.running);
        let mut running: Vec<String> = entries.map(|entry| entry.id.to_string()).collect();
        running.sort();
        Ok(running)
    };
    same("running", running(&mut ui)?.len(), 4)?;
    ui.send(Command::EndParts(ui.id.clone()))?;
    for id in &ids {
        home.wait_for_the_end(id.as_str())?;
    }
    let mut left = vec![ui.id.clone(), other.id.clone()];
    left.sort();
    same("running", running(&mut ui)?, left)?;
    other.end()?;
    ui.end()
}
