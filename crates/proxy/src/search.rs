//! `POST /search`: the sandbox asks for one web search.
//!
//! `piecrust_policy::search` decides, and writes the request that goes to the LLM API with the real
//! key. The switch and the list of the searches are the owner's ([`Search`]): no request can reach
//! them. The answer has the form of the one to a host command.

use http_body_util::{BodyExt, Limited};
use hyper::Request;
use hyper::body::Incoming;
use piecrust_policy::host_command::answer;
use piecrust_policy::search::{self, Query, Refusal, Searched};
use tokio::time::timeout;

use crate::switched::{KeepList, Leaving, Switch, body, json, not_sent};
use crate::{Answer, Shared};

/// The one request target.
pub(crate) const TARGET: &str = "/search";
const LOST: &str = "The search may have been sent, and its answer did not come.";

/// Writes down every search of the session.
pub type KeepSearches = KeepList<Searched>;

/// The web searches of a session.
pub type Search = Switch<Searched>;

pub(crate) async fn ask(shared: &Shared, request: Request<Incoming>) -> Result<Answer, Answer> {
    let query = match body(shared, request, search::MAX_BODY).await? {
        Some(body) => Query::parse(&body),
        None => Err(Refusal::TooLong),
    };
    let found = match query {
        Ok(query) => run(shared, query).await,
        Err(refused) => Err(not_sent(refused)),
    };
    Ok(json(match &found {
        Ok(text) => answer(false, text),
        Err(text) => answer(true, text),
    }))
}

/// The words are with the LLM API then, and it may cost something.
fn no_result(why: impl std::fmt::Display) -> String {
    format!("The search was sent and has no result: {why}.")
}

/// What the agent hears.
async fn run(shared: &Shared, query: Query) -> Result<String, String> {
    let list = &shared.search;
    let Leaving {
        by,
        _turn,
        mut open,
        request,
    } = list.ready(shared, &query).await?;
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
