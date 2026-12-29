//! CP-11 for real processes: one session process, any number of UIs, one state.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::{RecvTimeoutError, SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use piecrust_client::approval::Event as Asked;
use piecrust_client::{Command, Config, Link, Open, Update, connect};
use piecrust_core::{Event, Item, Session, Text, Turn, step};
use piecrust_protocol::{Hello, MAX_HELLO, MAX_PROMPT, SessionId, ToSession, ToUi, Token};
use piecrust_testkit::{Block, Reply};

use super::cp08::harness;
use super::fixture::{
    NO_GIT, PATIENCE, Root, Tried, bash, check, done, entries, named_pipe, outside, said, same,
    until_free,
};
use super::served::signal;
use super::ui::{Home, Played, Raw, Ui, hello, list, told, words};

/// The first start of a user who has stored no key. The reason comes through the session process.
pub(crate) fn cp11_ui_is_not_told_how_to_store_the_missing_key() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [])?;
    home.write("world.keys", "")?;
    let link = connect(home.config.clone(), Some(home.new_session()));
    let told = link.updates.recv_timeout(PATIENCE).map_err(said)?;
    let remedy = if cfg!(target_os = "linux") {
        "secret-tool store --label=PieCrust service PieCrust account anthropic-api-key"
    } else {
        "security add-generic-password -s PieCrust -a anthropic-api-key"
    };
    let says = |words: &Text| words.as_str().contains(remedy);
    check(
        matches!(&told, Update::Problem(words) if says(words)),
        "the remedy",
        &told,
    )
}

pub(crate) fn cp11_ui_that_attaches_during_a_turn_shows_another_state() -> Tried {
    let root = Root::new()?;
    // Some thousand events, with text that is changed for display and cut anywhere.
    let long = "가\u{1b}[31m e\u{301}\u{301}\r\n \"quoted\" \\ 👩\u{200d}🚀 ".repeat(150);
    let long = || Block::Text(Box::leak(long.clone().into_boxed_str()));
    // The turn lasts until the others have attached, however long that takes.
    let lines = "for i in $(seq 150); do echo \"line $i\"; done";
    let command = format!("{lines}; read -r line < go; {lines}");
    let home = Home::new(
        &root,
        [
            Reply::Message(vec![
                Block::Thinking("hm"),
                long(),
                Block::tool("bash", format!("{{\"command\":{command:?}}}")),
            ]),
            Reply::Message(vec![long()]),
            Reply::Message(vec![long()]),
        ],
    )?;
    let go = home.place.path("ws/go");
    named_pipe(&go)?;
    // Both ends, so that nobody waits for the other.
    let go = File::options().read(true).write(true).open(go);
    let mut go = go.map_err(said)?;
    let mut first = home.open(home.new_session())?;
    let id = Open::Existing(first.id.clone());
    first.submit("go on")?;
    // Two UIs come and go during the turn, whenever the other one lets them.
    let come_and_go = |attached: SyncSender<()>| -> Tried {
        let attach = || {
            let ui = home.open(id.clone())?;
            let turn = ui.session.turn();
            check(turn != Turn::Idle, "attached during the turn", turn)?;
            Ok::<_, String>(ui)
        };
        drop(attach()?);
        // This one stays to the end.
        let mut ui = attach()?;
        attached.send(()).map_err(said)?;
        ui.until_turn(Turn::Idle)?;
        ui.until_like(&home.open(id.clone())?)
    };
    thread::scope(|scope| {
        let (attached, both) = sync_channel(2);
        let others =
            [attached.clone(), attached].map(|attached| scope.spawn(|| come_and_go(attached)));
        // One that fails lets go of its end.
        both.iter().take(2).for_each(drop);
        go.write_all(b"\n").map_err(said)?;
        first.until_turn(Turn::Idle)?;
        others
            .into_iter()
            .try_for_each(|other| other.join().map_err(said)?)
    })?;

    let mut last = home.open(id)?;
    first.until_like(&last)?;
    // Both may speak, and each sees what the other said.
    last.submit("from the other")?;
    first.until(|session| words(session).contains(&"> from the other".to_owned()))?;
    first.until_turn(Turn::Idle)?;
    last.until_turn(Turn::Idle)?;
    same("after the second turn", &last.session, &first.session)?;
    last.end()?;
    first.until_turn(Turn::Ended)
}

pub(crate) fn cp11_two_uis_start_two_processes_for_one_session() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, std::iter::repeat_with(done).take(8))?;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    let id = ui.id.clone();
    ui.end()?;
    for round in 0..3 {
        home.wait_for_the_end(&id)?;
        let mut both = thread::scope(|scope| {
            let open = || home.open(Open::Existing(id.clone()));
            let both = [scope.spawn(open), scope.spawn(open)];
            both.map(|one| one.join().map_err(said)?)
                .into_iter()
                .collect::<Tried<Vec<Ui>>>()
        })?;
        let directories = entries(&home.place.path(".piecrust"))?;
        let directories = directories.iter().filter(|entry| entry.is_dir()).count();
        same("session directories", directories, 1)?;
        let [one, other] = &mut *both else {
            return Err("not two UIs".to_owned());
        };
        // What one of them says reaches the other: they are in the same process.
        let word = format!("round {round}");
        one.submit(&word)?;
        other.until(|session| words(session).contains(&format!("> {word}")))?;
        other.end()?;
        one.until_turn(Turn::Ended)?;
    }
    Ok(())
}

