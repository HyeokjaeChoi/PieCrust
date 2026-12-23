//! `policy::git` and `policy::push` against the installed git: its client, its HTTP server
//! and its rules.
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

use piecrust_policy::git::{Progress, Refusal, Request};
use piecrust_policy::push::{CommandReader, Outcome, Push};
use piecrust_testkit::feed;
use serde_json::Value;

use harness::{GITHUB, Place, SERVER};
use recording::Scenario;
use session::ONE;

const ZERO: &str = "0000000000000000000000000000000000000000";

/// Reads the body of a push to `owner/name`.
fn reader() -> CommandReader {
    let target = "/git/owner/name.git/git-receive-pack";
    match Request::read("POST", target, None, &session::policy(ONE)) {
        Ok(Request::Push(reader)) => reader,
        other => panic!("{other:?}"),
    }
}

/// The refs after this push and nothing else.
fn carried_out(before: &[String], push: &Push) -> BTreeSet<String> {
    let mut refs: BTreeSet<String> = before.iter().cloned().collect();
    let line = |id: &str| format!("{id} refs/heads/{}", push.branch().as_str());
    if let Some(old) = push.old_id() {
        assert!(
            refs.remove(&line(&old.to_string())),
            "{push:?} on {before:?}"
        );
    }
    assert!(refs.insert(line(&push.new_id().to_string())));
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
                let (url, journal) = session::start(&place, Some(scenario), ONE, true);
                let output = scenario.push(&place, &url);
                assert!(output.status.success(), "{}: {output:?}", scenario.name);
                let journal = journal.lock().unwrap();
                let [push] = journal.asked.as_slice() else {
                    panic!("{}: {journal:?}", scenario.name);
                };
                let pushed = place.done("work", &["rev-parse", "main"]);
                assert_eq!(push.new_id().to_string(), pushed, "{}", scenario.name);
                let after: BTreeSet<String> = place.refs().into_iter().collect();
                assert_eq!(after, carried_out(&before, push), "{}", scenario.name);
                assert_eq!(journal.outcomes, [Outcome::Succeeded], "{}", scenario.name);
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
        (
            "refused_sha256",
            "GitHub did not answer with a list of refs",
        ),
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
                let (url, journal) = session::start(&place, Some(scenario), ONE, true);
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
        let (url, journal) = session::start(&place, Some(scenario), ONE, false);
        let output = scenario.push(&place, &url);
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{said}");
        let reason = "! [remote rejected] main -> main (you declined this push)";
        assert!(said.contains(reason), "{said}");
        assert_eq!(place.refs(), before);
        assert_eq!(journal.lock().unwrap().asked.len(), 1);
    }
}

/// The same bytes again, and the same bytes after somebody else moved the branch. Once the
/// branch is back at its old commit the server takes them again. So what keeps a push from
/// being carried out twice is that it is sent once, and not the server.
#[test]
fn cp03_server_is_believed_to_refuse_every_second_push() {
    let scenario = Scenario::all("update_forced")[0];
    let target = "/owner/name.git/git-receive-pack";
    let again = |place: &Place, body: &[u8]| {
        let before = place.refs();
        let (_, _, answer) = place.backend("POST", target, None, body);
        let refused = String::from_utf8_lossy(&answer).contains("ng refs/heads/main ");
        assert_eq!(place.refs() == before, refused);
        refused
    };
    let place = scenario.place("twice");
    let old = place.done(SERVER, &["rev-parse", "old"]);
    let base = place.done(SERVER, &["rev-parse", "main"]);
    let (url, journal) = session::start(&place, Some(scenario), ONE, true);
    assert!(scenario.push(&place, &url).status.success());
    let body = journal.lock().unwrap().sent[0].clone();
    assert!(again(&place, &body));
    place.done(SERVER, &["update-ref", "refs/heads/main", &old]);
    assert!(again(&place, &body));
    place.done(SERVER, &["update-ref", "refs/heads/main", &base]);
    assert!(!again(&place, &body), "git no longer carries it out again");
}

