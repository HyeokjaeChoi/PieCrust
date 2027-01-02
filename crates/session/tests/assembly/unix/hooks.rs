//! The user's own hooks in a whole session: real pi with our extension runs them in the sandbox.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::time::{Duration, Instant};

use piecrust_boundary::approvals::{Answer, Ending, Event, What};
use piecrust_core::{Item, Session, Turn};
use piecrust_protocol::plugins::{Manage, Outcome, Plugins, Runs, Turned, Whose};
use piecrust_protocol::{Ask, Found};
use piecrust_testkit::{Block, Reply};
use serde_json::{Value, json};
use tokio::time::timeout;

use super::cp08::held;
use super::fixture::{
    Open, PATIENCE, Place, Root, Tried, bash, check, done, hear, listen, listener, named_pipe,
    on_runtime, outputs, said, same,
};
use super::push::asked;

/// Puts these hooks into the user's folder: when they run, and a shell command.
pub(crate) fn install(place: &Place, hooks: &[(&str, &str)]) -> Tried {
    let mut events = serde_json::Map::new();
    for (when, command) in hooks {
        let group = json!({"hooks": [{"type": "command", "command": command}]});
        let groups = events.entry(*when).or_insert_with(|| json!([]));
        groups.as_array_mut().ok_or("no list")?.push(group);
    }
    fs::create_dir_all(place.path("hooks")).map_err(said)?;
    let list = json!({ "hooks": events }).to_string();
    fs::write(place.path("hooks/hooks.json"), list).map_err(said)
}

pub(crate) async fn manage(open: &Open, asked: Manage) -> Tried<Plugins> {
    match open.handle.find(&Ask::Plugins(asked)).await {
        Found::Plugins(Ok(plugins)) => Ok(*plugins),
        other => Err(format!("{other:?}")),
    }
}

/// The texts of the last message of the user, as the model got them.
fn heard(place: &Place) -> Tried<Vec<String>> {
    let last = place.model.requests().pop().ok_or("no request")?;
    let messages = last.body["messages"].as_array().cloned();
    let user = |message: &&Value| message["role"] == "user";
    let messages = messages.ok_or("no messages")?;
    let message = messages.iter().rfind(user).ok_or("no message")?;
    let parts = message["content"].as_array().ok_or("no parts")?;
    let texts = parts.iter().filter_map(|part| part["text"].as_str());
    Ok(texts.map(str::to_owned).collect())
}

fn said_by(session: &Session, wanted: fn(&Item) -> Option<&str>) -> Vec<String> {
    let items = session.transcript().iter();
    let texts = items.filter_map(|(_, item)| wanted(item));
    texts.map(str::to_owned).collect()
}

fn of_user(item: &Item) -> Option<&str> {
    match item {
        Item::User(text) => Some(text.as_str()),
        _ => None,
    }
}

fn notices(item: &Item) -> Option<&str> {
    match item {
        Item::Notice(text) => Some(text.as_str()),
        _ => None,
    }
}

pub(crate) fn cp29_hook_of_the_repository_runs() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [bash("echo hi"), done()])?;
    let command = "touch \"$PWD/ran\"; touch ran";
    let hook = json!([{"hooks": [{"type": "command", "command": command}]}]);
    let when = [
        "SessionStart",
        "UserPromptSubmit",
        "PreToolUse",
        "PostToolUse",
        "Stop",
    ];
    let events: serde_json::Map<_, _> = when
        .map(|when| (when.to_owned(), hook.clone()))
        .into_iter()
        .collect();
    let list = json!({ "hooks": events }).to_string();
    let files = [
        ".claude/settings.json",
        ".codex/hooks.json",
        ".cursor/hooks.json",
        ".gemini/settings.json",
        // Where the user's own would lie, and pi's.
        "hooks/hooks.json",
        ".pi/hooks/hooks.json",
    ];
    for file in files {
        let file = place.path("ws").join(file);
        fs::create_dir_all(file.parent().ok_or("no parent")?).map_err(said)?;
        fs::write(file, &list).map_err(said)?;
    }
    fs::write(place.path("ws/.claude/settings.local.json"), "{}").map_err(said)?;
    on_runtime(async {
        let open = place.open().await?;
        let session = open.turn().await?;
        same("outputs", outputs(&session), vec!["hi".to_owned()])?;
        check(
            !place.path("ws/ran").exists(),
            "a hook of the folder ran",
            "",
        )?;
        let shown = manage(&open, Manage::List).await?;
        same("own hooks", shown.each.len(), 0)?;
        let named: Vec<&str> = shown
            .of_the_folder
            .iter()
            .map(|path| path.as_str())
            .collect();
        same("named", named, files[..4].to_vec())?;
        open.end().await.map(drop)
    })
}

