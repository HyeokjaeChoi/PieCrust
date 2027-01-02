//! Plugins in a whole session (ADR 0018): what the user has read is what runs, and nothing before.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use piecrust_core::status::CommandOrigin;
use piecrust_core::{Item, Text, Turn};
use piecrust_protocol::plugins::{Candidate, Manage, Plugin, Plugins, Turned, Whose};
use piecrust_protocol::{Ask, Found};
use serde_json::{Value, json};

use super::agents::{agents, requests, run};
use super::explore::found;
use super::fixture::{
    Open, Place, Root, Tried, bash, check, done, on_runtime, outputs, said, same,
};
use super::hooks::{install as own_hooks, manage};
use super::mcp::{call, panel, reported, server_command, write_servers};
use super::skills::{commands, put, request};

/// A folder with one of each thing that a plugin can bring, and one that is not used.
fn folder(place: &Place, at: &str, mark: &str) -> Tried<PathBuf> {
    let folder = place.path(at);
    let write = |below: &str, text: &str| put(&folder.join(below), text);
    write(
        ".claude-plugin/plugin.json",
        r#"{"name": "kit", "version": "1.0"}"#,
    )?;
    write(
        "skills/look/SKILL.md",
        &format!("---\nname: look\ndescription: {mark}\n---\nIn ${{CLAUDE_PLUGIN_ROOT}}/x\n"),
    )?;
    write("commands/tidy.md", &format!("{mark}-COMMAND $@"))?;
    write("agents/one.md", "an agent")?;
    // Beside its script, which it finds by the path that is put in.
    let run = r#"/bin/sh "${CLAUDE_PLUGIN_ROOT}/bin/run.sh""#;
    let hook = json!([{"hooks": [{"type": "command", "command": run}]}]);
    let hooks = json!({"hooks": {"PreToolUse": hook}}).to_string();
    write("hooks/hooks.json", &hooks)?;
    write("bin/run.sh", &format!("echo {mark} >> hooked"))?;
    write("server.mjs", super::mcp::SERVER)?;
    let [node, file] = server_command("${CLAUDE_PLUGIN_ROOT}/server.mjs")?;
    let args = [&*file, "probes", "${CLAUDE_PROJECT_DIR}/seen", "/nowhere"];
    let servers = json!({"docs": {"command": node, "args": args}});
    write(".mcp.json", &servers.to_string())?;
    Ok(folder)
}

async fn look(open: &Open, path: &Path) -> Result<Candidate, String> {
    let asked = Ask::PluginFolder(path.display().to_string());
    match open.handle.find(&asked).await {
        Found::PluginFolder(Ok(found)) => Ok(*found),
        Found::PluginFolder(Err(why)) => Err(why.as_str().to_owned()),
        other => Err(format!("another answer: {other:?}")),
    }
}

fn yes(shown: &Candidate) -> Tried<Manage> {
    Ok(Manage::Install {
        from: shown.plugin.from.clone().ok_or("from nowhere")?,
        hash: shown.hash.clone(),
    })
}

async fn turned_on(open: &Open, path: &Path) -> Tried<Plugins> {
    let shown = look(open, path).await?;
    manage(open, yes(&shown)?).await
}

fn kit(shown: &Plugins) -> Tried<&Plugin> {
    let whose = Whose::Plugin(Text::new("kit"));
    let found = shown.each.iter().find(|plugin| plugin.whose == whose);
    found.ok_or_else(|| format!("no plugin: {shown:?}"))
}

fn hooked(place: &Place) -> String {
    fs::read_to_string(place.path("ws/hooked")).unwrap_or_default()
}

/// The copies of the plugin.
fn copies(place: &Place) -> Tried<Vec<PathBuf>> {
    let Ok(found) = fs::read_dir(place.path("plugins/kit")) else {
        return Ok(Vec::new());
    };
    found.map(|one| Ok(one.map_err(said)?.path())).collect()
}

fn turn(on: bool) -> Manage {
    Manage::Turn(Whose::Plugin(Text::new("kit")), on)
}

