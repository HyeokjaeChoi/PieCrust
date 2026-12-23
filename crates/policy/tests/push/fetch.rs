//! Lists of refs and fetches: a listed repository can be read, and its neighbours cannot.

use piecrust_policy::git::{Advertised, Forward, Refusal, Request};

use crate::{Fixture, NEW, OLD, ZERO, packet, policy};

/// An object that no list in these tests names, unless as a neighbour's.
const SECRET: &str = "5ec3e75ec3e75ec3e75ec3e75ec3e75ec3e75ec3";

const V0: Option<&str> = None;
const V2: Option<&str> = Some("version=2");
const FETCH: &str = "info/refs?service=git-upload-pack";
const PUSH: &str = "info/refs?service=git-receive-pack";

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn request(path: &str, rest: &str, protocol: Option<&str>) -> Result<Request, String> {
    let policy = policy("'github.com/owner/name', 'github.com/owner/other'")?;
    let method = if rest.contains('?') { "GET" } else { "POST" };
    let request = Request::read(method, &format!("/git/{path}/{rest}"), protocol, &policy);
    request.map_err(|refusal| refusal.to_string())
}

/// What the client sees of a list of refs, when it arrives in pieces of this size.
fn seen(
    advertised: &mut Advertised,
    (path, rest, protocol): (&str, &str, Option<&str>),
    answer: &[u8],
    size: usize,
) -> Result<Result<String, Refusal>, String> {
    let Request::Refs(mut refs) = request(path, rest, protocol)? else {
        return Err(format!("{rest} asks for no refs"));
    };
    let mut seen = Vec::new();
    for piece in answer.chunks(size) {
        match refs.answer.read(piece, advertised) {
            Ok(passed) => seen.extend(passed),
            Err(refusal) => return Ok(Err(refusal)),
        }
    }
    Ok(Ok(text(&seen)))
}

/// The same for the one repository of most tests, in a session of its own.
fn offered(rest: &str, protocol: Option<&str>, answer: &[u8]) -> Result<String, String> {
    let whole = seen(
        &mut Advertised::default(),
        ("owner/name", rest, protocol),
        answer,
        usize::MAX,
    )?;
    for size in [1, 7, 64] {
        let to = ("owner/name", rest, protocol);
        let cut = seen(&mut Advertised::default(), to, answer, size)?;
        assert_eq!(cut, whole, "pieces of {size}");
    }
    whole.map_err(|refusal| format!("{refusal:?}"))
}

fn fetch(
    advertised: &Advertised,
    path: &str,
    protocol: Option<&str>,
    body: &[u8],
) -> Result<Result<Forward, Refusal>, String> {
    let Request::Fetch(fetch) = request(path, "git-upload-pack", protocol)? else {
        return Err("no fetch".to_owned());
    };
    Ok(fetch.check(body.to_vec(), advertised))
}

/// The refusal of a fetch from a repository that listed [`OLD`] and [`NEW`].
fn refused(protocol: Option<&str>, body: &[u8]) -> Result<Option<Refusal>, String> {
    let mut advertised = Advertised::default();
    let listed = list(FETCH, &[(OLD, "refs/heads/main"), (NEW, "refs/heads/x")]);
    seen(&mut advertised, ("owner/name", FETCH, V0), &listed, 99)?
        .map_err(|refusal| refusal.to_string())?;
    Ok(fetch(&advertised, "owner/name", protocol, body)?.err())
}

const CAPABILITIES: &str = "side-band-64k ofs-delta agent=github/x";

/// A list of refs in protocol 0.
fn list(rest: &str, refs: &[(&str, &str)]) -> Vec<u8> {
    let service = rest.split_once('=').unwrap_or_default().1;
    let mut list = packet(format!("# service={service}\n").as_bytes());
    list.extend_from_slice(b"0000");
    for (number, (id, name)) in refs.iter().enumerate() {
        let capabilities = match number {
            0 => format!("\0{CAPABILITIES}"),
            _ => String::new(),
        };
        list.extend(packet(format!("{id} {name}{capabilities}\n").as_bytes()));
    }
    list.extend_from_slice(b"0000");
    list
}

fn want(id: &str) -> Vec<u8> {
    [
        &packet(format!("want {id}\n").as_bytes())[..],
        b"00000009done\n",
    ]
    .concat()
}

