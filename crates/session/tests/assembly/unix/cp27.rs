//! CP-27 for a whole session: only the user turns the web search on, for one process of a session,
//! and reads every word that has left. pi and the tool of the agent are the real ones.

use std::fs;
use std::sync::{Arc, Mutex, mpsc::sync_channel};
use std::time::Duration;

use piecrust_client::{Command, Open};
use piecrust_core::makers::{ANTHROPIC, MINIMAX, Maker, OPENAI};
use piecrust_core::search::{missing, switch};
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

/// What the user does on the screen, who reads there that this company searches.
fn turn_on(ui: &mut Ui, by: &Maker) -> Tried {
    ui.until(|session| switch(session).is_some())?;
    let asked = switch(&ui.session).ok_or("no switch")?;
    check(
        asked.about.contains(by.name),
        "what the user reads",
        &asked.about,
    )?;
    ui.send(Command::Order(asked.order))?;
    ui.until(|session| searches(session) == Some(by.name))
}

/// Each search that has reached an LLM API: where it went, with which key, and its words.
fn searched(home: &Home) -> Vec<((String, String), String)> {
    let requests = home.place.model.requests().into_iter();
    let searches = requests.filter_map(|request| {
        // pi's own tools have no such type.
        let tools = request.body["tools"].to_string();
        let words = if tools.contains("web_search_20250305") {
            &request.body["messages"][0]["content"]
        } else if tools.contains(r#""type":"web_search""#) {
            &request.body["input"]
        } else {
            return None;
        };
        let words = words.as_str().unwrap_or("no words").to_owned();
        let keys = ["x-api-key", "authorization"].map(|name| request.header(name));
        let host = request.header("host").unwrap_or_default().to_owned();
        Some(((host, keys.into_iter().flatten().collect()), words))
    });
    searches.collect()
}

/// The words of each of them.
fn arrived(home: &Home) -> Vec<String> {
    searched(home).into_iter().map(|(_, words)| words).collect()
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
    turn_on(&mut ui, &ANTHROPIC)?;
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

    let off = switch(&ui.session).ok_or("no switch")?;
    same("the order", &off.order, &Order::Search(None))?;
    ui.send(Command::Order(off.order))?;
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
    turn_on(&mut ui, &ANTHROPIC)?;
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
        let on = Order::Search(Some(ANTHROPIC.id.to_owned()));
        open.handle.order(on).await;
        let is_on = |session: &Session| searches(session) == Some(ANTHROPIC.name);
        unread::until(&open, "on", is_on).await?;
        unread::fill(&open).await?;
        open.handle.order(Order::Search(None)).await;
        unread::until(&open, "off", |session| searches(session).is_none()).await?;
        open.end().await.map(drop)
    })
}

/// The user turns it on, and off again before its key is read, by the switch or by a model of
/// another company.
pub(crate) fn cp27_key_that_comes_late_turns_the_search_on_again() -> Tried {
    for off in [
        Order::Search(None),
        Order::Model("gpt-6.3-astra".to_owned()),
    ] {
        late(off)?;
    }
    Ok(())
}

fn late(off: Order) -> Tried {
    let root = Root::new()?;
    let models = r#"says '{"type":"response","command":"get_available_models","success":true,"data":{"models":[{"id":"claude-opus-5-5","name":"M","provider":"anthropic"},{"id":"gpt-6.3-astra","name":"N","provider":"openai"}]}}'"#;
    let script = format!("{}{models}\nexec sleep 600", unread::OFFERS);
    let place = Place::new(&root, "a", [])?;
    let (go_on, gate) = sync_channel::<()>(1);
    let gate = Mutex::new(gate);
    let mut inputs = place.inputs()?;
    inputs.programs.node = harness(&root, &script)?;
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
        let on = Order::Search(Some(ANTHROPIC.id.to_owned()));
        let takes = |session: &Session| session.takes(&on) && session.takes(&off);
        unread::until(&open, "the models", takes).await?;
        open.handle.order(on.clone()).await;
        unread::until(&open, "the wait", Session::search_waits).await?;
        open.handle.order(off.clone()).await;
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

    // The key that the search needs is there, and is not given.
    home.write("world.locked", "anthropic")?;
    let mut ui = home.open(Open::Existing(ui.id))?;
    ui.until(|session| model(session) == "MiniMax-M4" && switch(session).is_some())?;
    let asked = switch(&ui.session).ok_or("no switch")?;
    ui.send(Command::Order(asked.order))?;
    let why = "웹 검색을 켜지 못했습니다. Anthropic의 API key를 읽지 못했습니다";
    ui.until(|session| announced(session).iter().any(|line| line.starts_with(why)))?;
    same("the switch", searches(&ui.session), None)?;
    ui.end()?;

    // It is not there at all, so there is nothing to turn on.
    home.write("world.keys", "minimax")?;
    let mut ui = home.open(Open::Existing(ui.id))?;
    ui.until(|session| model(session) == "MiniMax-M4" && missing(session).is_some())?;
    let why = "웹 검색에는 Anthropic이나 OpenAI의 API key가 있어야 합니다.";
    same("why", missing(&ui.session).as_deref(), Some(why))?;
    check(switch(&ui.session).is_none(), "the switch", &ui.session)?;
    ui.end()?;

    // Now it is. The user has read this name, and no other one.
    home.write("world.locked", "")?;
    home.write("world.keys", "anthropic minimax")?;
    let mut ui = home.open(Open::Existing(ui.id))?;
    ui.until(|session| model(session) == "MiniMax-M4")?;
    ui.send(Command::Order(Order::Search(Some(MINIMAX.id.to_owned()))))?;
    turn_on(&mut ui, &ANTHROPIC)?;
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

pub(crate) fn cp27_search_goes_on_over_a_company_that_the_user_did_not_read() -> Tried {
    let root = Root::new()?;
    let script = [
        search("after the change"),
        done(),
        search("tokio 2.0"),
        Reply::Searched("tokio 2.0"),
        done(),
    ];
    let home = Home::new(&root, script)?;
    home.write("world.keys", "anthropic openai")?;
    let mut ui = home.open(home.new_session())?;
    turn_on(&mut ui, &ANTHROPIC)?;
    choose(&mut ui, "gpt-6.3-astra")?;
    let said = "모델의 제공사가 바뀌어 웹 검색을 껐습니다. 다시 켜면 OpenAI에서 검색합니다.";
    ui.until(|session| announced(session).iter().any(|line| line.contains(said)))?;
    same("the switch", searches(&ui.session), None)?;
    // A yes that was given for the company before does nothing any more.
    ui.send(Command::Order(Order::Search(Some(ANTHROPIC.id.to_owned()))))?;
    ui.turn()?;
    let told = last_output(&ui.session)?;
    check(told.contains(OFF), "after the change", told)?;
    same("the switch", searches(&ui.session), None)?;
    same("searches", searched(&home), Vec::new())?;

    turn_on(&mut ui, &OPENAI)?;
    ui.turn()?;
    let told = last_output(&ui.session)?;
    let whole =
        told.contains("Version 2.0 is out.") && told.contains("https://example.com/release");
    check(whole, "what the agent got", told)?;
    let company = (OPENAI.host.to_owned(), "Bearer sk-MARKER-openai".to_owned());
    let expected = vec![(company, "tokio 2.0".to_owned())];
    same("searches", searched(&home), expected)?;
    ui.end()
}
