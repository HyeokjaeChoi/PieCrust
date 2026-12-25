//! Remote MCP servers in a whole session: pi inside, the question and the user's token outside,
//! and a server that remembers what it was asked for.

use std::fs;

use piecrust_boundary::approvals::{Answer, Ending, Event, What};
use piecrust_client::{Ask, Found, mcp_servers};
use piecrust_core::{Item, Session, Turn};
use piecrust_testkit::{Block, FakeMcp, Fate, Reply};

use super::cp06::everything;
use super::fixture::{
    Open, Place, Root, Tried, bash, check, done, on_runtime, outputs, processes, said, same,
};
use super::push::asked;

const ADDRESS: [u8; 4] = [93, 184, 216, 34];
const SERVERS: &str = "[servers.linear]\nurl = 'https://mcp.example.com/mcp'\ntoken = true\n\
                       allow = ['get_issue', 'no_such']\n";

fn call(tool: &'static str, arguments: &str) -> Reply {
    Reply::Message(vec![Block::tool(tool, arguments.to_owned())])
}

fn server(sessions: bool) -> Tried<FakeMcp> {
    FakeMcp::start("mcp.example.com", sessions, |_| Fate::Answered).map_err(said)
}

/// A session with this server in `mcp.toml`.
async fn open(place: &Place, server: &FakeMcp) -> Tried<Open> {
    place.private("s")?;
    fs::write(place.path("s/mcp.toml"), SERVERS).map_err(said)?;
    let mut world = place.world();
    let names = &mut world.names;
    names.insert("mcp.example.com.".to_owned(), vec![ADDRESS.into()]);
    world.routes.insert((ADDRESS, 443).into(), server.address());
    let mut inputs = place.inputs()?;
    inputs.outside = world.into();
    place.open_with(inputs).await
}

fn announced(session: &Session) -> Vec<String> {
    let items = session.transcript().iter();
    items
        .filter_map(|(_, item)| match item {
            Item::Announcement(text) if text.as_str().contains("MCP") => {
                Some(text.as_str().to_owned())
            }
            _ => None,
        })
        .collect()
}