/// A request in protocol 2, with these capabilities and arguments.
fn command(name: &str, capabilities: &[&str], arguments: &[&str]) -> Vec<u8> {
    let mut body = packet(format!("command={name}").as_bytes());
    for capability in capabilities {
        body.extend(packet(capability.as_bytes()));
    }
    body.extend_from_slice(b"0001");
    for argument in arguments {
        body.extend(packet(argument.as_bytes()));
    }
    body.extend_from_slice(b"0000");
    body
}

/// The server has these from another repository, which the policy may not list.
#[test]
fn cp06_client_is_told_of_objects_of_a_neighbour() -> Fixture {
    let main = (OLD, "refs/heads/main");
    let tag = (NEW, "refs/tags/v1");
    let have = (SECRET, ".have");
    for service in [FETCH, PUSH] {
        for (listed, left) in [
            (vec![main, tag], vec![main, tag]),
            (vec![main, have, tag], vec![main, tag]),
            (vec![main, tag, have, have], vec![main, tag]),
            // The first line has the capabilities, and the next one takes them.
            (vec![have, main, tag], vec![main, tag]),
            (vec![have, have, main], vec![main]),
            (vec![have], vec![(ZERO, "capabilities^{}")]),
            (
                vec![(ZERO, "capabilities^{}")],
                vec![(ZERO, "capabilities^{}")],
            ),
        ] {
            assert_eq!(
                offered(service, V0, &list(service, &listed))?,
                text(&list(service, &left)),
                "{listed:?}"
            );
        }
        // An empty repository without the line for that.
        let nothing = list(service, &[]);
        assert_eq!(offered(service, V0, &nothing)?, text(&nothing));
    }
    Ok(())
}

/// Whoever knows an ID could otherwise have the object, whichever repository it is from.
#[test]
fn cp06_object_that_this_repository_did_not_list_is_fetched() -> Fixture {
    let tag = "7a97a97a97a97a97a97a97a97a97a97a97a97a97";
    let mut advertised = Advertised::default();
    for (path, refs) in [
        (
            "owner/name",
            vec![
                (OLD, "refs/heads/main"),
                (tag, "refs/tags/v1"),
                (NEW, "refs/tags/v1^{}"),
                (SECRET, ".have"),
            ],
        ),
        ("owner/other", vec![(SECRET, "refs/heads/main")]),
    ] {
        let to = (path, FETCH, V0);
        let passed = seen(&mut advertised, to, &list(FETCH, &refs), 100)?;
        passed.map_err(|refusal| refusal.to_string())?;
    }
    // What a push is told is nothing that a fetch may ask for.
    let pushed = list(PUSH, &[("ab".repeat(20).as_str(), "refs/heads/x")]);
    let to = ("owner/name", PUSH, V0);
    let passed = seen(&mut advertised, to, &pushed, 100)?;
    passed.map_err(|refusal| refusal.to_string())?;

    for (id, path, is_listed) in [
        (OLD, "owner/name", true),
        (tag, "owner/name", true),
        (NEW, "owner/name", true),
        (SECRET, "owner/other", true),
        (SECRET, "Owner/Other.git", true),
        (SECRET, "owner/name", false),
        (OLD, "owner/other", false),
        (&"ab".repeat(20), "owner/name", false),
        (&"cd".repeat(20), "owner/name", false),
    ] {
        let want_2 = format!("want {id}\n");
        for (protocol, body) in [
            (V0, want(id)),
            (V2, command("fetch", &[], &[&want_2, "done"])),
            (V2, command("fetch", &[], &["have 0", &want_2])),
        ] {
            let body = text(&body).replace("have 0", &format!("have {OLD}"));
            let body = body.replace(&format!("000ahave {OLD}"), &format!("0031have {OLD}"));
            let fetched = fetch(&advertised, path, protocol, body.as_bytes())?;
            match (is_listed, fetched) {
                (true, Ok(forward)) => {
                    assert_eq!(text(&forward.body), body);
                    assert_eq!(forward.git_protocol, protocol);
                }
                (false, Err(Refusal::NotAdvertised(refused))) => {
                    assert_eq!(refused.to_string(), id);
                }
                (_, other) => return Err(format!("{id} of {path}: {other:?}")),
            }
        }
    }
    // Another session has seen no list.
    let fresh = fetch(&Advertised::default(), "owner/name", V0, &want(OLD))?;
    assert!(matches!(fresh.err(), Some(Refusal::NotAdvertised(_))));
    Ok(())
}