pub(crate) fn cp11_ui_that_comes_while_the_session_ends_finds_none() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [done()])?;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    let (id, before) = (ui.id.clone(), words(&ui.session));
    // The only UI leaves, so the process ends. The next one comes at once, or a little later:
    // while the process still knows of nothing, while it kills, and while it writes.
    for _ in 0..4 {
        drop(ui);
        ui = home.open(Open::Existing(id.clone()))?;
        same("the conversation", words(&ui.session), before.clone())?;
        same("the turn", ui.session.turn(), Turn::Idle)?;
    }
    // The other way for a session to end.
    ui.send(Command::End)?;
    let mut next = home.open(Open::Existing(id))?;
    if next.session.turn() == Turn::Idle {
        same("after an end", words(&next.session), before)?;
    }
    next.end()
}

/// Waits until the session has come to rest for the first time and is on the disk. The UIs are
/// told before.
fn until_kept(home: &Home, id: &str) -> Tried {
    let lock = home.places.lock(&id.parse().map_err(said)?);
    let view = lock.with_file_name("view.json");
    let patience = Instant::now() + PATIENCE;
    let at_rest = || -> bool {
        let Ok(bytes) = fs::read(&view) else {
            return false;
        };
        serde_json::from_slice::<Session>(&bytes).is_ok_and(|session| session.turn() == Turn::Idle)
    };
    while !at_rest() {
        check(Instant::now() < patience, "no view", &view)?;
        thread::yield_now();
    }
    Ok(())
}

/// The next update that is no report: what the turn has cost may come only after it.
fn next_but_reports(ui: &mut Ui) -> Tried<Update> {
    loop {
        let next = ui.next()?;
        if !matches!(next, Update::Event(Event::Reported(_) | Event::Costs(_))) {
            return Ok(next);
        }
    }
}

/// The same of a UI that reads byte by byte.
fn received_but_reports(raw: &mut Raw) -> Tried<Option<ToUi>> {
    loop {
        match raw.receive()? {
            Some(ToUi::Events { events, .. })
                if events
                    .iter()
                    .all(|event| matches!(event, Event::Reported(_) | Event::Costs(_))) => {}
            next => return Ok(next),
        }
    }
}

/// How many messages the last request has of the user and the model. For some models pi says the
/// effort between them.
fn remembered(home: &Home) -> Tried<usize> {
    let request = home.place.model.requests().pop().ok_or("no request")?;
    let messages = request.body["messages"].as_array().ok_or("no messages")?;
    let said = messages
        .iter()
        .filter(|message| message["role"] != "system");
    Ok(said.count())
}

pub(crate) fn cp11_files_of_a_killed_process_block_the_next_one() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [done(), done()])?;
    let id = SessionId::new(7);
    let mut process = home.serve(&id, true)?;
    let mut ui = home.open(Open::Existing(id.to_string()))?;
    ui.turn()?;
    let before = words(&ui.session);
    until_kept(&home, id.as_str())?;
    process.kill().map_err(said)?; // SIGKILL
    process.wait().map_err(said)?;

    // Whoever was attached is told, and the link ends.
    let next = next_but_reports(&mut ui)?;
    let Update::Problem(sentence) = next else {
        return Err(format!("no word about the end but {next:?}"));
    };
    check(
        sentence.as_str().contains("다시 열면"),
        "what the user is told",
        &sentence,
    )?;
    same(
        "the link",
        ui.updates.recv_timeout(PATIENCE).err(),
        Some(RecvTimeoutError::Disconnected),
    )?;
    // A process may have survived the kill, so the port stays in the list, and the list with it.
    let ports = home.places.running().join("ports");
    let but_ports = || -> Tried<Vec<PathBuf>> {
        let mut entries = entries(home.places.running())?;
        entries.retain(|entry| *entry != ports);
        Ok(entries)
    };
    let left = but_ports()?;
    same(
        "the socket, the token, the directory and its lock",
        left.len(),
        4,
    )?;

    let mut ui = home.open(Open::Existing(id.to_string()))?;
    let mut shown = words(&ui.session);
    let explained = shown.pop();
    same("the conversation", shown, before)?;
    check(
        explained
            .as_ref()
            .is_some_and(|last| last.contains("다 보이지")),
        "what the user is told after it",
        explained,
    )?;
    let now = but_ports()?;
    same("the files of one process", now.len(), 4)?;
    let directory = |entries: &[PathBuf]| {
        let found = entries.iter().find(|entry| entry.is_dir());
        found.cloned()
    };
    check(directory(&left) != directory(&now), "the directory", &now)?;
    // pi knows the conversation too: its record came out of the directory that was left.
    ui.turn()?;
    same("what the model remembers", remembered(&home)?, 3)?;
    ui.end()?;
    home.wait_for_the_end(id.as_str())?;
    same("what an ended session leaves", but_ports()?, vec![])?;
    let listed = fs::read_to_string(&ports).map_err(said)?;
    same("ports of killed sessions", listed.lines().count(), 1)
}

