//! What the proxy will do with `policy::push`, without its HTTP and with a user who answers
//! at once. The server behind it stands in for GitHub.

use std::sync::{Arc, Mutex};

use piecrust_policy::path::PathFlavor;
use piecrust_policy::push::{self, CommandReader, OfferReader, Operation, Progress, Push};
use piecrust_policy::{Policy, push::check_pack};

use crate::harness::{Answer, Place, Request, serve};
use crate::recording::Scenario;

/// What reached the user, and the bodies that were sent on after a yes.
#[derive(Debug, Default)]
pub(crate) struct Journal {
    pub(crate) asked: Vec<Push>,
    pub(crate) sent: Vec<Vec<u8>>,
}

/// Starts it, and returns its URL and its journal.
pub(crate) fn start(
    place: &Place,
    scenario: &'static Scenario,
    approve: bool,
) -> (String, Arc<Mutex<Journal>>) {
    let journal: Arc<Mutex<Journal>> = Arc::default();
    let url = serve({
        let (place, journal) = (place.clone(), Arc::clone(&journal));
        move |request| {
            let journal = &mut journal.lock().unwrap();
            match forward(&place, scenario, approve, journal, &request) {
                Ok(answer) => answer,
                Err(refusal) => (403, "text/plain".to_owned(), refusal.to_string().into()),
            }
        }
    });
    (url, journal)
}

fn forward(
    place: &Place,
    scenario: &Scenario,
    approve: bool,
    journal: &mut Journal,
    request: &Request,
) -> Result<Answer, push::Refusal> {
    let policy = "git_repositories = ['github.com/owner/name']";
    let policy = Policy::parse(policy, PathFlavor::Linux, |_| None).unwrap();
    let read = push::Request::read(&request.method, &request.target, &policy)?;
    let github =
        |protocol, body: &[u8]| place.backend(&request.method, &read.upstream(), protocol, body);
    match read.operation() {
        Operation::FetchRefs | Operation::Fetch => {
            Ok(github(request.header("git-protocol"), &request.body))
        }
        Operation::PushRefs => {
            let (status, content_type, mut offer) = github(None, b"");
            scenario.withhold(&mut offer);
            let Progress::Done(head, rest) = OfferReader::default().read(&offer)? else {
                panic!("the offer ends early");
            };
            Ok((status, content_type, [&head, rest].concat()))
        }
        Operation::Push => {
            let result = |body| {
                let content_type = "application/x-git-receive-pack-result";
                Ok((200, content_type.to_owned(), body))
            };
            let Progress::Done(commands, pack) = CommandReader::default().read(&request.body)?
            else {
                panic!("the commands end early");
            };
            let Some(commands) = commands else {
                return result(Vec::new());
            };
            let push = match commands.decide(read.repository()) {
                Ok(push) => push,
                Err(refusal) => return result(commands.refuse(&refusal.to_string())),
            };
            check_pack(pack.len() as u64)?;
            journal.asked.push(push.clone());
            if !approve {
                return result(commands.refuse("you declined this push"));
            }
            let body = [&push.command_section(commands.answer()), pack].concat();
            journal.sent.push(body.clone());
            Ok(github(None, &body))
        }
    }
}
