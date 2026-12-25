//! CP-07: deny wins, and no other spelling of a path or host gets around it.
//!
//! Expected values are constants or stated properties, never output of the crate.
//! Each name says what is broken when the test fails.

mod collisions;
mod file;
mod hello;
mod host;
mod path;
mod properties;
mod tunnel;

use piecrust_policy::approval::{Action, Answer, Approved, Effect, Event, RequestId, UiId, step};
use piecrust_policy::domain::Host;
use piecrust_policy::path::PathFlavor;
use piecrust_policy::recovery::{read, recover};
use piecrust_policy::{Policy, PolicyError};

/// A broken fixture fails the test through `?`.
type Fixture = Result<(), String>;

/// Reads a policy file on a disk where every path is stored as the file spells it and
/// nothing is a symlink.
fn parse(text: &str, flavor: PathFlavor) -> Result<Policy, PolicyError> {
    Policy::parse(text, flavor, |path| Some(path.to_owned()))
}

fn policy(flavor: PathFlavor, text: &str) -> Result<Policy, String> {
    parse(text, flavor).map_err(|error| format!("fixture policy: {error:?}"))
}

/// What a user's yes to this host gives. No other way leads to an `Approved`.
fn approved(host: Host) -> Result<Approved<Host>, String> {
    let past = read(b"").map_err(|error| format!("{error:?}"))?;
    let mut approvals = recover(past, &policy(PathFlavor::Linux, "")?);
    let ui = UiId(1);
    let id = RequestId {
        process: 1,
        number: 1,
    };
    let answered = Event::Answered {
        ui,
        id,
        unknown: 0,
        answer: Answer::Approve,
    };
    for event in [
        Event::UiAttached(ui),
        Event::Submitted(Action::OpenHost(host)),
        answered,
    ] {
        step(&mut approvals, event).for_each(drop);
    }
    let effect = step(&mut approvals, Event::IntentRecorded(id)).next();
    let Some(Effect::AllowHost(approved)) = effect else {
        return Err(format!("not approved: {effect:?}"));
    };
    Ok(approved)
}