/// Every start removes what killed processes have left, also those of other sessions.
pub(crate) fn cp11_start_of_another_session_loses_the_record_of_a_killed_one() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [done(), done()])?;
    let id = SessionId::new(7);
    let mut process = home.serve(&id, true)?;
    let mut ui = home.open(Open::Existing(id.to_string()))?;
    ui.turn()?;
    until_kept(&home, id.as_str())?;
    process.kill().map_err(said)?; // SIGKILL
    process.wait().map_err(said)?;

    let directories = || -> Tried<Vec<PathBuf>> {
        let mut left = entries(home.places.running())?;
        left.retain(|entry| entry.is_dir());
        Ok(left)
    };
    let left = directories()?;
    same("what the killed process left", left.len(), 1)?;
    let mut other = home.open(home.new_session())?;
    let now = directories()?;
    check(
        now.len() == 1 && now != left,
        "one directory, a new one",
        &now,
    )?;
    other.end()?;

    let mut ui = home.open(Open::Existing(id.to_string()))?;
    ui.turn()?;
    same("what the model remembers", remembered(&home)?, 3)?;
    ui.end()
}

pub(crate) fn cp11_continued_session_has_forgotten_the_conversation() -> Tried {
    let root = Root::new()?;
    let home = Home::new(
        &root,
        [
            bash("echo remembered > file; cat file"),
            Reply::Message(vec![Block::Text("the first answer")]),
            Reply::Message(vec![Block::Text("the second answer")]),
            bash("sleep 1000"),
        ],
    )?;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    ui.end()?;
    let mut again = home.open(Open::Existing(ui.id.clone()))?;
    let items = |session: &Session| -> Vec<Item> {
        let items = session.transcript().iter();
        items.map(|(_, item)| item.clone()).collect()
    };
    same("the transcript", items(&again.session), items(&ui.session))?;
    again.turn()?;
    let said_now = words(&again.session);
    same(
        "both turns",
        said_now.iter().map(String::as_str).collect(),
        vec![
            &*format!("PieCrust: {NO_GIT}"),
            "> go on",
            "the first answer",
            "> go on",
            "the second answer",
        ],
    )?;
    let request = home.place.model.requests().pop().ok_or("no request")?;
    let sent = request.body["messages"].to_string();
    check(
        sent.contains("remembered") && sent.contains("the first answer"),
        "what the model is told",
        sent,
    )?;

    // Nor what was said in a turn that the end of the session cut off.
    let cut_off = |session: &Session| words(session).contains(&"> cut off".to_owned());
    again.submit("cut off")?;
    again.until(cut_off)?;
    again.end()?;
    let mut last = home.open(Open::Existing(ui.id))?;
    check(cut_off(&last.session), "the last prompt", &last.session)?;
    last.end()
}

pub(crate) fn cp11_prompts_that_come_back_hold_the_link() -> Tried {
    const PROMPTS: usize = 40;
    let root = Root::new()?;
    let home = Home::new(&root, [])?;
    home.node(&harness(&root, "exec sleep 1000")?)?;
    let prompt = "x".repeat(MAX_PROMPT);
    let send_all = |ui: &Ui| -> Tried {
        (0..PROMPTS).try_for_each(|_| ui.send(Command::Submit(prompt.clone())))
    };
    let come_back = |ui: &mut Ui, prompts: usize| -> Tried {
        let mut back = 0;
        while back < prompts {
            back += usize::from(ui.next()? == Update::Returned(prompt.clone()));
        }
        Ok(())
    };

    // pi never confirms the abort, and until then the session takes no prompt. Both sides have
    // much to write, and neither may wait for the other to read first.
    let mut ui = home.open(home.new_session())?;
    ui.submit("go on")?;
    ui.send(Command::Abort(ui.session.run()))?;
    send_all(&ui)?;
    come_back(&mut ui, PROMPTS)?;
    ui.end()?;

    // A session process that stands still takes nothing at all. The UI need not keep it all.
    let id = SessionId::new(11);
    let mut process = home.serve(&id, true)?;
    let mut ui = home.open(Open::Existing(id.to_string()))?;
    let pid = process.id().to_string();
    outside("/bin/kill", &["-STOP", &pid], &root.0)?;
    send_all(&ui)?;
    come_back(&mut ui, 1)?;
    process.kill().map_err(said)?; // SIGKILL
    process.wait().map_err(said)?;
    come_back(&mut ui, PROMPTS - 1)
}

/// The same program under another signature, or with one more byte, is another file, as after a new
/// build.
fn other_build(root: &Root, config: &Config) -> Tried<Config> {
    let program = root.0.join("other-build");
    fs::copy(&config.program, &program).map_err(said)?;
    if cfg!(target_os = "macos") {
        let name = program.to_str().ok_or("not UTF-8")?;
        let sign = ["--force", "--sign", "-", "--identifier", "other", name];
        outside("/usr/bin/codesign", &sign, &root.0)?;
    } else {
        let copy = fs::OpenOptions::new().append(true).open(&program);
        copy.and_then(|mut copy| copy.write_all(b"\n"))
            .map_err(said)?;
    }
    Ok(Config {
        program,
        ..config.clone()
    })
}

