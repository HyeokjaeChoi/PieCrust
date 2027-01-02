//! `POST /host-command`: the sandbox asks for one program to be run outside of it.
//!
//! The request comes with the session token like one to the LLM API. The policy reads it, and
//! what waits here is a [`CommandQuestion`]. The head of the answer goes out at once. While
//! the user thinks and the command runs, a space follows once a minute, because Node gives up on
//! a silent answer after five. The last thing is one JSON object, so whoever reads the whole
//! answer as JSON sees nothing of the spaces.

use std::sync::Arc;

use http_body_util::{BodyExt, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::{Method, Request, StatusCode};
use piecrust_policy::approval::SIZE_LIMIT;
use piecrust_policy::host_command::{self, answer};
use tokio::sync::mpsc;
use tokio::time::{sleep_until, timeout};

use crate::git::held::take_turn;
use crate::git::stream;
use crate::{Answer, Question, Shared, refusal};

/// The one request target.
pub(crate) const TARGET: &str = "/host-command";
const KIND: &str = "application/json";
const NOBODY: &str = "Nobody can be asked for an approval now, so the command was not run.";
const LOST: &str = "Nobody knows whether the command ran or what became of it. Do not run it \
                    again before you have looked.";

/// A host command that the sandbox asks for. Dropping it answers that nobody knows what became
/// of it, so whoever takes one has to [`tell`](Requester::tell).
#[derive(Debug)]
#[must_use]
pub struct CommandQuestion {
    request: host_command::Request,
    requester: Requester,
}

/// The tool in the sandbox that waits for the end of a command.
#[derive(Debug, Clone)]
pub struct Requester(pub(crate) mpsc::Sender<String>);

impl CommandQuestion {
    pub fn request(&self) -> &host_command::Request {
        &self.request
    }

    pub fn requester(&self) -> Requester {
        self.requester.clone()
    }
}

impl Requester {
    /// Returns when the tool has left, or has been told.
    pub async fn gone(&self) {
        self.0.closed().await;
    }

    /// Tells how it ended, in words for the model. Only the first call counts.
    pub fn tell(&self, failed: bool, text: &str) {
        self.say(answer(failed, text));
    }

    pub(crate) fn say(&self, answer: String) {
        let _gone = self.0.try_send(answer);
    }
}

/// The body of a tool's request, or `None` if it is longer than `limit` or was cut off.
pub(crate) async fn body(
    shared: &Shared,
    request: Request<Incoming>,
    limit: usize,
) -> Result<Option<Bytes>, Answer> {
    if request.method() != Method::POST {
        let message = "PieCrust refused this request: a tool's request comes as POST";
        return Err(refusal(StatusCode::METHOD_NOT_ALLOWED, message));
    }
    let body = Limited::new(request.into_body(), limit).collect();
    let body = timeout(shared.limits.body_time, body).await;
    let body = body.map_err(|_| {
        let message = "PieCrust did not get the whole request in time";
        refusal(StatusCode::REQUEST_TIMEOUT, message)
    })?;
    Ok(body.ok().map(|body| body.to_bytes()))
}

/// The answer to a tool, which waits for its last word: what is told, or `lost` if nobody is left
/// to tell it.
pub(crate) fn last_word(
    shared: &Shared,
    mut told: mpsc::Receiver<String>,
    lost: impl FnOnce() -> String + Send + 'static,
) -> Answer {
    let breath = shared.limits.breath;
    stream(KIND, move |mut writer| async move {
        let last = loop {
            match timeout(breath, told.recv()).await {
                Ok(told) => break told.unwrap_or_else(lost),
                Err(_) if writer.send_data(Bytes::from_static(b" ")).await.is_ok() => {}
                Err(_) => return,
            }
        };
        let _gone = writer.send_data(last.into()).await;
    })
}

pub(crate) async fn ask(
    shared: &Arc<Shared>,
    request: Request<Incoming>,
) -> Result<Answer, Answer> {
    let read = match body(shared, request, SIZE_LIMIT).await? {
        Some(body) => host_command::Request::parse(&body),
        None => Err(host_command::Refusal::TooLong),
    };
    let (tell, told) = mpsc::channel(1);
    let requester = Requester(tell);
    match read {
        Ok(request) => {
            while let Err(turn) = take_turn(shared) {
                sleep_until(turn).await;
            }
            let question = CommandQuestion {
                request,
                requester: requester.clone(),
            };
            let asked = shared.questions.send(Question::Command(question)).await;
            if asked.is_err() {
                requester.tell(true, NOBODY);
            }
        }
        Err(refused) => requester.tell(true, &format!("The command was not run: {refused}.")),
    }
    // From here on it is the owner's.
    drop(requester);
    Ok(last_word(shared, told, || answer(true, LOST)))
}