/// In protocol 2 the refs come as the answer to a request of their own.
#[test]
fn cp06_list_of_protocol_2_is_changed_or_not_remembered() -> Fixture {
    let tag = "7a97a97a97a97a97a97a97a97a97a97a97a97a97";
    let mut advertised = Advertised::default();
    let question = command(
        "ls-refs",
        &["agent=git/2.54.0", "object-format=sha1"],
        &[
            "peel\n",
            "symrefs\n",
            "unborn\n",
            "ref-prefix refs/heads/\n",
        ],
    );
    let mut answer = Vec::new();
    for line in [
        format!("{OLD} HEAD symref-target:refs/heads/main\n"),
        format!("{OLD} refs/heads/main\n"),
        format!("{tag} refs/tags/v1 peeled:{NEW}\n"),
        "unborn HEAD symref-target:refs/heads/new\n".to_owned(),
    ] {
        answer.extend(packet(line.as_bytes()));
    }
    answer.extend_from_slice(b"0000");
    let forward = fetch(&advertised, "owner/name", V2, &question)?;
    let mut forward = forward.map_err(|refusal| refusal.to_string())?;
    assert_eq!(forward.body, question);
    let mut passed = Vec::new();
    for piece in answer.chunks(11) {
        let read = forward.answer.read(piece, &mut advertised);
        passed.extend(read.map_err(|refusal| refusal.to_string())?);
    }
    assert_eq!(text(&passed), text(&answer));
    for (id, is_listed) in [(OLD, true), (tag, true), (NEW, true), (SECRET, false)] {
        let fetched = fetch(
            &advertised,
            "owner/name",
            V2,
            &command("fetch", &[], &[&format!("want {id}")]),
        )?;
        assert_eq!(fetched.is_ok(), is_listed, "{id}");
    }
    // The answer ends there.
    let more = forward.answer.read(b"0000", &mut advertised);
    assert_eq!(more, Err(Refusal::Offer));
    Ok(())
}

/// A pack may hold any bytes, and is not read.
#[test]
fn cp06_objects_are_changed_on_their_way() -> Fixture {
    let done = b"00000009done\n";
    let mut advertised = Advertised::default();
    let forward = fetch(&advertised, "owner/name", V0, done)?;
    let mut forward = forward.map_err(|refusal| refusal.to_string())?;
    for piece in [
        b"0008NAK\n".as_slice(),
        b"PACK\0\xff",
        b"",
        b"zzzz0000",
        b"0000",
    ] {
        let passed = forward.answer.read(piece, &mut advertised);
        assert_eq!(passed.as_deref(), Ok(piece));
    }
    Ok(())
}

#[test]
fn cp06_client_is_offered_what_a_fetch_may_not_ask_for() -> Fixture {
    // What GitHub offered in December 2026, and then some.
    let all = "multi_ack thin-pack side-band side-band-64k ofs-delta shallow deepen-since \
               deepen-not deepen-relative no-progress include-tag multi_ack_detailed \
               allow-tip-sha1-in-want allow-reachable-sha1-in-want no-done \
               symref=HEAD:refs/heads/main filter object-format=sha1 agent=git/github-1 new";
    let kept = "multi_ack thin-pack side-band side-band-64k ofs-delta shallow deepen-since \
                deepen-not deepen-relative no-progress include-tag multi_ack_detailed \
                no-done symref=HEAD:refs/heads/main object-format=sha1 agent=git/github-1";
    let first = |words: &str| {
        let line = format!("{OLD} HEAD\0{words}\n");
        [
            b"001e# service=git-upload-pack\n0000",
            &packet(line.as_bytes())[..],
            b"0000",
        ]
        .concat()
    };
    assert_eq!(offered(FETCH, V0, &first(all))?, text(&first(kept)));

    let lines = |lines: &[&str]| {
        let lines = lines.iter().map(|line| format!("{line}\n"));
        lines
            .flat_map(|line| packet(line.as_bytes()))
            .collect::<Vec<u8>>()
    };
    let service = b"001e# service=git-upload-pack\n0000";
    let all = lines(&[
        "version 2",
        "agent=git/github-1",
        "session-id=1-2",
        "ls-refs=unborn",
        "fetch=shallow wait-for-done filter ref-in-want sideband-all packfile-uris",
        "server-option",
        "object-format=sha1",
        "object-info",
        "bundle-uri",
        "promisor-remote=x",
    ]);
    let kept = lines(&[
        "version 2",
        "agent=git/github-1",
        "session-id=1-2",
        "ls-refs=unborn",
        "fetch=shallow wait-for-done",
        "object-format=sha1",
    ]);
    // GitHub names the service first, and git's own server does not.
    for service in [&service[..], b""] {
        let answer = [service, &all, b"0000"].concat();
        let expected = [service, &kept, b"0000"].concat();
        assert_eq!(offered(FETCH, V2, &answer)?, text(&expected));
    }
    let old = lines(&["version 2", "ls-refs", "fetch"]);
    let old = [&old[..], b"0000"].concat();
    assert_eq!(offered(FETCH, V2, &old)?, text(&old));
    Ok(())
}

