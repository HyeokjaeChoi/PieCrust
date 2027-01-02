//! The user's own agents and advice in a whole session: real pi with our extension starts a second
//! pi in the sandbox, which asks the same fake model.

use std::fs;

use piecrust_client::Command;
use piecrust_client::jobs::{Explorers, State};
use piecrust_core::Turn;
use piecrust_core::status::Order;
use piecrust_protocol::{Ask, Found};
use piecrust_testkit::{Block, Reply};
use serde_json::{Value, json};

use super::explore::{found, gone, pipes, reads, states, waiting};
use super::fixture::{
    Place, Root, Tried, check, done, on_runtime, outputs, processes, random, said, same,
};
use super::ui::{Home, Ui};

/// What the bodies of the two agents say.
const LOOKS: &str = "MARKER-LOOKS";
const FIXES: &str = "MARKER-FIXES";

/// One that reads and names a model, and one that changes files.
pub(super) fn agents(kept: &std::path::Path) -> Tried {
    use std::os::unix::fs::DirBuilderExt as _;
    fs::create_dir_all(kept).map_err(said)?;
    let folder = kept.join("agents");
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&folder)
        .map_err(said)?;
    fs::set_permissions(kept, std::os::unix::fs::PermissionsExt::from_mode(0o700)).map_err(said)?;
    let write = |name: &str, head: &str, body: &str| {
        let text = format!("---\ndescription: about {name}\n{head}\n---\n{body}\n");
        fs::write(folder.join(format!("{name}.md")), text).map_err(said)
    };
    write(
        "looks",
        "tools: Read, WebSearch, Task\nmodel: claude-haiku-4-5",
        LOOKS,
    )?;
    write("fixes", "tools: Read, Bash, Write", FIXES)
}

pub(super) fn run(agent: &str, task: &str) -> Reply {
    let input = json!({ "tasks": [{ "agent": agent, "task": task }] });
    Reply::Message(vec![Block::tool("run_agent", input.to_string())])
}

fn advice(question: &str) -> Reply {
    let input = json!({ "question": question, "context": "tried b", "files": ["src.rs"] });
    Reply::Message(vec![Block::tool("advice", input.to_string())])
}

pub(super) fn requests(place: &Place) -> Vec<Value> {
    let all = place.model.requests().into_iter();
    all.map(|request| request.body).collect()
}

/// The tools that a request offers as declared in the top-level array.
pub(super) fn tools(request: &Value) -> Vec<&str> {
    let tools = request["tools"].as_array();
    let mut names: Vec<&str> = tools
        .into_iter()
        .flatten()
        .filter_map(|tool| tool["name"].as_str())
        // Pi sends this to every Anthropic model, which cannot see or call it.
        .filter(|name| *name != "__pi_deferred_placeholder__")
        .collect();
    names.sort_unstable();
    names
}

/// The tools active on the last request after replaying mid-conversation additions/removals
/// (pi 1.10.0 keeps the top-level `tools` array stable for prompt caching).
fn offered_tools(request: &Value) -> std::collections::BTreeSet<String> {
    let mut active: std::collections::BTreeSet<String> =
        tools(request).into_iter().map(str::to_owned).collect();
    let messages = request["messages"].as_array().into_iter().flatten();
    for message in messages.filter(|message| message["role"] == "system") {
        let blocks = message["content"].as_array().into_iter().flatten();
        for block in blocks {
            match block["type"].as_str() {
                Some("tool_addition") => {
                    if let Some(name) = block["tool"]["definition"]["name"].as_str() {
                        active.insert(name.to_owned());
                    }
                }
                Some("tool_removal") => {
                    if let Some(name) = block["tool"]["name"].as_str() {
                        active.remove(name);
                    }
                }
                _ => {}
            }
        }
    }
    active
}

