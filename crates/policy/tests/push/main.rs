//! CP-01, CP-02, CP-03 and CP-06, the part of `git fetch` and `git push` that is decided from
//! what git and GitHub say: what is approved is what happens, and nothing else is asked about,
//! gets the credential or is read with it.
//!
//! Expected values are constants, the recording of a real git, or stated properties, never
//! output of the crate. Each name says what is broken when the test fails.
//! `crates/testkit/tests/real_git` holds the same module against the installed git.

mod answer;
mod approved;
mod command;
mod fetch;
mod fixture;
mod journal;
mod pack;
mod properties;
mod report;
mod request;

use piecrust_policy::Policy;
use piecrust_policy::git::{Progress, Refusal, Request};
use piecrust_policy::path::PathFlavor;
use piecrust_policy::push::{Answer, CommandReader, PackReader, Push, Upload};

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

/// A pack without objects, as `git pack-objects` writes it.
const EMPTY_PACK: &[u8; 32] = b"PACK\0\0\0\x02\0\0\0\0\
    \x02\x9d\x08\x82\x3b\xd8\xa8\xea\xb5\x10\xad\x6a\xc7\x5c\x82\x3c\xfd\x3e\xd3\x1e";

/// What becomes of the ref updates in a body.
#[derive(Debug, PartialEq)]
enum Fate {
    /// It ended inside them.
    Unfinished,
    /// Refused as a request, so that git shows no reason.
    Unreadable(Refusal),
    /// No commands. This many bytes were read.
    Nothing(usize),
    /// Refused with an answer that git shows.
    Refused(Refusal),
    /// Put to the user, with [`EMPTY_PACK`]. The pack begins behind this many bytes.
    Asked(Push, usize),
}

/// The answer to a push, and the push with [`EMPTY_PACK`] or a refusal.
type Decided = (Answer, Result<Upload, Refusal>);

fn read<'a>(pieces: impl IntoIterator<Item = &'a [u8]>) -> (Fate, Option<Decided>) {
    let mut reader = reader();
    let mut taken = 0;
    for piece in pieces {
        taken += piece.len();
        match reader.read(piece) {
            Err(refusal) => return (Fate::Unreadable(refusal), None),
            Ok(Progress::More(next)) => reader = next,
            Ok(Progress::Done(None, rest)) => return (Fate::Nothing(taken - rest.len()), None),
            Ok(Progress::Done(Some(commands), rest)) => {
                let read = taken - rest.len();
                let decided = (commands.answer(), commands.decide().map(complete));
                let fate = match &decided.1 {
                    Ok(upload) => Fate::Asked(upload.push().clone(), read),
                    Err(refusal) => Fate::Refused(refusal.clone()),
                };
                return (fate, Some(decided));
            }
        }
    }
    (Fate::Unfinished, None)
}

fn complete(mut pack: PackReader) -> Upload {
    match pack.add(EMPTY_PACK).and_then(|()| pack.finish()) {
        Ok(upload) => upload,
        Err(refusal) => unreachable!("the empty pack: {refusal}"),
    }
}

fn fate(body: &[u8]) -> Fate {
    read([body]).0
}

/// The answer to a push with this one line, and the push.
fn pushed(line: &str) -> Result<(Answer, Upload), String> {
    match read([body([line]).as_slice()]) {
        (_, Some((answer, Ok(upload)))) => Ok((answer, upload)),
        (fate, _) => Err(format!("{fate:?}")),
    }
}

/// Reads the body of a push to the one listed repository.
fn reader() -> CommandReader {
    let target = "/git/owner/name.git/git-receive-pack";
    let request = policy("'github.com/owner/name'")
        .map(|policy| Request::read("POST", target, None, &policy));
    match request {
        Ok(Ok(Request::Push(reader))) => reader,
        other => unreachable!("{other:?}"),
    }
}

/// Repository, branch, old and new object ID as they are shown.
type Shown = (String, String, Option<String>, String);

fn shown(push: &Push) -> Shown {
    (
        push.repository().to_string(),
        push.branch().as_str().to_owned(),
        push.old_id().map(|id| id.to_string()),
        push.new_id().to_string(),
    )
}

/// What the user is asked about a body, if the user is asked at all.
fn asked(body: &[u8]) -> Option<Shown> {
    match fate(body) {
        Fate::Asked(push, _) => Some(shown(&push)),
        Fate::Unfinished | Fate::Unreadable(_) | Fate::Nothing(_) | Fate::Refused(_) => None,
    }
}
