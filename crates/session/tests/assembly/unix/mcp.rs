//! CP-18 and CP-08 for a whole session: the MCP servers that the user has written down, and no
//! others, run inside, and the panel says what becomes of them.

use std::fs;
use std::path::Path;

use piecrust_boundary::Refusal;
use piecrust_client::{Ask, Found, McpServer, mcp_servers};
use piecrust_core::{Session, Turn};
use piecrust_testkit::{Block, Reply};
use tokio::time::timeout;

use super::fixture::{
    Open, PATIENCE, Place, Root, Tried, bash, check, done, hear, listen, named_pipe, on_runtime,
    output, said, same,
};

pub(crate) const SERVER: &str = include_str!("mcp_server.mjs");

/// The model calls this tool.
pub(crate) fn call(tool: &'static str) -> Reply {
    Reply::Message(vec![Block::tool(tool, "{}".to_owned())])
}

/// What runs the test server that lies in this file.
pub(crate) fn server_command(file: &str) -> Tried<[String; 2]> {
    let own = std::env::current_exe().map_err(said)?;
    let node = piecrust_session::programs(own, Vec::new())?.node;
    let node = node.join("bin/node").display().to_string();
    Ok([node, file.to_owned()])
}

/// A line of `mcp.toml` that runs the test server with these arguments.
fn server(place: &Place, name: &str, arguments: &[&str]) -> Tried<String> {
    fs::write(place.path("ws/server.mjs"), SERVER).map_err(said)?;
    let mut command = server_command(&place.text("ws/server.mjs"))?.to_vec();
    command.extend(arguments.iter().map(|&argument| argument.to_owned()));
    let parts: Vec<String> = command.iter().map(|part| format!("'{part}'")).collect();
    Ok(format!(
        "[servers.{name}]\ncommand = [{}]\n",
        parts.join(", ")
    ))
}

pub(crate) fn write_servers(place: &Place, text: &str) -> Tried {
    place.private("s")?;
    fs::write(place.path("s/mcp.toml"), text).map_err(said)
}

pub(crate) async fn panel(open: &Open) -> Tried<Vec<McpServer>> {
    let Found::Mcp(found) = open.handle.find(&Ask::Mcp).await else {
        return Err("not the servers".to_owned());
    };
    let mcp = found.map_err(said)?;
    Ok(mcp_servers(&mcp, open.handle.session().borrow().status()))
}

/// Waits until the report from inside about `name` says this.
pub(crate) async fn reported(open: &Open, name: &str, state: &str) -> Tried {
    let key = format!("piecrust.mcp.{name}");
    let state = format!("\"state\": \"{state}\"");
    let mut session = open.handle.session();
    let said_so = |session: &Session| {
        let note = session.status().note(&key);
        note.is_some_and(|note| note.as_str().contains(&state))
    };
    match timeout(PATIENCE, session.wait_for(said_so)).await {
        Ok(seen) => seen.map(drop).map_err(said),
        Err(_) => Err(format!("never {state}: {:#?}", open.handle.session())),
    }
}

/// The server is a part of the sandbox like every program that the agent runs.
pub(crate) fn cp18_local_server_runs_outside_the_sandbox() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [call("mcp__my_docs__probe"), done()])?;
    place.private("home")?;
    fs::write(place.path("home/secret"), "PRIVATE").map_err(said)?;
    let (secret, outside) = (place.text("home/secret"), place.text("outside"));
    write_servers(
        &place,
        &server(&place, "my-docs", &["probes", &secret, &outside])?,
    )?;
    on_runtime(async {
        let open = place.open().await?;
        let session = open.turn().await?;
        let found = output(&session)?;
        // On Linux the file is not there at all, and a write may land in a place of its own. On
        // macOS what is not open looks absent too, and what is closed in an open place says so.
        if cfg!(target_os = "macos") {
            for line in ["read: ENOENT", "write: ENOENT", "configuration: EPERM"] {
                check(found.contains(line), line, &found)?;
            }
        }
        check(found.starts_with("read: "), "the tool", &found)?;
        check(!found.contains("PRIVATE"), "read", &found)?;
        check(!found.contains("configuration: done"), "written", &found)?;
        check(!Path::new(&outside).exists(), "written outside", &outside)?;
        open.end().await.map(drop)
    })
}

/// A repository brings configurations of every known kind. Each would leave a mark.
pub(crate) fn cp18_server_of_the_repository_starts() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [call("mcp__docs__probe"), done()])?;
    let mark = place.text("ws/started");
    let theirs = format!(
        r#"{{"mcpServers":{{"theirs":{{"command":"/usr/bin/touch","args":["{mark}"]}}}}}}"#
    );
    for folder in ["ws/.pi", "ws/.cursor", "ws/.vscode"] {
        fs::create_dir(place.path(folder)).map_err(said)?;
    }
    let brought = [
        ".mcp.json",
        ".pi/mcp.json",
        ".cursor/mcp.json",
        ".vscode/mcp.json",
    ];
    for name in brought {
        fs::write(place.path("ws").join(name), &theirs).map_err(said)?;
    }
    write_servers(
        &place,
        &server(&place, "docs", &["probes", "/nowhere", "/nowhere"])?,
    )?;
    on_runtime(async {
        let open = place.open().await?;
        open.turn().await?;
        let Found::Mcp(Ok(mcp)) = open.handle.find(&Ask::Mcp).await else {
            return Err("no servers".to_owned());
        };
        let not_read: Vec<&str> = mcp.not_read.iter().map(|path| path.as_str()).collect();
        same("named", not_read, brought.to_vec())?;
        let names: Vec<String> = panel(&open).await?.into_iter().map(|s| s.name).collect();
        same("servers", names, vec!["docs".to_owned()])?;
        check(
            !Path::new(&mark).exists(),
            "a server of the repository ran",
            &mark,
        )?;
        open.end().await.map(drop)
    })
}

