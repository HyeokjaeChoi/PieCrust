//! Nothing is sent without the approval of exactly this push.

use piecrust_policy::approval::{self, Action, Answer, Approved, Effect, Event, UiId, step};
use piecrust_policy::domain::Host;
use piecrust_policy::git::takes_pushes;
use piecrust_policy::push::{Sending, Upload, refuse};
use piecrust_policy::recovery;

use crate::{CAPABILITIES, Fixture, NEW, OLD, ZERO, policy, pushed};

/// A person's yes to this push, with its intent on the disk.
pub(crate) fn approved(push: approval::Push) -> Result<Approved<approval::Push>, String> {
    let past = recovery::read(b"").map_err(|error| format!("{error:?}"))?;
    let mut approvals = recovery::recover(past, &policy("")?);
    let ui = UiId(1);
    drop(step(&mut approvals, Event::UiAttached(ui)));
    let submitted = step(&mut approvals, Event::Submitted(Action::Push(push)));
    let Some(Effect::Show { id, .. }) = submitted.last() else {
        return Err(format!("{submitted:?}"));
    };
    let (id, answer) = (*id, Answer::Approve);
    drop(step(&mut approvals, Event::Answered { ui, id, answer }));
    match step(&mut approvals, Event::IntentRecorded(id)).pop() {
        Some(Effect::StartPush(approved)) => Ok(approved),
        other => Err(format!("{other:?}")),
    }
}

/// What is sent once this very push was approved.
pub(crate) fn send(upload: Upload) -> Result<Sending, String> {
    let approved = approved(upload.push().into())?;
    let shown = format!("{upload:?}");
    upload.send(approved).ok_or(shown)
}

#[test]
fn cp02_upload_is_sent_with_the_approval_of_another_push() -> Fixture {
    let upload = || pushed(&format!("{OLD} {NEW} refs/heads/main\0{CAPABILITIES}"));
    let same = approval::Push {
        repository: "github.com/owner/name".to_owned(),
        branch: "main".to_owned(),
        old: OLD.to_owned(),
        new: NEW.to_owned(),
    };
    assert_eq!(approval::Push::from(upload()?.1.push()), same);
    assert!(upload()?.1.send(approved(same.clone())?).is_some());
    let change = |change: &dyn Fn(&mut approval::Push)| {
        let mut other = same.clone();
        change(&mut other);
        other
    };
    for other in [
        change(&|push| push.repository = "github.com/owner/other".to_owned()),
        change(&|push| push.branch = "Main".to_owned()),
        change(&|push| push.old = ZERO.to_owned()),
        change(&|push| push.new = OLD.to_owned()),
    ] {
        let sent = upload()?.1.send(approved(other.clone())?);
        assert!(sent.is_none(), "sent with the approval of {other:?}");
    }
    Ok(())
}

/// The ref updates could not be read, so nobody knows which refs to reject. git prints the
/// message of band 3 as `remote: <reason>`.
#[test]
fn cp02_reason_of_an_unreadable_push_is_lost_or_breaks_the_answer() {
    assert_eq!(refuse("no"), b"0007\x03no0000");
    assert_eq!(refuse("a\nb\0\u{1b}[2J"), b"000a\x03ab[2J0000");
    let long = [b"00cd\x03".to_vec(), vec![b'x'; 200], b"0000".to_vec()].concat();
    assert_eq!(refuse(&"x".repeat(5000)), long);
}

/// git shows a line of band 2 at once. A client without the band would take it for the report.
#[test]
fn cp02_waiting_push_is_silent_or_breaks_the_answer() -> Fixture {
    let answer = |capabilities: &str| {
        pushed(&format!("{OLD} {NEW} refs/heads/main\0{capabilities}")).map(|(answer, _)| answer)
    };
    let with_band = answer("report-status side-band-64k")?;
    assert_eq!(with_band.message("wait\n\0now"), b"000d\x02waitnow\n");
    assert_eq!(answer("report-status")?.message("wait"), b"");
    Ok(())
}

/// Code inside can push to this host with a token of its own once a tunnel to it is open.
#[test]
fn cp02_host_that_takes_pushes_is_opened_without_a_warning() -> Fixture {
    for (host, takes) in [
        ("github.com", true),
        ("GitHub.com.", true),
        ("api.github.com", true),
        ("a.gist.github.com", true),
        ("notgithub.com", false),
        ("github.com.evil.example", false),
        ("github.example", false),
    ] {
        let parsed = Host::parse(host).map_err(|error| format!("{error:?}"))?;
        assert_eq!(takes_pushes(&parsed), takes, "{host}");
    }
    Ok(())
}