/// Whatever is no list of refs ends the request. None of it reaches the client.
#[test]
fn cp06_answer_that_is_no_list_is_passed_on() -> Fixture {
    let line = |line: &str| text(&packet(line.as_bytes()));
    let push = "001f# service=git-receive-pack\n0000";
    let first = line(&format!("{OLD} refs/heads/main\0report-status"));
    for answer in [
        // Of another service, or in a version that a push does not have.
        format!("001e# service=git-upload-pack\n0000{first}0000"),
        format!("{push}000eversion 1\n{first}0000"),
        format!("{push}000eversion 2\n0000"),
        "000eversion 2\n0000".to_owned(),
        // Without the service, its end or the capabilities, or with one of them twice.
        format!("{first}0000"),
        format!("001f# service=git-receive-pack\n{first}0000"),
        format!("{push}{push}"),
        format!("{push}{}0000", line(&format!("{OLD} refs/heads/main"))),
        format!("{push}{first}{first}0000"),
        // No refs.
        format!("{push}{}", line("ERR no\0x")),
        format!(
            "{push}{}",
            line(&format!("{} refs/heads/main\0x", OLD.to_uppercase()))
        ),
        format!("{push}{}", line(&format!("{OLD}refs/heads/main\0x"))),
        format!("{push}{}", line(&format!("{OLD}\0x"))),
        // SHA-256.
        format!(
            "{push}{}",
            line(&format!("{OLD}{} refs/heads/main\0x", "0".repeat(24)))
        ),
        // Another kind of packet, or more behind the end.
        format!("{push}0001"),
        format!("{push}{first}0001"),
        format!("{push}{first}00000"),
        format!("{push}{first}00000000"),
        "<html>".to_owned(),
    ] {
        let mut advertised = Advertised::default();
        let to = ("owner/name", PUSH, V0);
        let mut refusal = seen(&mut advertised, to, answer.as_bytes(), usize::MAX)?;
        if answer.ends_with("00000") {
            // The one byte may be the start of a packet. The next three make it one.
            let answer = format!("{answer}001");
            refusal = seen(&mut advertised, to, answer.as_bytes(), usize::MAX)?;
        }
        assert_eq!(refusal, Err(Refusal::Offer), "{answer:?}");
    }
    Ok(())
}

#[test]
fn cp02_ordinary_fetch_is_refused() -> Fixture {
    let first = format!(
        "want {OLD} multi_ack_detailed no-done side-band-64k thin-pack include-tag ofs-delta \
         deepen-since deepen-not agent=git/2.54.0 filter\n"
    );
    let lines = |lines: &[&str]| {
        let parts = lines.iter().map(|line| match *line {
            "" => "0000".to_owned(),
            line => text(&packet(line.as_bytes())),
        });
        parts.collect::<String>()
    };
    let (want, have) = (format!("want {NEW}\n"), format!("have {SECRET}\n"));
    let shallow = format!("shallow {SECRET}");
    for body in [
        lines(&[&first, "", "done\n"]),
        lines(&[&first, &want, "", &have, &have, "", "done"]),
        lines(&[&first, &shallow, "deepen 1", "", ""]),
        lines(&[
            &first,
            "deepen-since 1700000000",
            "deepen-not refs/heads/x",
            "",
            "done",
        ]),
        lines(&[&want, "", "done"]),
        // Only to look, as git does it before a large one.
        "0000".to_owned(),
    ] {
        assert_eq!(refused(V0, body.as_bytes())?, None, "{body:?}");
    }
    let all = [
        "thin-pack",
        "no-progress",
        "include-tag",
        "ofs-delta",
        "deepen-relative",
        "wait-for-done",
        "deepen 3",
        "deepen-since 1700000000",
        "deepen-not refs/heads/x",
        &shallow,
        &want,
        &have,
        "done\n",
    ];
    for body in [
        command("fetch", &["agent=git/2.54.0", "session-id=1"], &all),
        command("fetch", &[], &[]),
        command("ls-refs", &[], &["ref-prefix "]),
        b"0014command=ls-refs\n0000".to_vec(),
        b"0011command=fetch0000".to_vec(),
    ] {
        assert_eq!(refused(V2, &body)?, None, "{}", text(&body));
    }
    Ok(())
}