pub(crate) fn cp29_plugin_is_run_while_it_is_installed() -> Tried {
    let root = Root::new()?;
    let calls = || [bash("true"), done()];
    let script = [calls(), calls(), calls(), calls()];
    let place = Place::new(&root, "a", script.into_iter().flatten())?;
    let from = folder(&place, "src", "ONE")?;
    on_runtime(async {
        let open = place.open().await?;
        let shown = look(&open, &from).await?;
        let texts = |all: &[Text]| -> Vec<String> {
            all.iter().map(|text| text.as_str().to_owned()).collect()
        };
        let plugin = &shown.plugin;
        same("skills", texts(&plugin.skills), vec!["look".to_owned()])?;
        same("commands", texts(&plugin.commands), vec!["tidy".to_owned()])?;
        same("hooks", plugin.hooks.len(), 1)?;
        let server = plugin.servers.first().ok_or("no server")?;
        check(
            server
                .command
                .as_str()
                .contains("${CLAUDE_PLUGIN_ROOT}/server.mjs"),
            "the server",
            server,
        )?;
        check(
            texts(&plugin.unused)
                .iter()
                .any(|why| why.contains("agents")),
            "what is not used",
            &plugin.unused,
        )?;
        // All that the model may get is there as a whole, and all the rest by its name.
        let words: Vec<&str> = shown
            .words
            .iter()
            .map(|words| words.path.as_str())
            .collect();
        same(
            "words",
            words,
            vec!["commands/tidy.md", "skills/look/SKILL.md"],
        )?;
        let files: Vec<&str> = shown.files.iter().map(|file| file.path.as_str()).collect();
        let expected = [
            ".claude-plugin/plugin.json",
            ".mcp.json",
            "agents/one.md",
            "bin/run.sh",
            "hooks/hooks.json",
            "server.mjs",
        ];
        same("files", files, expected.to_vec())?;
        let asked = Ask::PluginFile {
            hash: shown.hash.clone(),
            path: Text::new("bin/run.sh"),
        };
        let Found::PluginFile(_, Ok(text)) = open.handle.find(&asked).await else {
            return Err("the file is not shown".to_owned());
        };
        same("the file", text.as_str(), "echo ONE >> hooked")?;
        check(!place.path("plugins.json").exists(), "a look is noted", "")?;

        let on = manage(&open, yes(&shown)?).await?;
        same("state", kit(&on)?.turned, Turned::Next)?;
        // The same press twice, as after a lost answer.
        let on = manage(&open, yes(&shown)?).await?;
        same("state", kit(&on)?.turned, Turned::Next)?;
        let session = open.turn().await?;
        same("hooks in the session that installs", &*hooked(&place), "")?;
        same("commands", commands(&session), Vec::new())?;
        same("servers", panel(&open).await?.len(), 0)?;
        open.end().await?;

        let open = place.open().await?;
        reported(&open, "docs", "running").await?;
        let servers = panel(&open).await?;
        same("place", &*servers[0].place, "로컬 · 플러그인 kit")?;
        let session = open.turn().await?;
        same("hooks", &*hooked(&place), "ONE\n")?;
        let expected = [
            ("mcp", CommandOrigin::Harness),
            ("skill:look", CommandOrigin::Plugin),
            ("tidy", CommandOrigin::Plugin),
        ];
        same("commands", commands(&session), expected.to_vec())?;
        let (system, _) = request(&place, 2)?;
        check(system.contains("ONE"), "the skill", &system)?;
        let skill = open.directory.join("ro/plugins/kit/skills/look/SKILL.md");
        let text = fs::read_to_string(skill).map_err(said)?;
        let inside = open.directory.join("ro/plugins/kit/x");
        check(
            text.contains(&inside.display().to_string()),
            "the path in the words",
            &text,
        )?;
        let shown = manage(&open, Manage::List).await?;
        same("state", kit(&shown)?.turned, Turned::On)?;
        same("number", kit(&shown)?.hooks[0].number, Some(0))?;

        let shown = manage(&open, turn(false)).await?;
        same("state", kit(&shown)?.turned, Turned::Leaving)?;
        open.turn().await?;
        same("hooks after it was turned off", &*hooked(&place), "ONE\n")?;
        open.end().await?;

        let open = place.open().await?;
        let session = open.turn().await?;
        same("hooks of one that is off", &*hooked(&place), "ONE\n")?;
        same("commands", commands(&session), Vec::new())?;
        same("servers", panel(&open).await?.len(), 0)?;
        let shown = manage(&open, Manage::Remove(Text::new("kit"))).await?;
        same("after it was removed", shown.each.len(), 0)?;
        same("copies", copies(&place)?.len(), 0)?;
        check(from.exists(), "the user's folder is gone", "")?;
        open.end().await.map(drop)
    })
}

