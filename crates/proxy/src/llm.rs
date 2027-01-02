//! The LLM route: one checked request to the API of a maker, sent with its real key.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Body, Bytes, Incoming};
use hyper::client::conn::http1::SendRequest;
use hyper::header::{
    ACCEPT, ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, HOST, HeaderValue,
    TRANSFER_ENCODING, USER_AGENT,
};
use hyper::http::response::Parts;
use hyper::{Request, StatusCode, Uri};
use piecrust_policy::llm::{self, Refusal, Upstream};
use piecrust_policy::makers::{self, Maker, NOT_CHOSEN, Way};
use secrecy::{ExposeSecret, SecretString};
use tokio::task::{JoinSet, spawn_blocking};
use tokio::time::timeout;

use crate::git::{Writer, stream};
use crate::socket::Socket;
use crate::spending::Open;
use crate::{Answer, Shared, refusal, sole, tunnel};

/// Headers of the API's answer that pi reads. Nothing else of the answer's head is passed on.
const PASSED_ON: [&str; 5] = [
    "content-type",
    "retry-after",
    "retry-after-ms",
    "x-should-retry",
    "request-id",
];

/// How many models are remembered. pi offers sixteen.
const MODELS: usize = 32;

/// The models that requests were sent on for, each once, the last one first. Only code inside
/// says which one pi has chosen, and it can ask any.
#[derive(Debug, Clone, Default)]
pub struct Models(Arc<Mutex<Seen>>);

#[derive(Debug, Default)]
struct Seen {
    asked: Vec<String>,
    instead: BTreeSet<String>,
}

impl Models {
    pub fn seen(&self) -> Vec<String> {
        self.now().asked.clone()
    }

    /// Those that the requests let answer instead.
    pub fn instead(&self) -> Vec<String> {
        self.now().instead.iter().cloned().collect()
    }

    fn now(&self) -> MutexGuard<'_, Seen> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The names of `instead` are the policy's own, and few.
    fn ask<'a>(&self, model: String, instead: impl Iterator<Item = &'a str>) {
        let mut now = self.now();
        now.asked.retain(|other| *other != model);
        now.asked.insert(0, model);
        now.asked.truncate(MODELS);
        now.instead.extend(instead.map(str::to_owned));
    }
}

/// Before the name of a maker in the path of a request.
pub(crate) const PREFIX: &str = "/llm/";

/// The maker whose API a request asks for, and what it asks there.
pub(crate) fn asked(uri: &Uri) -> Option<(&'static Maker, &str)> {
    let target = uri.path_and_query()?.as_str().strip_prefix(PREFIX)?;
    let maker = makers::at(target)?;
    Some((maker, target.strip_prefix(maker.id)?))
}

/// The makers that the user has chosen a model of in this session, with their keys, and the one that
/// the conversation goes to now. Every clone is the same one.
///
/// Whoever runs the session opens one when the user chooses a model of it, and for nothing that the
/// sandbox says. Its key is not here before that. The key stays, so that the user can come back, and
/// nothing goes there meanwhile.
#[derive(Debug, Clone, Default)]
pub struct Makers(Arc<Mutex<Opened>>);

#[derive(Debug, Default)]
pub(crate) struct Opened {
    pub(crate) keys: BTreeMap<&'static str, SecretString>,
    chosen: Option<&'static str>,
}

impl Makers {
    /// An error if this cannot be a key: one with a line break in it would write a header of its
    /// own.
    pub fn open(&self, maker: &'static Maker, key: SecretString) -> io::Result<()> {
        if HeaderValue::from_str(key.expose_secret()).is_err() {
            let problem = "the LLM key is not a header value";
            return Err(io::Error::new(io::ErrorKind::InvalidInput, problem));
        }
        self.now().keys.insert(maker.id, key);
        Ok(())
    }

    pub fn is_open(&self, maker: &Maker) -> bool {
        self.now().keys.contains_key(maker.id)
    }

