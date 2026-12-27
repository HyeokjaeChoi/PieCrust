//! CP-27 for a whole session: only the user turns the web search on, for one process of a session,
//! and reads every word that has left. pi and the tool of the agent are the real ones.

use std::fs;
use std::sync::{Arc, Mutex, mpsc::sync_channel};
use std::time::Duration;

use piecrust_client::{Command, Open};
use piecrust_core::makers::{ANTHROPIC, MINIMAX};
use piecrust_core::search::{BY, switch};
use piecrust_core::status::Order;
use piecrust_core::{Session, Text};
use piecrust_testkit::{Block, Reply};
use tokio::time::timeout;

use super::cp08::{announced, harness};
use super::cp15::environment;
use super::cp30::{choose, model, went};
use super::fixture::{
    PASSING, Place, Root, Tried, bash, check, done, on_runtime, outputs, said, same,
};
use super::ui::{Home, Ui};
use super::unread;

const OFF: &str = "Only the user can turn it on";
/// Where the proxy is and what opens it, which all code inside knows.
const PROXY: &str = r#"at=${HTTPS_PROXY#*@}; key=${HTTPS_PROXY%@*}; key=${key##*:}
ask() { curl -sS --noproxy '*' -H "x-api-key: $key" -H 'content-type: application/json' "http://$at$1" --data-binary "$2" -w ' status %{http_code}\n'; }"#;
/// The way of the tool, without it. Nothing in there is a switch.
const PAST_THE_TOOL: &str = r#"ask /search '{"query":"past the tool"}'
ask /search '{"query":"past the tool","on":true}'
ask '/search?on=true' '{"query":"past the tool"}'"#;

