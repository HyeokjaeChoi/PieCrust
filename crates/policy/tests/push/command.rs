//! The ref updates, line by line.

use piecrust_policy::push::{CommandReader, Progress, Refusal, check_pack};

use crate::{CAPABILITIES, Fixture, NEW, OLD, Outcome, ZERO, asked, body, outcome, packet, update};

/// 32 KiB of packets.
const LIMIT: usize = 32_768;

fn with(capabilities: &str) -> Outcome {
    outcome(&body([format!(
        "{OLD} {NEW} refs/heads/main\0{capabilities}"
    )]))
}

fn unknown(capability: &str) -> Outcome {
    Outcome::Unreadable(Refusal::Capability(capability.to_owned()))
}

#[test]
fn cp01_line_with_two_readings_is_accepted() {
    let malformed = Outcome::Unreadable(Refusal::Command);
    let upper = NEW.to_uppercase();
    for line in [
        // git reads upper case, another server may not.
        format!("{OLD} {upper} refs/heads/main\0{CAPABILITIES}"),
        format!("{OLD}  {NEW} refs/heads/main\0{CAPABILITIES}"),
        format!("{OLD}\t{NEW}\trefs/heads/main\0{CAPABILITIES}"),
        format!(" {OLD} {NEW} refs/heads/main\0{CAPABILITIES}"),
        format!("{OLD} {NEW}  refs/heads/main\0{CAPABILITIES}"),
        format!("{OLD} {NEW} refs/heads/main \0{CAPABILITIES}"),
        format!("{OLD} {NEW} refs/heads/main refs/heads/x\0{CAPABILITIES}"),
        format!("{OLD} {NEW} refs/heads/main\nrefs/heads/x\0{CAPABILITIES}"),
        format!("{OLD} {NEW} refs/heads/main\n\0{CAPABILITIES}"),
        // Object IDs cut short, too long, or not one.
        format!(
            "{} {NEW} refs/heads/main\0{CAPABILITIES}",
            OLD.split_at(1).1
        ),
        format!("{OLD}0 {NEW} refs/heads/main\0{CAPABILITIES}"),
        format!(
            "{OLD} {} refs/heads/main\0{CAPABILITIES}",
            NEW.split_at(39).0
        ),
        format!(
            "{OLD} g{} refs/heads/main\0{CAPABILITIES}",
            NEW.split_at(1).1
        ),
        format!(
            "{OLD} \u{0660}{} refs/heads/main\0{CAPABILITIES}",
            NEW.split_at(2).1
        ),
        format!("{OLD} {NEW}\0{CAPABILITIES}"),
        format!("{OLD} {NEW} \0{CAPABILITIES}"),
        format!("\0{CAPABILITIES}"),
        // Not under refs/, where git would still follow it.
        format!("{OLD} {NEW} HEAD\0{CAPABILITIES}"),
        format!("{OLD} {NEW} main\0{CAPABILITIES}"),
        format!("{OLD} {NEW} Refs/heads/main\0{CAPABILITIES}"),
    ] {
        assert_eq!(outcome(&body([&line])), malformed, "{line:?}");
    }
}

#[test]
fn cp01_second_line_hides_from_the_reader() {
    let malformed = Outcome::Unreadable(Refusal::Command);
    for second in [
        // git takes capabilities from every line that has a NUL in it.
        format!("{ZERO} {NEW} refs/heads/x\0 push-options"),
        format!("{ZERO} {NEW} refs/heads/x\0"),
        format!("shallow {OLD}"),
        "push-cert\0 report-status".to_owned(),
        "ci.skip".to_owned(),
    ] {
        let body = body([update("refs/heads/main"), second.clone()]);
        assert_eq!(outcome(&body), malformed, "{second:?}");
    }
}

/// git finds capabilities behind any white space, and stops at a NUL.
#[test]
fn cp01_capability_hides_behind_other_white_space() {
    for (capabilities, named) in [
        (
            " report-status agent=x\tpush-options",
            "agent?x?push-options",
        ),
        (
            " report-status agent=x\npush-options",
            "agent?x?push-options",
        ),
        (
            " report-status agent=x\u{b}push-options",
            "agent?x?push-options",
        ),
        (
            " report-status agent=x\0push-options",
            "agent?x?push-options",
        ),
        (" report-status\tpush-options", "report-status?push-options"),
        (" report-status agent=x\u{a0}y", "agent?x?y"),
    ] {
        assert_eq!(with(capabilities), unknown(named), "{capabilities:?}");
    }
}

