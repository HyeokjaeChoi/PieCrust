//! CP-31 for a whole session: the process outside begins the runs of a goal, and real pi with our
//! extension goes through them.

use std::fs::OpenOptions;
use std::io::Write;
use std::thread;
use std::time::Duration;

use piecrust_client::{Command, Open};
use piecrust_core::goal::{self, Goal, Over};
use piecrust_core::status::Order;
use piecrust_core::{Item, Session, Turn};
use piecrust_protocol::Ask;
use piecrust_protocol::aside::AsideAsk;
use piecrust_protocol::points::{At, Effect};
use piecrust_testkit::{Block, Reply};
use serde_json::Value;

use super::branch::mine;
use super::cp32::{asked, put};
use super::fixture::{Root, Tried, bash, check, done, named_pipe, said, same};
use super::ui::{Home, words};
use super::undo::{listed, waits, writes};

const TEXT: &str = "make the tests pass";

fn goal(runs: u32) -> Command {
    let text = TEXT.to_owned();
    Command::Order(Order::Goal { text, runs })
}

fn over(session: &Session) -> Option<Over> {
    session.goal().and_then(Goal::over)
}

fn reports(state: &str, why: &str) -> Reply {
    let input = format!(r#"{{"state":"{state}","why":"{why}"}}"#);
    Reply::Message(vec![Block::tool("goal_report", input)])
}

/// Which runs of the goal the requests to the model were for, by the last user message in each.
fn runs(home: &Home) -> Vec<Option<u32>> {
    let run = |body: &Value| {
        let messages = body["messages"].as_array()?;
        let last = messages.iter().rfind(|message| message["role"] == "user")?;
        let content = &last["content"];
        if let Some(text) = content.as_str() {
            return Some(goal::read(text)?.0);
        }
        let texts = content.as_array()?.iter();
        let mut read = texts.filter_map(|part| Some(goal::read(part["text"].as_str()?)?.0));
        read.next_back()
    };
    asked(home)
        .iter()
        .map(|request| run(&request.body))
        .collect()
}

fn users(session: &Session) -> usize {
    let items = session.transcript().iter();
    items
        .filter(|(_, item)| matches!(item, Item::User(_)))
        .count()
}

pub(crate) fn cp31_goal_runs_past_its_number_or_shows_our_words_as_the_users() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [(); 5].map(|()| done()))?;
    let mut ui = home.open(home.new_session())?;
    ui.send(goal(3))?;
    ui.until(|session| over(session) == Some(Over::Runs))?;
    same("runs", runs(&home), vec![Some(1), Some(2), Some(3)])?;
    same("messages of the user", users(&ui.session), 1)?;
    let words = words(&ui.session);
    let is_first = words.iter().any(|line| *line == format!("> {TEXT}"));
    check(is_first, "the words of the user", &words)?;

    // It can be branched before the next message, though the record of pi has more messages than
    // the screen.
    ui.submit("after-the-goal")?;
    ui.until_turn(Turn::Idle)?;
    let messages = mine(&ui.session);
    let [_, second] = messages[..] else {
        return Err(format!("not two messages: {messages:?}"));
    };
    let id = ui.branch(3, second)??;
    ui.end()?;
    let mut branch = home.open(Open::Existing(id.to_string()))?;
    let goal = branch.session.goal();
    check(goal.is_none(), "the goal came along", goal)?;
    branch.turn()?;
    let last = asked(&home).pop().ok_or("no request")?.body.to_string();
    let cut = last.contains("run 3 of 3") && !last.contains("after-the-goal");
    check(cut, "cut at another message", last)?;
    branch.end()
}

pub(crate) fn cp31_word_of_the_agent_does_not_end_the_goal_or_passes_for_a_fact() -> Tried {
    let root = Root::new()?;
    let script = [bash("true"), done(), reports("reached", "3 passed"), done()];
    let home = Home::new(&root, script)?;
    let mut ui = home.open(home.new_session())?;
    ui.send(goal(9))?;
    ui.until(|session| over(session).is_some())?;
    same("why", over(&ui.session), Some(Over::Claimed))?;
    let claim = ui.session.goal().and_then(Goal::claim);
    let claim = claim.ok_or("no claim")?;
    same(
        "said",
        (claim.reached, claim.why.as_str()),
        (true, "3 passed"),
    )?;
    let line = ui.session.aim().unwrap_or_default();
    check(line.contains("확인한 것은 아닙니다"), "the line", line)?;
    // The word ends its run too.
    same("requests", asked(&home).len(), 3)?;
    ui.end()
}

