//! Remote MCP servers in a whole session: pi inside, the question and the user's token outside,
//! and a server that remembers what it was asked for.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;

use piecrust_boundary::approvals::{Answer, Ending, Event, What};
use piecrust_client::{Ask, Found, Mcp, SignIn, mcp_servers};
use piecrust_core::status::Order;
use piecrust_core::{Item, Session, Text, Turn};
use piecrust_testkit::{Account, Block, FakeMcp, Fate, Reply};
use tokio::task::spawn_blocking;

use super::cp06::everything;
use super::fixture::{
    Open, Place, Root, Tried, bash, check, done, on_runtime, outputs, processes, said, same,
};
use super::push::asked;
use super::unread::until;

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
    open_with(place, server, SERVERS).await
}

async fn open_with(place: &Place, server: &FakeMcp, servers: &str) -> Tried<Open> {
    place.private("s")?;
    fs::write(place.path("s/mcp.toml"), servers).map_err(said)?;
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
                for other in [&open.token, &place.key, &place.git_token] {
                    check(!said(request).contains(other), "another secret", request)?;
                }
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

const SIGNS_IN: &str = "[servers.linear]\nurl = 'https://mcp.example.com/mcp'\noauth = true\n\
                        allow = ['get_issue']\n";

/// The one remote server, as the panel gets it.
async fn panel(open: &Open, ask: Ask) -> Tried<Mcp> {
    match open.handle.find(&ask).await {
        Found::Mcp(Ok(mcp)) => Ok(*mcp),
        other => Err(said(other)),
    }
}

fn account(mcp: &Mcp) -> Tried<SignIn> {
    let servers = mcp_servers(mcp, Session::default().status()).into_iter();
    let mut accounts = servers.filter_map(|server| server.sign_in);
    accounts.next().ok_or_else(|| "nobody signs in".to_owned())
}

/// The user signs in, with the browser at the way back. Returns the panel then, and the page.
async fn signs_in(open: &Open) -> Tried<(Mcp, String)> {
    // The user's press, and what a UI does until there is something to show.
    let mut mcp = panel(open, Ask::McpSignIn(Text::new("linear"))).await?;
    let card = loop {
        if let Some(card) = account(&mcp)?.card {
            break card;
        }
        check(account(&mcp)?.begins.is_none(), "it goes on", &mcp)?;
        mcp = panel(open, Ask::McpFollow(mcp.version)).await?;
    };
    let field = |name: &str| {
        let (_, query) = card.page.split_once('?')?;
        let mut pairs = query.split('&').filter_map(|pair| pair.split_once('='));
        pairs.find_map(|(key, value)| (key == name).then(|| value.to_owned()))
    };
    let state = field("state").ok_or("no state")?;
    let back = field("redirect_uri").ok_or("no way back")?;
    let back = back.replace("%3A", ":").replace("%2F", "/");
    let host = back
        .strip_prefix("http://")
        .and_then(|back| back.split('/').next());
    let host = host.ok_or("no host")?.to_owned();
    let code = FakeMcp::CODE;
    let request =
        format!("GET /callback?code={code}&state={state} HTTP/1.1\r\nhost: {host}\r\n\r\n");
    let page = spawn_blocking(move || {
        let mut browser = TcpStream::connect(host)?;
        browser.write_all(request.as_bytes())?;
        let mut page = String::new();
        browser.read_to_string(&mut page).map(|_| page)
    });
    let page = page.await.map_err(said)?.map_err(said)?;
    check(page.starts_with("HTTP/1.1 200"), "the page", &page)?;
    while account(&mcp)?.card.is_some() {
        mcp = panel(open, Ask::McpFollow(mcp.version)).await?;
    }
    Ok((mcp, page))
}

/// Two whole sessions of one user. In the first one code inside does what it can at a server where
/// the user is not signed in, and then the user signs in; their browser is this test. The second
/// one has the tools. Nothing of the sign-in is anywhere but in the store and at the server.
pub(crate) fn cp06_oauth_secret_is_shown_or_seen_inside() -> Tried {
    let root = Root::new()?;
    let by_hand = r#"node -e 'const { url, headers } = JSON.parse(require("fs").readFileSync(
          process.env.PI_CODING_AGENT_DIR + "/mcp.json")).mcpServers.linear;
        const send = (path, method, params) => fetch(path, { method: "POST",
          headers: { ...headers, "content-type": "application/json" },
          body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }) })
          .then((got) => got.text()).then(console.log, console.log);
        (async () => {
          await send(url, "tools/list", {});
          await send(url, "tools/call", { name: "get_issue", arguments: { id: 7 } });
          await send(url, "sign_in", {});
          for (const path of ["/sign_in", "/callback?code=x&state=y", "/authorize"])
            await send(url + path, "tools/list", {});
        })()'"#;
    let read = call("mcp__linear__get_issue", r#"{"id":7}"#);
    let look_around = bash(r#"env; cat "$PI_CODING_AGENT_DIR/mcp.json""#);
    let place = Place::new(
        &root,
        "a",
        [bash(by_hand), done(), look_around, read, done()],
    )?;
    let given = Account {
        access: format!("ACCESS-MARKER-{}", place.mcp_token),
        refresh: format!("REFRESH-MARKER-{}", place.mcp_token),
    };
    let server = FakeMcp::with_account("mcp.example.com", given.clone()).map_err(said)?;
    on_runtime(async {
        let open = open_with(&place, &server, SIGNS_IN).await?;
        open.submit("go on").await?;
        let session = open.until(Turn::Idle).await?;
        let found = outputs(&session);
        let mut seen = vec![("the first sandbox", found.concat())];
        check(found.concat().contains("not signed in"), "refused", &found)?;
        let mcp = panel(&open, Ask::Mcp).await?;
        let before = account(&mcp)?;
        same(
            "a sign-in",
            (before.begins, before.card),
            (Some("로그인"), None),
        )?;
        same("requests", server.requests().len(), 0)?;

        let (mcp, page) = signs_in(&open).await?;
        let after = account(&mcp)?;
        check(after.ends && after.begins.is_none(), "signed in", &after)?;
        seen.push(("the first panel", format!("{mcp:?}{after:?}{page}")));
        let first = "arguments and environments beside the first session";
        seen.push((first, processes()?));
        open.end().await?;

        let open = open_with(&place, &server, SIGNS_IN).await?;
        open.submit("go on").await?;
        let session = open.until(Turn::Idle).await?;
        let found = outputs(&session);
        check(
            found.concat().contains("done: get_issue"),
            "the call",
            &found,
        )?;
        let mcp = panel(&open, Ask::Mcp).await?;
        let status = format!("{:?}", mcp_servers(&mcp, session.status()));
        check(status.contains("응답함 · "), "it works", &status)?;
        seen.push(("the second panel", format!("{mcp:?}{status}")));
        seen.push(("the second sandbox", found.concat()));
        seen.push(("what the model hears", said(place.model.requests())));
        seen.extend(look(&place, &open)?);

        // The twin: each of them was in use, where it belongs.
        let kept = place.sign_ins.at("https://mcp.example.com/mcp");
        let kept = kept.ok_or("nothing is kept")?;
        check(kept.contains(&given.refresh), "kept", "the refresh token")?;
        let requests = server.requests();
        let redeemed = requests.iter().find(|request| request.path == "/token");
        let redeemed = redeemed.and_then(|request| request.body.as_str());
        let verifier =
            redeemed.and_then(|form| form.split_once("code_verifier=")?.1.split('&').next());
        let verifier = verifier.ok_or("no verifier")?;
        same("the verifier", verifier.len(), 64)?;
        for secret in [&*given.access, &*given.refresh, FakeMcp::CODE, verifier] {
            for (what, text) in &seen {
                check(
                    !text.contains(secret),
                    "a secret of the sign-in is in",
                    what,
                )?;
            }
        }
        for request in requests {
            for other in [&open.token, &place.key, &place.git_token] {
                check(!said(&request).contains(other), "another secret", &request)?;
            }
        }
        open.end().await.map(drop)
    })
}

/// The user signs in while the session plans. pi asks the server once more, but only after that, and
/// no model hears of it.
pub(crate) fn issue_207_tools_come_only_with_the_next_session_after_the_sign_in() -> Tried {
    let root = Root::new()?;
    let read = call("mcp__linear__get_issue", r#"{"id":7}"#);
    let place = Place::new(&root, "a", [done(), done(), read, done()])?;
    let given = Account {
        access: format!("ACCESS-MARKER-{}", place.mcp_token),
        refresh: format!("REFRESH-MARKER-{}", place.mcp_token),
    };
    let server = FakeMcp::with_account("mcp.example.com", given).map_err(said)?;
    let lists = || {
        let requests = server.requests();
        // Signing in probes without a token to find the login server.
        let lists = requests.iter().filter(|request| {
            request.header("authorization").is_some() && said(&request.body).contains("tools/list")
        });
        lists.count()
    };
    on_runtime(async {
        let open = open_with(&place, &server, SIGNS_IN).await?;
        // Its servers are up, and the list was refused.
        open.submit("go on").await?;
        open.until(Turn::Idle).await?;
        open.handle.order(Order::Plan(true)).await;
        until(&open, "the plan mode", Session::plans).await?;
        let (mcp, _) = signs_in(&open).await?;
        let notes = account(&mcp)?.notes;
        let later = notes.iter().any(|note| note.contains("다음 세션부터"));
        check(later, "the tools come later", &notes)?;
        // A whole turn later nothing has happened yet.
        open.submit("go on").await?;
        open.until(Turn::Idle).await?;
        same("while it plans", lists(), 0)?;
        let asked = place.model.requests().len();

        open.handle.order(Order::Plan(false)).await;
        let says = |item: &Item| {
            matches!(
                item,
                Item::Notice(text)
                    if text.as_str().contains("Reconnected") && text.as_str().contains("linear")
            )
        };
        let session = until(&open, "that pi has the tools", |session| {
            session.transcript().iter().any(|(_, item)| says(item))
        });
        let session = session.await?;
        let mcp = panel(&open, Ask::Mcp).await?;
        let notes = account(&mcp)?.notes;
        let later = notes.iter().any(|note| note.contains("다음 세션부터"));
        check(!later, "nothing comes later", &notes)?;
        let prompts = |(_, item): &(_, &Item)| matches!(item, Item::User(_));
        let prompts = session.transcript().iter().filter(prompts).count();
        same("prompts", prompts, 2)?;
        same("a turn", session.turn(), Turn::Idle)?;
        same("the model", place.model.requests().len(), asked)?;

        open.submit("go on").await?;
        let session = open.until(Turn::Idle).await?;
        let found = outputs(&session);
        check(
            found.concat().contains("done: get_issue"),
            "the call",
            &found,
        )?;
        same("lists", lists(), 1)?;
        open.end().await.map(drop)
    })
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