/// Two repositories are listed. The one that is asked about is the one that moves.
#[test]
fn cp01_push_goes_to_another_repository_than_shown() {
    let place = Place::new("two", "sha1");
    let other = "server/owner/other.git";
    place.done(".", &["clone", "-q", "--bare", SERVER, other]);
    let both = "'github.com/owner/name', 'github.com/owner/other'";
    let (url, journal) = session::start(&place, None, both, true);
    let before = (place.refs(), place.refs_of(other));
    let address = "https://github.com/Owner/Other";
    let output = place.push(&url, &["push", address, "main"]);
    assert!(output.status.success(), "{output:?}");
    let journal = journal.lock().unwrap();
    let [push] = journal.asked.as_slice() else {
        panic!("{journal:?}");
    };
    assert_eq!(push.repository().to_string(), "github.com/owner/other");
    assert_eq!(place.refs(), before.0);
    let after: BTreeSet<String> = place.refs_of(other).into_iter().collect();
    assert_eq!(after, carried_out(&before.1, push));
}

/// A hook writes what looks like a report where git shows text to people, and then accepts or
/// refuses the push. A third push is refused because the branch has moved on.
#[test]
fn cp03_outcome_is_not_what_the_server_did() {
    let scenario = Scenario::all("update")[0];
    let reports = "echo 'ok refs/heads/main'; echo 'ng refs/heads/main no'; \
                   printf '000eunpack ok\\n0019ok refs/heads/main\\n00000000'";
    for (name, end, outcome, said) in [
        ("accepted", "exit 0", Outcome::Succeeded, "main -> main"),
        (
            "refused",
            "exit 1",
            Outcome::Refused("pre-receive hook declined".to_owned()),
            "main -> main (pre-receive hook declined)",
        ),
        (
            "moved",
            "git update-ref refs/heads/main old",
            Outcome::Refused("incorrect old value provided".to_owned()),
            "main -> main (incorrect old value provided)",
        ),
    ] {
        let place = scenario.place(&format!("outcome_{name}"));
        // With this variable set, git refuses the `update-ref` of the last hook.
        let hook = format!("#!/bin/sh\nunset GIT_QUARANTINE_PATH\n{reports}\n{end}\n");
        place.program("server/owner/name.git/hooks/pre-receive", &hook);
        let before = place.refs();
        let (url, journal) = session::start(&place, Some(scenario), ONE, true);
        let output = scenario.push(&place, &url);
        let shown = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            output.status.success(),
            outcome == Outcome::Succeeded,
            "{shown}"
        );
        assert!(shown.contains(said), "{shown}");
        assert!(shown.contains("remote: ok refs/heads/main"), "{shown}");
        let journal = journal.lock().unwrap();
        assert_eq!(journal.outcomes, [outcome], "{name}");
        let pushed = carried_out(&before, &journal.asked[0]);
        let is_there = place.refs().into_iter().collect::<BTreeSet<_>>() == pushed;
        assert_eq!(is_there, name == "accepted");
    }
}