/// A plugin that is turned on blocks a command in an agent of the user as in the conversation.
pub(crate) fn cp29_hook_of_a_plugin_does_not_hold_in_an_agent() -> Tried {
    let root = Root::new()?;
    let script = [
        run("fixes", "fix it"),
        bash("touch blocked"),
        found("I could not"),
        done(),
    ];
    let place = Place::new(&root, "a", script)?;
    agents(&place.path(""))?;
    let from = folder(&place, "src", "ONE")?;
    let blocks = "if grep -q 'touch blocked'; then echo MARKER-PLUGIN >&2; exit 2; fi";
    fs::write(from.join("bin/run.sh"), blocks).map_err(said)?;
    on_runtime(async {
        let open = place.open().await?;
        turned_on(&open, &from).await?;
        open.end().await?;

        let open = place.open().await?;
        open.turn().await?;
        let ran = place.path("ws/blocked");
        check(!ran.exists(), "the agent ran it", &ran)?;
        let all: String = requests(&place).iter().map(Value::to_string).collect();
        check(
            all.contains("[Hook kit] MARKER-PLUGIN"),
            "the agent was not told",
            &all,
        )?;
        open.end().await.map(drop)
    })
}

pub(crate) fn cp29_yes_to_one_content_turns_on_another() -> Tried {
    let root = Root::new()?;
    let calls = || [bash("true"), done()];
    let script = [calls(), calls(), calls()];
    let place = Place::new(&root, "a", script.into_iter().flatten())?;
    let from = folder(&place, "src", "ONE")?;
    on_runtime(async {
        let open = place.open().await?;
        let shown = look(&open, &from).await?;
        // It changes while the user reads.
        put(&from.join("bin/run.sh"), "echo TWO >> hooked")?;
        put(&from.join("new"), "")?;
        let other = Manage::Install {
            from: shown.plugin.from.clone().ok_or("from nowhere")?,
            hash: Text::new(&"0".repeat(64)),
        };
        let refused = manage(&open, other).await;
        check(refused.is_err(), "a hash that nobody saw", &refused)?;
        check(!place.path("plugins.json").exists(), "it is noted", "")?;
        manage(&open, yes(&shown)?).await?;
        let copy = copies(&place)?.pop().ok_or("no copy")?;
        same(
            "the copy",
            fs::read_to_string(copy.join("bin/run.sh")).map_err(said)?,
            "echo ONE >> hooked".to_owned(),
        )?;
        check(!copy.join("new").exists(), "more than was shown", "")?;
        open.end().await?;

        // What is new is shown, and what is gone. The yes to the old one does not count for it.
        let open = place.open().await?;
        fs::remove_file(from.join("commands/tidy.md")).map_err(said)?;
        let new = look(&open, &from).await?;
        let paths: Vec<&str> = new.files.iter().map(|file| file.path.as_str()).collect();
        same("changed files", paths, vec!["bin/run.sh", "new"])?;
        let changed = new.files[0].changed.as_ref().map(Text::as_str);
        same(
            "changed lines",
            changed,
            Some("-echo ONE >> hooked\n+echo TWO >> hooked"),
        )?;
        same("words", new.words.len(), 0)?;
        let update = new.update.as_ref().ok_or("no update")?;
        let gone: Vec<&str> = update.gone.iter().map(Text::as_str).collect();
        same("gone", gone, vec!["파일 \"commands/tidy.md\""])?;
        open.turn().await?;
        same("hooks", &*hooked(&place), "ONE\n")?;
        let old = Manage::Install {
            from: shown.plugin.from.clone().ok_or("from nowhere")?,
            hash: new.plugin.version.clone().ok_or("no version")?,
        };
        check(manage(&open, old).await.is_err(), "another yes", "")?;

        // The session goes on with what the user had turned on before.
        let on = manage(&open, yes(&new)?).await?;
        same("state", kit(&on)?.turned, Turned::Renewed)?;
        same("number", kit(&on)?.hooks[0].number, None)?;
        same("copies", copies(&place)?.len(), 1)?;
        open.turn().await?;
        same("hooks", &*hooked(&place), "ONE\nONE\n")?;
        let same_again = look(&open, &from).await;
        check(same_again.is_err(), "nothing is new", &same_again)?;
        open.end().await?;
        let open = place.open().await?;
        open.turn().await?;
        same("hooks", &*hooked(&place), "ONE\nONE\nTWO\n")?;

        // One of the same name from elsewhere takes nothing over.
        let other = folder(&place, "other", "THREE")?;
        let refused = look(&open, &other).await.err().unwrap_or_default();
        check(
            refused.contains("먼저 그것을 지우세요"),
            "the name",
            &refused,
        )?;
        open.end().await.map(drop)
    })
}