/// One line feed at the end of a line means nothing to git, and neither do more spaces.
#[test]
fn cp01_line_as_other_git_clients_write_it_is_refused() {
    let expected = Some((
        "github.com/owner/name".to_owned(),
        "main".to_owned(),
        Some(OLD.to_owned()),
        NEW.to_owned(),
    ));
    for capabilities in [
        " report-status",
        "report-status",
        " report-status\n",
        "report-status  side-band-64k ",
        " report-status-v2 ofs-delta atomic agent=JGit/7.0 session-id=a.b/c",
        " report-status report-status-v2",
    ] {
        let line = format!("{OLD} {NEW} refs/heads/main\0{capabilities}");
        assert_eq!(asked(&body([&line])), expected, "{capabilities:?}");
    }
}

#[test]
fn cp02_unknown_or_repeated_capability_is_accepted() {
    for (word, named) in [
        ("push-options", "push-options"),
        ("push-cert=nonce", "push-cert?nonce"),
        ("delete-refs=1", "delete-refs?1"),
        ("object-format=sha256", "object-format?sha256"),
        ("object-format", "object-format"),
        ("Atomic", "Atomic"),
        ("atomic=1", "atomic?1"),
        ("atomic=", "atomic?"),
        ("agent", "agent"),
        ("agent=", "agent?"),
        ("agent=\u{e9}", "agent??"),
        ("session-id=\u{1b}[2J", "session-id???2J"),
        ("x-agent=1", "x-agent?1"),
        ("report-status", "report-status"),
        ("quiet quiet", "quiet"),
        ("agent=a agent=b", "agent?b"),
    ] {
        assert_eq!(
            with(&format!(" report-status {word}")),
            unknown(named),
            "{word}"
        );
    }
}

#[test]
fn cp02_client_that_cannot_be_told_of_a_refusal_is_asked_about() {
    for capabilities in ["", " ", " side-band-64k agent=x"] {
        assert_eq!(with(capabilities), Outcome::Unreadable(Refusal::NoReport));
    }
    let bare = format!("{OLD} {NEW} refs/heads/main");
    assert_eq!(
        outcome(&body([bare])),
        Outcome::Unreadable(Refusal::NoReport)
    );
}

#[test]
fn cp02_deletion_or_second_command_is_asked_about() {
    let deletion = format!("{OLD} {ZERO} refs/heads/main\0{CAPABILITIES}");
    let second = |name: &str| body([update("refs/heads/main"), format!("{ZERO} {NEW} {name}")]);
    let shallow = body([format!("shallow {OLD}\n"), update("refs/heads/main")]);
    for (body, refusal) in [
        (body([deletion]), Refusal::Deletion),
        (second("refs/heads/x"), Refusal::Several),
        (second("refs/heads/main"), Refusal::Several),
        (body([update("refs/tags/v1")]), Refusal::NotABranch),
        (body([update("refs/pull/1/head")]), Refusal::NotABranch),
        (body([update("refs/headsx/main")]), Refusal::NotABranch),
        (body([update("refs/heads")]), Refusal::NotABranch),
        (shallow, Refusal::Shallow),
    ] {
        assert_eq!(outcome(&body), Outcome::Refused(refusal));
    }
    // A shallow line has an object ID and nothing else.
    for line in [
        "shallow ".to_owned(),
        format!("shallow {OLD} "),
        format!("shallow {OLD}\0{CAPABILITIES}"),
    ] {
        let body = body([line.clone(), update("refs/heads/main")]);
        assert_eq!(
            outcome(&body),
            Outcome::Unreadable(Refusal::Command),
            "{line:?}"
        );
    }
}

#[test]
fn cp02_list_without_commands_is_asked_about() {
    assert_eq!(outcome(b"0000"), Outcome::Nothing(4));
    assert_eq!(outcome(b"0000PACK"), Outcome::Nothing(4));
    let shallow = body([format!("shallow {OLD}")]);
    assert_eq!(outcome(&shallow), Outcome::Nothing(shallow.len() - 4));
}