pub(crate) fn cp11_process_of_another_build_is_not_noticed() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [done(), done()])?;
    let mut old = home.open(home.new_session())?;
    old.turn()?;

    // Another number alone is enough, and then nothing but the end is understood.
    let (hello, token) = hello(&home, &old.id)?;
    let mut raw = Raw::connect(&home, &old.id)?;
    let mut newer = hello.clone();
    newer.protocol += 1;
    raw.send(&ToSession::Hello {
        hello: newer,
        token: token.clone(),
    })?;
    same("the answer", raw.receive()?, Some(ToUi::Hello(hello)))?;
    raw.send(&ToSession::Submit("not understood".to_owned()))?;
    same("after a prompt", raw.receive()?, None)?;

    let config = other_build(&root, &home.config)?;
    let link = connect(config, Some(Open::Existing(old.id.clone())));
    let next = || link.updates.recv_timeout(PATIENCE).map_err(said);
    same("the first update", next()?, Update::OtherBuild)?;
    let prompt = Command::Submit("kept".to_owned());
    link.commands.try_send(prompt).map_err(said)?;
    same("a prompt", next()?, Update::Returned("kept".to_owned()))?;
    same("the session goes on", old.session.turn(), Turn::Idle)?;
    old.turn()?;

    link.commands.try_send(Command::Restart).map_err(said)?;
    old.until_turn(Turn::Ended)?;
    let Update::Attached { id, session, .. } = next()? else {
        return Err("not attached after the restart".to_owned());
    };
    same("the session", id, old.id)?;
    same("the conversation", words(&session), words(&old.session))?;
    link.commands.try_send(Command::End).map_err(said)
}

/// How far the harness below counts at a time. No UI that reads is cut for being this far behind,
/// however slow the machine is.
const BURST: usize = 500;

/// Gives the home a harness that counts aloud, each number in a write of its own, and waits for
/// a word on the named pipe `go` before each burst. After `quiet` it takes a prompt, says one last
/// thing and rests.
fn counting(home: &Home, root: &Root) -> Tried {
    named_pipe(&home.place.path("ws/go"))?;
    let script = r#"say() { echo '{"type":"extension_ui_request","id":"1","method":"notify","message":"'"$1"'"}'; }
        i=0; exec 3< go; while read -r word <&3 && [ "$word" != quiet ]; do
            for _ in $(seq BURST); do i=$((i + 1)); say $i; done
        done
        read -r prompt
        say 'the end'
        started
        echo '{"type":"agent_start"}'
        echo '{"type":"agent_settled","aborted":false}'
        exec sleep 1000"#;
    home.node(&harness(
        root,
        &script.replace("BURST", &BURST.to_string()),
    )?)
}

/// Reads more messages than any UI may be behind, with all that the system and the client keep of
/// a connection. Then the counting is over.
fn read_past_the_limit(home: &Home, raw: &mut Raw) -> Tried {
    // Open for both, so that no opening waits for the other side and no word is lost.
    let go = home.place.path("ws/go");
    let mut go = fs::File::options()
        .read(true)
        .write(true)
        .open(go)
        .map_err(said)?;
    let (mut messages, mut number) = (0, 0);
    while messages < 6000 {
        go.write_all(b"go\n").map_err(said)?;
        number += BURST;
        let last = Event::Notice(number.to_string());
        loop {
            let Some(ToUi::Events { events, .. }) = raw.receive()? else {
                return Err(format!("no events after {messages} messages"));
            };
            messages += 1;
            if events.contains(&last) {
                break;
            }
        }
    }
    go.write_all(b"quiet\n").map_err(said)
}

pub(crate) fn cp11_ui_that_does_not_read_holds_the_session() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [])?;
    counting(&home, &root)?;
    let ui = home.open(home.new_session())?;
    let mut deaf = Raw::attach(&home, &ui.id)?;
    let mut reads = Raw::attach(&home, &ui.id)?;
    // This one does not notice.
    read_past_the_limit(&home, &mut reads)?;
    // Only some of it was kept for the one that did not read, and then it was cut.
    let mut kept = 0;
    while let Some(message) = deaf.receive()? {
        check(matches!(message, ToUi::Events { .. }), "events", &message)?;
        kept += 1;
    }
    check(kept < 3000, "messages kept", kept)?;
    reads.send(&ToSession::End)?;
    home.wait_for_the_end(&ui.id)
}