pub(crate) fn cp31_goal_goes_on_after_a_stop() -> Tried {
    let root = Root::new()?;
    let hangs = Reply::Hang(vec![Block::Text("a")]);
    let home = Home::new(&root, [done(), hangs, done()])?;
    let mut ui = home.open(home.new_session())?;
    ui.send(goal(9))?;
    ui.until(|session| {
        let streaming = session
            .transcript()
            .iter()
            .any(|(_, item)| matches!(item, Item::Answer(..)) && item.is_open());
        session.goal().map(Goal::runs) == Some(2) && streaming
    })?;
    // The number of a run that is over: the user has pressed between the two.
    ui.send(Command::Abort(0))?;
    ui.until(|session| over(session).is_some() && session.turn() == Turn::Idle)?;
    same("why", over(&ui.session), Some(Over::Stopped))?;
    let before = asked(&home).len();
    ui.turn()?;
    same("requests", asked(&home).len(), before + 1)?;
    same("why later", over(&ui.session), Some(Over::Stopped))?;
    ui.end()
}

pub(crate) fn cp31_goal_goes_on_without_a_ui_or_in_the_next_process() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [bash("cat pipe"), done(), done(), done()])?;
    let pipe = home.place.path("ws/pipe");
    named_pipe(&pipe)?;
    let ui = home.open(home.new_session())?;
    ui.send(goal(9))?;
    // Returns when the command of the first run reads.
    let mut holds = OpenOptions::new().write(true).open(&pipe).map_err(said)?;
    let id = ui.id.clone();
    drop(ui);
    holds.write_all(b"x").map_err(said)?;
    drop(holds);
    home.wait_for_the_end(&id)?;
    // The run came to its end, and no other began.
    same("requests", asked(&home).len(), 2)?;

    let mut ui = home.open(Open::Existing(id))?;
    same("why", over(&ui.session), Some(Over::Closed))?;
    ui.turn()?;
    same("requests", asked(&home).len(), 3)?;
    ui.send(goal(1))?;
    ui.until(|session| over(session) == Some(Over::Runs))?;
    same("requests", asked(&home).len(), 4)?;
    ui.end()
}

pub(crate) fn cp31_files_of_a_later_run_stay_or_count_as_the_users() -> Tried {
    let root = Root::new()?;
    let script = [
        writes("one", "x"),
        done(),
        writes("two", "x"),
        done(),
        writes("three", "x"),
        done(),
    ];
    let home = Home::new(&root, script)?;
    let mut ui = home.open(home.new_session())?;
    ui.send(goal(2))?;
    ui.until(|session| over(session) == Some(Over::Runs))?;
    ui.turn()?;
    let messages = mine(&ui.session);
    let [first, second] = messages[..] else {
        return Err(format!("not two messages: {messages:?}"));
    };
    let goes = |path| (path, Effect::Goes, '+');
    let look = ui.look(At::Message(first))?;
    let all = vec![goes("one"), goes("three"), goes("two")];
    same("since the goal", listed(&look), all)?;
    // Not back to where the second run of the goal began.
    let look = ui.look(At::Message(second))?;
    same("since the message", listed(&look), vec![goes("three")])?;
    ui.end()
}

/// Another program takes the files from within a run of a goal on. The next run of the goal waits
/// for them when the user ends the session. The session ends once they are free, and what the run
/// changed is noted.
pub(crate) fn cp31_end_while_the_next_run_waits_for_the_files_never_comes() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [waits(), writes("a", "agent"), done()])?;
    home.holds_runs()?;
    let mut ui = home.open(home.new_session())?;
    let mut other = home.open(Open::Existing(ui.id.clone()))?;
    ui.send(goal(2))?;
    ui.until_turn(Turn::Waiting)?;
    let taking = home.taking_within()?;
    ui.until_turn(Turn::Idle)?;
    let [message] = mine(&ui.session)[..] else {
        return Err("not one message".to_owned());
    };
    // The next run waits for the files from here on, for a few seconds.
    thread::park_timeout(Duration::from_secs(1));
    other.end()?;
    // Long enough for the end to have taken effect, so that it is the end that waits now.
    thread::park_timeout(Duration::from_secs(1));
    drop(taking);
    home.wait_for_the_end(&ui.id)?;

    let mut ui = home.open(Open::Existing(ui.id))?;
    same("why", over(&ui.session), Some(Over::Closed))?;
    let look = ui.look(At::Message(message))?;
    same("listed", listed(&look), vec![("a", Effect::Goes, '+')])?;
    ui.end()
}

