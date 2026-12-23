//! What GitHub says about a push that was sent, and what git is told about it.

use piecrust_policy::push::{Answer, Outcome, Upload};

use crate::approved::send;
use crate::{CAPABILITIES, Fixture, NEW, OLD, packet, pushed};

/// What git 2.54.0 with `git http-backend` answers to the request that [`Upload::send`] writes.
const SUCCEEDED: &[u8] = b"002e\x01000eunpack ok\n0017ok refs/heads/main\n00000000";
const REFUSED: &[u8] =
    b"004b\x01000eunpack ok\n0034ng refs/heads/main incorrect old value provided\n00000000";

fn upload() -> Result<(Answer, Upload), String> {
    pushed(&format!("{OLD} {NEW} refs/heads/main\0{CAPABILITIES}"))
}

/// The outcome and the messages.
fn read<'a>(
    status: u16,
    pieces: impl IntoIterator<Item = &'a [u8]>,
) -> Result<(Outcome, String), String> {
    let mut report = send(upload()?.1)?.report;
    for piece in pieces {
        report.read(piece);
    }
    let (outcome, messages) = report.finish(status);
    Ok((outcome, String::from_utf8_lossy(&messages).into_owned()))
}

fn band(number: u8, text: &[u8]) -> Vec<u8> {
    packet(&[&[number], text].concat())
}

/// A whole answer with these lines on band 1.
fn report(lines: &[&str]) -> Vec<u8> {
    let lines: Vec<u8> = lines
        .iter()
        .flat_map(|line| packet(line.as_bytes()))
        .collect();
    [&band(1, &[&lines, &b"0000"[..]].concat())[..], b"0000"].concat()
}

fn refused(reason: &str) -> Outcome {
    Outcome::Refused(reason.to_owned())
}

#[test]
fn cp03_answer_of_git_is_read_as_something_else() -> Fixture {
    for (answer, expected) in [
        (SUCCEEDED, Outcome::Succeeded),
        (REFUSED, refused("incorrect old value provided")),
    ] {
        for size in 1..=answer.len() {
            assert_eq!(
                read(200, answer.chunks(size))?,
                (expected.clone(), String::new())
            );
        }
        // Cut short anywhere, nobody knows.
        for end in 0..answer.len() {
            let (start, _) = answer.split_at(end);
            assert_eq!(read(200, [start])?.0, Outcome::Unknown, "{end}");
        }
        // Text for people may come before the report and between its parts.
        let (front, back) = answer.split_at(answer.len() - 4);
        let text = band(2, b"Resolving deltas: 100%\n");
        let mixed = [&text, front, &text, back].concat();
        let said = "Resolving deltas: 100%\n".repeat(2);
        assert_eq!(read(200, [mixed.as_slice()])?, (expected, said));
    }
    // A server may cut the report anywhere, and leave out the line feeds.
    let lines = b"000dunpack ok0016ok refs/heads/main0000";
    let cut: Vec<u8> = lines.chunks(5).flat_map(|part| band(1, part)).collect();
    let cut = [&cut[..], b"0000"].concat();
    assert_eq!(read(200, [cut.as_slice()])?.0, Outcome::Succeeded);
    // What did not unpack was not carried out.
    let broken = report(&[
        "unpack index-pack abnormal exit\n",
        "ng refs/heads/main unpacker error\n",
    ]);
    assert_eq!(read(200, [&broken[..]])?.0, refused("unpacker error"));
    Ok(())
}

/// Success is claimed only on the word of one exact answer.
#[test]
fn cp03_doubtful_answer_is_a_success_or_a_refusal() -> Fixture {
    let succeeded = String::from_utf8_lossy(SUCCEEDED).into_owned();
    let doubtful = [
        // Not about our branch, or not only.
        report(&["unpack ok\n", "ok refs/heads/other\n"]),
        report(&["unpack ok\n", "ok refs/heads/main2\n"]),
        report(&["unpack ok\n", "ok refs/heads/main x\n"]),
        report(&["unpack ok\n", "ng refs/heads/other no\n"]),
        report(&["unpack ok\n", "ng refs/heads/main2 no\n"]),
        report(&["unpack ok\n", "ng refs/heads/main\n"]),
        report(&[
            "unpack ok\n",
            "ok refs/heads/main\n",
            "ok refs/heads/other\n",
        ]),
        report(&[
            "unpack ok\n",
            "ok refs/heads/main\n",
            "ng refs/heads/main no\n",
        ]),
        // An option line belongs to the other form of the report.
        report(&[
            "unpack ok\n",
            "ok refs/heads/main\n",
            "option forced-update\n",
        ]),
        // Not a report.
        report(&["unpack ok\n"]),
        report(&["ok refs/heads/main\n"]),
        report(&["ok refs/heads/main\n", "unpack ok\n"]),
        report(&["unpack failed\n", "ok refs/heads/main\n"]),
        report(&["ok\n", "ok refs/heads/main\n"]),
        report(&["unpack ok\n", "maybe refs/heads/main\n"]),
        report(&["unpack ok\n", "ok\n"]),
        report(&[]),
        report(&["unpack ok\n", "ng refs/heads/main \u{e9}\n"])
            .into_iter()
            .filter(|byte| *byte != 0xa9)
            .collect(),
        // Framed in another way, or something behind it.
        format!("{succeeded}0000").into_bytes(),
        format!("{succeeded}\n").into_bytes(),
        succeeded.replace("00000000", "0000x0000").into_bytes(),
        succeeded.replace("00000000", "00010000").into_bytes(),
        succeeded.replace("00000000", "00000001").into_bytes(),
        [
            band(1, b"000eunpack ok\n0017ok refs/heads/main\n0000x"),
            b"0000".to_vec(),
        ]
        .concat(),
        b"000eunpack ok\n0017ok refs/heads/main\n0000".to_vec(),
        b"<html>".to_vec(),
        b"0000".to_vec(),
        // Band 3 ends an answer with an error, and there is no band 4.
        [band(3, b"fatal"), SUCCEEDED.to_vec()].concat(),
        [band(4, b"x"), SUCCEEDED.to_vec()].concat(),
        [packet(b"")[..].to_vec(), SUCCEEDED.to_vec()].concat(),
    ];
    for answer in doubtful {
        let text = String::from_utf8_lossy(&answer).into_owned();
        assert_eq!(read(200, [&answer[..]])?.0, Outcome::Unknown, "{text:?}");
    }
    Ok(())
}

