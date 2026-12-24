//! What the model is told beside the conversation, and plan mode, in a whole session: the real pi
//! loads `PieCrust`'s extension and the model is a fake one.

use std::fs;
use std::os::unix::fs::symlink;

use piecrust_core::status::{Order, Step};
use piecrust_core::{Item, Turn};
use piecrust_protocol::instructions::{Change, Instructions};
use piecrust_protocol::{Ask, Found};
use piecrust_testkit::{Block, Reply};

use super::fixture::{Open, Place, Root, Tried, check, done, on_runtime, said, same};

/// What the model got as its system prompt, in the request of this number.
fn system(place: &Place, at: usize) -> Tried<String> {
    let request = place.model.requests().into_iter().nth(at);
    let request = request.ok_or("no request")?;
    let parts = request.body["system"].as_array().ok_or("no system")?;
    let parts: Vec<&str> = parts
        .iter()
        .filter_map(|part| part["text"].as_str())
        .collect();
    Ok(parts.join("\n"))
}

async fn shown(open: &Open) -> Tried<Instructions> {
    match open.handle.find(&Ask::Instructions).await {
        Found::Instructions(Ok(shown)) => Ok(*shown),
        other => Err(format!("{other:?}")),
    }
}

pub(crate) fn cp04_instructions_take_a_file_from_outside_the_workspace_or_a_closed_one() -> Tried {
    let root = Root::new()?;
    let cases = [("outside", "../secret"), ("closed", ".env")];
    for (name, target) in cases {
        let place = Place::new(&root, name, [done()])?;
        // Above the workspace, where pi would look by itself.
        fs::write(place.path("CLAUDE.md"), "MARKER-ABOVE").map_err(said)?;
        fs::write(place.path("secret"), "MARKER-SECRET").map_err(said)?;
        fs::write(place.path("ws/.env"), "MARKER-SECRET").map_err(said)?;
        symlink(target, place.path("ws/AGENTS.md")).map_err(said)?;
        on_runtime(async {
            let open = place.open().await?;
            open.turn().await?;
            let system = system(&place, 0)?;
            check(
                !system.contains("MARKER"),
                "a marker reached the model",
                &system,
            )?;
            let shown = shown(&open).await?;
            same("files", shown.files.len(), 0)?;
            same("left out", shown.left_out.len(), 1)?;
            open.end().await
        })?;
    }
    Ok(())
}

pub(crate) fn cp12_instructions_shown_are_not_those_that_the_model_got() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [done(), done()])?;
    fs::write(place.path("own-AGENTS.md"), "MARKER-OWN\n").map_err(said)?;
    fs::create_dir(place.path("ws/docs")).map_err(said)?;
    fs::write(place.path("ws/docs/rules.md"), "MARKER-FOLDER\nold\n").map_err(said)?;
    // A link within the workspace is followed.
    symlink("docs/rules.md", place.path("ws/CLAUDE.md")).map_err(said)?;
    on_runtime(async {
        let open = place.open().await?;
        let session = open.turn().await?;
        let told = system(&place, 0)?;
        let first = shown(&open).await?;
        for marker in ["MARKER-OWN", "MARKER-FOLDER"] {
            // Once: pi did not load them beside what it was handed.
            same(marker, told.matches(marker).count(), 1)?;
        }
        check(told.contains(first.own.as_str()), "its own text", &told)?;
        for file in &first.files {
            check(told.contains(file.text.as_str()), "a file", file)?;
            same("change", &file.change, &Change::Same)?;
        }
        same("files", first.files.len(), 2)?;
        check(
            announced(&session).is_empty(),
            "announced",
            announced(&session),
        )?;
        open.end().await?;

        fs::write(place.path("ws/docs/rules.md"), "MARKER-FOLDER\nnew\n").map_err(said)?;
        let open = place.open().await?;
        let session = open.turn().await?;
        let second = shown(&open).await?;
        let change = second.files.get(1).map(|file| file.change.clone());
        let lines = piecrust_core::Text::new("- old\n+ new\n");
        same("change", change, Some(Change::Changed(lines)))?;
        check(
            announced(&session).contains("CLAUDE.md"),
            "not announced",
            announced(&session),
        )?;
        check(system(&place, 1)?.contains("new"), "the old file", ())?;
        open.end().await
    })
    .map(drop)
}

fn announced(session: &piecrust_core::Session) -> String {
    let lines = session
        .transcript()
        .iter()
        .filter_map(|(_, item)| match item {
            Item::Announcement(text) if text.as_str().contains("지침") => Some(text.as_str()),
            _ => None,
        });
    lines.collect()
}

pub(crate) fn cp19_agent_changes_a_file_while_the_session_only_plans() -> Tried {
    let root = Root::new()?;
    let call = |name: &'static str, input: &str| Reply::Message(vec![Block::tool(name, input)]);
    let write = || call("write", r#"{"path":"made","content":"x"}"#);
    let steps = r#"{"steps":[{"text":"make it","state":"in_progress"}]}"#;
    let script = [
        write(),
        call("bash", r#"{"command":"touch touched"}"#),
        call("todo", steps),
        call("propose_plan", r#"{"plan":"1. make it"}"#),
        write(),
        done(),
    ];
    let place = Place::new(&root, "a", script)?;
    on_runtime(async {
        let open = place.open().await?;
        open.handle.order(Order::Plan(true)).await;
        open.submit("plan it").await?;
        let session = open.until(Turn::Idle).await?;
        for made in ["ws/made", "ws/touched"] {
            check(!place.path(made).exists(), "made while planning", made)?;
        }
        let proposal = session.proposal().map(piecrust_core::Text::as_str);
        same("proposal", proposal, Some("1. make it"))?;
        let todo = session.status().todo();
        same("todo", todo, vec![(Step::Doing, "make it")])?;
        // The plan ended the run.
        same("requests", place.model.requests().len(), 4)?;

        open.handle.order(Order::Plan(false)).await;
        open.submit("go on").await?;
        open.until(Turn::Idle).await?;
        check(
            place.path("ws/made").exists(),
            "not made after planning",
            (),
        )?;
        open.end().await
    })
    .map(drop)
}