#[test]
fn cp02_push_without_a_pack_is_asked_about() {
    for bytes in [0, 31, (2 << 30) + 1, u64::MAX] {
        assert_eq!(check_pack(bytes), Err(Refusal::Pack), "{bytes}");
    }
    for bytes in [32, 2 << 30] {
        assert_eq!(check_pack(bytes), Ok(()), "{bytes}");
    }
}

/// Such an update could be carried out again and again.
#[test]
fn cp03_update_that_changes_nothing_is_accepted() {
    for id in [OLD, ZERO] {
        let line = format!("{id} {id} refs/heads/main\0{CAPABILITIES}");
        assert_eq!(
            outcome(&body([line])),
            Outcome::Unreadable(Refusal::Command)
        );
    }
}

/// `git check-ref-format` documents these rules. `real_git` compares many more names.
#[test]
fn cp01_name_that_git_refuses_is_accepted() {
    for name in [
        "refs/heads/",
        "refs/heads/a..b",
        "refs/heads/../main",
        "refs/heads/.a",
        "refs/heads/a/.b",
        "refs/heads/a.",
        "refs/heads/a.lock",
        "refs/heads/a.lock/b",
        "refs/heads//a",
        "refs/heads/a/",
        "refs/heads/a@{1}",
        "refs/heads/a b",
        "refs/heads/a~1",
        "refs/heads/a^",
        "refs/heads/a:b",
        "refs/heads/a?",
        "refs/heads/a*",
        "refs/heads/a[b",
        "refs/heads/a\\b",
        "refs/heads/a\u{1b}[2J",
        "refs/heads/a\u{7f}",
        "refs//heads/a",
        "refs/./heads/a",
    ] {
        let malformed = Outcome::Unreadable(Refusal::Command);
        assert_eq!(outcome(&body([update(name)])), malformed, "{name:?}");
    }
}

#[test]
fn cp01_branch_is_shown_that_looks_like_another() {
    let forty = "ABCDEF0123456789abcdef012345678901234567";
    let misleading = [
        // GitHub or git makes no branch with one of these names.
        "refs/heads/main",
        "refs/x",
        "HEAD",
        "-f",
        "--force",
        OLD,
        forty,
        // Cyrillic, fullwidth, another encoding of a letter, right to left, invisible.
        "m\u{430}in",
        "\u{ff4d}ain",
        "caf\u{e9}",
        "cafe\u{301}",
        "\u{1112}\u{1161}\u{11ab}",
        "\u{5d0}/main",
        "main\u{200b}",
        "main\u{202e}",
        "main\u{3164}",
        "main\u{a0}",
        "\u{d7a4}",
        "\u{abff}",
    ];
    for name in misleading {
        let body = body([update(&format!("refs/heads/{name}"))]);
        assert_eq!(
            outcome(&body),
            Outcome::Refused(Refusal::BranchName),
            "{name:?}"
        );
    }
    let mut not_utf8 = update("refs/heads/mainXX").into_bytes();
    let place = not_utf8
        .iter()
        .position(|byte| *byte == b'X')
        .unwrap_or_default();
    not_utf8.splice(place..place + 2, [0xc3, 0x28]);
    assert_eq!(
        outcome(&body([not_utf8])),
        Outcome::Refused(Refusal::BranchName)
    );
}

#[test]
fn cp01_ordinary_branch_name_is_refused_or_changed() -> Fixture {
    for name in [
        "main",
        "Main",
        "feature/a-b_c.d",
        "dependabot/npm_and_yarn/@types/node-20",
        "user's#1+2=3!%&(x),\"y\";<z>|$`{}",
        "@",
        "head",
        "a-",
        "refs",
        "ref/s",
        "x/refs/heads/main",
        "기능/결제-1",
        "가힣",
        OLD.split_at(39).0,
        &format!("{OLD}0"),
        &OLD.replace('9', "g"),
    ] {
        let shown = asked(&body([update(&format!("refs/heads/{name}"))]));
        let (_, branch, ..) = shown.ok_or(format!("{name} was refused"))?;
        assert_eq!(branch, name);
    }
    Ok(())
}