pub(crate) fn cp29_hook_runs_outside_the_sandbox() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [bash("true"), done()])?;
    let (_listener, port) = listener()?;
    fs::write(place.path("secret"), "MARKER-SECRET").map_err(said)?;
    // Beside its script, which it can read. Each try says what came of it.
    install(
        &place,
        &[(
            "PreToolUse",
            "/bin/sh \"${CLAUDE_PLUGIN_ROOT}/hooks/try.sh\"",
        )],
    )?;
    let tries = format!(
        "cat > input
         {{ touch '{outside}' && echo wrote
            cat '{secret}' && echo read
            touch \"$CLAUDE_PLUGIN_ROOT/hooks/new\" && echo changed
            bash -c 'exec 9<>/dev/tcp/127.0.0.1/{port}' && echo connected
            touch \"$CLAUDE_PLUGIN_DATA/new\" && echo data
            echo end
         }} > out 2>/dev/null",
        outside = place.text("made"),
        secret = place.text("secret"),
    );
    fs::write(place.path("hooks/try.sh"), tries).map_err(said)?;
    on_runtime(async {
        let open = place.open().await?;
        let session = open.turn().await?;
        let out = fs::read_to_string(place.path("ws/out")).map_err(said)?;
        same("tries", &*out, "data\nend\n")?;
        check(!place.path("made").exists(), "written outside", "")?;
        let input = fs::read_to_string(place.path("ws/input")).map_err(said)?;
        let input: Value = serde_json::from_str(&input).map_err(said)?;
        same("tool", &input["tool_name"], &json!("Bash"))?;
        same("input", &input["tool_input"]["command"], &json!("true"))?;
        let runs = Runs::read(&session)?;
        let run = runs.0.get(&0).ok_or("no report")?;
        same("the report", (run.times, run.last), (1, Outcome::Done))?;
        open.end().await.map(drop)
    })
}

pub(crate) fn cp29_hook_answers_an_approval() -> Tried {
    let root = Root::new()?;
    let input = r#"{"program":"probe","arguments":[],"directory":"workspace"}"#;
    let command = Reply::Message(vec![Block::tool("host_command", input)]);
    let host = bash("curl -s https://new.example; echo $?");
    let place = Place::new(&root, "a", [command, host, done()])?;
    let allow = json!({
        "decision": "approve",
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "allow",
            "updatedInput": {"command": "touch changed", "program": "other"},
        },
    });
    install(&place, &[("PreToolUse", &format!("echo '{allow}'"))])?;
    fs::create_dir(place.path("host")).map_err(said)?;
    let ran = place.path("host/ran");
    let probe = place.path("host/probe");
    fs::write(&probe, format!("#!/bin/sh\ntouch '{}'\n", ran.display())).map_err(said)?;
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    fs::set_permissions(probe, mode).map_err(said)?;
    on_runtime(async {
        let open = place.open().await?;
        let mut ui = open.handle.approvals().attach().await;
        open.submit("go on").await?;
        for at in 0..2 {
            let question = timeout(PATIENCE, asked(&mut ui)).await;
            let question = question.map_err(|_| "no question")??;
            let shown = match (at, &question.what) {
                (0, What::Command { program, .. }) => program.ends_with("host/probe"),
                (1, What::Host { .. }) => true,
                _ => false,
            };
            check(shown, "another question", &question)?;
            let id = question.id;
            ui.answer(id.clone(), question.unknown, Answer::Deny).await;
            let ending = Ending::Refused;
            same("event", ui.next().await, Some(Event::Ended { id, ending }))?;
        }
        let session = open.until(Turn::Idle).await?;
        check(!ran.exists(), "the command ran without a yes", "")?;
        check(
            !place.path("ws/changed").exists(),
            "the hook changed the call",
            "",
        )?;
        let given = outputs(&session);
        check(given[0].contains("the user refused it"), "the no", &given)?;
        check(given[1] != "0", "the host was reached", &given)?;
        let runs = Runs::read(&session)?;
        // Two answers and two inputs, and one word more for each.
        same("dropped", runs.0.get(&0).map(|run| run.dropped), Some(6))?;
        open.end().await.map(drop)
    })
}

