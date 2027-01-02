//! What a web search and a new image have in common: a switch and a list that are the owner's, where
//! no request can reach them, and the order in which something leaves.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{fmt, io};

use http_body_util::{BodyExt, Either, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::header::{CONTENT_TYPE, HeaderValue};
use hyper::{Method, Request, Response, StatusCode};
use piecrust_policy::switched::{Listed, Switched};
use tokio::task::spawn_blocking;
use tokio::time::timeout;

use crate::spending::Open;
use crate::{Answer, Makers, Shared, llm, refusal};

/// Writes the whole list down. It may block, and is called on threads for that.
pub type KeepList<E> = Arc<dyn Fn(&[E]) -> io::Result<()> + Send + Sync>;

/// The switch of a session and what has left because of it, for whoever runs the session. Every
/// clone is the same one.
pub struct Switch<E: Listed>(Arc<Inner<E>>);

struct Inner<E: Listed> {
    now: Mutex<Switched<E>>,
    /// Held while the list is written, so that no older one replaces a newer one.
    writing: Mutex<()>,
    keep: KeepList<E>,
    keys: Makers,
}

impl<E: Listed> Clone for Switch<E> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<E: Listed> fmt::Debug for Switch<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Switch").field(&*self.now()).finish()
    }
}

impl<E: Listed> Switch<E> {
    /// Goes on with the list that was kept, `None` if it cannot be read. It is off.
    pub fn new(listed: Option<Vec<E>>, keep: KeepList<E>) -> Self {
        Self(Arc::new(Inner {
            now: Mutex::new(Switched::new(listed)),
            writing: Mutex::new(()),
            keep,
            keys: Makers::default(),
        }))
    }

    /// The keys for this. They open those makers to nothing else: the conversation goes only where
    /// [`Makers`] of the [`Config`](crate::Config) lets it.
    pub fn keys(&self) -> &Makers {
        &self.0.keys
    }

    /// Only the user does this, and has read who gets the words. `None` turns it off, and one that
    /// has left already is answered.
    pub fn switch(&self, by: Option<&'static E::By>) {
        self.now().switch(by);
    }

    /// Who gets the words, while it is on.
    pub fn on(&self) -> Option<&'static E::By> {
        self.now().on()
    }

    /// The list cannot be read, so nothing leaves.
    pub fn is_lost(&self) -> bool {
        self.now().is_lost()
    }

    /// Everything, the oldest one first.
    pub fn listed(&self) -> Vec<E> {
        self.now().listed().to_vec()
    }

    pub(crate) fn now(&self) -> MutexGuard<'_, Switched<E>> {
        self.0.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// False if it failed. It blocks.
    fn save(&self) -> bool {
        let writing = self.0.writing.lock();
        let _writing = writing.unwrap_or_else(PoisonError::into_inner);
        let listed = self.listed();
        (self.0.keep)(&listed).is_ok()
    }

    pub(crate) async fn saved(&self) -> bool {
        let list = self.clone();
        spawn_blocking(move || list.save()).await.unwrap_or(false)
    }

    /// The request for these words, which may leave now: it is on, counted, paid for and listed. Or
    /// what the agent hears, and nothing has left.
    pub(crate) async fn ready(
        &self,
        shared: &Shared,
        words: &E::Words,
    ) -> Result<Leaving<E>, String> {
        let by = self.now().begin(clock()).map_err(not_sent)?;
        let turn = Turn(self.clone());
        let (maker, target, body) = E::request(words, by);
        let spending = shared.spending.clone();
        let held = spawn_blocking(move || spending.admit_own(maker, |ledger| E::hold(by, ledger)));
        let held = held.await;
        let held = held.map_err(|_| not_sent("PieCrust could not count its cost"))?;
        let open = held.map_err(not_sent)?;
        let request = llm::ready(shared, self.keys(), maker, target, &[].into(), body).await;
        let request = request.map_err(|_| not_sent("PieCrust could not reach the LLM API"))?;

        self.now().list(words, clock());
        let refused = match self.saved().await {
            false => Some(not_sent(
                "it could not be written into the list of the user",
            )),
            // The user may have turned it off meanwhile, and on again for another company.
            true => self.now().send().err().map(not_sent),
        };
        if let Some(refused) = refused {
            self.now().withdraw();
            self.saved().await;
            return Err(refused);
        }
        Ok(Leaving {
            by,
            request,
            open,
            _turn: turn,
        })
    }
}

/// The one that leaves. While this lives, no other one can begin.
pub(crate) struct Leaving<E: Listed> {
    pub(crate) by: &'static E::By,
    pub(crate) request: llm::Ready,
    pub(crate) open: Open,
    pub(crate) _turn: Turn<E>,
}

pub(crate) struct Turn<E: Listed>(Switch<E>);

impl<E: Listed> Drop for Turn<E> {
    fn drop(&mut self) {
        self.0.now().end();
    }
}

fn clock() -> Duration {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.unwrap_or_default()
}

pub(crate) fn not_sent(why: impl fmt::Display) -> String {
    format!("Nothing was sent: {why}.")
}

/// What the sandbox asks with, `None` if it is longer than that or cut off, and then nobody hears
/// the answer.
pub(crate) async fn body(
    shared: &Shared,
    request: Request<Incoming>,
    most: usize,
) -> Result<Option<Bytes>, Answer> {
    if request.method() != Method::POST {
        let message = "PieCrust refused this request: it has to come as POST";
        return Err(refusal(StatusCode::METHOD_NOT_ALLOWED, message));
    }
    // One byte more, so that the policy sees that it is too long.
    let body = Limited::new(request.into_body(), most + 1).collect();
    let body = timeout(shared.limits.body_time, body).await;
    let body = body.map_err(|_| {
        let message = "PieCrust did not get the whole request in time";
        refusal(StatusCode::REQUEST_TIMEOUT, message)
    })?;
    Ok(body.ok().map(|body| body.to_bytes()))
}

pub(crate) fn json(body: String) -> Answer {
    let mut answer = Response::new(Either::Left(Full::new(Bytes::from(body))));
    let json = HeaderValue::from_static("application/json");
    answer.headers_mut().insert(CONTENT_TYPE, json);
    answer
}