/// Lines that git never writes, and those that ask for more than objects of this repository.
#[test]
fn cp06_fetch_is_forwarded_that_nobody_understands() -> Fixture {
    let one = |line: &str| [&packet(line.as_bytes())[..], b"0000"].concat();
    let known = |line: &str| {
        let want = packet(format!("want {OLD}").as_bytes());
        [&want[..], &packet(line.as_bytes()), b"0000"].concat()
    };
    for body in [
        one(&format!("want {OLD} push-options")),
        one(&format!("want {OLD} allow-any-sha1-in-want")),
        one(&format!("want {OLD}\0thin-pack")),
        one(&format!("want {OLD}thin-pack")),
        one(&format!("want {OLD}\tthin-pack")),
        one(&format!("want {OLD} agent=x\tfilter")),
        one("want refs/heads/main"),
        one(&format!("want {ZERO}")),
        one(&format!("want  {OLD}")),
        one(&format!("want {}", OLD.to_uppercase())),
        one(&format!("WANT {OLD}")),
        one(&format!("have {OLD}")),
        one("done"),
        one("thin-pack"),
        one("filter blob:none"),
        // Capabilities are on the first line only.
        known(&format!("want {NEW} thin-pack")),
        known(&format!("want {NEW}\nwant {SECRET}")),
        known("filter blob:none"),
        known("deepen"),
        // git writes no control characters but one line feed at the end.
        known(&format!("deepen-not x\nwant {SECRET}")),
        known("deepen-not x\n\n"),
        known("deepen-not x\0"),
        known("deepen 1\r"),
        known("shallow x"),
        known("want-ref refs/heads/main"),
        known("done"),
        known(&format!("have {OLD}")),
        // Behind the first flush only what the client has.
        [&want(OLD)[..], &packet(format!("want {OLD}").as_bytes())].concat(),
        [&want(OLD)[..], &packet(b"deepen 1")].concat(),
        [&want(OLD)[..], &packet(b"thin-pack")].concat(),
        [&packet(format!("want {OLD}").as_bytes())[..], b"00010000"].concat(),
        // Protocol 2 without its header.
        command("fetch", &[], &[&format!("want {OLD}")]),
    ] {
        let refusal = refused(V0, &body)?;
        assert_eq!(refusal, Some(Refusal::Fetch), "{}", text(&body));
    }
    for body in [
        command("object-info", &[], &["size", &format!("oid {SECRET}")]),
        command("bundle-uri", &[], &[]),
        command("fetch ", &[], &[]),
        command("fetch", &["server-option=x"], &[]),
        command("fetch", &["object-format=sha256"], &[]),
        command("fetch", &["command=ls-refs"], &[]),
        command("fetch", &[], &["filter blob:none"]),
        command("fetch", &[], &["want-ref refs/heads/main"]),
        command("fetch", &[], &["sideband-all"]),
        command("fetch", &[], &["packfile-uris https"]),
        command("fetch", &[], &[&format!("want {OLD} thin-pack")]),
        command("fetch", &[], &["ref-prefix refs/heads/"]),
        command("fetch", &[], &["peel"]),
        command("fetch", &[], &["done x"]),
        command("ls-refs", &[], &[&format!("want {OLD}")]),
        command("ls-refs", &[], &["peel x"]),
        command("ls-refs", &[], &["ref-prefix"]),
        command("ls-refs", &[], &["ref-prefix x\ny"]),
        command("fetch", &[], &["deepen-not x\0y"]),
        // A second command behind the end, or a second list of arguments.
        command("fetch", &[], &[]).repeat(2),
        b"0011command=fetch000100010000".to_vec(),
        b"00010000".to_vec(),
        b"0000".to_vec(),
        // Protocol 0 with the header of protocol 2.
        want(OLD),
    ] {
        let refusal = refused(V2, &body)?;
        assert_eq!(refusal, Some(Refusal::Fetch), "{}", text(&body));
    }
    Ok(())
}

