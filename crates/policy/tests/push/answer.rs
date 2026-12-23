//! What is written: the new request to GitHub and the refusals to git.

use piecrust_policy::git::{Fetch, Refusal};

use crate::{Fixture, NEW, OLD, ZERO, body, packet, pushed, read, update};

fn refusal(lines: &[String], reason: &str) -> Result<Vec<u8>, String> {
    let (fate, decided) = read([body(lines).as_slice()]);
    Ok(decided.ok_or(format!("{fate:?}"))?.0.refuse(reason))
}

/// The same request for every client. GitHub took one of this form in the spike
/// (docs/evidence, S4).
#[test]
fn cp01_new_request_differs_from_the_approved_push() -> Fixture {
    let main = "refs/heads/main";
    let sent = |old: &str| {
        format!(
            "00ae{old} {NEW} {main}\0 report-status side-band-64k quiet object-format=sha1 \
             agent=git/piecrust0000"
        )
    };
    for (old, capabilities) in [
        (OLD, " report-status-v2 side-band-64k quiet agent=evil"),
        (ZERO, " report-status atomic ofs-delta session-id=evil"),
        (OLD, "report-status report-status-v2 side-band-64k"),
    ] {
        let (_, upload) = pushed(&format!("{old} {NEW} {main}\0{capabilities}"))?;
        let sending = crate::approved::send(upload)?;
        assert_eq!(String::from_utf8_lossy(&sending.section), sent(old));
        assert_eq!(sending.path, "/owner/name.git/git-receive-pack");
        // The section and the 32 bytes of the pack.
        assert_eq!(sending.content_length, 0xae + 4 + 32);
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

/// The user's git prints these. None may hold a character that git or a terminal obeys.
#[test]
fn cp02_refusal_cannot_be_shown_on_one_line() {
    for refusal in [
        Refusal::Request,
        Refusal::LargeFiles,
        Refusal::Repository("github.com/owner/name".to_owned()),
        Refusal::Framing,
        Refusal::TooLong,
        Refusal::Fetch,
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

/// `git` prints "remote error: " and what follows `ERR `.
#[test]
fn cp06_reason_of_a_refused_fetch_breaks_the_answer() {
    let cases = [
        ("no\n0000\0\u{1b}[2J", "0011ERR no0000[2J"),
        ("", "0008ERR "),
    ];
    for (reason, expected) in cases {
        assert_eq!(Fetch::refuse(reason), expected.as_bytes());
    }
    let expected = format!("00d0ERR {}", "x".repeat(200));
    assert_eq!(Fetch::refuse(&"x".repeat(5000)), expected.as_bytes());
}