    /// From now on requests go to this one and to no other, and with `None` to none at all. Call it
    /// when the user has chosen, and not when the sandbox says that it has taken the choice.
    pub fn choose(&self, maker: Option<&'static Maker>) {
        self.now().chosen = maker.map(|maker| maker.id);
    }

    /// So that the user is not asked for the same key twice.
    pub fn key(&self, maker: &Maker) -> Option<SecretString> {
        self.now().keys.get(maker.id).cloned()
    }

    fn header(&self, maker: &Maker) -> Option<(&'static str, HeaderValue)> {
        let (name, before) = maker.key;
        let now = self.now();
        let key = now.keys.get(maker.id)?.expose_secret();
        let mut value = HeaderValue::from_str(&format!("{before}{key}")).ok()?;
        value.set_sensitive(true);
        Some((name, value))
    }

    pub(crate) fn now(&self) -> MutexGuard<'_, Opened> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// An error if the model that the user has chosen last is none of this maker. The user hears of it.
fn chosen(shared: &Shared, maker: &'static Maker) -> Result<(), Answer> {
    if shared.makers.now().chosen == Some(maker.id) {
        return Ok(());
    }
    shared.spending.closed(maker, shared.makers.is_open(maker));
    let message = format!(
        "{NOT_CHOSEN} {}, and only the user can change it",
        maker.name
    );
    Err(refusal(StatusCode::FORBIDDEN, &message))
}

/// Passes on the API's answer as it arrives. This always ends, and what is held for the request is
/// settled then: also when the API or the client is silent for too long. The connection to the API
/// lives in here, so it closes too when the client has gone and this is dropped.
pub(crate) async fn pass(
    silence: Duration,
    mut from: impl Body<Data = Bytes> + Unpin,
    connection: JoinSet<()>,
    mut to: Writer,
    mut open: Open,
) {
    let is_whole = loop {
        let data = match timeout(silence, from.frame()).await {
            Ok(None) => break true,
            Ok(Some(Ok(frame))) => frame.into_data().unwrap_or_default(),
            Ok(Some(Err(_))) | Err(_) => break false,
        };
        open.feed(&data);
        // The client may leave as soon as it has the last piece.
        if from.is_end_stream() {
            open.whole();
        }
        if !matches!(timeout(silence, to.send_data(data)).await, Ok(Ok(()))) {
            break false;
        }
    };
    if is_whole {
        open.whole();
    }
    drop((open, connection));
    if !is_whole {
        // The client sees an answer that was cut, not one that ended.
        to.abort(io::ErrorKind::UnexpectedEof.into());
    }
}

/// Reads the request within the limits, has the policy decide it, and sends what the
/// policy wrote.
pub(crate) async fn forward(
    shared: &Shared,
    client: &Socket,
    request: Request<Incoming>,
) -> Result<Answer, Answer> {
    let (head, body) = request.into_parts();
    let not_found = || {
        refusal(
            StatusCode::NOT_FOUND,
            &format!("PieCrust refused this request: {}", Refusal::Target),
        )
    };
    // A request line with a host in it is for a forwarding proxy, which this is not.
    if head.uri.scheme().is_some() || head.uri.authority().is_some() {
        return Err(not_found());
    }
    let (maker, target) = asked(&head.uri).ok_or_else(not_found)?;
    chosen(shared, maker)?;

    // One length, in digits. hyper has dropped a length that came with a transfer
    // encoding, so a request with both ends here too.
    let framing = || {
        let message = "PieCrust refused this request: the body needs one Content-Length and no Transfer-Encoding";
        refusal(StatusCode::BAD_REQUEST, message)
    };
    if head.headers.contains_key(TRANSFER_ENCODING) {
        return Err(framing());
    }
    let length = sole(&head.headers, CONTENT_LENGTH.as_str()).ok_or_else(framing)?;
    if length.is_empty() || !length.iter().all(u8::is_ascii_digit) {
        return Err(framing());
    }
    let length = std::str::from_utf8(length)
        .ok()
        .and_then(|digits| digits.parse::<usize>().ok());
    let too_large = || {
        refusal(
            StatusCode::PAYLOAD_TOO_LARGE,
            &format!("PieCrust refused this request: {}", Refusal::TooLarge),
        )
    };
    let length = length
        .filter(|length| *length <= llm::MAX_BODY)
        .ok_or_else(too_large)?;

    // The bodies of all requests in flight fit in a fixed amount of memory.
    let slow = || {
        refusal(
            StatusCode::REQUEST_TIMEOUT,
            "PieCrust did not get the whole request in time",
        )
    };
    let kib = u32::try_from(length / 1024 + 1).map_err(|_| too_large())?;
    let reading = async {
        let held = shared.bodies.acquire_many(kib).await.map_err(|_| slow())?;
        let body = Limited::new(body, llm::MAX_BODY)
            .collect()
            .await
            .map_err(|_| framing())?;
        Ok::<_, Answer>((held, body.to_bytes()))
    };
    let (_held, body) = timeout(shared.limits.body_time, reading)
        .await
        .map_err(|_| slow())??;

    let headers: Vec<(&str, &[u8])> = head
        .headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_bytes()))
        .collect();
    let answering = async {
        let mut place = shared.spending.place();
        let (aside, upstream, mut open) = loop {
            // Once more after each wait: the user may have chosen something else meanwhile.
            chosen(shared, maker)?;
            let decision = llm::check(
                maker,
                &llm::Request {
                    method: head.method.as_str(),
                    target,
                    headers: &headers,
                    body: &body,
                },
                &shared.spending.rules(),
            );
            let checked = decision.map_err(|refused| match refused {
                Refusal::Method | Refusal::Target => not_found(),
                Refusal::TooLarge => too_large(),
                other => refusal(
                    StatusCode::BAD_REQUEST,
                    &format!("PieCrust refused this request: {other}"),
                ),
            })?;
            let aside = checked.is_aside();
            let spending = shared.spending.clone();
            let admitting = spawn_blocking(move || (spending.admit(checked, &mut place), place));
            let lost = |_| {
                refusal(
                    StatusCode::BAD_GATEWAY,
                    "PieCrust could not count the request",
                )
            };
            let (admitted, kept) = admitting.await.map_err(lost)?;
            place = kept;
            let admitted = admitted.map_err(|why| {
                let message = format!("PieCrust refused this request: {why}");
                refusal(StatusCode::FORBIDDEN, &message)
            })?;
            if let Some((upstream, open)) = admitted {
                break (aside, upstream, open);
            }
            // Until then nothing is held for it. The client can leave, and then this is dropped.
            place.changed().await;
        };
        drop(body);
        if aside {
            open.mark_aside();
        }
        send(shared, maker, upstream, open).await
    };
    tokio::select! {
        answer = answering => answer,
        // What waits leaves its place, and what runs is cut.
        () = client.ends() => Err(refusal(
            StatusCode::BAD_REQUEST,
            "PieCrust refused this request: something came behind it",
        )),
    }
}