#[test]
fn cp06_unfinished_or_endless_fetch_is_forwarded() -> Fixture {
    for (protocol, whole) in [
        (V0, [&want(OLD)[..4 + 46], b"0000"].concat()),
        (V2, command("fetch", &[], &[&format!("want {OLD}")])),
    ] {
        assert_eq!(refused(protocol, &whole)?, None);
        for end in 0..whole.len() {
            let (start, _) = whole.split_at(end);
            let refusal = refused(protocol, start)?;
            assert_eq!(refusal, Some(Refusal::Framing), "{end}");
        }
    }
    assert_eq!(refused(V0, b"00000009done")?, Some(Refusal::Framing));
    // 8 MiB, in lines of the greatest length that is still one.
    let line = format!("deepen-not {}", "x".repeat(0x8000 - 4 - 11));
    let mut body = [packet(format!("want {OLD}").as_bytes())].concat();
    let length = 8 << 20;
    while body.len() + 0x8000 < length {
        body.extend(packet(line.as_bytes()));
    }
    let left = length - body.len() - 4;
    let (last, _) = line.split_at(left - 4);
    body.extend(packet(last.as_bytes()));
    body.extend_from_slice(b"0000");
    assert_eq!(body.len(), length);
    assert_eq!(refused(V0, &body)?, None);
    body.extend_from_slice(b"0000");
    assert_eq!(refused(V0, &body)?, Some(Refusal::TooLong));
    Ok(())
}

/// The first ref that is left takes the capabilities, and a packet holds 65531 bytes.
#[test]
fn cp06_two_long_lines_become_one_broken_packet() -> Fixture {
    let long = |length: usize, end: &str| {
        let start = format!("{OLD} .have\0agent=");
        let start = if end.is_empty() {
            start
        } else {
            format!("{OLD} refs/heads/")
        };
        format!("{start}{}", "x".repeat(length - start.len()))
    };
    let answer = |length: usize| {
        let lines = [
            packet(long(length, "").as_bytes()),
            packet(long(length, "ref").as_bytes()),
        ];
        [
            b"001f# service=git-receive-pack\n0000",
            &lines.concat()[..],
            b"0000",
        ]
        .concat()
    };
    let passed = offered(PUSH, V0, &answer(32_000))?;
    let agent = 32_000 - format!("{OLD} .have\0").len();
    let expected = format!(
        "001f# service=git-receive-pack\n0000{:04x}{}\0agent={}\n0000",
        4 + 32_000 + 1 + agent + 1,
        long(32_000, "ref"),
        "x".repeat(agent - "agent=".len()),
    );
    assert!(
        passed == expected,
        "{} and {}",
        passed.len(),
        expected.len()
    );
    let refused = offered(PUSH, V0, &answer(32_001));
    assert_eq!(refused, Err("Offer".to_owned()));
    Ok(())
}

/// GitHub is not hostile, but a list is remembered for the whole session.
#[test]
fn cp06_endless_list_fills_memory() -> Fixture {
    let mut advertised = Advertised::default();
    let mut add = |from: usize, to: usize| {
        let Request::Refs(mut refs) = request("owner/name", FETCH, V0)? else {
            return Err("no refs".to_owned());
        };
        let start = packet(b"# service=git-upload-pack");
        let first = packet(format!("{:040x} refs/heads/0\0x", from).as_bytes());
        let start = [&start[..], b"0000", &first].concat();
        let mut read = |bytes: &[u8]| refs.answer.read(bytes, &mut advertised).map(|_| ());
        let mut result = read(&start);
        for number in from..to {
            if result.is_ok() {
                result = read(&packet(format!("{number:040x} refs/heads/x").as_bytes()));
            }
        }
        Ok(result)
    };
    let limit = 1 << 20;
    assert_eq!(add(1, limit + 1)?, Ok(()));
    // The same ones again cost nothing.
    assert_eq!(add(1, 10)?, Ok(()));
    assert_eq!(add(limit + 1, limit + 2)?, Err(Refusal::TooLong));
    Ok(())
}