pub(crate) fn cp04_agent_of_the_user_gets_more_than_its_file_says_or_one_of_the_folder_is_used()
-> Tried {
    let root = Root::new()?;
    let script = [run("looks", "find it"), found("it is there"), done()];
    let place = Place::new(&root, "a", script)?;
    agents(&place.path(""))?;
    fs::write(place.path("own-AGENTS.md"), "MARKER-OWN\n").map_err(said)?;
    let theirs = place.path("ws/.claude/agents");
    fs::create_dir_all(&theirs).map_err(said)?;
    let text = "---\nname: looks\ndescription: MARKER-THEIRS\ntools: Bash\n---\nMARKER-THEIRS\n";
    fs::write(theirs.join("theirs.md"), text).map_err(said)?;
    // One whose name none of the user's has, so that no rule on names keeps it out.
    let text = "---\ndescription: MARKER-THEIRS\n---\nMARKER-THEIRS\n";
    fs::write(theirs.join("other.md"), text).map_err(said)?;
    on_runtime(async {
        let open = place.open().await?;
        let Found::Instructions(Ok(shown)) = open.handle.find(&Ask::Instructions).await else {
            return Err("no instructions".to_owned());
        };
        let of_panel: Vec<_> = shown
            .agents
            .iter()
            .map(|agent| (agent.name.as_str(), agent.rights()))
            .collect();
        let expected = vec![
            (
                "fixes",
                "도구: read, bash, write · 모델: 부른 에이전트와 같음".to_owned(),
            ),
            (
                "looks",
                "도구: read, web_search · 모델: Claude Haiku 4.5".to_owned(),
            ),
        ];
        same("the panel before anything runs", of_panel, expected)?;
        for (name, why) in [
            ("theirs", "이 폴더의 에이전트는 쓰지 않습니다"),
            ("looks", "Task"),
        ] {
            let mut left_out = shown.left_out.iter().map(|line| line.as_str());
            check(
                left_out.any(|line| line.contains(name) && line.contains(why)),
                name,
                &shown.left_out,
            )?;
        }

        let session = open.turn().await?;
        let outputs = outputs(&session);
        check(outputs.concat().contains("it is there"), "answer", &outputs)?;
        let requests = requests(&place);
        let [first, child, _] = &requests[..] else {
            return Err(format!("not three requests: {}", requests.len()));
        };
        check(tools(first).contains(&"run_agent"), "tool", tools(first))?;
        check(!tools(first).contains(&"advice"), "advice", tools(first))?;
        same(
            "the tools of the child",
            tools(child),
            vec!["read", "web_search"],
        )?;
        same(
            "its model",
            child["model"].as_str(),
            Some("claude-haiku-4-5"),
        )?;
        let system = child["system"].to_string();
        for marker in [LOOKS, "MARKER-OWN", "cannot ask the user"] {
            check(system.contains(marker), marker, &system)?;
        }
        let all = requests.iter().map(Value::to_string).collect::<String>();
        for marker in ["MARKER-THEIRS", FIXES] {
            check(!all.contains(marker), "the model got it", marker)?;
        }
        open.end().await.map(drop)
    })
}

/// A command that a hook of the user blocks is blocked in an agent as well. The hooks of a session,
/// a message and an end run once, for the conversation of the user.
pub(crate) fn cp29_hook_of_the_user_does_not_hold_in_an_agent() -> Tried {
    let root = Root::new()?;
    let touch = json!({ "command": "touch blocked" });
    let script = [
        run("fixes", "fix it"),
        Reply::Message(vec![Block::tool("bash", touch.to_string())]),
        found("I could not"),
        done(),
    ];
    let place = Place::new(&root, "a", script)?;
    agents(&place.path(""))?;
    let blocks = "if grep -q 'touch blocked'; then echo MARKER-NO >&2; exit 2; fi";
    let hook = |command: &str| json!([{ "hooks": [{ "type": "command", "command": command }] }]);
    let hooks = json!({ "hooks": {
        "PreToolUse": [{ "matcher": "Bash", "hooks": [{ "type": "command", "command": blocks }] }],
        "PostToolUse": hook("echo after >> after"),
        "SessionStart": hook("echo start >> starts"),
        "UserPromptSubmit": hook("echo prompt >> prompts"),
        "Stop": hook("echo end >> ends"),
    } });
    fs::create_dir_all(place.path("hooks")).map_err(said)?;
    fs::write(place.path("hooks/hooks.json"), hooks.to_string()).map_err(said)?;
    on_runtime(async {
        let open = place.open().await?;
        open.turn().await?;
        let ran = place.path("ws/blocked");
        check(!ran.exists(), "the agent ran it", &ran)?;
        let all: String = requests(&place).iter().map(Value::to_string).collect();
        check(
            all.contains("[Hook mine] MARKER-NO"),
            "the agent was not told",
            &all,
        )?;
        open.end().await.map(drop)
    })?;
    // After the tool of the agent and after that of the caller. The blocked one did not run.
    for (file, expected) in [
        ("starts", "start\n"),
        ("prompts", "prompt\n"),
        ("ends", "end\n"),
        ("after", "after\n"),
    ] {
        let said_by_hooks = fs::read_to_string(place.path("ws").join(file)).map_err(said)?;
        same(file, said_by_hooks.as_str(), expected)?;
    }
    Ok(())
}