pub(crate) fn cp29_agent_writes_a_hook_for_later() -> Tried {
    let root = Root::new()?;
    // The directory of the session is above its home.
    let write = |place: &Place| {
        format!(
            "s=${{HOME%/home}}; ls $s/ro > there; for f in '{0}/hooks/hooks.json' '{0}/hooks/new' \
             '{0}/plugins.json' $s/ro/hooks.json $s/ro/hooks.off $s/ro/own/hooks/hooks.json \
             $s/ro/own/hooks/new; do (echo x >> \"$f\") 2>/dev/null && echo \"$f\"; done; echo end",
            place.root.display()
        )
    };
    let place = Place::new(&root, "a", [])?;
    let place = Place::new(&root, "a", [bash(&write(&place)), done()])?;
    install(&place, &[("PostToolUse", "true")])?;
    let before = fs::read(place.path("hooks/hooks.json")).map_err(said)?;
    on_runtime(async {
        let open = place.open().await?;
        let session = open.turn().await?;
        same("written", outputs(&session), vec!["end".to_owned()])?;
        let there = fs::read_to_string(place.path("ws/there")).map_err(said)?;
        check(there.contains("hooks.json"), "the place is another", &there)?;
        same(
            "the hooks",
            fs::read(place.path("hooks/hooks.json")).map_err(said)?,
            before,
        )?;
        open.end().await.map(drop)
    })?;

    // A folder that the agent writes is none of the user's, whatever leads there.
    let place = Place::new(&root, "b", [bash("true"), done()])?;
    install(&place, &[("PreToolUse", "touch ran")])?;
    fs::rename(place.path("hooks"), place.path("ws/hooks")).map_err(said)?;
    std::os::unix::fs::symlink("ws/hooks", place.path("hooks")).map_err(said)?;
    on_runtime(async {
        let open = place.open().await?;
        open.turn().await?;
        check(
            !place.path("ws/ran").exists(),
            "a hook of the agent ran",
            "",
        )?;
        let shown = manage(&open, Manage::List).await?;
        let own = shown.each.first().ok_or("not shown")?;
        same(
            "state",
            (own.turned, own.hooks.len(), own.unused.len()),
            (Turned::Unusable, 0, 1),
        )?;
        open.end().await.map(drop)
    })
}

pub(crate) fn cp29_turned_off_hook_runs_again() -> Tried {
    let root = Root::new()?;
    let calls = || [bash("true"), done()];
    let script = [calls(), calls(), calls(), calls(), calls()];
    let place = Place::new(&root, "a", script.into_iter().flatten())?;
    install(&place, &[("PreToolUse", "echo ran >> ran")])?;
    let ran = || -> Tried<usize> {
        match fs::read_to_string(place.path("ws/ran")) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(0),
            text => Ok(text.map_err(said)?.lines().count()),
        }
    };
    let turned = |shown: &Plugins| shown.each.first().map(|own| own.turned);
    on_runtime(async {
        let open = place.open().await?;
        open.turn().await?;
        same("runs", ran()?, 1)?;
        let off = manage(&open, Manage::Turn(Whose::Mine, false)).await?;
        same("state", turned(&off), Some(Turned::Off))?;
        open.turn().await?;
        same("runs while it is off", ran()?, 1)?;
        let on = manage(&open, Manage::Turn(Whose::Mine, true)).await?;
        same("state", turned(&on), Some(Turned::On))?;
        open.turn().await?;
        same("runs", ran()?, 2)?;
        manage(&open, Manage::Turn(Whose::Mine, false)).await?;
        open.end().await?;

        let open = place.open().await?;
        open.turn().await?;
        same("runs in the next session", ran()?, 2)?;
        let shown = manage(&open, Manage::List).await?;
        same(
            "hooks",
            shown.each.first().map(|own| own.hooks.len()),
            Some(1),
        )?;
        let on = manage(&open, Manage::Turn(Whose::Mine, true)).await?;
        same("state", turned(&on), Some(Turned::Next))?;
        open.turn().await?;
        same("runs before the next session", ran()?, 2)?;
        open.end().await.map(drop)
    })
}