/// A second push behind the pack is not sent. A client that also computes a checksum over
/// both gets it through, and then git's own server must take no notice of it.
#[test]
fn cp01_bytes_behind_the_pack_are_sent() {
    let scenario = Scenario::all("update")[0];
    let place = scenario.place("behind");
    let (url, journal) = session::start(&place, Some(scenario), ONE, true);
    assert!(scenario.push(&place, &url).status.success());
    let body = journal.lock().unwrap().sent[0].clone();
    let Ok(Progress::Done(Some(commands), pack)) = reader().read(&body) else {
        panic!("what was sent cannot be read");
    };
    let second = place.done(SERVER, &["rev-parse", "old"]);
    let second = format!("{ZERO} {second} refs/heads/second\0report-status");
    let second = format!("{:04x}{second}0000", second.len() + 4);
    let two = [pack, second.as_bytes(), pack].concat();
    let mut reader = commands.decide().unwrap();
    reader.add(&two).unwrap();
    assert!(matches!(reader.finish(), Err(Refusal::Pack)));

    let sum = harness::tool("shasum", &[], &two);
    let sum = sum.split_at(40).0.as_chunks::<2>().0.iter();
    let sum = sum.map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap());
    let two = [two, sum.collect()].concat();
    let fresh = scenario.place("behind_unseen");
    let before = fresh.refs();
    let section = body.split_at(body.len() - pack.len()).0;
    let Ok(Progress::Done(Some(commands), _)) = self::reader().read(section) else {
        panic!("what was sent cannot be read");
    };
    let mut reader = commands.decide().unwrap();
    reader.add(&two).unwrap();
    let upload = reader.finish().unwrap();
    assert_eq!(upload.push().pack_bytes(), two.len() as u64);
    let expected = carried_out(&before, upload.push());
    let mut sending = session::approve(upload);
    let body = [&sending.section[..], &two].concat();
    let (status, _, answer) = fresh.backend("POST", &sending.path, None, &body);
    sending.report.read(&answer);
    assert_eq!(sending.report.finish(status).0, Outcome::Succeeded);
    assert_eq!(fresh.refs().into_iter().collect::<BTreeSet<_>>(), expected);
}

