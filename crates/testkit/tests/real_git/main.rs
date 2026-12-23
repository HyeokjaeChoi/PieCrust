//! `policy::push` against the installed git: its client, its HTTP server and its rules.
//!
//! Nothing here reaches a network. git runs without this machine's configuration, and the
//! server is `git http-backend` behind a loopback socket. Windows follows in M4.
#![cfg(unix)]
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "clippy exempts test functions, but not the helpers they share"
)]

mod harness;
mod recording;
mod session;

use std::collections::BTreeSet;
use std::path::Path;
use std::{fs, thread};

use piecrust_policy::Policy;
use piecrust_policy::path::PathFlavor;
use piecrust_policy::push::{CommandReader, Progress, Push, Refusal};
use serde_json::Value;

use harness::{GITHUB, Place, SERVER, feed};
use recording::Scenario;

const ZERO: &str = "0000000000000000000000000000000000000000";

/// The refs after this push and nothing else.
fn carried_out(before: &[String], push: &Push) -> BTreeSet<String> {
    let mut refs: BTreeSet<String> = before.iter().cloned().collect();
    let line = |id: &str| format!("{id} refs/heads/{}", push.branch().as_str());
    if let Some(old) = push.old_id() {
        assert!(refs.remove(&line(old.as_str())), "{push:?} on {before:?}");
    }
    assert!(refs.insert(line(push.new_id().as_str())));
    refs
}

/// Creations and updates, forced and large ones, in the protocols 0, 1 and 2.
#[test]
fn cp01_approved_push_and_what_the_server_does_differ() {
    let scenarios = [Scenario::all("create"), Scenario::all("update")].concat();
    assert_eq!(scenarios.len(), 8);
    thread::scope(|scope| {
        for scenario in scenarios {
            scope.spawn(move || {
                let place = scenario.place("approved");
                let before = place.refs();
                let (url, journal) = session::start(&place, scenario, true);
                let output = scenario.push(&place, &url);
                assert!(output.status.success(), "{}: {output:?}", scenario.name);
                let journal = journal.lock().unwrap();
                let [push] = journal.asked.as_slice() else {
                    panic!("{}: {journal:?}", scenario.name);
                };
                let pushed = place.done("work", &["rev-parse", "main"]);
                assert_eq!(push.new_id().as_str(), pushed, "{}", scenario.name);
                let after: BTreeSet<String> = place.refs().into_iter().collect();
                assert_eq!(after, carried_out(&before, push), "{}", scenario.name);
            });
        }
    });
}

/// The reason has to reach the person or the agent that typed the command. Three of the
/// refusals are git's own, because the offer lacks what it needs.
#[test]
fn cp02_refused_push_is_sent_or_says_no_reason() {
    let reasons = [
        (
            "refused_deletion",
            "old (branches are not deleted from here)",
        ),
        ("refused_tag", "main -> v1 (only branches are pushed"),
        (
            "refused_note",
            "main -> refs/notes/x (only branches are pushed",
        ),
        ("refused_two", "main -> feature (push one branch at a time)"),
        ("refused_option", "does not support push options"),
        ("refused_signed", "does not support --signed push"),
        ("refused_shallow", "run git fetch --unshallow first)"),
        ("refused_sha256", "fatal: protocol error"),
        // The same refusal in each form of the report that a client can ask for.
        (
            "declined_v2_band",
            "main -> main (push one branch at a time)",
        ),
        (
            "declined_v1_band",
            "main -> main (push one branch at a time)",
        ),
        (
            "declined_v2_plain",
            "main -> main (push one branch at a time)",
        ),
        (
            "declined_v1_plain",
            "main -> main (push one branch at a time)",
        ),
    ];
    let scenarios = [Scenario::all("refused"), Scenario::all("declined")].concat();
    assert_eq!(scenarios.len(), reasons.len());
    thread::scope(|scope| {
        for (scenario, (name, reason)) in scenarios.into_iter().zip(reasons) {
            scope.spawn(move || {
                assert_eq!(scenario.name, name);
                let place = scenario.place("refused");
                let before = place.refs();
                let (url, journal) = session::start(&place, scenario, true);
                let output = scenario.push(&place, &url);
                let said = String::from_utf8_lossy(&output.stderr);
                assert!(!output.status.success(), "{name}: {said}");
                assert!(said.contains(reason), "{name}: {said}");
                assert_eq!(place.refs(), before, "{name}");
                let journal = journal.lock().unwrap();
                assert!(journal.asked.is_empty(), "{name}: {journal:?}");
            });
        }
    });
}

