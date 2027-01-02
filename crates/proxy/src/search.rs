//! `POST /search`: the sandbox asks for one web search.
//!
//! `piecrust_policy::search` decides, and writes the request that goes to the LLM API with the real
//! key. The switch and the list of the searches are the owner's ([`Search`]): no request can reach
//! them. The answer has the form of the one to a host command.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{fmt, io};

use http_body_util::{BodyExt, Either, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::header::{CONTENT_TYPE, HeaderValue};
use hyper::{Method, Request, Response, StatusCode};
use piecrust_policy::host_command::answer;
use piecrust_policy::search::{self, By, Query, Refusal, Searched, Searches};
use tokio::task::spawn_blocking;
use tokio::time::timeout;

use crate::{Answer, Makers, Shared, llm, refusal};

/// The one request target.
pub(crate) const TARGET: &str = "/search";
const LOST: &str = "The search may have been sent, and its answer did not come.";

/// Writes down every search of the session. It may block, and is called on threads for that.
pub type KeepSearches = Arc<dyn Fn(&[Searched]) -> io::Result<()> + Send + Sync>;

/// The web searches of a session, for whoever runs it. Every clone is the same one.
#[derive(Clone)]
pub struct Search(Arc<Inner>);

struct Inner {
    now: Mutex<Searches>,
    /// Held while the list is written, so that no older one replaces a newer one.
    writing: Mutex<()>,
    keep: KeepSearches,
    keys: Makers,
}

impl fmt::Debug for Search {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Search").field(&*self.now()).finish()
    }
}

impl Search {
    /// Goes on with the list that was kept, `None` if it cannot be read. The search is off.
    pub fn new(listed: Option<Vec<Searched>>, keep: KeepSearches) -> Self {
        Self(Arc::new(Inner {
            now: Mutex::new(Searches::new(listed)),
            writing: Mutex::new(()),
            keep,
            keys: Makers::default(),
        }))
    }

    /// The keys for the searches. They open those makers to nothing else: the conversation goes only
    /// where [`Makers`] of the [`Config`](crate::Config) lets it.
    pub fn keys(&self) -> &Makers {
        &self.0.keys
    }

    /// Only the user does this, and has read who gets the words. `None` turns it off, and one that
    /// has left already is answered.
    pub fn switch(&self, by: Option<&'static By>) {
        self.now().switch(by);
    }

    /// Who searches, while the search is on.
    pub fn on(&self) -> Option<&'static By> {
        self.now().on()
    }

    /// The list cannot be read, so nothing is searched for.
    pub fn is_lost(&self) -> bool {
        self.now().is_lost()
    }

    /// Every search, the oldest one first.
    pub fn listed(&self) -> Vec<Searched> {
        self.now().listed().to_vec()
    }

    fn now(&self) -> MutexGuard<'_, Searches> {
        self.0.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begin(&self) -> Result<(&'static By, Turn), Refusal> {
        let by = self.now().begin(clock())?;
        Ok((by, Turn(self.clone())))
    }

    /// False if it failed. It blocks.
    fn save(&self) -> bool {
        let writing = self.0.writing.lock();
        let _writing = writing.unwrap_or_else(PoisonError::into_inner);
        let listed = self.listed();
        (self.0.keep)(&listed).is_ok()
    }

    async fn saved(&self) -> bool {
        let search = self.clone();
        spawn_blocking(move || search.save()).await.unwrap_or(false)
    }
}

/// The one search that runs. While this lives, no other one can begin.
struct Turn(Search);

impl Drop for Turn {
    fn drop(&mut self) {
        self.0.now().end();
    }
}

fn clock() -> Duration {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.unwrap_or_default()
}

pub(crate) async fn ask(shared: &Shared, request: Request<Incoming>) -> Result<Answer, Answer> {
    if request.method() != Method::POST {
        let message = "PieCrust refused this request: a search comes as POST";
        return Err(refusal(StatusCode::METHOD_NOT_ALLOWED, message));
    }
    // One byte more, so that the policy sees that it is too long.
    let body = Limited::new(request.into_body(), search::MAX_BODY + 1).collect();
    let body = timeout(shared.limits.body_time, body).await;
    let body = body.map_err(|_| {
        let message = "PieCrust did not get the whole request in time";
        refusal(StatusCode::REQUEST_TIMEOUT, message)
    })?;
    let query = match body {
        Ok(body) => Query::parse(&body.to_bytes()),
        // Longer than the limit, or cut off, and then nobody hears it.
        Err(_) => Err(Refusal::TooLong),
    };
    let found = match query {
        Ok(query) => run(shared, query).await,
        Err(refused) => Err(not_sent(refused)),
    };
    let (failed, text) = match &found {
        Ok(text) => (false, text),
        Err(text) => (true, text),
    };
    let body = Bytes::from(answer(failed, text));
    let mut answer = Response::new(Either::Left(Full::new(body)));
    let json = HeaderValue::from_static("application/json");
    answer.headers_mut().insert(CONTENT_TYPE, json);
    Ok(answer)
}

fn not_sent(why: impl std::fmt::Display) -> String {
    format!("Nothing was sent: {why}.")
}

/// The words are with the LLM API then, and it may cost something.
fn no_result(why: impl std::fmt::Display) -> String {
    format!("The search was sent and has no result: {why}.")
}

/// What the agent hears. Nothing leaves before the search is on, counted, paid for and listed.
async fn run(shared: &Shared, query: Query) -> Result<String, String> {
    let list = &shared.search;
    let (by, _turn) = list.begin().map_err(not_sent)?;
    let spending = shared.spending.clone();
    let held = spawn_blocking(move || spending.admit_search(by)).await;
    let held = held.map_err(|_| not_sent("PieCrust could not count its cost"))?;
    let mut open = held.map_err(not_sent)?;
    let request = llm::ready(
        shared,
        list.keys(),
        by.maker,
        by.maker.target,
        &[].into(),
        query.request(by),
    )
    .await;
    let request = request.map_err(|_| not_sent("PieCrust could not reach the LLM API"))?;

    list.now().list(&query, clock());
    let refused = match list.saved().await {
        false => Some(not_sent(
            "it could not be written into the list of the user",
        )),
        // The user may have turned it off meanwhile, and on again for another company.
        true => (list.on() != Some(by)).then(|| not_sent(Refusal::Off)),
    };
    if let Some(refused) = refused {
        list.now().withdraw();
        list.saved().await;
        return Err(refused);
    }

    list.now().send();
    let answering = async {
        let (head, body, _connection) = request.send(&mut open).await.map_err(|_| LOST)?;
        let status = head.status;
        list.now().answered(Vec::new());
        let body = Limited::new(body, shared.limits.search_answer).collect();
        let body = body.await.map_err(|_| LOST)?;
        Ok::<_, &str>((status, body.to_bytes()))
    };
    let answered = timeout(shared.limits.search_time, answering).await;
    let told = match answered.unwrap_or(Err(LOST)) {
        Ok((status, body)) if status.is_success() => {
            let found = search::read(by, &query, &body);
            open.costs(found.end);
            list.now().answered(found.instead);
            found.text.map_err(no_result)
        }
        Ok((status, _)) => Err(no_result(search::refused(by, status.as_u16()))),
        Err(lost) => Err(lost.to_owned()),
    };
    // There is nothing to refuse any more if this fails, and what the file says then is true too.
    list.saved().await;
    told
}