#[test]
fn cp01_ref_name_limit_is_off_by_one() {
    // GitHub counts the whole ref: "refs longer than 255 bytes are not allowed".
    let name = |length: usize| format!("refs/heads/{}", "a".repeat(length - 11));
    assert!(asked(&body([update(&name(255))])).is_some());
    let malformed = Outcome::Unreadable(Refusal::Command);
    assert_eq!(outcome(&body([update(&name(256))])), malformed);
}

#[test]
fn cp01_endless_command_list_fills_memory() {
    // Whole packets, up to the last byte that is allowed.
    let first = packet(update("refs/heads/main").as_bytes());
    let command = |name: &str| packet(format!("{ZERO} {NEW} refs/heads/{name}").as_bytes());
    let mut section = first;
    let mut number = 0;
    while section.len() + 300 < LIMIT {
        section.extend(command(&format!("{number:06}")));
        number += 1;
    }
    let last = |length: usize| command(&"x".repeat(length - command("").len()));
    let left = LIMIT - section.len();
    for (length, expected) in [
        (left, Outcome::Refused(Refusal::Several)),
        (left + 1, Outcome::Unreadable(Refusal::TooLong)),
    ] {
        let body = [&section[..], &last(length), b"0000PACK"].concat();
        assert_eq!(outcome(&body), expected);
    }
    // The announced length is enough: nothing of the line has to arrive.
    assert_eq!(outcome(b"ffff"), Outcome::Unreadable(Refusal::TooLong));
    assert_eq!(outcome(b"8001"), Outcome::Unreadable(Refusal::TooLong));
    assert_eq!(outcome(b"8000"), Outcome::Unfinished);
}

/// Every packet length but the right one, in front of the same bytes.
#[test]
fn cp01_broken_framing_is_read_as_a_push() -> Fixture {
    let whole = body([update("refs/heads/main")]);
    let (_, rest) = whole.split_at(4);
    let right = whole.len() - 8;
    for size in (0..=0xffff).filter(|size| *size != right) {
        let body = [format!("{size:04x}").as_bytes(), rest].concat();
        match (size, outcome(&body)) {
            (0, Outcome::Nothing(4)) => {}
            (1..=4, Outcome::Unreadable(Refusal::Framing)) => {}
            (5.., Outcome::Unreadable(_)) if size < right + 8 || size > LIMIT => {}
            // It waits for bytes that a longer body could still bring.
            (5.., Outcome::Unfinished) if size > right => {}
            (_, other) => return Err(format!("{size:04x}: {other:?}")),
        }
    }
    // Not four lower-case digits.
    let digits = format!("{right:04x}");
    assert_eq!(asked(&whole), asked(&[digits.as_bytes(), rest].concat()));
    for place in 0..4 {
        for byte in (0..=u8::MAX).filter(|byte| !matches!(byte, b'0'..=b'9' | b'a'..=b'f')) {
            let mut body = whole.clone();
            body.splice(place..=place, [byte]);
            assert_eq!(
                outcome(&body),
                Outcome::Unreadable(Refusal::Framing),
                "{byte:#x}"
            );
        }
    }
    Ok(())
}

#[test]
fn cp01_unfinished_command_list_is_decided() {
    let whole = body([format!("shallow {OLD}"), update("refs/heads/main")]);
    let section = whole.len() - 4;
    for end in 0..section {
        assert_eq!(outcome(&whole[..end]), Outcome::Unfinished, "{end}");
    }
    assert_eq!(
        outcome(&whole[..section]),
        Outcome::Refused(Refusal::Shallow)
    );
}

/// The bytes behind the flush packet are the caller's, to the last one.
#[test]
fn cp01_pack_loses_a_byte() {
    let whole = body([update("refs/heads/main")]);
    let section = whole.len() - 4;
    for split in 0..=whole.len() {
        let (front, back) = whole.split_at(split);
        let mut reader = CommandReader::default();
        let mut pack = None;
        for piece in [front, back] {
            match pack.take() {
                Some(before) => pack = Some([before, piece.to_vec()].concat()),
                None => match std::mem::take(&mut reader).read(piece) {
                    Ok(Progress::More(next)) => reader = next,
                    Ok(Progress::Done(_, rest)) => pack = Some(rest.to_vec()),
                    Err(refusal) => unreachable!("{refusal}"),
                },
            }
        }
        assert_eq!(pack.as_deref(), Some(&whole[section..]), "{split}");
    }
}