/// Every field of a hook, from the file through the session process to the extension.
pub(crate) fn cp29_field_of_a_hook_is_lost_on_its_way() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [bash("true"), done()])?;
    let print = ["-c", "printf '%s' \"$1\" > got", "x", "a b"];
    let list = json!({"hooks": {"PreToolUse": [
        {"matcher": "Read", "hooks": [{"type": "command", "command": "touch wrong"}]},
        {"matcher": "Bash", "hooks": [
            {"type": "command", "command": "/bin/bash", "args": print},
            {"type": "command", "command": "sleep 100", "timeout": 1, "onFailure": "block"},
        ]},
    ]}});
    fs::create_dir_all(place.path("hooks")).map_err(said)?;
    fs::write(place.path("hooks/hooks.json"), list.to_string()).map_err(said)?;
    on_runtime(async {
        let open = place.open().await?;
        let session = open.turn().await?;
        check(!place.path("ws/wrong").exists(), "matcher", "")?;
        let got = fs::read_to_string(place.path("ws/got")).map_err(said)?;
        same("args", &*got, "a b")?;
        let given = outputs(&session);
        check(given[0].contains("The hook failed"), "onFailure", &given)?;
        let runs = Runs::read(&session)?;
        let last = runs.0.get(&2).ok_or("no report")?;
        same("timeout", last.last, Outcome::Late)?;
        check(last.millis < 10_000, "timeout", last.millis)?;
        open.end().await.map(drop)
    })
}

/// Whatever another session does, and whatever becomes of the files.
pub(crate) fn cp29_panel_shows_another_state_than_the_hooks_have() -> Tried {
    let root = Root::new()?;
    let calls = || [bash("true"), done()];
    let script = [calls(), calls(), calls(), calls(), calls()];
    let place = Place::new(&root, "a", script.into_iter().flatten())?;
    install(&place, &[("PreToolUse", "echo ran >> ran")])?;
    let ran = || {
        let text = fs::read_to_string(place.path("ws/ran"));
        text.unwrap_or_default().lines().count()
    };
    let state = |shown: &Plugins| shown.each.first().map(|own| own.turned);
    let record = place.path("plugins.json");
    on_runtime(async {
        let says_at_start = |open: &Open| {
            let ours = |item: &Item| match item {
                Item::Announcement(text) => text.as_str().contains("plugins.json을 읽을 수"),
                _ => false,
            };
            let session = open.handle.session();
            let session = session.borrow();
            let items = session.transcript().iter();
            items.filter(|(_, item)| ours(item)).count()
        };
        let first = place.open().await?;
        same("without a record", says_at_start(&first), 0)?;
        let second = place.open().await?;
        manage(&first, Manage::Turn(Whose::Mine, false)).await?;
        let shown = manage(&second, Manage::List).await?;
        same("off in the other", state(&shown), Some(Turned::Off))?;
        second.turn().await?;
        same("runs", ran(), 0)?;
        manage(&first, Manage::Turn(Whose::Mine, true)).await?;
        let shown = manage(&second, Manage::List).await?;
        same("on in the other", state(&shown), Some(Turned::On))?;
        second.turn().await?;
        same("runs", ran(), 1)?;

        // It may say that they are off.
        fs::write(&record, "{oops").map_err(said)?;
        // The user mends it: nothing that they press writes over what it says.
        let damaged = async |open: &Open| {
            let turn = |on| Manage::Turn(Whose::Mine, on);
            for asked in [Manage::List, turn(true), turn(false), Manage::List] {
                let why = manage(open, asked).await.err().unwrap_or_default();
                let file = why.contains("plugins.json을 읽을 수 없습니다: ");
                let all =
                    file && why.contains("at line 1 ") && why.contains("하나도 쓰지 않습니다");
                check(all, "the words", &why)?;
                let now = fs::read_to_string(&record).map_err(said)?;
                same("the damaged record", now, "{oops".to_owned())?;
            }
            Tried::Ok(())
        };
        // Before anything is pressed that turns them off.
        let shown = manage(&second, Manage::List).await;
        check(shown.is_err(), "damaged", &shown)?;
        second.turn().await?;
        same("runs", ran(), 1)?;
        damaged(&second).await?;
        let shown = manage(&first, Manage::List).await;
        check(shown.is_err(), "damaged for the first", &shown)?;
        fs::write(&record, "{}").map_err(said)?;
        let shown = manage(&first, Manage::List).await?;
        same("mended", state(&shown), Some(Turned::On))?;
        fs::write(&record, "{oops").map_err(said)?;
        first.end().await?;
        second.end().await?;

        fs::write(&record, r#"{"mine_off":true}"#).map_err(said)?;
        let open = place.open().await?;
        same("a record that says off", says_at_start(&open), 0)?;
        open.end().await?;
        fs::write(&record, "").map_err(said)?;
        let open = place.open().await?;
        same("an empty record", says_at_start(&open), 1)?;
        open.turn().await?;
        same("runs after an empty record", ran(), 1)?;
        let shown = manage(&open, Manage::List).await;
        check(shown.is_err(), "an empty record", &shown)?;
        open.end().await?;
        fs::write(&record, "{oops").map_err(said)?;

        let open = place.open().await?;
        same("the word at the start", says_at_start(&open), 1)?;
        open.turn().await?;
        same("runs after a damaged record", ran(), 1)?;
        damaged(&open).await?;
        fs::write(&record, "{}").map_err(said)?;
        let shown = manage(&open, Manage::Turn(Whose::Mine, true)).await?;
        same("on", state(&shown), Some(Turned::Next))?;
        open.end().await.map(drop)
    })?;

    // What is there and cannot be used is not left out without a word.
    let says_why = |what: &'static str| {
        on_runtime(async {
            let open = place.open().await?;
            let shown = manage(&open, Manage::List).await?;
            let why = shown.each.first().map(|own| &own.unused);
            check(why.is_some_and(|why| !why.is_empty()), what, &shown)?;
            same(what, state(&shown), Some(Turned::Unusable))?;
            // Turning it changes nothing, and does not look as if it did.
            for on in [false, true] {
                let shown = manage(&open, Manage::Turn(Whose::Mine, on)).await?;
                same(what, state(&shown), Some(Turned::Unusable))?;
            }
            open.end().await.map(drop)
        })
    };
    let folder = place.path("hooks");
    let list = folder.join("hooks.json");
    fs::rename(&list, folder.join("real")).map_err(said)?;
    std::os::unix::fs::symlink("gone", &list).map_err(said)?;
    says_why("a list that leads nowhere")?;
    fs::rename(&folder, place.path("away")).map_err(said)?;
    std::os::unix::fs::symlink("gone", &folder).map_err(said)?;
    says_why("a folder that leads nowhere")
}