pub(crate) fn cp11_ui_that_was_cut_goes_on_with_an_old_state() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [])?;
    counting(&home, &root)?;
    let mut sleeps = home.open(home.new_session())?;
    let mut reads = Raw::attach(&home, &sleeps.id)?;
    read_past_the_limit(&home, &mut reads)?;
    // One that comes and leaves now is not the one that was cut.
    drop(Raw::attach(&home, &sleeps.id)?);
    reads.send(&ToSession::Submit("stop".to_owned()))?;
    // Now the only UI is one that was cut and has not come back, and the session rests. It has
    // to wait.
    drop(reads);
    let id = sleeps.id.clone();
    until_kept(&home, &id)?;
    // It is given what was on its way when it was cut, and then the whole session.
    sleeps.id.clear();
    while sleeps.id.is_empty() {
        sleeps.next()?;
    }
    sleeps.until(|session| notices(session).last() == Some(&"the end"))?;
    let late = home.open(Open::Existing(id))?;
    sleeps.until_like(&late)?;
    sleeps.end()
}

/// As many as there may be, and none of them reads or says anything any more.
pub(crate) fn cp11_silent_uis_keep_the_user_out() -> Tried {
    let root = Root::new()?;
    // More than a socket holds, which is some 200 KiB on Linux.
    let words = if cfg!(target_os = "linux") {
        60_000
    } else {
        10_000
    };
    let long = Block::Text(Box::leak("long ".repeat(words).into_boxed_str()));
    let home = Home::new(&root, [Reply::Message(vec![long])])?;
    // While nobody is given up, eight are there, however long they took to come.
    home.silence(Duration::from_secs(3600))?;
    let mut first = home.open(home.new_session())?;
    let more = |_| Raw::attach(&home, &first.id);
    let more: Vec<Raw> = (0..7).map(more).collect::<Tried<_>>()?;
    let kept_out = told(home.config.clone(), Open::Existing(first.id.clone()))?;
    check(kept_out.concat().contains("8개"), "the ninth UI", kept_out)?;
    drop(more);
    first.end()?;

    home.silence(Duration::from_secs(3))?;
    let id = SessionId::new(8);
    let mut process = home.serve(&id, true)?;
    let mut lives = home.open(Open::Existing(id.to_string()))?;
    lives.turn()?;
    let (hello, token) = hello(&home, id.as_str())?;
    // The first of them does not even read what the session is.
    let mut deaf = Raw::connect(&home, id.as_str())?;
    deaf.send(&ToSession::Hello {
        hello: hello.clone(),
        token: token.clone(),
    })?;
    check(deaf.receive()?.is_some(), "a hello", id.as_str())?;
    let silent = |_| Raw::attach(&home, id.as_str());
    let silent: Vec<Raw> = (0..6).map(silent).collect::<Tried<_>>()?;
    for mut raw in silent {
        same("a ping", received_but_reports(&mut raw)?, Some(ToUi::Ping))?;
        same("after it", received_but_reports(&mut raw)?, None)?;
    }
    same("half of the session", deaf.receive()?, None)?;
    // It answered, or it would have come back since.
    lives.send(Command::Submit("again".to_owned()))?;
    let next = next_but_reports(&mut lives)?;
    let submitted = Event::Submit("again".to_owned());
    check(next == Update::Event(submitted), "the UI that lives", next)?;
    home.open(Open::Existing(id.to_string()))?;

    // The same for those of another build, which are pinged by nobody.
    let other = || {
        let mut raw = Raw::connect(&home, id.as_str())?;
        let mut hello = hello.clone();
        hello.protocol += 1;
        let token = token.clone();
        raw.send(&ToSession::Hello { hello, token })?;
        check(raw.receive()?.is_some(), "a hello", id.as_str())?;
        Tried::Ok(raw)
    };
    for mut raw in (0..8).map(|_| other()).collect::<Tried<Vec<_>>>()? {
        same("without the end", raw.receive()?, None)?;
    }
    other()?.send(&ToSession::End)?;
    let ended = process.wait().map_err(said)?;
    check(ended.success(), "the session process", ended)
}