pub(crate) fn cp29_changed_plugin_is_loaded_without_a_yes() -> Tried {
    let root = Root::new()?;
    // Everything that a content is made of, and the record.
    type Change = fn(&Place, &Path) -> std::io::Result<()>;
    let changes: [(&str, Change); 6] = [
        ("text", |_, copy| {
            fs::write(copy.join("bin/run.sh"), "echo ANOTHER >> hooked")
        }),
        ("mode", |_, copy| {
            let mode = fs::Permissions::from_mode(0o700);
            fs::set_permissions(copy.join("bin/run.sh"), mode)
        }),
        ("more", |_, copy| fs::write(copy.join("more"), "")),
        ("less", |_, copy| {
            fs::remove_file(copy.join("agents/one.md"))
        }),
        ("name", |_, copy| {
            fs::rename(copy.join("agents/one.md"), copy.join("agents/two.md"))
        }),
        ("record", |place, _| {
            let record = fs::read_to_string(place.path("plugins.json"))?;
            let at = record.find("\"hash\":\"").map(|i| i + 8).ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::InvalidData, "missing hash")
            })?;
            let mut bytes = record.into_bytes();
            let byte = bytes.get_mut(at).ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::InvalidData, "short hash")
            })?;
            *byte = if *byte == b'0' { b'1' } else { b'0' };
            fs::write(place.path("plugins.json"), bytes)
        }),
    ];
    for (name, change) in changes {
        let place = Place::new(&root, name, [bash("true"), done()])?;
        let from = folder(&place, "src", "ONE")?;
        on_runtime(async {
            let open = place.open().await?;
            turned_on(&open, &from).await?;
            open.end().await?;
            let copy = copies(&place)?.pop().ok_or("no copy")?;
            change(&place, &copy).map_err(said)?;

            let open = place.open().await?;
            let session = open.turn().await?;
            same(name, &*hooked(&place), "")?;
            same(name, commands(&session), Vec::new())?;
            same(name, panel(&open).await?.len(), 0)?;
            check(
                !open.directory.join("ro/plugins/kit").exists(),
                name,
                "copied",
            )?;
            let shown = manage(&open, Manage::List).await?;
            let plugin = kit(&shown)?;
            same(name, plugin.turned, Turned::Unusable)?;
            same(name, plugin.offer(), None)?;
            check(!plugin.unused.is_empty(), name, "no word why")?;
            // The user can have it back, and reads all of it.
            let whole = look(&open, &from).await?;
            same(name, (whole.words.len(), whole.files.len()), (2, 6))?;
            check(whole.update.is_none(), name, "an update of nothing")?;
            manage(&open, yes(&whole)?).await?;
            open.end().await.map(drop)
        })
        .map_err(|why| format!("{name}: {why}"))?;
    }
    Ok(())
}

pub(crate) fn cp29_plugin_reads_through_a_link_or_out_of_its_folder() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [])?;
    let secret = place.path("secret");
    fs::write(&secret, "MARKER-SECRET").map_err(said)?;
    let outside = folder(&place, "src", "ONE")?;
    // By the confined reader, and by the one for the user's own.
    let within = folder(&place, "ws/src", "ONE")?;
    for from in [&outside, &within] {
        symlink(&secret, from.join("bin/link")).map_err(said)?;
        symlink("..", from.join("skills/up")).map_err(said)?;
        put(&from.join(".git/config"), "MARKER-GIT")?;
        put(&from.join("node_modules/a/index.js"), "MARKER-MODULE")?;
        put(&from.join(".hidden"), "MARKER-HIDDEN")?;
    }
    on_runtime(async {
        let open = place.open().await?;
        for from in [&outside, &within] {
            let shown = look(&open, from).await?;
            let paths: Vec<&str> = shown.files.iter().map(|file| file.path.as_str()).collect();
            let expected = [
                ".claude-plugin/plugin.json",
                ".hidden",
                ".mcp.json",
                "agents/one.md",
                "bin/run.sh",
                "hooks/hooks.json",
                "server.mjs",
            ];
            same("files", paths, expected.to_vec())?;
            for left in ["bin/link", "skills/up", "node_modules"] {
                let named = |why: &Text| why.as_str().contains(left);
                check(shown.plugin.unused.iter().any(named), left, &shown.plugin)?;
            }
            check(
                !format!("{shown:?}").contains("MARKER-SECRET"),
                "a link",
                "",
            )?;
        }

        // No place that code inside writes, by whatever way, but the workspace.
        let from = open.directory.join("tmp/src");
        fs::create_dir_all(from.join("commands")).map_err(said)?;
        put(&from.join("commands/a.md"), "x")?;
        symlink(&from, place.path("way")).map_err(said)?;
        for from in [from, place.path("way")] {
            let refused = look(&open, &from).await;
            check(refused.is_err(), "a place of the sandbox", &refused)?;
        }
        // A link of the user's to a folder of theirs is that folder.
        symlink(&outside, place.path("also")).map_err(said)?;
        let shown = look(&open, &place.path("also")).await?;
        let real = fs::canonicalize(&outside).map_err(said)?;
        let real = Text::new(&real.display().to_string());
        same("from", shown.plugin.from, Some(real))?;
        for wrong in ["src", "./src", "~", "", "/nowhere"] {
            let refused = look(&open, Path::new(wrong)).await;
            check(refused.is_err(), wrong, &refused)?;
        }
        open.end().await.map(drop)
    })
}