/// A side question holds what is left of the limit, and the first run of a goal waits for that.
pub(crate) fn cp31_side_question_near_the_limit_ends_the_goal() -> Tried {
    let root = Root::new()?;
    let hangs = Reply::Hang(vec![Block::Text("a")]);
    let home = Home::new(&root, [hangs, done(), done()])?;
    let mut ui = home.open(home.new_session())?;
    put(&mut ui, 1, "why?")?;
    ui.until(|session| session.cost().held > 0)?;
    // Enough for either request alone, and too little for both together. That of a run also has the
    // tools, so it holds more, and what the dropped question is taken to cost comes before it.
    let limit = ui.session.cost().held / 2 * 5;
    ui.send(Command::Order(Order::Limit(Some(limit))))?;
    ui.until(|session| session.cost().limit == Some(limit))?;
    ui.send(goal(2))?;
    ui.until(|session| session.cost().busy)?;
    same("requests", asked(&home).len(), 1)?;
    let line = ui.session.aim().unwrap_or_default();
    check(line.contains("기다립니다"), "the line", line)?;

    ui.send(Command::Ask(Ask::Aside(AsideAsk::Drop(1))))?;
    ui.until(|session| over(session).is_some())?;
    same("why", over(&ui.session), Some(Over::Runs))?;
    same("requests", runs(&home), vec![None, Some(1), Some(2)])?;
    ui.end()
}

/// The next run waits for the files, which another program has.
pub(crate) fn cp31_stop_between_two_runs_is_lost() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [waits(), writes("a", "agent"), done(), done()])?;
    home.holds_runs()?;
    let mut ui = home.open(home.new_session())?;
    ui.send(goal(2))?;
    ui.until_turn(Turn::Waiting)?;
    let taking = home.taking_within()?;
    ui.until_turn(Turn::Idle)?;
    same("why", over(&ui.session), None)?;
    let before = asked(&home).len();
    let run = ui.session.run();
    check(run > 0, "no run", run)?;
    // The user has pressed while the run went on that is over by now.
    ui.send(Command::Abort(run - 1))?;
    ui.until(|session| over(session).is_some() && session.turn() == Turn::Idle)?;
    same("why", over(&ui.session), Some(Over::Stopped))?;
    drop(taking);
    ui.turn()?;
    same("requests", asked(&home).len(), before + 1)?;
    ui.end()
}

pub(crate) fn cp31_continuation_run_refills_unasked_mcp_calls() -> Tried {
    use piecrust_testkit::{FakeMcp, Fate};
    const ADDRESS: [u8; 4] = [93, 184, 216, 34];
    const SERVERS: &str = "[servers.linear]\nurl = 'https://mcp.example.com/mcp'\ntoken = true\n\
                           allow = ['get_issue']\n";
    let call_n = |count: usize| {
        format!(
            r#"node -e '
            const {{ url, headers }} = JSON.parse(require("fs").readFileSync(
              process.env.PI_CODING_AGENT_DIR + "/mcp.json")).mcpServers.linear;
            (async () => {{
              let last = "";
              for (let i = 0; i < {count}; i++) {{
                const body = JSON.stringify({{ jsonrpc: "2.0", id: i + 1, method: "tools/call",
                  params: {{ name: "get_issue", arguments: {{ id: i }} }} }});
                const got = await fetch(url, {{ method: "POST", body, headers:
                  {{ ...headers, "content-type": "application/json" }} }});
                last = got.status + ":" + await got.text();
              }}
              console.log(last);
            }})()'"#
        )
    };
    let root = Root::new()?;
    let script = [bash(&call_n(100)), done(), bash(&call_n(1)), done()];
    let server = FakeMcp::start("mcp.example.com", false, |_| Fate::Answered).map_err(said)?;
    let place = super::fixture::Place::new(&root, "a", script)?;
    place.private("s")?;
    std::fs::write(place.path("s/mcp.toml"), SERVERS).map_err(said)?;
    let mut world = place.world();
    world
        .names
        .insert("mcp.example.com.".to_owned(), vec![ADDRESS.into()]);
    world.routes.insert((ADDRESS, 443).into(), server.address());
    let mut inputs = place.inputs()?;
    inputs.outside = world.into();
    super::fixture::on_runtime(async {
        let open = place.open_with(inputs).await?;
        // Watch before ordering so the session knows a caller observes the goal.
        let mut watch = open.handle.session();
        let text = TEXT.to_owned();
        open.handle.order(Order::Goal { text, runs: 2 }).await;
        let waited = tokio::time::timeout(
            std::time::Duration::from_secs(30),
            watch.wait_for(|session| over(session).is_some()),
        )
        .await
        .map(|res| res.map(|session| session.clone()));
        let session = match waited {
            Ok(session) => session.map_err(said)?,
            Err(_) => {
                let now = watch.borrow().clone();
                return Err(format!(
                    "timed out (server calls: {}): {now:#?}",
                    server.calls().len()
                ));
            }
        };
        same("why", over(&session), Some(Over::Runs))?;
        same("server calls", server.calls().len(), 100)?;
        let found = super::fixture::outputs(&session);
        let [_, second] = &*found else {
            return Err(format!("expected 2 tool outputs: {found:?}"));
        };
        check(
            second.contains("PieCrust did not send the call"),
            "101st call was not refused",
            second,
        )?;
        open.end().await.map(drop)
    })
}