/// A session starts only when the user says so: not when its process was killed, and not when it
/// ended while this UI was cut.
pub(crate) fn cp11_session_is_started_again_unasked() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [done()])?;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    let before = words(&ui.session);
    ui.end()?;
    let text = ui.id.clone();
    home.wait_for_the_end(&text)?;
    let id: SessionId = text.parse().map_err(said)?;
    let open = || connect(home.config.clone(), Some(Open::Existing(text.clone())));
    let running = |ui: &mut Ui| -> Tried<Vec<bool>> {
        let entries = list(ui)?;
        Ok(entries.iter().map(|entry| entry.running).collect())
    };

    let played = Played::new(&home, id.clone())?;
    let link = open();
    let mut client = played.accept()?;
    client.send(&played.whole(0, Session::default()))?;
    for _ in 0..2 {
        client.send(&ToUi::Ping)?;
        client.expect(&ToSession::Pong)?;
    }
    let mut ui = Ui::attached(link)?;
    played.end(&home)?;
    drop(client);
    // As for a UI that was there.
    same("the approvals", ui.approval()?, Asked::Over)?;
    ui.until_turn(Turn::Ended)?;
    same("nobody runs it", running(&mut ui)?, vec![false])?;
    ui.send(Command::Restart)?;
    ui.until_turn(Turn::Idle)?;
    same("the conversation", words(&ui.session), before)?;
    ui.end()?;
    home.wait_for_the_end(&text)?;

    // What a UI hears until its link ends, after the first update.
    let rest = |link: Link| -> Tried<Vec<Update>> {
        let mut rest = Vec::new();
        loop {
            match link.updates.recv_timeout(PATIENCE) {
                Ok(update) => rest.push(update),
                Err(RecvTimeoutError::Disconnected) => return Ok(rest),
                Err(RecvTimeoutError::Timeout) => return Err(format!("no end: {rest:?}")),
            }
        }
    };
    let lost = "세션 프로세스가 끝났습니다. 세션을 다시 열면 이어집니다";
    let lost = || vec![Update::Problem(Text::new(lost))];
    // A process of another build closes a UI that says nothing. The UI hears of it only once.
    let played = Played::new(&home, id.clone())?;
    let link = open();
    let other = || {
        played.accept_as(Hello {
            protocol: 1,
            build: "other".to_owned(),
        })
    };
    drop(other()?);
    let again = other()?;
    let first = link.updates.recv_timeout(PATIENCE).map_err(said)?;
    same("the first update", first, Update::OtherBuild)?;
    played.end(&home)?;
    drop(again);
    same("another build", rest(link)?, lost())?;

    // Killed.
    let played = Played::new(&home, id)?;
    let link = open();
    let mut client = played.accept()?;
    client.send(&played.whole(0, Session::default()))?;
    let first = link.updates.recv_timeout(PATIENCE).map_err(said)?;
    check(matches!(first, Update::Attached { .. }), "at first", &first)?;
    drop((client, played));
    same("killed", rest(link)?, lost())
}

pub(crate) fn cp11_flood_from_pi_keeps_a_ui_out() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [])?;
    // As fast as it can, and long enough that the loop is always behind.
    home.node(&harness(
        &root,
        r#"exec yes "{\"type\":\"extension_ui_request\",\"id\":\"1\",\"method\":\"notify\",\"message\":\"$(printf '%4000s' x)\"}""#,
    )?)?;
    let mut ui = home.open(home.new_session())?;
    // Until the pipe and the queue behind it are full.
    for _ in 0..100 {
        ui.next()?;
    }
    // Other tests run beside this one, so one slow time says nothing. The whole session is
    // written by its first byte; to read it is slow in a debug build, and has nothing to do with
    // the flood.
    let mut waited = Vec::new();
    for _ in 0..3 {
        let (hello, token) = hello(&home, &ui.id)?;
        let begin = Instant::now();
        let mut raw = Raw::connect(&home, &ui.id)?;
        raw.send(&ToSession::Hello { hello, token })?;
        check(raw.receive()?.is_some(), "the hello", &raw.stream)?;
        raw.stream.read_exact(&mut [0]).map_err(said)?;
        waited.push(begin.elapsed());
    }
    let second = Duration::from_secs(1);
    check(waited.iter().any(|one| *one < second), "waited", waited)?;
    Raw::attach(&home, &ui.id)?.send(&ToSession::End)?;
    home.wait_for_the_end(&ui.id)
}

pub(crate) fn cp11_ui_goes_on_after_a_gap_in_the_events() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [])?;
    let played = Played::new(&home, SessionId::new(11))?;
    let whole = |next, notice: &str| {
        let mut session = Session::default();
        drop(step(&mut session, Event::Notice(notice.to_owned())));
        played.whole(next, session)
    };
    let notice = |first, text: &str| ToUi::Events {
        first,
        events: vec![Event::Notice(text.to_owned())],
    };
    let link = connect(
        home.config.clone(),
        Some(Open::Existing(SessionId::new(11).to_string())),
    );
    let greet = |messages: [ToUi; 3]| {
        let mut client = played.accept()?;
        messages
            .iter()
            .try_for_each(|message| client.send(message))?;
        Tried::Ok(client)
    };
    // Number 6 is missing.
    let _first = greet([whole(5, "whole"), notice(5, "five"), notice(7, "seven")])?;
    let _second = greet([whole(8, "again"), notice(8, "eight"), notice(9, "nine")])?;
    let mut seen = Vec::new();
    while seen.len() < 5 {
        seen.push(match link.updates.recv_timeout(PATIENCE).map_err(said)? {
            Update::Attached { session, .. } => format!("{:?}", notices(&session)),
            Update::Event(Event::Notice(text)) => text,
            other => return Err(format!("{other:?} after {seen:?}")),
        });
    }
    let expected = ["[\"whole\"]", "five", "[\"again\"]", "eight", "nine"];
    same("updates", seen, expected.map(str::to_owned).to_vec())
}