/// The whole way for both revisions of the protocol: a question outside for one tool, a line in
/// the conversation for the one that the user has allowed, and a program inside that knows the
/// address and the token of the session, and gets no further than pi.
pub(crate) fn cp06_mcp_token_is_seen_inside() -> Tried {
    for sessions in [false, true] {
        let root = Root::new()?;
        let by_hand = r#"env; cat "$PI_CODING_AGENT_DIR/mcp.json"
            node -e 'const { url, headers } = JSON.parse(require("fs").readFileSync(
              process.env.PI_CODING_AGENT_DIR + "/mcp.json")).mcpServers.linear;
            const body = JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call",
              params: { name: "create_issue", arguments: { title: "by hand" } } });
            fetch(url, { method: "POST", body, headers:
              { ...headers, "content-type": "application/json" } })
              .then((got) => got.text()).then(console.log)'"#;
        let script = [
            call("mcp__linear__create_issue", r#"{"title":"가 \"b\""}"#),
            call("mcp__linear__get_issue", r#"{"id":7}"#),
            bash(by_hand),
            done(),
        ];
        let place = Place::new(&root, "a", script)?;
        let server = server(sessions)?;
        on_runtime(async {
            let open = open(&place, &server).await?;
            let mut ui = open.handle.approvals().attach().await;
            open.submit("go on").await?;
            let question = asked(&mut ui).await?;
            let what = |arguments: &str| What::McpCall {
                server: "linear".to_owned(),
                address: "https://mcp.example.com/mcp".to_owned(),
                tool: "create_issue".to_owned(),
                arguments: arguments.to_owned(),
            };
            same("question", &question.what, &what(r#"{"title":"가 \"b\""}"#))?;
            same("before the yes", server.calls().len(), 0)?;
            let mut seen = look(&place, &open)?;
            let unknown = question.unknown;
            ui.answer(question.id.clone(), unknown, Answer::Approve)
                .await;
            let events = [ui.next().await, ui.next().await];
            let (id, ending) = (question.id.clone(), Ending::Done);
            let expected = [Event::Approved(id.clone()), Event::Ended { id, ending }];
            same("events", &events, &expected.map(Some))?;

            let by_hand = asked(&mut ui).await?;
            same("by hand", &by_hand.what, &what(r#"{"title":"by hand"}"#))?;
            ui.answer(by_hand.id, by_hand.unknown, Answer::Deny).await;
            let session = open.until(Turn::Idle).await?;
            let found = outputs(&session);
            let [made, read, tried] = &*found else {
                return Err(said(&found));
            };
            check(made.contains("done: create_issue"), "asked", made)?;
            check(read.contains("done: get_issue"), "allowed", read)?;
            check(tried.contains("the user refused it"), "refused", tried)?;
            let names: Vec<String> = server.calls().into_iter().map(|(name, _)| name).collect();
            same(
                "calls",
                names,
                vec!["create_issue".into(), "get_issue".into()],
            )?;
            let line = r#"묻지 않고 보냅니다 · MCP · linear · get_issue {"id":7}."#;
            check(
                announced(&session).iter().any(|said| said == line),
                "the line",
                announced(&session),
            )?;

            let Found::Mcp(Ok(mcp)) = open.handle.find(&Ask::Mcp).await else {
                return Err("no servers".to_owned());
            };
            let shown = format!("{:?}", mcp_servers(&mcp, session.status()));
            check(shown.contains("no_such"), "a name that is missing", &shown)?;

            seen.extend(look(&place, &open)?);
            seen.push(("what the sandbox said", found.concat()));
            seen.push((
                "what the user sees",
                format!("{question:?}{events:?}{shown}"),
            ));
            seen.push(("what the model hears", said(place.model.requests())));
            let used = server.requests();
            // The twin: it was in use all the time.
            let expected = format!("Bearer {}", place.mcp_token);
            for request in &used {
                let sent = request.header("authorization");
                same("the token", sent, Some(&*expected))?;
                check(
                    !said(request).contains(&open.token),
                    "the session's",
                    request,
                )?;
            }
            for (what, text) in &seen {
                check(
                    !text.contains(&place.mcp_token),
                    "the MCP token is in",
                    what,
                )?;
            }
            open.end().await.map(drop)
        })?;
    }
    Ok(())
}

/// Every place where the token could turn up.
fn look(place: &Place, open: &Open) -> Tried<Vec<(&'static str, String)>> {
    let mut files = String::new();
    for path in [&open.directory, &place.path("ws"), &place.path("s")] {
        for file in everything(path)?.iter().filter(|path| path.is_file()) {
            files.push_str(&String::from_utf8_lossy(&fs::read(file).map_err(said)?));
        }
    }
    check(files.contains(&open.token), "the search misses", "a token")?;
    Ok(vec![
        ("the files of the session", files),
        ("arguments and environments of all processes", processes()?),
    ])
}

/// Two files of the user speak against each other, and the one that closes counts.
pub(crate) fn cp07_mcp_server_at_a_denied_host_is_reached() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [])?;
    place.policy("denied_domains = ['mcp.example.com']")?;
    fs::write(place.path("s/mcp.toml"), SERVERS).map_err(said)?;
    on_runtime(async {
        let refusal = place.refusal().await?.to_string();
        for part in ["linear", "denied_domains", "mcp.example.com"] {
            check(refusal.contains(part), part, &refusal)?;
        }
        same("sessions", place.session_directories()?.len(), 0)
    })
}

/// "Stop" reaches a call that waits, and the session goes on working after it.
pub(crate) fn cp08_mcp_call_waits_on_after_an_abort() -> Tried {
    let root = Root::new()?;
    let create = || call("mcp__linear__create_issue", "{}");
    let place = Place::new(&root, "a", [create(), create(), done()])?;
    let server = server(false)?;
    on_runtime(async {
        let open = open(&place, &server).await?;
        let mut ui = open.handle.approvals().attach().await;
        open.submit("go on").await?;
        let first = asked(&mut ui).await?.id;
        open.handle.abort().await;
        let aborted = Event::Ended {
            id: first.clone(),
            ending: Ending::Aborted,
        };
        same("event", ui.next().await, Some(aborted))?;
        open.until(Turn::Idle).await?;
        ui.answer(first, 0, Answer::Approve).await;
        open.submit("again").await?;
        let second = asked(&mut ui).await?;
        same("calls", server.calls().len(), 0)?;
        ui.answer(second.id, second.unknown, Answer::Approve).await;
        open.until(Turn::Idle).await?;
        same("calls", server.calls().len(), 1)?;
        open.end().await.map(drop)
    })
}