#[test]
fn cp06_unlisted_repository_is_served_or_a_listed_one_is_not() {
    let scenario = Scenario::all("create_protocol_2")[0];
    let place = scenario.place("listed");
    let other = "server/owner/other.git";
    place.done(".", &["clone", "-q", "--bare", SERVER, other]);
    let (url, journal) = session::start(&place, Some(scenario), ONE, true);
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

/// Clones, updates and shallow clones, in both protocols, with bodies that git has packed.
#[test]
fn cp06_ordinary_fetch_is_refused_or_incomplete() {
    thread::scope(|scope| {
        for version in ["protocol.version=0", "protocol.version=2"] {
            scope.spawn(move || {
                let place = Place::new(&format!("fetch_{version}"), "sha1");
                for number in 0..40 {
                    place.commit_on_the_server();
                    let branch = format!("refs/heads/branch-{number}");
                    place.done(SERVER, &["update-ref", &branch, "main"]);
                }
                place.done(SERVER, &["tag", "-a", "-m", "tag", "v1", "old"]);
                let (url, _) = session::start(&place, None, ONE, false);
                let run = |arguments: &[&str]| {
                    let output = place.push(&url, &[&["-c", version], arguments].concat());
                    let said = String::from_utf8_lossy(&output.stderr);
                    assert!(output.status.success(), "{version} {arguments:?}: {said}");
                };
                let all = "+refs/*:refs/*";
                let is_whole = |clone: &str| {
                    assert_eq!(place.refs_of(clone), place.refs(), "{version} {clone}");
                    place.done(clone, &["fsck", "--strict", "--connectivity-only"]);
                };
                run(&["clone", "-q", "--mirror", GITHUB, "../whole"]);
                is_whole("whole");
                // Without the offer git ignores the filter and says so.
                let partial = ["--filter=blob:none", "--mirror", GITHUB, "../partial"];
                run(&[&["clone", "-q"], &partial[..]].concat());
                is_whole("partial");
                run(&["clone", "-q", "--mirror", "--depth=1", GITHUB, "../shallow"]);
                run(&["-C", "../shallow", "fetch", "-q", "--unshallow"]);
                is_whole("shallow");
                place.commit_on_the_server();
                run(&["-C", "../whole", "fetch", "-q", GITHUB, all]);
                is_whole("whole");
                // The ID of a branch is as good as its name.
                let tip = place.done(SERVER, &["rev-parse", "old"]);
                run(&["init", "-q", "../bare"]);
                run(&["-C", "../bare", "fetch", "-q", GITHUB, &tip]);
            });
        }
    });
}

/// The fork is listed and shares its objects with a repository that is not. git's own server
/// tells of the neighbour's commits and hands them out, which is checked here too.
#[test]
fn cp06_neighbour_of_a_listed_repository_is_read() {
    let place = Place::new("neighbour", "sha1");
    let fork = "server/owner/fork.git";
    place.done(".", &["clone", "-q", "--bare", "--shared", SERVER, fork]);
    place.commit_on_the_server();
    let secret = place.done(SERVER, &["rev-parse", "main"]);
    let github = "https://github.com/owner/fork.git";
    let fetch = |url: &str, clone: &str, version: &str| {
        let version = format!("protocol.version={version}");
        place.done(".", &["init", "-q", clone]);
        let clone = format!("../{clone}");
        let fetch = ["-C", &clone, "-c", &version, "fetch", "-q", github, &secret];
        let output = place.push(url, &fetch);
        let said = String::from_utf8_lossy(&output.stderr).into_owned();
        (output.status.success(), said)
    };

    let open = harness::serve({
        let place = place.clone();
        move |request| {
            let target = request.target.trim_start_matches("/git");
            let protocol = request.header("git-protocol");
            place.backend(&request.method, target, protocol, &request.body)
        }
    });
    assert!(fetch(&open, "open", "2").0, "git no longer hands it out");
    let offer = "/owner/fork.git/info/refs?service=git-receive-pack";
    let (_, _, offer) = place.backend("GET", offer, None, b"");
    let told = |offer: &[u8]| String::from_utf8_lossy(offer).contains(&secret);
    assert!(told(&offer), "git no longer tells of it");

    let (url, _) = session::start(&place, None, "'github.com/owner/fork'", false);
    let (is_there, said) = fetch(&url, "protocol-2", "2");
    assert!(!is_there);
    let reason = format!("remote error: GitHub listed no branch or tag at {secret}");
    assert!(said.contains(&reason), "{said}");
    // Protocol 0 is not offered it, so git itself refuses.
    let (is_there, said) = fetch(&url, "protocol-0", "0");
    assert!(!is_there);
    assert!(
        said.contains("not allow request for unadvertised object"),
        "{said}"
    );
    // A push is told nothing either, and works.
    let trace = [
        "-c",
        "protocol.version=0",
        "push",
        github,
        "old:refs/heads/new",
    ];
    place.done("work", &["branch", "old", "main~2"]);
    let mut push = place.push_command(&url, &trace);
    let output = push.env("GIT_TRACE_PACKET", "1").output().unwrap();
    assert!(!told(&output.stderr) && !output.stderr.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("you declined this push"));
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
    let output = feed(server, &request).unwrap();

    let mut expected = packet(b"unpack ok\n");
    let mut refused = 0;
    for name in &names {
        let reason = match reader().read(&deletion(name)) {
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
        let Ok(Progress::Done(Some(commands), _)) = reader().read(body.as_bytes()) else {
            panic!("{name}");
        };
        assert_eq!(commands.decide().is_ok(), is_branch, "{name}");
    }
}

/// The words of a request, up to its pack or its signature, without the version of git.
fn lines(body: &str) -> Vec<Vec<&str>> {
    let mut lines = Vec::new();
    let mut rest = body;
    while let Some((size, _)) = rest.split_at_checked(4) {
        let Ok(size) = usize::from_str_radix(size, 16) else {
            break;
        };
        let (line, after) = rest.split_at(size.max(4));
        rest = after;
        if line.contains("certificate version") {
            break;
        }
        let words = line.split_at(4).1.split(' ');
        lines.push(words.filter(|word| !word.starts_with("agent=")).collect());
    }
    lines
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
                sent.push(format!(
                    "{name} {} {} {} {:?}",
                    exchange["method"],
                    exchange["target"],
                    exchange["headers"],
                    lines(body),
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
