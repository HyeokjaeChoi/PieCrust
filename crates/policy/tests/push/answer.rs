//! What is written: the new request to GitHub, the refusal to git, and the shortened offer.

use piecrust_policy::push::{OfferReader, Progress, Refusal};

use crate::{Fixture, NEW, OLD, Outcome, ZERO, body, outcome, packet, read, update};

/// The section that is sent for a body, as text.
fn section(line: &str) -> Result<String, String> {
    match outcome(&body([line])) {
        Outcome::Asked(push, answer, _) => {
            Ok(String::from_utf8_lossy(&push.command_section(answer)).into_owned())
        }
        other => Err(format!("{other:?}")),
    }
}

fn refusal(lines: &[String], reason: &str) -> Result<Vec<u8>, String> {
    let (outcome, commands) = read([body(lines).as_slice()]);
    Ok(commands.ok_or(format!("{outcome:?}"))?.refuse(reason))
}

/// GitHub took a request of this form in the spike (docs/evidence, S4).
#[test]
fn cp01_new_request_differs_from_the_approved_push() -> Fixture {
    let main = "refs/heads/main";
    for (line, expected) in [
        (
            format!("{OLD} {NEW} {main}\0 report-status-v2 side-band-64k quiet agent=evil"),
            format!(
                "00b1{OLD} {NEW} {main}\0 report-status-v2 side-band-64k quiet \
                 object-format=sha1 agent=git/piecrust0000"
            ),
        ),
        (
            format!("{ZERO} {NEW} {main}\0 report-status atomic ofs-delta session-id=evil"),
            format!(
                "009a{ZERO} {NEW} {main}\0 report-status object-format=sha1 \
                 agent=git/piecrust0000"
            ),
        ),
        (
            format!("{OLD} {NEW} {main}\0report-status report-status-v2 side-band-64k"),
            format!(
                "00ab{OLD} {NEW} {main}\0 report-status-v2 side-band-64k \
                 object-format=sha1 agent=git/piecrust0000"
            ),
        ),
    ] {
        assert_eq!(section(&line)?, expected);
    }
    Ok(())
}

#[test]
fn cp02_reason_of_a_refusal_breaks_the_answer() -> Fixture {
    let line = |capabilities: &str| vec![format!("{OLD} {NEW} refs/heads/main\0{capabilities}")];
    let answer = |reason: &str| refusal(&line("report-status"), reason);
    // A line feed or a NUL would begin another line of the report.
    assert_eq!(
        answer("no\nok refs/heads/main\0\u{1b}[2J")?,
        b"000eunpack ok\n002fng refs/heads/main nook refs/heads/main[2J\n0000"
    );
    let long = answer(&"x".repeat(5000))?;
    let expected = [
        packet(b"unpack ok\n"),
        packet(format!("ng refs/heads/main {}\n", "x".repeat(200)).as_bytes()),
        b"0000".to_vec(),
    ];
    assert_eq!(long, expected.concat());
    Ok(())
}

/// A band holds 65515 bytes. The largest list of commands with the longest reason needs more.
#[test]
fn cp02_long_refusal_does_not_fit_a_packet() -> Fixture {
    let mut lines = vec![update("refs/heads/main")];
    lines.extend((0..300).map(|n| format!("{ZERO} {NEW} refs/heads/{n:04}")));
    let banded = refusal(&lines, &"x".repeat(200))?;
    // Read back by hand, without the crate.
    let (mut rest, mut report, mut bands) = (banded.as_slice(), Vec::new(), Vec::new());
    loop {
        let digits = rest.get(..4).ok_or("no length")?;
        let size = std::str::from_utf8(digits).map_err(|error| error.to_string())?;
        let size = usize::from_str_radix(size, 16).map_err(|error| error.to_string())?;
        if size == 0 {
            break;
        }
        let band = rest.get(4..size).ok_or("cut short")?;
        assert_eq!(band.first(), Some(&1));
        report.extend_from_slice(band.get(1..).unwrap_or_default());
        bands.push(size);
        rest = rest.get(size..).unwrap_or_default();
    }
    assert_eq!(rest, b"0000");
    assert_eq!(bands.len(), 2);
    // git reads no packet longer than this.
    assert_eq!(bands.first(), Some(&65520));
    let mut expected = packet(b"unpack ok\n");
    for name in std::iter::once("main".to_owned()).chain((0..300).map(|n| format!("{n:04}"))) {
        let line = format!("ng refs/heads/{name} {}\n", "x".repeat(200));
        expected.extend(packet(line.as_bytes()));
    }
    expected.extend_from_slice(b"0000");
    assert!(report == expected, "the report was changed by the bands");
    Ok(())
}