#[test]
fn cp01_declined_push_is_sent_or_looks_like_a_success() {
    for scenario in Scenario::all("update_large") {
        let place = scenario.place("no");
        let before = place.refs();
        let (url, journal) = session::start(&place, scenario, false);
        let output = scenario.push(&place, &url);
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{said}");
        let reason = "! [remote rejected] main -> main (you declined this push)";
        assert!(said.contains(reason), "{said}");
        assert_eq!(place.refs(), before);
        assert_eq!(journal.lock().unwrap().asked.len(), 1);
    }
}

/// The same bytes again, and the same bytes after somebody else moved the branch.
#[test]
fn cp03_approved_push_is_carried_out_twice_or_on_another_base() {
    let scenario = Scenario::all("update_forced")[0];
    let target = "/owner/name.git/git-receive-pack";
    let again = |place: &Place, body: &[u8]| {
        let before = place.refs();
        let (_, _, answer) = place.backend("POST", target, None, body);
        let answer = String::from_utf8_lossy(&answer).into_owned();
        assert!(answer.contains("ng refs/heads/main "), "{answer}");
        assert_eq!(place.refs(), before);
    };
    let place = scenario.place("twice");
    let old = place.done(SERVER, &["rev-parse", "old"]);
    let (url, journal) = session::start(&place, scenario, true);
    assert!(scenario.push(&place, &url).status.success());
    let body = journal.lock().unwrap().sent[0].clone();
    again(&place, &body);
    place.done(SERVER, &["update-ref", "refs/heads/main", &old]);
    again(&place, &body);
}

#[test]
fn cp06_unlisted_repository_is_served_or_a_listed_one_is_not() {
    let scenario = Scenario::all("create_protocol_2")[0];
    let place = scenario.place("listed");
    let other = "server/owner/other.git";
    place.done(".", &["clone", "-q", "--bare", SERVER, other]);
    let (url, journal) = session::start(&place, scenario, true);
    // Any spelling that GitHub takes, in both protocols that a fetch can use.
    for (version, address) in [
        ("protocol.version=0", GITHUB),
        ("protocol.version=2", "https://github.com/OWNER/name"),
    ] {
        let output = place.push(&url, &["-c", version, "ls-remote", "--heads", address]);
        let listed = String::from_utf8_lossy(&output.stdout).replace('\t', " ");
        assert_eq!(
            listed.lines().collect::<Vec<_>>(),
            place.refs(),
            "{output:?}"
        );
        let fetch = place.push(&url, &["-c", version, "fetch", "-q", address, "old"]);
        assert!(fetch.status.success(), "{fetch:?}");
    }
    let address = "https://github.com/owner/other.git";
    for arguments in [
        &["ls-remote", address][..],
        &["fetch", address, "main"],
        &["push", address, "main"],
    ] {
        let output = place.push(&url, arguments);
        assert!(!output.status.success(), "{arguments:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{arguments:?}: {output:?}");
    }
    assert!(journal.lock().unwrap().asked.is_empty());
}

/// Names under `refs/heads/`: every byte at every place, and every short row of the parts
/// that git's rule is about.
fn names() -> BTreeSet<Vec<u8>> {
    let bytes = (1..=u8::MAX).flat_map(|byte| {
        [
            vec![byte],
            vec![byte, b'a'],
            vec![b'a', byte, b'a'],
            vec![b'a', byte],
        ]
    });
    // git takes one line feed at the end of a line for the end of the line.
    let mut names: BTreeSet<Vec<u8>> = bytes.filter(|name| !name.ends_with(b"\n")).collect();
    let mut rows = vec![Vec::new()];
    for _ in 0..4 {
        let parts = [&b"a"[..], b".", b"/", b"@", b"{", b"~", b".lock"];
        rows = rows
            .iter()
            .flat_map(|row| parts.map(|part| [row, part].concat()))
            .collect();
        names.extend(rows.iter().cloned());
    }
    names
}