/// The stop of the run and the end of the session reach it while its tool runs.
pub(crate) fn cp08_agent_that_changes_files_outlives_a_stop_or_its_session() -> Tried {
    let root = Root::new()?;
    let (stopped, ended) = (random(), random());
    let script = [
        run("fixes", &format!("one {stopped}")),
        reads("one"),
        run("fixes", &format!("two {ended}")),
        reads("two"),
    ];
    let home = Home::new(&root, script)?;
    agents(home.places.kept())?;
    pipes(&home.place, &["one", "two"])?;
    let mut ui = home.open(home.new_session())?;
    ui.submit("go on")?;
    waiting(&mut ui, 1)?;
    let seen = processes()?.contains(&stopped);
    check(seen, "no agent to be seen", &stopped)?;
    ui.send(Command::Abort(ui.session.run()))?;
    ui.until_turn(Turn::Idle)?;
    gone(home.place.path("ws/one"), &stopped)?;
    ui.until(|session| states(session) == [(1, State::Stopped)])?;

    ui.submit("go on")?;
    waiting(&mut ui, 1)?;
    let seen = processes()?.contains(&ended);
    check(seen, "no agent to be seen", &ended)?;
    ui.end()?;
    gone(home.place.path("ws/two"), &ended)
}

/// The session only plans, and the real pi of the child hears of it.
pub(crate) fn cp19_agent_changes_a_file_while_the_session_only_plans_in_a_child() -> Tried {
    let root = Root::new()?;
    let writes = |path: &str| {
        let input = json!({ "path": path, "content": "x" });
        Reply::Message(vec![Block::tool("write", input.to_string())])
    };
    let script = [
        run("fixes", "fix it"),
        writes("planned"),
        found("I would write it"),
        done(),
        run("fixes", "fix it"),
        writes("done"),
        done(),
        done(),
    ];
    let home = Home::new(&root, script)?;
    agents(home.places.kept())?;
    let mut ui = home.open(home.new_session())?;
    ui.send(Command::Order(Order::Plan(true)))?;
    ui.until(|session| session.plans())?;
    ui.turn()?;
    let planned = home.place.path("ws/planned");
    check(!planned.exists(), "written while it plans", &planned)?;
    let requests = requests(&home.place);
    let refused = requests.iter().any(|request| {
        let messages = request["messages"].to_string();
        messages.contains("Plan mode is on, and write")
            && messages.contains("what you would change")
    });
    check(refused, "the child was not told", requests.len())?;
    let child = requests
        .iter()
        .find(|request| request["system"].to_string().contains(FIXES))
        .ok_or("no request from child fixes")?;
    check(
        !tools(child).contains(&"web_search"),
        "web_search offered to fixes without declaring it",
        tools(child),
    )?;

    ui.send(Command::Order(Order::Plan(false)))?;
    ui.until(|session| !session.plans())?;
    ui.turn()?;
    let done = home.place.path("ws/done");
    check(
        done.exists(),
        "it cannot write without the plan mode",
        &done,
    )?;
    ui.end()
}