fn offer(answer: &[u8]) -> Result<Vec<u8>, Refusal> {
    match OfferReader::default().read(answer)? {
        Progress::Done(head, rest) => Ok([head.as_slice(), rest].concat()),
        Progress::More(_) => Err(Refusal::Framing),
    }
}

fn advertised(first: &str) -> Vec<u8> {
    [
        b"001f# service=git-receive-pack\n0000".as_slice(),
        &packet(first.as_bytes()),
        b"0000",
    ]
    .concat()
}

#[test]
fn cp02_offer_of_an_empty_repository_is_refused_or_changed() -> Fixture {
    // git offers capabilities on a line of their own where there is no ref.
    let offered = advertised(&format!(
        "{ZERO} capabilities^{{}}\0report-status push-options new-thing agent=github/x\n"
    ));
    let expected = advertised(&format!(
        "{ZERO} capabilities^{{}}\0report-status agent=github/x\n"
    ));
    let filtered = offer(&offered).map_err(|refusal| refusal.to_string())?;
    assert_eq!(
        String::from_utf8_lossy(&filtered),
        String::from_utf8_lossy(&expected)
    );
    // An answer in the format of another service or protocol, or no such answer.
    for answer in [
        b"001e# service=git-upload-pack\n0000".as_slice(),
        b"001e# service=git-upload-pack\n00000006a\0",
        b"001f# service=git-receive-pack\n0006a\x000000",
        b"001f# service=git-receive-pack\n00000000",
        b"001f# service=git-receive-pack\n0000000eversion 1\n",
        b"000000000006a\0",
        b"0006a\x0000000006a\0",
        b"<html>",
    ] {
        let refused = offer(answer);
        let text = String::from_utf8_lossy(answer);
        let by_protocol = matches!(refused, Err(Refusal::Offer));
        assert!(
            by_protocol || matches!(refused, Err(Refusal::Framing)),
            "{text}: {refused:?}"
        );
    }
    assert_eq!(offer(b"<html>"), Err(Refusal::Framing));
    assert_eq!(
        offer(b"001f# service=git-receive-pack\n0000000eversion 1\n"),
        Err(Refusal::Offer)
    );
    Ok(())
}

/// The user's git prints these. None may hold a character that git or a terminal obeys.
#[test]
fn cp02_refusal_cannot_be_shown_on_one_line() {
    for refusal in [
        Refusal::Request,
        Refusal::Repository("github.com/owner/name".to_owned()),
        Refusal::Framing,
        Refusal::TooLong,
        Refusal::Command,
        Refusal::Signed,
        Refusal::Capability("push-options".to_owned()),
        Refusal::NoReport,
        Refusal::Shallow,
        Refusal::Several,
        Refusal::Deletion,
        Refusal::NotABranch,
        Refusal::BranchName,
        Refusal::Pack,
        Refusal::Offer,
    ] {
        let text = refusal.to_string();
        assert!((20..=200).contains(&text.len()), "{text}");
        assert!(
            text.bytes().all(|b| b == b' ' || b.is_ascii_graphic()),
            "{text}"
        );
    }
    assert!(
        Refusal::Repository("x/y".to_owned())
            .to_string()
            .ends_with("x/y")
    );
    assert!(
        Refusal::Capability("x-y".to_owned())
            .to_string()
            .contains("'x-y'")
    );
}