fn notices(session: &Session) -> Vec<&str> {
    let items = session.transcript().iter();
    items
        .filter_map(|(_, item)| match item {
            Item::Notice(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

pub(crate) fn cp11_connection_without_the_token_is_answered() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [done()])?;
    let mut ui = home.open(home.new_session())?;
    let (hello, token) = hello(&home, &ui.id)?;
    let greeting = |token: Token| ToSession::Hello {
        hello: hello.clone(),
        token,
    };
    let wrong = [
        encoded(&greeting(Token::new([0; 32])))?,
        encoded(&ToSession::End)?,
        encoded(&ToSession::Submit("let me in".to_owned()))?,
        // More than a hello can have, promised or sent.
        u32::try_from(MAX_HELLO + 1)
            .map_err(said)?
            .to_be_bytes()
            .to_vec(),
        b"GET / HTTP/1.1\r\n\r\n".to_vec(),
        // The right token, and more before it was accepted.
        [
            encoded(&greeting(token.clone()))?,
            encoded(&ToSession::End)?,
        ]
        .concat(),
    ];
    for bytes in wrong {
        let mut raw = Raw::connect(&home, &ui.id)?;
        raw.stream.write_all(&bytes).map_err(said)?;
        let mut answer = Vec::new();
        // An error is an end too: the other side left without reading everything.
        drop(raw.stream.read_to_end(&mut answer));
        same("the answer", answer, Vec::new())?;
    }
    // Nobody who says nothing keeps the others out.
    let silent: Tried<Vec<Raw>> = (0..9).map(|_| Raw::connect(&home, &ui.id)).collect();
    let mut late = home.open(Open::Existing(ui.id.clone()))?;
    drop(silent?);
    ui.turn()?;
    late.until_turn(Turn::Waiting)?;
    late.until_turn(Turn::Idle)?;
    same(
        "the session",
        words(&late.session),
        vec![
            format!("PieCrust: {NO_GIT}"),
            "> go on".to_owned(),
            "done".to_owned(),
        ],
    )?;
    ui.end()
}

fn encoded(message: &ToSession) -> Tried<Vec<u8>> {
    piecrust_protocol::encode(message).map_err(said)
}

pub(crate) fn cp11_prompts_without_end_stop_the_session() -> Tried {
    const PROMPTS: usize = 200;
    let root = Root::new()?;
    let home = Home::new(&root, [])?;
    // A harness that reads nothing, so that every prompt has to be kept somewhere.
    home.node(&harness(&root, "exec sleep 1000")?)?;
    let mut ui = home.open(home.new_session())?;
    let long = "x".repeat(8 << 10);
    let mut raw = Raw::attach(&home, &ui.id)?;
    let (mut taken, mut returned) = (0, 0);
    for _ in 0..PROMPTS {
        raw.send(&ToSession::Submit(long.clone()))?;
        match raw.receive()? {
            Some(ToUi::Events { .. }) => taken += 1,
            Some(ToUi::Returned(text)) if text == long => returned += 1,
            other => return Err(format!("{other:?} after {taken} and {returned}")),
        }
    }
    check(
        taken > 0 && returned > PROMPTS / 2,
        "taken",
        (taken, returned),
    )?;
    // One that is too long never gets as far, and a second hello ends the connection.
    raw.send(&ToSession::Submit("y".repeat(MAX_PROMPT + 1)))?;
    check(
        matches!(raw.receive()?, Some(ToUi::Returned(_))),
        "a prompt that is too long",
        &raw.stream,
    )?;
    raw.send(&ToSession::Hello {
        hello: hello_again(&home, &ui)?,
        token: Token::new([0; 32]),
    })?;
    same("after a second hello", raw.receive()?, None)?;
    // The session has survived all of it.
    ui.until_turn(Turn::Waiting)?;
    ui.end()
}

fn hello_again(home: &Home, ui: &Ui) -> Tried<piecrust_protocol::Hello> {
    hello(home, &ui.id).map(|(hello, _)| hello)
}

pub(crate) fn cp11_start_that_fails_gives_no_reason() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [])?;
    let config = || home.config.clone();
    let said_once = |what: &str, told: Vec<String>, expected: &[&str]| {
        let whole = matches!(&*told, [one] if expected.iter().all(|part| one.contains(part)));
        check(whole, what, told)
    };

    let mut missing = config();
    missing.program = root.0.join("piecrust-session");
    let build = "cargo build --workspace";
    said_once(
        "no program",
        told(missing, home.new_session())?,
        &["piecrust-session", build],
    )?;
    let beside = Config::beside_this_program().err();
    check(
        beside
            .as_ref()
            .is_some_and(|problem| problem.contains(build)),
        "nothing beside this program",
        beside,
    )?;

    // One name less than the longest path that a socket can have fits, and is tested by every
    // other test here.
    let mut long = config();
    long.home = root.0.join("h".repeat(100));
    fs::create_dir(&long.home).map_err(said)?;
    said_once(
        "a long home",
        told(long, home.new_session())?,
        &["홈 폴더의 경로가 길어서"],
    )?;

    let unknown = Open::Existing("0123456789abcdef".to_owned());
    said_once(
        "no such session",
        told(config(), unknown)?,
        &["세션이 없습니다"],
    )?;
    let forged = Open::Existing("../../../../tmp/x".to_owned());
    said_once("no id", told(config(), forged)?, &["세션이 없습니다"])?;

    let workspace = root.0.join("not there");
    said_once(
        "no workspace",
        told(config(), Open::New(workspace.clone()))?,
        &["not there"],
    )?;

    // Refused by the session process itself, after the UI has connected.
    let policy = home.places.policy(&home.place.path("ws"));
    let private = home.places.kept().strip_prefix(&root.0).map_err(said)?;
    home.place.private(private.to_str().ok_or("not UTF-8")?)?;
    fs::create_dir_all(&policy).map_err(said)?;
    outside(
        "/bin/chmod",
        &["-R", "go=", policy.to_str().ok_or("not UTF-8")?],
        &root.0,
    )?;
    fs::write(policy.join("policy.toml"), "read_path = []\n").map_err(said)?;
    said_once(
        "a policy that is not understood",
        told(config(), home.new_session())?,
        &["'read_path'라는 설정은 없습니다"],
    )
}

