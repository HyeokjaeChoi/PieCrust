//! Nothing is sent without the approval of exactly this push.

use piecrust_policy::approval::{Action, Answer, Approved, Effect, Event, UiId, step};
use piecrust_policy::domain::Host;
use piecrust_policy::git::takes_pushes;
use piecrust_policy::push::{Push, Sending, Upload, refuse};
use piecrust_policy::recovery;

use crate::{CAPABILITIES, Fixture, NEW, OLD, ZERO, policy, pushed};

/// A person's yes to this push, with its intent on the disk.
pub(crate) fn approved(push: Push) -> Result<Approved<Push>, String> {
    let past = recovery::read(b"").map_err(|error| format!("{error:?}"))?;
    let mut approvals = recovery::recover(past, &policy("")?);
    let ui = UiId(1);
    step(&mut approvals, Event::UiAttached(ui)).for_each(drop);
    let shown = step(&mut approvals, Event::Submitted(Action::Push(push))).last();
    let Some(Effect::Show { id, unknown, .. }) = shown else {
        return Err(format!("{shown:?}"));
    };
    let answered = Event::Answered {
        ui,
        id,
        unknown,
        answer: Answer::Approve,
    };
    step(&mut approvals, answered).for_each(drop);
    match step(&mut approvals, Event::IntentRecorded(id)).last() {
        Some(Effect::StartPush(approved)) => Ok(approved),
        other => Err(format!("{other:?}")),
    }
}

/// What is sent once this very push was approved.
pub(crate) fn send(upload: Upload) -> Result<Sending, String> {
    let approved = approved(upload.push().clone())?;
    let shown = format!("{upload:?}");
    upload.send(approved).ok_or(shown)
}

#[test]
fn cp02_upload_is_sent_with_the_approval_of_another_push() -> Fixture {
    let upload = || pushed(&format!("{OLD} {NEW} refs/heads/main\0{CAPABILITIES}"));
    let same = ["github.com/owner/name", "main", OLD, NEW, "32"];
    let approve = |fields: [&str; 5]| {
        let push = Push::from_fields(fields).ok_or("not a push")?;
        approved(push)
    };
    assert_eq!(upload()?.1.push().fields(), same);
    assert!(upload()?.1.send(approve(same)?).is_some());
    for (field, other) in [
        (0, "github.com/owner/other"),
        (1, "Main"),
        (2, ZERO),
        (3, "0000000000000000000000000000000000000001"),
        (4, "33"),
    ] {
        let mut fields = same;
        *fields.get_mut(field).ok_or("no field")? = other;
        let sent = upload()?.1.send(approve(fields)?);
        assert!(sent.is_none(), "sent with the approval of {fields:?}");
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