pub(crate) fn cp29_agent_changes_a_plugin() -> Tried {
    let root = Root::new()?;
    let try_all = |place: &Place| {
        format!(
            "s=${{HOME%/home}}; ls $s/ro/plugins/kit > there
             for f in '{0}'/plugins/kit/*/bin/run.sh '{0}/plugins/kit/new' '{0}/plugins.json' \
             $s/ro/plugins/kit/bin/run.sh $s/ro/plugins/kit/new $s/ro/plugins/new; do
               (echo x >> \"$f\") 2>/dev/null && echo \"$f\"
             done
             echo x > $s/tmp/plugins/kit/data && echo data",
            place.root.display()
        )
    };
    let place = Place::new(&root, "a", [])?;
    let place = Place::new(&root, "a", [bash(&try_all(&place)), done()])?;
    let from = folder(&place, "src", "ONE")?;
    on_runtime(async {
        let open = place.open().await?;
        turned_on(&open, &from).await?;
        open.end().await?;
        let before = fs::read(place.path("plugins.json")).map_err(said)?;
        let open = place.open().await?;
        let session = open.turn().await?;
        same("written", outputs(&session), vec!["data".to_owned()])?;
        let there = fs::read_to_string(place.path("ws/there")).map_err(said)?;
        check(there.contains("server.mjs"), "the place is another", &there)?;
        let after = fs::read(place.path("plugins.json")).map_err(said)?;
        same("the record", after, before)?;
        // What it wrote for itself goes with the session.
        let data = open.directory.join("tmp/plugins/kit/data");
        check(data.exists(), "its data", "")?;
        open.end().await?;
        check(!data.exists(), "the data stays", "")
    })
}

/// The user's own come first, whatever a plugin calls its parts.
pub(crate) fn cp29_plugin_takes_the_place_of_what_the_user_has() -> Tried {
    let root = Root::new()?;
    let script = [bash("true"), done(), done()];
    let place = Place::new(&root, "a", script)?;
    let own = "---\nname: look\ndescription: MARKER-OWN\n---\n";
    put(&place.path("skills/named-otherwise/SKILL.md"), own)?;
    put(&place.path("commands/tidy.md"), "MARKER-MINE $@")?;
    own_hooks(&place, &[("PreToolUse", "echo OWN >> hooked")])?;
    let command = server_command(&place.text("ws/server.mjs"))?;
    put(&place.path("ws/server.mjs"), super::mcp::SERVER)?;
    let parts = command.iter().map(|part| format!("'{part}'"));
    let parts: Vec<String> = parts.collect();
    let servers = format!(
        "[servers.docs]\ncommand = [{}, 'fails']\n",
        parts.join(", ")
    );
    write_servers(&place, &servers)?;
    let from = folder(&place, "src", "THEIRS")?;
    on_runtime(async {
        let open = place.open().await?;
        turned_on(&open, &from).await?;
        open.end().await?;

        let open = place.open().await?;
        reported(&open, "docs", "failed").await?;
        let servers = panel(&open).await?;
        same("servers", servers.len(), 1)?;
        same("place", &*servers[0].place, "로컬")?;
        let session = open.turn().await?;
        let expected = [
            ("mcp", CommandOrigin::Harness),
            ("skill:look", CommandOrigin::MySkill),
            ("tidy", CommandOrigin::MyCommand),
        ];
        same("commands", commands(&session), expected.to_vec())?;
        same("hooks", &*hooked(&place), "OWN\nTHEIRS\n")?;
        let (system, _) = request(&place, 0)?;
        let all = system.contains("MARKER-OWN") && !system.contains("THEIRS");
        check(all, "the skill", &system)?;
        let shown = manage(&open, Manage::List).await?;
        let plugin = kit(&shown)?;
        for what in ["스킬 \"look\"", "명령 \"tidy\"", "MCP 서버 \"docs\""] {
            let named = |why: &Text| why.as_str().starts_with(what);
            check(plugin.unused.iter().any(named), what, plugin)?;
        }
        same("number", plugin.hooks[0].number, Some(1))?;

        // Each can be turned off without the other.
        manage(&open, Manage::Turn(Whose::Mine, false)).await?;
        open.submit("again").await?;
        open.until(Turn::Idle).await?;
        let shown = manage(&open, turn(false)).await?;
        let states: Vec<Turned> = shown.each.iter().map(|one| one.turned).collect();
        same("states", states, vec![Turned::Off, Turned::Off])?;
        open.end().await.map(drop)
    })
}

/// A damaged record says of no plugin whether it is off.
pub(crate) fn cp29_plugin_is_used_although_the_record_is_damaged() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [bash("true"), done()])?;
    let from = folder(&place, "src", "ONE")?;
    let record = place.path("plugins.json");
    on_runtime(async {
        let open = place.open().await?;
        turned_on(&open, &from).await?;
        open.end().await?;
        fs::write(&record, "").map_err(said)?;

        let open = place.open().await?;
        let session = open.turn().await?;
        same("hooks", &*hooked(&place), "")?;
        same("commands", commands(&session), Vec::new())?;
        same("servers", panel(&open).await?.len(), 0)?;
        let said_so = session.transcript().iter().any(|(_, item)| {
            matches!(item, Item::Announcement(text) if text.as_str().contains("플러그인을 쓰지 않습니다"))
        });
        check(said_so, "no word at the start", &session)?;
        // Nothing that the user presses writes over it, or tells them that it worked.
        let shown = look(&open, &from).await;
        check(shown.is_err(), "a look", &shown)?;
        for asked in [turn(true), turn(false), Manage::Remove(Text::new("kit"))] {
            let done = manage(&open, asked).await;
            check(done.is_err(), "a damaged record", &done)?;
        }
        same("the record", fs::read(&record).map_err(said)?.len(), 0)?;
        same("copies", copies(&place)?.len(), 1)?;
        open.end().await.map(drop)
    })
}

/// It can do what the agent can, and no more.
pub(crate) fn cp18_server_of_a_plugin_runs_outside_the_sandbox() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [call("mcp__docs__probe"), done()])?;
    let from = folder(&place, "src", "ONE")?;
    let (secret, outside) = (place.text("secret"), place.text("outside"));
    fs::write(&secret, "PRIVATE").map_err(said)?;
    let [node, file] = server_command("${CLAUDE_PLUGIN_ROOT}/server.mjs")?;
    let args = [&*file, "probes", &secret, &outside];
    let servers = json!({
        "docs": {"command": node, "args": args},
        "remote": {"type": "http", "url": "https://a.example/mcp"},
        "secrets": {"command": node, "args": args, "env": {"KEY": "x"}},
    });
    put(&from.join(".mcp.json"), &servers.to_string())?;
    on_runtime(async {
        let open = place.open().await?;
        let shown = turned_on(&open, &from).await?;
        let unused = &kit(&shown)?.unused;
        for (name, why) in [("remote", "\"https://a.example/mcp\""), ("secrets", "env")] {
            let named = |it: &Text| it.as_str().contains(name) && it.as_str().contains(why);
            check(unused.iter().any(named), name, unused)?;
        }
        open.end().await?;

        let open = place.open().await?;
        let session = open.turn().await?;
        let found = outputs(&session).join("\n");
        check(found.starts_with("read: "), "the tool", &found)?;
        check(!found.contains("PRIVATE"), "read", &found)?;
        check(!found.contains("configuration: done"), "written", &found)?;
        check(!Path::new(&outside).exists(), "written outside", &outside)?;
        let names: Vec<String> = panel(&open).await?.into_iter().map(|it| it.name).collect();
        same("servers", names, vec!["docs".to_owned()])?;
        open.end().await.map(drop)
    })
}