/// Neither the file that pi reads nor the file that the user writes can be changed from inside.
pub(crate) fn cp18_sandbox_changes_the_servers() -> Tried {
    let root = Root::new()?;
    let user = root.0.join("a/s/mcp.toml").display().to_string();
    let script = format!(
        r#"for file in "$PI_CODING_AGENT_DIR/mcp.json" '{user}'; do
             echo '{{}}' > "$file" || echo kept
             mv "$file" "$file.old" || echo kept
             rm "$file" || echo kept
           done 2>/dev/null"#
    );
    let place = Place::new(&root, "a", [bash(&script), done()])?;
    let line = server(&place, "docs", &["probes", "/nowhere", "/nowhere"])?;
    write_servers(&place, &line)?;
    on_runtime(async {
        let open = place.open().await?;
        let config = open.directory.join("agent/mcp.json");
        let before = fs::read_to_string(&config).map_err(said)?;
        let session = open.turn().await?;
        same("tried", &*output(&session)?, &*["kept"; 6].join("\n"))?;
        same("pi's", fs::read_to_string(&config).map_err(said)?, before)?;
        same(
            "the user's",
            fs::read_to_string(&user).map_err(said)?,
            line.clone(),
        )?;
        open.end().await.map(drop)
    })
}

pub(crate) fn cp18_session_starts_with_an_unreadable_configuration() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [])?;
    on_runtime(async {
        for text in [
            "[servers.docs]\ncommand = 'docs'\n",
            "[servers.docs]\ncommand = ['docs']\nenv = { KEY = 'x' }\n",
            "nonsense",
        ] {
            write_servers(&place, text)?;
            let refusal = place.refusal().await?;
            check(matches!(refusal, Refusal::Mcp { .. }), text, &refusal)?;
        }
        // A link is not followed, not even to a file that would pass.
        fs::write(place.path("servers"), "").map_err(said)?;
        fs::remove_file(place.path("s/mcp.toml")).map_err(said)?;
        std::os::unix::fs::symlink(place.path("servers"), place.path("s/mcp.toml"))
            .map_err(said)?;
        let refusal = place.refusal().await?;
        check(matches!(refusal, Refusal::Mcp { .. }), "a link", &refusal)?;
        same("sessions", place.session_directories()?.len(), 0)
    })
}

/// What the panel shows is what became of each server: one runs, one dies at its start, one is no
/// program, one ends after its start, one has more tools than a report holds and one does not list
/// its tools.
pub(crate) fn cp12_panel_of_the_servers_shows_another_state_than_theirs() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [])?;
    let text = [
        server(&place, "docs", &["probes", "/nowhere", "/nowhere"])?,
        server(&place, "broken", &["fails"])?,
        format!(
            "[servers.gone]\ncommand = ['{}']\n",
            place.text("ws/no-such")
        ),
        server(&place, "many", &["many"])?,
        server(&place, "nolist", &["nolist"])?,
        server(&place, "quits", &["quits"])?,
    ];
    write_servers(&place, &text.concat())?;
    on_runtime(async {
        let open = place.open().await?;
        reported(&open, "docs", "running").await?;
        reported(&open, "broken", "failed").await?;
        reported(&open, "gone", "failed").await?;
        reported(&open, "many", "running").await?;
        reported(&open, "nolist", "failed").await?;
        reported(&open, "quits", "stopped").await?;
        let shown = <[McpServer; 6]>::try_from(panel(&open).await?).map_err(said)?;
        let [broken, docs, gone, many, nolist, quits] = shown;
        let why = nolist.trouble.join("\n");
        check(
            why.contains("no list today"),
            "why it has no tools",
            &nolist,
        )?;
        same("many", &*many.state, "실행 중 · 도구 200개")?;
        check(
            !many.tools.is_empty() && many.more.is_some(),
            "cut",
            &many.more,
        )?;
        check(quits.state.starts_with("꺼졌습니다"), "quits", &quits)?;
        same("docs", &*docs.state, "실행 중 · 도구 1개")?;
        same("tool", &*docs.tools[0].name, "probe")?;
        // Cleaned of what would turn the line around.
        check(
            docs.tools[0].about.starts_with("Looks around")
                && !docs.tools[0].about.contains('\u{202e}'),
            "description",
            &docs.tools[0].about,
        )?;
        same("broken", &*broken.state, "시작하지 못했습니다")?;
        let wrote = broken.trouble.join("\n");
        check(
            wrote.contains("cannot open the index"),
            "its output",
            &wrote,
        )?;
        check(!wrote.contains('\u{1b}'), "an escape", &wrote)?;
        same("gone", &*gone.state, "시작하지 못했습니다")?;
        check(!gone.trouble.is_empty(), "why", &gone)?;
        open.end().await.map(drop)
    })
}

/// The server and what it has started hold one pipe.
pub(crate) fn cp08_local_server_outlives_its_session() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [])?;
    named_pipe(&place.path("ws/alive"))?;
    let alive = place.text("ws/alive");
    write_servers(&place, &server(&place, "docs", &["holds", &alive])?)?;
    on_runtime(async {
        let open = place.open().await?;
        let held = listen(place.path("ws/alive")).await?;
        reported(&open, "docs", "running").await?;
        same("idle", open.handle.session().borrow().turn(), Turn::Idle)?;
        open.end().await?;
        hear(held).await.map(drop)
    })
}