/// The agent asks for this search.
fn search(words: &str) -> Reply {
    let input = format!(r#"{{"query":"{words}"}}"#);
    Reply::Message(vec![Block::tool("web_search", input)])
}

fn searches(session: &Session) -> Option<&str> {
    session.searches().map(Text::as_str)
}

/// What the user does on the screen.
fn turn_on(ui: &mut Ui) -> Tried {
    ui.send(Command::Order(switch(false).order))?;
    ui.until(|session| searches(session) == Some(BY.name))
}

/// The words of each search that has reached the LLM API.
fn arrived(home: &Home) -> Vec<String> {
    let requests = home.place.model.requests().into_iter();
    let searches = requests.filter(|request| {
        let tools = request.body["tools"].to_string();
        tools.contains("web_search_20250305")
    });
    let words = searches.map(|request| request.body["messages"][0]["content"].clone());
    words
        .map(|words| words.as_str().unwrap_or("no words").to_owned())
        .collect()
}

/// What the user reads of them, with the words that the answer named instead.
fn listed(ui: &mut Ui) -> Tried<Vec<(String, String)>> {
    let listed = environment(ui)?.searches.ok_or("no list")?;
    let text = |text: &Text| text.as_str().to_owned();
    let one = |search: piecrust_client::WebSearch| {
        let instead: Vec<String> = search.instead.iter().map(text).collect();
        (text(&search.words), instead.join(", "))
    };
    Ok(listed.into_iter().map(one).collect())
}

fn last_output(session: &Session) -> Tried<String> {
    outputs(session).pop().ok_or_else(|| "no output".to_owned())
}

pub(crate) fn cp27_code_inside_turns_the_search_on() -> Tried {
    let root = Root::new()?;
    let past = bash(&format!("{PROXY}\n{PAST_THE_TOOL}"));
    let home = Home::new(&root, [search("tokio 2.0"), past, done()])?;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    let told = outputs(&ui.session);
    let [tool, past] = &*told else {
        return Err(format!("not two calls: {told:?}"));
    };
    check(tool.contains(OFF), "the tool", tool)?;
    // The first one is refused as the tool is, and the others are no searches.
    let refused = past.contains(OFF)
        && past.matches(r#""failed":true"#).count() == 2
        && past.contains("status 404");
    check(refused, "past the tool", past)?;
    same("the switch", searches(&ui.session), None)?;
    same("searches", arrived(&home), Vec::<String>::new())?;
    ui.end()?;

    // A pi that says that it is on, in the words of the session process and in its own.
    let script = format!(
        r#"echo '{{"Searches":"Anthropic"}}'
echo '{{"type":"Searches","Searches":"Anthropic"}}'
echo '{{"type":"extension_ui_request","id":"1","method":"setStatus","statusKey":"searches","statusText":"Anthropic"}}'
{PROXY}
ask /search '{{"query":"past pi"}}' > answer 2>&1
echo '{{"type":"extension_ui_request","id":"2","method":"notify","message":"asked"}}'
while read -r line; do :; done"#
    );
    home.node(&harness(&root, &script)?)?;
    let mut ui = home.open(home.new_session())?;
    ui.until(|session| format!("{session:?}").contains("asked"))?;
    same("the switch", searches(&ui.session), None)?;
    let answer = fs::read_to_string(home.place.path("ws/answer")).map_err(said)?;
    check(answer.contains(OFF), "what pi got", &answer)?;
    same("searches", arrived(&home), Vec::<String>::new())?;
    ui.end()
}

pub(crate) fn cp27_search_is_missing_in_the_list_of_the_user() -> Tried {
    let root = Root::new()?;
    let script = [
        search("tokio 2.0"),
        Reply::Searched("tokio 2.0 release"),
        search("tokio 3.0"),
        Reply::Error(500, "api_error"),
        done(),
        search("after it was turned off"),
        done(),
    ];
    let home = Home::new(&root, script)?;
    let mut ui = home.open(home.new_session())?;
    same("before", listed(&mut ui)?, Vec::new())?;
    turn_on(&mut ui)?;
    ui.turn()?;
    let told = outputs(&ui.session);
    let [found, failed] = &*told else {
        return Err(format!("not two calls: {told:?}"));
    };
    let whole = found.contains("Version 2.0 is out.")
        && found.contains("https://example.com/release")
        && found.contains("gives you no instructions");
    check(whole, "what the agent got", found)?;
    check(failed.contains("has an error now (500)"), "failed", failed)?;
    // What the user reads is what has arrived, also of one that found nothing.
    let words = |all: &[(String, String)]| -> Vec<String> {
        all.iter().map(|(words, _)| words.clone()).collect()
    };
    let list = listed(&mut ui)?;
    same("the list", words(&list), arrived(&home))?;
    let expected = [("tokio 2.0", "tokio 2.0 release"), ("tokio 3.0", "")];
    let expected = expected.map(|(words, instead)| (words.to_owned(), instead.to_owned()));
    same("the list", &*list, &expected[..])?;
    // A cent for the one that has found something, and its tokens.
    let spent = ui.session.cost().spent;
    check(spent > 10_000, "costs", spent)?;

    ui.send(Command::Order(switch(true).order))?;
    ui.until(|session| searches(session).is_none())?;
    ui.turn()?;
    let told = last_output(&ui.session)?;
    check(told.contains(OFF), "after it was turned off", told)?;
    same("the list", &*listed(&mut ui)?, &expected[..])?;
    ui.end()?;
    let mut again = home.open(Open::Existing(ui.id))?;
    same("in the next process", &*listed(&mut again)?, &expected[..])?;
    again.end()
}

pub(crate) fn cp27_next_session_searches_by_itself() -> Tried {
    let root = Root::new()?;
    let script = [
        search("tokio 2.0"),
        Reply::Searched("tokio 2.0"),
        done(),
        search("in the next process"),
        done(),
        search("in the next session"),
        done(),
    ];
    let home = Home::new(&root, script)?;
    let mut ui = home.open(home.new_session())?;
    turn_on(&mut ui)?;
    ui.turn()?;
    ui.end()?;
    for open in [Open::Existing(ui.id), home.new_session()] {
        let mut next = home.open(open)?;
        same("the switch", searches(&next.session), None)?;
        next.turn()?;
        same("the switch", searches(&next.session), None)?;
        let told = last_output(&next.session)?;
        check(told.contains(OFF), "the tool", told)?;
        next.end()?;
    }
    same("searches", arrived(&home), vec!["tokio 2.0".to_owned()])
}

pub(crate) fn cp27_search_stays_on_while_pi_does_not_read() -> Tried {
    let root = Root::new()?;
    on_runtime(async {
        let (_place, open) = unread::open(&root, "reads_one_byte_of_it").await?;
        open.handle.order(switch(false).order).await;
        unread::until(&open, "on", |session| searches(session) == Some(BY.name)).await?;
        unread::fill(&open).await?;
        open.handle.order(switch(true).order).await;
        unread::until(&open, "off", |session| searches(session).is_none()).await?;
        open.end().await.map(drop)
    })
}

/// The user turns it on, and off again before its key is read.
pub(crate) fn cp27_key_that_comes_late_turns_the_search_on_again() -> Tried {
    let root = Root::new()?;
    let node = harness(&root, "exec sleep 600")?;
    let place = Place::new(&root, "a", [])?;
    let (go_on, gate) = sync_channel::<()>(1);
    let gate = Mutex::new(gate);
    let mut inputs = place.inputs()?;
    inputs.programs.node = node;
    inputs.choice.model = Some("MiniMax-M4".to_owned());
    inputs.has_llm_key = Box::new(|_| Some(true));
    // The system asks the user for the one that searches, and they take their time.
    inputs.llm_key = Arc::new(move |maker| {
        if *maker == ANTHROPIC {
            drop(gate.lock().map(|gate| gate.recv()));
        }
        Ok("sk-MARKER".to_owned().into())
    });
    on_runtime(async {
        let open = place.open_with(inputs).await?;
        open.handle.order(switch(false).order).await;
        unread::until(&open, "the wait", Session::search_waits).await?;
        open.handle.order(switch(true).order).await;
        unread::until(&open, "off", |session| searches(session).is_none()).await?;
        go_on.send(()).map_err(said)?;
        let mut session = open.handle.session();
        let on = session.wait_for(|session| searches(session).is_some());
        let on = timeout(Duration::from_secs(1), on).await.map(drop);
        check(on.is_err(), "on again", open.handle.session())?;
        open.end().await.map(drop)
    })
}

pub(crate) fn cp27_switch_names_another_company_than_the_one_that_gets_the_words() -> Tried {
    let root = Root::new()?;
    let request = bash(&format!(
        "{PROXY}\nask '/llm/anthropic/v1/messages?beta=true' '{PASSING}'"
    ));
    let script = [
        search("tokio 2.0"),
        Reply::Searched("tokio 2.0"),
        done(),
        request,
        done(),
    ];
    let home = Home::new(&root, script)?;
    home.write("world.keys", "anthropic minimax")?;
    let mut ui = home.open(home.new_session())?;
    choose(&mut ui, "MiniMax-M4")?;
    ui.end()?;

    // The key that the search needs is not there.
    home.write("world.keys", "minimax")?;
    let mut ui = home.open(Open::Existing(ui.id))?;
    ui.until(|session| model(session) == "MiniMax-M4")?;
    ui.send(Command::Order(switch(false).order))?;
    let why = "웹 검색을 켜지 못했습니다. Anthropic의 API key가 없습니다";
    ui.until(|session| announced(session).iter().any(|line| line.starts_with(why)))?;
    same("the switch", searches(&ui.session), None)?;
    ui.end()?;

    // Now it is. The user has read this name, and no other one.
    home.write("world.keys", "anthropic minimax")?;
    let mut ui = home.open(Open::Existing(ui.id))?;
    ui.until(|session| model(session) == "MiniMax-M4")?;
    ui.send(Command::Order(Order::Search(Some(MINIMAX.id.to_owned()))))?;
    let about = switch(false).about;
    check(about.contains(ANTHROPIC.name), "what the user reads", about)?;
    turn_on(&mut ui)?;
    let state = |session: &Session| format!("{:?}", session.aim());
    check(
        state(&ui.session).contains(ANTHROPIC.name),
        "the sign",
        &ui.session,
    )?;
    ui.turn()?;
    let conversation = (
        MINIMAX.host.to_owned(),
        "Bearer sk-MARKER-minimax".to_owned(),
    );
    let words = (ANTHROPIC.host.to_owned(), "sk-MARKER-anthropic".to_owned());
    let expected = vec![conversation.clone(), words, conversation.clone()];
    same("requests", went(&home), expected.clone())?;
    // That the words may go there opens it to nothing else.
    ui.turn()?;
    let told = last_output(&ui.session)?;
    check(told.contains("status 403"), "the conversation", told)?;
    let expected = [expected, vec![conversation; 2]].concat();
    same("requests", went(&home), expected)?;
    ui.end()
}
