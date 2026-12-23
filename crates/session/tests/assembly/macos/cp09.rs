//! CP-09 for a whole session: a harness that breaks the protocol does not hold it.

use std::fs::File;

use piecrust_boundary::Ended;
use piecrust_core::{Item, Session, Turn};

use super::cp08::harness;
use super::fixture::{Place, Root, Tried, check, on_runtime, same};

fn last(session: &Session) -> String {
    let last = session.transcript().iter().last();
    match last.map(|(_, item)| item) {
        Some(Item::Problem(text)) => text.as_str().to_owned(),
        other => format!("{other:?}"),
    }
}

pub(crate) fn cp09_harness_that_does_not_read_holds_the_session() -> Tried {
    let root = Root::new()?;
    // Asks the user without end and never reads that each question was dismissed.
    let node = harness(
        &root,
        r#"exec yes '{"type":"extension_ui_request","id":"1","method":"confirm","title":"Sure?"}'"#,
    )?;
    let place = Place::new(&root, "a", [])?;
    on_runtime(async {
        let mut inputs = place.inputs()?;
        inputs.programs.node = node;
        let open = place.open_with(inputs).await?;
        let session = open.until(Turn::Ended).await?;
        same(
            "what the user is told",
            &*last(&session),
            "pi took no more input, so PieCrust ended the session.",
        )?;
        open.over().await.map(drop)
    })
}

pub(crate) fn cp09_harness_that_is_gone_leaves_the_session_open() -> Tried {
    let root = Root::new()?;
    let node = harness(&root, "echo 'no such option: --mode' >&2; exit 3")?;
    let place = Place::new(&root, "a", [])?;
    on_runtime(async {
        let mut inputs = place.inputs()?;
        inputs.programs.node = node;
        let open = place.open_with(inputs).await?;
        let session = open.until(Turn::Ended).await?;
        let told = last(&session);
        check(
            told.contains("ended by itself") && told.contains("no such option: --mode"),
            "what the user is told",
            told,
        )?;
        same("ended", open.over().await?, Ended::Exited(3))
    })
}

pub(crate) fn cp06_session_runs_on_without_its_way_out() -> Tried {
    let root = Root::new()?;
    let node = harness(
        &root,
        r#"while sleep 0.1; do /usr/bin/curl -s "$HTTPS_PROXY" >&2; done"#,
    )?;
    let place = Place::new(&root, "a", [])?;
    on_runtime(async {
        let mut inputs = place.inputs()?;
        inputs.programs.node = node;
        let open = place.open_with(inputs).await?;
        // This process has no descriptor left from here on, also while the session ends.
        let mut taken = Vec::new();
        while let Ok(file) = File::open("/dev/null") {
            taken.push(file);
        }
        let session = open.until(Turn::Ended).await?;
        same(
            "what the user is told",
            &*last(&session),
            "PieCrust could take no more connections from the sandbox, so it ended the session.",
        )?;
        let ended = open.over().await?;
        drop(taken);
        check(
            ended != Ended::SurvivorsPossible,
            "ended",
            format!("{ended:?}"),
        )
    })
}