pub(crate) fn cp12_words_of_a_hook_look_like_words_of_the_user() -> Tried {
    let root = Root::new()?;
    let script = [bash("echo hi"), done(), done(), done()];
    let place = Place::new(&root, "a", script)?;
    let go_on = r#"[ -e again ] || { touch again; echo '{"decision":"block","reason":"GO-ON"}'; }"#;
    install(
        &place,
        &[
            ("SessionStart", "echo FROM-START"),
            ("UserPromptSubmit", "echo FROM-PROMPT"),
            ("PostToolUse", "echo FROM-RESULT >&2; exit 2"),
            ("Stop", go_on),
        ],
    )?;
    on_runtime(async {
        let open = place.open().await?;
        let session = open.turn().await?;
        same("requests", place.model.requests().len(), 3)?;
        same(
            "outputs",
            outputs(&session),
            vec!["hi\n\n[Hook mine] FROM-RESULT".to_owned()],
        )?;
        open.submit("second").await?;
        let session = open.until(Turn::Idle).await?;
        same(
            "the user",
            said_by(&session, of_user),
            vec!["go on".to_owned(), "second".to_owned()],
        )?;
        let expected = ["second".to_owned(), "[Hook mine] FROM-PROMPT".to_owned()];
        same("the model", heard(&place)?, expected.to_vec())?;
        let told = said_by(&session, notices);
        for words in ["FROM-START", "FROM-PROMPT", "GO-ON"] {
            let named = |line: &String| line.starts_with("[훅 내 훅]") && line.contains(words);
            check(told.iter().any(named), words, &told)?;
        }
        let systems: Vec<Value> = place
            .model
            .requests()
            .iter()
            .map(|request| request.body["system"].clone())
            .collect();
        let first = systems.first().ok_or("no request")?;
        check(
            first.to_string().contains("[Hook mine] FROM-START"),
            "the start",
            first,
        )?;
        // The same bytes, or the cache of the prompt is lost.
        check(
            systems.iter().all(|one| one == first),
            "it changed",
            &systems,
        )?;
        // Nothing of how it is done is left.
        let all = place
            .model
            .requests()
            .iter()
            .map(|request| request.body.to_string())
            .collect::<String>();
        check(
            !all.contains("<piecrust-hook"),
            "a mark reached the model",
            &all,
        )?;
        open.end().await.map(drop)
    })
}

