//! CP-01, CP-02, CP-03 and CP-06, the part of `git push` that is decided from the request:
//! what is approved is what happens, and nothing else is asked about or gets the credential.
//!
//! Expected values are constants, the recording of a real git, or stated properties, never
//! output of the crate. Each name says what is broken when the test fails.
//! `crates/testkit/tests/real_git` holds the same module against the installed git.

mod answer;
mod command;
mod fixture;
mod properties;
mod request;

use piecrust_policy::Policy;
use piecrust_policy::path::PathFlavor;
use piecrust_policy::push::{Answer, CommandReader, Commands, Progress, Push, Refusal, Request};

/// A broken fixture fails the test through `?`.
type Fixture = Result<(), String>;

const OLD: &str = "9e80398ee0a2b268e1a5d309ad0063926cf797d1";
const NEW: &str = "17fbfff1bf27afd44e9a3ae4ecf3bab5cfbe8079";
const ZERO: &str = "0000000000000000000000000000000000000000";
/// What git asks for when it is offered no more than this crate knows.
const CAPABILITIES: &str =
    " report-status-v2 side-band-64k quiet object-format=sha1 agent=git/2.54.0-Darwin";

fn policy(repositories: &str) -> Result<Policy, String> {
    let text = format!("git_repositories = [{repositories}]");
    Policy::parse(&text, PathFlavor::Linux, |_| None)
        .map_err(|error| format!("fixture policy: {error:?}"))
}

fn packet(line: &[u8]) -> Vec<u8> {
    let mut packet = format!("{:04x}", line.len() + 4).into_bytes();
    packet.extend_from_slice(line);
    packet
}

/// A body with these lines, the flush packet and the start of a pack.
fn body<L: AsRef<[u8]>>(lines: impl IntoIterator<Item = L>) -> Vec<u8> {
    let mut body: Vec<u8> = lines
        .into_iter()
        .flat_map(|line| packet(line.as_ref()))
        .collect();
    body.extend_from_slice(b"0000PACK");
    body
}

/// The first line of a push that updates this ref from [`OLD`] to [`NEW`].
fn update(name: &str) -> String {
    format!("{OLD} {NEW} {name}\0{CAPABILITIES}")
}

/// What becomes of a body.
#[derive(Debug, PartialEq)]
enum Outcome {
    /// It ended inside the ref updates.
    Unfinished,
    /// Refused as a request, so that git shows no reason.
    Unreadable(Refusal),
    /// No commands. This many bytes were read.
    Nothing(usize),
    /// Refused with an answer that git shows.
    Refused(Refusal),
    /// Put to the user. The pack begins behind this many bytes.
    Asked(Push, Answer, usize),
}

fn read<'a>(pieces: impl IntoIterator<Item = &'a [u8]>) -> (Outcome, Option<Commands>) {
    let mut reader = CommandReader::default();
    let mut taken = 0;
    for piece in pieces {
        taken += piece.len();
        match reader.read(piece) {
            Err(refusal) => return (Outcome::Unreadable(refusal), None),
            Ok(Progress::More(next)) => reader = next,
            Ok(Progress::Done(None, rest)) => return (Outcome::Nothing(taken - rest.len()), None),
            Ok(Progress::Done(Some(commands), rest)) => {
                let outcome = match commands.decide(repository().repository()) {
                    Ok(push) => Outcome::Asked(push, commands.answer(), taken - rest.len()),
                    Err(refusal) => Outcome::Refused(refusal),
                };
                return (outcome, Some(commands));
            }
        }
    }
    (Outcome::Unfinished, None)
}

fn outcome(body: &[u8]) -> Outcome {
    read([body]).0
}

/// A push request to the one listed repository.
fn repository() -> Request {
    let request = policy("'github.com/owner/name'")
        .map(|policy| Request::read("POST", "/git/owner/name.git/git-receive-pack", &policy));
    match request {
        Ok(Ok(request)) => request,
        other => unreachable!("{other:?}"),
    }
}

/// Repository, branch, old and new object ID as they are shown.
type Shown = (String, String, Option<String>, String);

fn shown(push: &Push) -> Shown {
    (
        push.repository().to_string(),
        push.branch().as_str().to_owned(),
        push.old_id().map(|id| id.as_str().to_owned()),
        push.new_id().as_str().to_owned(),
    )
}

/// What the user is asked about a body, if the user is asked at all.
fn asked(body: &[u8]) -> Option<Shown> {
    match outcome(body) {
        Outcome::Asked(push, ..) => Some(shown(&push)),
        Outcome::Unfinished
        | Outcome::Unreadable(_)
        | Outcome::Nothing(_)
        | Outcome::Refused(_) => None,
    }
}