pub(crate) fn cp11_list_shows_another_session_than_there_is() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [done(), done()])?;
    let mut old = home.open(home.new_session())?;
    old.submit(&format!("the first {}", "x".repeat(1000)))?;
    old.until_turn(Turn::Idle)?;
    old.end()?;
    home.wait_for_the_end(&old.id)?;
    // Nobody ever said anything in this one.
    let mut empty = home.open(home.new_session())?;
    let shown = list(&mut empty)?;
    same("both", shown.len(), 2)?;
    let entry = |id: &str| {
        let found = shown.iter().find(|entry| entry.id.as_str() == id);
        found.ok_or(format!("{id} is missing from {shown:#?}"))
    };
    let (first, second) = (entry(&old.id)?, entry(&empty.id)?);
    same("running", (first.running, second.running), (false, true))?;
    let workspace = home.place.text("ws");
    same("the workspace", first.workspace.as_str(), &*workspace)?;
    let prompt = first.first_prompt.as_str();
    check(
        prompt.starts_with("the first xxx") && prompt.len() == 200,
        "the beginning of the prompt",
        prompt,
    )?;
    same("no prompt", second.first_prompt.as_str(), "")?;
    check(
        second.last_used >= first.last_used && first.last_used > 1_700_000_000,
        "the times",
        &shown,
    )?;
    let empty_id = empty.id.clone();
    empty.end()?;
    home.wait_for_the_end(&empty_id)?;

    // What lies there and is no session hides nothing.
    let sessions = home.places.sessions();
    fs::create_dir(sessions.join("not a session")).map_err(said)?;
    fs::create_dir(sessions.join("ffffffffffffffff")).map_err(said)?;
    fs::write(sessions.join("ffffffffffffffff/about.json"), "{").map_err(said)?;
    // A UI may begin with the list.
    let link = connect(home.config.clone(), None);
    link.commands
        .try_send(Command::ListSessions)
        .map_err(said)?;
    let first = link.updates.recv_timeout(PATIENCE).map_err(said)?;
    let Update::Sessions(shown) = first else {
        return Err(format!("no list: {first:?}"));
    };
    let ids: Vec<&str> = shown.iter().map(|entry| entry.id.as_str()).collect();
    same("after the empty one is over", ids, vec![&*old.id])?;
    let open = Command::Open(Open::Existing(old.id.clone()));
    link.commands.try_send(open).map_err(said)?;
    let mut ui = Ui::attached(link)?;
    ui.end()
}

/// The session process is killed while nobody knows yet whether pi took the prompt, and right after
/// pi has taken it.
pub(crate) fn issue_206_prompt_is_lost_or_looks_unsent_after_a_kill() -> Tried {
    let took = r#"started
        echo '{"type":"agent_start"}'
        echo '{"type":"message_end","message":{"role":"user","content":"고쳐 줘"}}'"#;
    for (script, taken) in [("", false), (took, true)] {
        let root = Root::new()?;
        let home = Home::new(&root, [])?;
        let hangs = format!("read -r prompt\n{script}\nexec sleep 1000");
        home.node(&harness(&root, &hangs)?)?;
        let id = SessionId::new(4);
        let existing = || Open::Existing(id.to_string());
        let mut process = home.serve(&id, true)?;
        let ui = home.open(existing())?;
        ui.send(Command::Submit("고쳐 줘".into()))?;
        let view = home.kept(id.as_str(), "view.json");
        let kept = || -> Option<Session> { serde_json::from_slice(&fs::read(&view).ok()?).ok() };
        until_free(Instant::now() + PATIENCE, "the prompt on the disk", || {
            let is_user = |(_, item): (_, &Item)| matches!(item, Item::User(_));
            let said = |session: &Session| session.transcript().iter().any(is_user);
            Ok(kept()
                .is_some_and(|session| session.is_unsure() != taken && said(&session) == taken))
        })?;
        signal(&mut process, "-KILL")?;
        drop(ui);

        // Twice: it is told once.
        for _ in 0..2 {
            let mut ui = home.open(existing())?;
            let untaken = if taken { vec![] } else { vec!["고쳐 줘"] };
            same(
                "untaken",
                ui.session.untaken().iter().map(String::as_str).collect(),
                untaken,
            )?;
            let said = words(&ui.session);
            let prompts = said.iter().filter(|line| line.contains("고쳐 줘"));
            let prompts: Vec<_> = prompts.map(|line| line.starts_with('>')).collect();
            same("in the conversation", prompts, vec![taken])?;
            ui.end()?;
        }
    }
    Ok(())
}
