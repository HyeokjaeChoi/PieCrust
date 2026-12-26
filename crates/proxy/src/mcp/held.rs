//! A call that waits: for the user's answer, or for the owner of the session to let it through.

use std::fmt;
use std::pin::pin;
use std::sync::Arc;

use hyper::body::Bytes;
use piecrust_policy::approval::Approved;
use piecrust_policy::mcp::message::{Id, refusal};
use piecrust_policy::mcp::{AllowedCall, McpCall, Permitted as _};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot};
use tokio::time::{sleep_until, timeout};

use super::upstream::{self, CallEnd};
use super::{Server, json, not_sent};
use crate::git::held::take_turn;
use crate::git::stream;
use crate::{Answer, Question, Shared};

const EVENTS: &str = "text/event-stream";
const LOST: &str = "Nobody knows whether the call was sent or what became of it. Do not call the \
                    tool again before you have looked.";

/// A call of a tool that waits. `T` is [`McpCall`] for one that needs the user's yes, and
/// [`AllowedCall`] for one whose tool the user has named in `allow`.
///
/// Dropping it answers that nobody knows what became of it, so whoever takes one has to
/// [`refuse`](Caller::refuse) or [`tell`](Caller::tell).
#[must_use]
pub struct HeldCall<T> {
    call: T,
    caller: Caller,
    server: Arc<Server>,
    shared: Arc<Shared>,
    _place: OwnedSemaphorePermit,
}

impl<T: fmt::Debug> fmt::Debug for HeldCall<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("HeldCall").field(&self.call).finish()
    }
}

/// Whoever in the sandbox waits for the end of a call.
#[derive(Debug, Clone)]
pub struct Caller(mpsc::Sender<String>);

impl Caller {
    /// Returns when the caller has left, has cancelled the call, or has been told.
    pub async fn gone(&self) {
        self.0.closed().await;
    }

    pub fn is_gone(&self) -> bool {
        self.0.is_closed()
    }

    /// Tells how it ended, with the text of [`HeldCall::send`]. Only the first call counts.
    pub fn tell(&self, result: String) {
        let _gone = self.0.try_send(result);
    }

    /// Tells that the call was not sent, and why.
    pub fn refuse(&self, reason: &str) {
        self.tell(not_sent(reason));
    }
}

type Told = mpsc::Receiver<String>;

impl<T> HeldCall<T> {
    /// Whether the server gets the user's token with it.
    pub fn uses_token(&self) -> bool {
        self.server.remote.token || self.server.account.is_some()
    }

    /// `None` if there are too many already.
    pub(super) fn new(
        shared: &Arc<Shared>,
        server: &Arc<Server>,
        call: T,
        places: &Arc<Semaphore>,
    ) -> Option<(Self, Told)> {
        let place = Arc::clone(places).try_acquire_owned().ok()?;
        let (tell, told) = mpsc::channel(1);
        let held = Self {
            call,
            caller: Caller(tell),
            server: Arc::clone(server),
            shared: Arc::clone(shared),
            _place: place,
        };
        Some((held, told))
    }

    pub fn caller(&self) -> Caller {
        self.caller.clone()
    }
}

impl HeldCall<McpCall> {
    /// What the user has to see. The approval is compared with it.
    pub fn call(&self) -> &McpCall {
        &self.call
    }

    /// Carries the call out: one request, over a connection that is made only now. The text is
    /// for [`Caller::tell`]. If this is dropped, nobody knows. Nothing is ever sent again.
    pub async fn send(self, approved: Approved<McpCall>) -> (CallEnd, String) {
        if approved.value() != &self.call {
            let end = CallEnd::NotSent("승인은 다른 호출에 대한 것이었습니다".to_owned());
            return (end, not_sent("the approval was for another call"));
        }
        upstream::call(&self.shared, &self.server, &approved).await
    }
}

impl HeldCall<AllowedCall> {
    pub fn call(&self) -> &McpCall {
        self.call.call()
    }

    /// The same for a call that needs no approval: the user has written the name of its tool into
    /// their configuration.
    pub async fn send(self) -> (CallEnd, String) {
        let tool = self.call().tool().clone();
        *self.server.known().unasked.entry(tool).or_default() += 1;
        upstream::call(&self.shared, &self.server, &self.call).await
    }
}

/// The head of the answer goes out at once. While the call waits, and while the server works, a
/// comment follows once a minute, because pi gives up on a silent answer after five.
pub(super) fn answer<T: Send + 'static>(
    shared: &Arc<Shared>,
    id: Id,
    held: Option<(HeldCall<T>, Told)>,
    cancelled: oneshot::Receiver<()>,
    question: impl FnOnce(Box<HeldCall<T>>) -> Question,
) -> Answer {
    let Some((held, mut told)) = held else {
        return json(id.called(&not_sent("too many calls are under way")));
    };
    let question = question(Box::new(held));
    let shared = Arc::clone(shared);
    stream(EVENTS, move |mut writer| async move {
        let breath = shared.limits.breath;
        let asked = async {
            // One that nobody is asked about needs no turn.
            if !matches!(question, Question::AllowedMcp(_)) {
                while let Err(turn) = take_turn(&shared) {
                    sleep_until(turn).await;
                }
            }
            if shared.questions.send(question).await.is_err() {
                return not_sent("nobody can be asked for an approval now");
            }
            told.recv().await.unwrap_or_else(|| refusal(LOST))
        };
        let ended = async {
            tokio::select! {
                biased;
                _ = cancelled => None,
                result = asked => Some(result),
            }
        };
        let mut ended = pin!(ended);
        let result = loop {
            match timeout(breath, &mut ended).await {
                Ok(Some(result)) => break result,
                // The end of this task is what tells everybody that the caller has gone.
                Ok(None) => return,
                Err(_) => {
                    let sign = Bytes::from_static(b": \n\n");
                    if writer.send_data(sign).await.is_err() {
                        return;
                    }
                }
            }
        };
        let event = format!("event: message\ndata: {}\n\n", id.called(&result));
        let _gone = writer.send_data(event.into()).await;
    })
}