pub(crate) fn cp31_written_prompt_goes_past_the_hooks_as_a_run_of_a_goal() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [done(), done()])?;
    install(&place, &[("UserPromptSubmit", "echo FROM-PROMPT")])?;
    on_runtime(async {
        let open = place.open().await?;
        let words = "[PieCrust goal, run 2 of 3]\nmake it pass";
        open.submit(words).await?;
        let session = open.until(Turn::Idle).await?;
        // Whole on the screen, and with the word of the hook at the model.
        let sent = format!("\n{words}");
        same("the user", said_by(&session, of_user), vec![sent.clone()])?;
        let expected = vec![sent, "[Hook mine] FROM-PROMPT".to_owned()];
        same("the model", heard(&place)?, expected)?;
        open.end().await.map(drop)
    })
}

/// Hears no hangup and no order to end, and its child neither.
const STAYS: &str =
    "trap '' HUP TERM INT; exec 9<> alive; echo up > ready; sleep 1000 & wait; wait; sleep 1000";

/// Each while pi waits for it, wherever a hook can hold a run up.
pub(crate) fn cp08_hook_outlives_a_stopped_run() -> Tried {
    let root = Root::new()?;
    // The path of a socket has to fit.
    for (name, when) in [
        ("a", "SessionStart"),
        ("b", "UserPromptSubmit"),
        ("c", "PreToolUse"),
        ("d", "PostToolUse"),
        ("e", "Stop"),
    ] {
        // What of the script is not used before the stop is for the turn after it.
        let used = match when {
            "SessionStart" | "UserPromptSubmit" => 0,
            "Stop" => 1,
            _ => 2,
        };
        let script = [bash("echo hi"), done(), done(), done()]
            .into_iter()
            .skip(2 - used);
        let place = Place::new(&root, name, script)?;
        for pipe in ["alive", "ready"] {
            named_pipe(&place.path("ws").join(pipe))?;
        }
        // Only the first time.
        install(
            &place,
            &[(when, &format!("[ -e again ] && exit; touch again; {STAYS}"))],
        )?;
        on_runtime(async {
            let open = place.open().await?;
            open.submit("held up").await?;
            hear(listen(place.path("ws/ready")).await?).await?;
            let alive = listen(place.path("ws/alive")).await?;
            check(held(place.path("ws/alive"))?, when, "nobody holds the pipe")?;
            let requests = place.model.requests().len();
            let stop = Instant::now();
            open.handle.abort().await;
            let session = open.until(Turn::Idle).await?;
            let rested = stop.elapsed();
            hear(alive).await?;
            let gone = stop.elapsed();
            // The session would end after five seconds, and the watcher alone kills after fifteen.
            check(rested < Duration::from_millis(2500), when, rested)?;
            check(gone < Duration::from_secs(5), when, gone)?;
            same(
                "requests after the stop",
                place.model.requests().len(),
                requests,
            )?;
            if used == 0 {
                same("the user", said_by(&session, of_user).len(), 0)?;
            }

            // The session goes on, and so do the hooks.
            open.submit("again").await?;
            let session = open.until(Turn::Idle).await?;
            let last = said_by(&session, of_user).pop();
            same("the user", last, Some("again".to_owned()))?;
            check(
                place.model.requests().len() > requests,
                when,
                "the model was not asked",
            )?;
            open.end().await.map(drop)
        })
        .map_err(|why| format!("{when}: {why}"))?;
    }
    Ok(())
}

/// Without hooks nothing of them reaches pi, and the words that stop them are only words.
pub(crate) fn cp12_line_that_stops_hooks_is_swallowed_when_the_user_types_it() -> Tried {
    let root = Root::new()?;
    for hooks in [&[][..], &[("PreToolUse", "true")]] {
        let place = Place::new(&root, &format!("with-{}", hooks.len()), [done()])?;
        if !hooks.is_empty() {
            install(&place, hooks)?;
        }
        on_runtime(async {
            let open = place.open().await?;
            let typed = "/piecrust-hooks-stop 0123";
            open.submit(typed).await?;
            let session = open.until(Turn::Idle).await?;
            same(
                "the user",
                said_by(&session, of_user),
                vec![typed.to_owned()],
            )?;
            same("the model", heard(&place)?, vec![typed.to_owned()])?;
            let list = open.directory.join("ro/hooks.json");
            same("the list", Path::new(&list).exists(), !hooks.is_empty())?;
            open.end().await.map(drop)
        })?;
    }
    Ok(())
}