/// The names in band 2 are the client's choice, and so is what they look like.
#[test]
fn cp03_text_for_people_changes_the_outcome() -> Fixture {
    let said = [
        "ok refs/heads/main\n",
        "ng refs/heads/main no\n",
        "unpack failed\n",
        "000eunpack ok\n0017ok refs/heads/main\n0000",
        "error: cannot lock ref 'refs/heads/main': reference already exists\n",
        "\u{1}\u{3}0000",
    ];
    for (answer, expected) in [
        (SUCCEEDED, Outcome::Succeeded),
        (REFUSED, refused("incorrect old value provided")),
        (b"0000", Outcome::Unknown),
    ] {
        for said in said {
            let text = band(2, said.as_bytes());
            let answer = [&text, answer].concat();
            let expected = (expected.clone(), said.to_owned());
            assert_eq!(read(200, answer.chunks(7))?, expected);
        }
    }
    Ok(())
}

#[test]
fn cp03_status_is_taken_for_the_outcome() -> Fixture {
    for (status, expected) in [
        (399, Outcome::Unknown),
        // It says these before it takes anything.
        (401, refused("GitHub answered with status 401")),
        (403, refused("GitHub answered with status 403")),
        (404, refused("GitHub answered with status 404")),
        // A timeout, or whatever stands before GitHub, may say these after the push went on.
        (400, Outcome::Unknown),
        (402, Outcome::Unknown),
        (405, Outcome::Unknown),
        (408, Outcome::Unknown),
        (429, Outcome::Unknown),
        (499, Outcome::Unknown),
        // GitHub may have carried it out before it failed.
        (500, Outcome::Unknown),
        (502, Outcome::Unknown),
        (302, Outcome::Unknown),
        (201, Outcome::Unknown),
        (100, Outcome::Unknown),
    ] {
        for answer in [SUCCEEDED, REFUSED, b"", b"<html>"] {
            assert_eq!(read(status, [answer])?.0, expected, "{status}");
        }
    }
    assert_eq!(read(200, [&b""[..]])?.0, Outcome::Unknown);
    Ok(())
}

#[test]
fn cp03_endless_answer_fills_memory() -> Fixture {
    // The messages are cut, and what counts comes through.
    let text = band(2, &[b'x'; 60_000]);
    let answer = [&text, &text, &text, SUCCEEDED].concat();
    let (outcome, messages) = read(200, [answer.as_slice()])?;
    assert_eq!(outcome, Outcome::Succeeded);
    assert_eq!(messages, "x".repeat(65_536));
    // A report is as long as one line about a ref with a reason can be.
    let long = |length: usize| {
        report(&[
            "unpack ok\n",
            &format!("ng refs/heads/main {}", "x".repeat(length)),
        ])
    };
    // Lengths, "unpack ok", the ref, the end.
    let left = 4096 - 14 - 4 - 19 - 4;
    assert_eq!(read(200, [&long(left)[..]])?.0, refused(&"x".repeat(200)));
    assert_eq!(read(200, [&long(left + 1)[..]])?.0, Outcome::Unknown);
    Ok(())
}

/// Each client gets the outcome in its own form, whatever GitHub was asked for.
#[test]
fn cp03_client_is_told_another_outcome() -> Fixture {
    let ok = "000eunpack ok\n0017ok refs/heads/main\n0000";
    let no = "000eunpack ok\n001ang refs/heads/main no\n0000";
    let unknown = "000eunpack ok\n0061ng refs/heads/main the result is unknown; \
                   look at the branch on GitHub before you push again\n0000";
    for (outcome, text) in [
        (Outcome::Succeeded, ok),
        (refused("no"), no),
        (Outcome::Unknown, unknown),
    ] {
        for form in ["report-status", "report-status-v2"] {
            let (plain, _) = pushed(&format!("{OLD} {NEW} refs/heads/main\0{form}"))?;
            // This client has no place for messages.
            assert_eq!(
                String::from_utf8_lossy(&plain.write(&outcome, b"hello")),
                text
            );
            let line = format!("{OLD} {NEW} refs/heads/main\0{form} side-band-64k");
            let (banded, _) = pushed(&line)?;
            let expected = [band(1, text.as_bytes()), b"0000".to_vec()].concat();
            assert_eq!(banded.write(&outcome, b""), expected);
            let expected = [band(2, b"hello"), expected].concat();
            assert_eq!(banded.write(&outcome, b"hello"), expected);
        }
    }
    Ok(())
}

/// Text from GitHub gets into the answer, and a line feed in it would begin another line.
#[test]
fn cp03_reason_of_github_writes_the_report() -> Fixture {
    let reason = "no\nok refs/heads/main\0\u{1b}[2J";
    let answer = report(&["unpack ok\n", &format!("ng refs/heads/main {reason}\n")]);
    let shown = "nook refs/heads/main[2J";
    assert_eq!(read(200, [&answer[..]])?.0, refused(shown));
    Ok(())
}