/// What went wrong stays here: the sandbox learns nothing about this machine's network.
fn unreachable() -> Answer {
    refusal(
        StatusCode::BAD_GATEWAY,
        "PieCrust could not reach the LLM API",
    )
}

/// A request to the LLM API and a connection for it. Nothing of it has left yet.
pub(crate) struct Ready {
    sender: SendRequest<Full<Bytes>>,
    request: Request<Full<Bytes>>,
    connection: JoinSet<()>,
    silence: Duration,
}

/// A new request to this maker, made of constants and what the user has written down, its key, and a
/// target and a body that the policy wrote.
/// Nothing of the client's request is copied into it.
pub(crate) async fn ready(
    shared: &Shared,
    keys: &Makers,
    maker: &'static Maker,
    target: &str,
    betas: &BTreeSet<&'static str>,
    body: Vec<u8>,
) -> Result<Ready, Answer> {
    let (name, key) = keys.header(maker).ok_or_else(unreachable)?;
    let connected = match maker.own.and_then(|own| own.local) {
        Some(address) => tunnel::local(shared, address).await,
        None => tunnel::https(shared, maker.host).await,
    };
    let (sender, connection) = connected.map_err(|refused| refused.unwrap_or_else(unreachable))?;

    let betas: Vec<&str> = betas.iter().copied().collect();
    let mut request = Request::new(Full::new(Bytes::from(body)));
    *request.method_mut() = hyper::Method::POST;
    *request.uri_mut() = target.parse().map_err(|_| unreachable())?;
    let headers = request.headers_mut();
    headers.insert(HOST, HeaderValue::from_static(maker.host));
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
    // What comes back is passed on as it is, so it must not be compressed.
    headers.insert(ACCEPT_ENCODING, HeaderValue::from_static("identity"));
    headers.insert(USER_AGENT, HeaderValue::from_static("piecrust"));
    if matches!(maker.way, Way::Messages { .. }) {
        headers.insert("anthropic-version", HeaderValue::from_static(llm::VERSION));
    }
    if !betas.is_empty() {
        let betas = HeaderValue::from_str(&betas.join(",")).map_err(|_| unreachable())?;
        headers.insert("anthropic-beta", betas);
    }
    if !maker.is_keyless() {
        headers.insert(name, key);
    }
    Ok(Ready {
        sender,
        request,
        connection,
        silence: shared.limits.api_silence,
    })
}

