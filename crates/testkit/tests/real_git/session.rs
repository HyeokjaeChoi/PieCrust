//! What the proxy will do with `policy::git` and `policy::push`, without its HTTP and with a
//! user who answers at once. The server behind it stands in for GitHub.

use std::sync::{Arc, Mutex};

use piecrust_policy::Policy;
use piecrust_policy::approval::{Action, Answer as Said, Effect, Event, UiId, step};
use piecrust_policy::git::{self, Advertised, Fetch, Forward, Progress};
use piecrust_policy::path::PathFlavor;
use piecrust_policy::push::{CommandReader, Outcome, Push, Sending, Upload};
use piecrust_policy::recovery::{read, recover};

use piecrust_testkit::Place;

use crate::harness::{Answer, Request, serve};
use crate::recording::Scenario;

/// What the policy lists in most tests.
pub(crate) const ONE: &str = "'github.com/owner/name'";

/// What reached the user, the bodies that were sent on after a yes, and how that went.
#[derive(Debug, Default)]
pub(crate) struct Journal {
    pub(crate) asked: Vec<Push>,
    pub(crate) sent: Vec<Vec<u8>>,
    pub(crate) outcomes: Vec<Outcome>,
}

/// One session, in which these repositories are listed.
struct Session {
    place: Place,
    scenario: Option<&'static Scenario>,
    policy: Policy,
    approve: bool,
    advertised: Advertised,
}

pub(crate) fn policy(repositories: &str) -> Policy {
    let policy = format!("git_repositories = [{repositories}]");
    Policy::parse(&policy, PathFlavor::Linux, |_| None).unwrap()
}

/// The user says yes to it at once.
pub(crate) fn approve(upload: Upload) -> Sending {
    let mut approvals = recover(read(b"").unwrap(), &policy(""));
    let ui = UiId(1);
    step(&mut approvals, Event::UiAttached(ui)).for_each(drop);
    let push = Action::Push(upload.push().clone());
    let shown = step(&mut approvals, Event::Submitted(push)).last();
    let Some(Effect::Show { id, unknown, .. }) = shown else {
        panic!("{shown:?}");
    };
    let answered = Event::Answered {
        ui,
        id,
        unknown,
        answer: Said::Approve,
    };
    step(&mut approvals, answered).for_each(drop);
    match step(&mut approvals, Event::IntentRecorded(id)).last() {
        Some(Effect::StartPush(approved)) => upload.send(approved).unwrap(),
        other => panic!("{other:?}"),
    }
}

/// Starts a session, and returns its URL and its journal.
pub(crate) fn start(
    place: &Place,
    scenario: Option<&'static Scenario>,
    repositories: &str,
    approve: bool,
) -> (String, Arc<Mutex<Journal>>) {
    let journal: Arc<Mutex<Journal>> = Arc::default();
    let mut session = Session {
        place: place.clone(),
        scenario,
        policy: policy(repositories),
        approve,
        advertised: Advertised::default(),
    };
    let url = serve({
        let journal = Arc::clone(&journal);
        move |request| {
            let journal = &mut journal.lock().unwrap();
            match session.answer(journal, &request) {
                Ok(answer) => answer,
                Err(refusal) => (403, "text/plain".to_owned(), refusal.to_string().into()),
            }
        }
    });
    (url, journal)
}

impl Session {
    fn answer(&mut self, journal: &mut Journal, request: &Request) -> Result<Answer, git::Refusal> {
        let protocol = request.header("git-protocol");
        match git::Request::read(&request.method, &request.target, protocol, &self.policy)? {
            git::Request::Refs(refs) => self.forward(refs),
            git::Request::Fetch(fetch) => {
                match fetch.check(request.body.clone(), &self.advertised) {
                    Ok(fetch) => self.forward(fetch),
                    Err(refusal) => {
                        let content_type = "application/x-git-upload-pack-result".to_owned();
                        Ok((200, content_type, Fetch::refuse(&refusal.to_string())))
                    }
                }
            }
            git::Request::Push(reader) => {
                let content_type = "application/x-git-receive-pack-result".to_owned();
                Ok((
                    200,
                    content_type,
                    self.push(journal, reader, &request.body)?,
                ))
            }
        }
    }

    fn forward(&mut self, mut request: Forward) -> Result<Answer, git::Refusal> {
        let (status, content_type, mut body) = self.place.backend(
            request.method,
            &request.path,
            request.git_protocol,
            &request.body,
        );
        if let Some(scenario) = self.scenario {
            scenario.withhold(&mut body);
        }
        assert_eq!(status, 200);
        let mut passed = Vec::new();
        for piece in body.chunks(1000) {
            passed.extend(request.answer.read(piece, &mut self.advertised)?);
        }
        Ok((status, content_type, passed))
    }

    fn push(
        &self,
        journal: &mut Journal,
        reader: CommandReader,
        body: &[u8],
    ) -> Result<Vec<u8>, git::Refusal> {
        let Progress::Done(commands, bytes) = reader.read(body)? else {
            panic!("the commands end early");
        };
        let Some(commands) = commands else {
            return Ok(Vec::new());
        };
        let answer = commands.answer();
        let upload = commands.decide().and_then(|mut pack| {
            for piece in bytes.chunks(1000) {
                pack.add(piece)?;
            }
            pack.finish()
        });
        let upload = match upload {
            Ok(upload) => upload,
            Err(refusal) => return Ok(answer.refuse(&refusal.to_string())),
        };
        assert_eq!(upload.push().pack_bytes(), bytes.len() as u64);
        journal.asked.push(upload.push().clone());
        if !self.approve {
            return Ok(answer.refuse("you declined this push"));
        }
        let mut sending = approve(upload);
        let body = [&sending.section, bytes].concat();
        assert_eq!(sending.content_length, body.len() as u64);
        journal.sent.push(body.clone());
        let (status, _, report) = self.place.backend("POST", &sending.path, None, &body);
        for piece in report.chunks(7) {
            sending.report.read(piece);
        }
        let (outcome, messages) = sending.report.finish(status);
        journal.outcomes.push(outcome.clone());
        Ok(answer.write(&outcome, &messages))
    }
}