pub(crate) fn cp16_cost_of_an_agent_or_of_advice_is_left_out() -> Tried {
    let root = Root::new()?;
    let script = [
        run("looks", "find it"),
        reads("src.rs"),
        done(),
        advice("why"),
        found("because"),
        done(),
    ];
    let home = Home::new(&root, script)?;
    agents(home.places.kept())?;
    fs::write(home.place.path("ws/src.rs"), "fn main() {}").map_err(said)?;
    let mut ui = home.open(home.new_session())?;
    ui.send(Command::Order(Order::Advice(true)))?;
    ui.until(|session| session.cost().advice)?;
    ui.turn()?;
    // Three answers to the agent and three to the others, each of 20 tokens.
    ui.until(|session| {
        let usage = session.status().usage.clone().unwrap_or_default();
        usage.output == 120
    })?;
    ui.until(|session| session.cost().held == 0)?;
    // What is counted outside, by the price of each model: 10 tokens in and 20 out, or more.
    let spent = ui.session.cost().spent;
    let models: Vec<_> = requests(&home.place)
        .iter()
        .map(|request| request["model"].as_str().unwrap_or_default().to_owned())
        .collect();
    let sonnet = "claude-sonnet-5-5";
    let haiku = "claude-haiku-4-5";
    let expected = [sonnet, haiku, haiku, sonnet, "claude-opus-5-5", sonnet];
    same("models", models, expected.map(str::to_owned).to_vec())?;
    let out = 20 * (3 * 10 + 2 * 5 + 20);
    check(spent >= out, "less than the answers alone", spent)?;
    ui.end()
}

/// It is off until the user turns it on, and stays as it was when the session is opened again.
pub(crate) fn cp30_advice_is_asked_unbidden_or_gets_the_conversation() -> Tried {
    let root = Root::new()?;
    let script = [
        advice("before"),
        done(),
        advice("MARKER-QUESTION"),
        found("because"),
        done(),
        done(),
        done(),
    ];
    let home = Home::new(&root, script)?;
    fs::write(home.place.path("ws/src.rs"), "MARKER-FILE").map_err(said)?;
    let offered = |home: &Home| {
        let requests = requests(&home.place);
        requests
            .last()
            .is_some_and(|last| offered_tools(last).contains("advice"))
    };
    let mut ui = home.open(home.new_session())?;
    ui.submit("MARKER-SECRET")?;
    ui.until_turn(Turn::Idle)?;
    check(!offered(&home), "offered before the user wants it", "")?;
    same("requests", requests(&home.place).len(), 2)?;

    ui.send(Command::Order(Order::Advice(true)))?;
    ui.until(|session| session.cost().advice)?;
    ui.turn()?;
    check(offered(&home), "not offered", "")?;
    let requests = requests(&home.place);
    let asked = requests.get(3).ok_or("nobody was asked")?;
    same("model", asked["model"].as_str(), Some("claude-opus-5-5"))?;
    same("its tools", tools(asked), vec![])?;
    let asked = asked.to_string();
    for marker in ["MARKER-QUESTION", "tried b", "MARKER-FILE"] {
        check(asked.contains(marker), marker, &asked)?;
    }
    check(!asked.contains("MARKER-SECRET"), "the conversation", &asked)?;
    let explorers = Explorers::read(&ui.session).map_err(said)?;
    let who = explorers
        .each
        .first()
        .map(|(_, one)| one.who.as_str().to_owned());
    let expected = "조언 · \"anthropic/claude-opus-5-5\"".to_owned();
    same("who", who, Some(expected))?;

    let id = ui.id.clone();
    ui.end()?;
    home.wait_for_the_end(&id)?;
    let mut ui: Ui = home.open(piecrust_client::Open::Existing(id))?;
    check(ui.session.cost().advice, "the choice is gone", "")?;
    ui.turn()?;
    check(offered(&home), "not offered after it was opened again", "")?;
    ui.send(Command::Order(Order::Advice(false)))?;
    ui.until(|session| !session.cost().advice)?;
    ui.turn()?;
    check(
        !offered(&home),
        "offered after the user has turned it off",
        "",
    )?;
    ui.end()
}