impl Ready {
    /// The head of the answer, and its body for as long as the connection is kept.
    pub(crate) async fn send(
        mut self,
        open: &mut Open,
    ) -> Result<(Parts, Incoming, JoinSet<()>), Answer> {
        open.sent();
        let answered = timeout(self.silence, self.sender.send_request(self.request)).await;
        let (head, body) = answered
            .map_err(|_| {
                refusal(
                    StatusCode::GATEWAY_TIMEOUT,
                    "The request timed out: the LLM API said nothing for too long",
                )
            })?
            .map_err(|_| unreachable())?
            .into_parts();
        if !head.status.is_success() {
            open.refused(head.status.as_u16());
        }
        // A redirect is not followed and not passed on: the key and the body stay with one host.
        let encoded = head
            .headers
            .get(CONTENT_ENCODING)
            .is_some_and(|encoding| encoding != "identity");
        if head.status.is_informational() || head.status.is_redirection() || encoded {
            return Err(unreachable());
        }
        Ok((head, body, self.connection))
    }
}

async fn send(
    shared: &Shared,
    maker: &'static Maker,
    upstream: Upstream,
    mut open: Open,
) -> Result<Answer, Answer> {
    let keys = &shared.makers;
    let Upstream {
        target,
        betas,
        model,
        body,
    } = upstream;
    let request = ready(shared, keys, maker, &target, &betas, body).await?;
    // The body and the connection take a while, and the user may have chosen another one since.
    chosen(shared, maker)?;
    shared.models.ask(model, open.instead());
    let (head, body, connection) = request.send(&mut open).await?;
    let silence = shared.limits.api_silence;
    let length = body.size_hint().exact();
    let mut answer = stream("", move |to| pass(silence, body, connection, to, open));
    answer.headers_mut().remove(CONTENT_TYPE);
    if let Some(length) = length {
        answer.headers_mut().insert(CONTENT_LENGTH, length.into());
    }
    *answer.status_mut() = head.status;
    for name in PASSED_ON {
        for value in head.headers.get_all(name) {
            answer.headers_mut().append(name, value.clone());
        }
    }
    Ok(answer)
}
