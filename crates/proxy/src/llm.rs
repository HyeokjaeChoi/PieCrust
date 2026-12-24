//! The LLM route: one checked request to the LLM API, sent with the real key.

use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};

use http_body_util::{BodyExt, Either, Full, Limited};
use hyper::body::{Body, Bytes, Frame, Incoming, SizeHint};
use hyper::header::{
    ACCEPT, ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, HOST, HeaderValue,
    TRANSFER_ENCODING, USER_AGENT,
};
use hyper::{Request, Response, StatusCode};
use piecrust_policy::llm::{self, Refusal, Upstream};
use secrecy::ExposeSecret;
use tokio::task::JoinSet;
use tokio::time::timeout;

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
/// says which one pi has chosen, and it can ask any. The API may answer with one of the request's
/// `fallbacks` instead, and that is not in here.
#[derive(Debug, Clone, Default)]
pub struct Models(Arc<Mutex<Vec<String>>>);

impl Models {
    pub fn seen(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn ask(&self, model: String) {
        let mut seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        seen.retain(|other| *other != model);
        seen.insert(0, model);
        seen.truncate(MODELS);
    }
}

/// The body of the API's answer, passed on as it arrives. The connection to the API lives
/// in here, so it closes when the client has gone and this is dropped.
pub(crate) struct Relay {
    body: Incoming,
    _connection: JoinSet<()>,
}

impl Body for Relay {
    type Data = Bytes;
    type Error = hyper::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, hyper::Error>>> {
        Pin::new(&mut self.body).poll_frame(cx)
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

/// Reads the request within the limits, has the policy decide it, and sends what the
/// policy wrote.
pub(crate) async fn forward(shared: &Shared, request: Request<Incoming>) -> Result<Answer, Answer> {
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
    let target = head
        .uri
        .path_and_query()
        .map_or("", |target| target.as_str());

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
    let decision = llm::check(&llm::Request {
        method: head.method.as_str(),
        target,
        headers: &headers,
        body: &body,
    });
    drop(body);
    let upstream = decision.map_err(|refused| match refused {
        Refusal::Method | Refusal::Target => not_found(),
        Refusal::TooLarge => too_large(),
        other => refusal(
            StatusCode::BAD_REQUEST,
            &format!("PieCrust refused this request: {other}"),
        ),
    })?;
    send(shared, upstream).await
}

/// A new request, made of constants, the checked body and the key. Nothing of the
/// client's request is copied into it.
async fn send(shared: &Shared, upstream: Upstream) -> Result<Answer, Answer> {
    // What went wrong stays here: the sandbox learns nothing about this machine's network.
    let unreachable = || {
        refusal(
            StatusCode::BAD_GATEWAY,
            "PieCrust could not reach the LLM API",
        )
    };
    let connected = tunnel::https(shared, llm::HOST).await;
    let (mut sender, driver) = connected.map_err(|refused| refused.unwrap_or_else(unreachable))?;

    let mut key = HeaderValue::from_str(shared.key.expose_secret()).map_err(|_| unreachable())?;
    key.set_sensitive(true);
    let betas: Vec<&str> = upstream.betas.into_iter().collect();
    let mut request = Request::new(Full::new(Bytes::from(upstream.body)));
    *request.method_mut() = hyper::Method::POST;
    *request.uri_mut() = hyper::Uri::from_static(llm::TARGET);
    let headers = request.headers_mut();
    headers.insert(HOST, HeaderValue::from_static(llm::HOST));
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
    // What comes back is passed on as it is, so it must not be compressed.
    headers.insert(ACCEPT_ENCODING, HeaderValue::from_static("identity"));
    headers.insert(USER_AGENT, HeaderValue::from_static("piecrust"));
    headers.insert("anthropic-version", HeaderValue::from_static(llm::VERSION));
    if !betas.is_empty() {
        let betas = HeaderValue::from_str(&betas.join(",")).map_err(|_| unreachable())?;
        headers.insert("anthropic-beta", betas);
    }
    headers.insert("x-api-key", key);

    shared.models.ask(upstream.model);
    let (head, body) = sender
        .send_request(request)
        .await
        .map_err(|_| unreachable())?
        .into_parts();
    // A redirect is not followed and not passed on: the key and the body stay with one host.
    let encoded = head
        .headers
        .get(CONTENT_ENCODING)
        .is_some_and(|encoding| encoding != "identity");
    if head.status.is_informational() || head.status.is_redirection() || encoded {
        return Err(unreachable());
    }
    let mut answer = Response::new(Either::Right(Either::Left(Relay {
        body,
        _connection: driver,
    })));
    *answer.status_mut() = head.status;
    for name in PASSED_ON {
        for value in head.headers.get_all(name) {
            answer.headers_mut().append(name, value.clone());
        }
    }
    Ok(answer)
}