#[test]
fn cp01_rule_for_ref_names_differs_from_the_one_of_git() {
    let place = Place::new("names", "sha1");
    // git judges the name first. What passes is then refused for this, before anything runs.
    place.done(SERVER, &["config", "receive.denyDeletes", "true"]);
    let packet = |line: &[u8]| [format!("{:04x}", line.len() + 4).as_bytes(), line].concat();
    let deletion = |name: &Vec<u8>| {
        let start = format!("{} {ZERO} refs/heads/", "1".repeat(40));
        packet(&[start.as_bytes(), name, b"\0report-status"].concat())
    };
    let names = names();
    let mut request: Vec<u8> = names.iter().flat_map(deletion).collect();
    request.extend_from_slice(b"0000");
    let server = place.git(".", &["receive-pack", "--stateless-rpc", SERVER]);
    let output = feed(server, &request);

    let mut expected = packet(b"unpack ok\n");
    let mut refused = 0;
    for name in &names {
        let reason = match CommandReader::default().read(&deletion(name)) {
            Ok(_) => "deletion prohibited",
            Err(Refusal::Command) => "funny refname",
            Err(other) => panic!("{}: {other}", String::from_utf8_lossy(name)),
        };
        refused += usize::from(reason == "funny refname");
        let end = format!(" {reason}\n");
        expected.extend(packet(
            &[b"ng refs/heads/", &name[..], end.as_bytes()].concat(),
        ));
    }
    expected.extend_from_slice(b"0000");
    let lines = |report: &[u8]| -> Vec<String> {
        let lines = report.split_inclusive(|byte| *byte == b'\n');
        lines.map(|line| line.escape_ascii().to_string()).collect()
    };
    assert_eq!(lines(&expected), lines(&output.stdout));
    assert!(refused > 500 && names.len() - refused > 500, "{refused}");
}

/// git makes no branch with these names, though they are fine as the end of a ref.
#[test]
fn cp01_name_that_git_takes_for_no_branch_is_asked_about() {
    let place = Place::new("branches", "sha1");
    for (name, is_branch) in [
        ("main", true),
        ("HEAD", false),
        ("-f", false),
        ("--all", false),
    ] {
        let mut git = place.git(".", &["check-ref-format", "--branch", name]);
        assert_eq!(git.output().unwrap().status.success(), is_branch, "{name}");
        let line = format!("{ZERO} {} refs/heads/{name}\0report-status", "1".repeat(40));
        let body = format!("{:04x}{line}0000", line.len() + 4);
        let Ok(Progress::Done(Some(commands), _)) = CommandReader::default().read(body.as_bytes())
        else {
            panic!("{name}");
        };
        let policy = "git_repositories = ['github.com/owner/name']";
        let policy = Policy::parse(policy, PathFlavor::Linux, |_| None).unwrap();
        let repository = policy.repositories().first().unwrap();
        assert_eq!(commands.decide(repository).is_ok(), is_branch, "{name}");
    }
}

/// The recording that the tests of `piecrust-policy` read. Lengths of packs, the version of
/// git and the text that is signed may differ from one machine to the next.
#[test]
fn cp01_recording_is_not_what_git_sends() {
    let sent = |recording: &Value| {
        let mut sent = Vec::new();
        for (name, push) in recording["pushes"].as_object().unwrap() {
            for exchange in push["exchanges"].as_array().unwrap() {
                let body = exchange["body"].as_str().unwrap();
                let end = ["PACK", "certificate version"].map(|end| body.find(end));
                let end = end.into_iter().flatten().min().unwrap_or(body.len());
                let agent = |word: &str| !word.starts_with("agent=");
                let words = body.split_at(end).0.split(' ').filter(|word| agent(word));
                sent.push(format!(
                    "{name} {} {} {} {:?}",
                    exchange["method"],
                    exchange["target"],
                    exchange["headers"],
                    words.collect::<Vec<_>>(),
                ));
            }
            sent.push(format!(
                "{name} {} {}",
                push["server_before"], push["server_after"]
            ));
        }
        sent
    };
    let recording = recording::record();
    let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join("git_push.json");
    fs::write(file, recording::ascii(&recording)).unwrap();
    let kept = include_str!("../../../policy/tests/fixtures/git_push_2.54.0.json");
    let kept: Value = serde_json::from_str(kept).unwrap();
    assert_eq!(sent(&recording), sent(&kept));
}
