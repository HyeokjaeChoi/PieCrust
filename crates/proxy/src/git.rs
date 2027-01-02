//! The git route: `git fetch` goes to GitHub with the user's credential, and `git push` waits
//! for an approval first. `piecrust_policy::git` and `piecrust_policy::push` decide.
//!
//! Nothing of a client's request is copied: what goes to GitHub is made of constants, of what
//! the policy wrote and of the credential. A redirect is not followed, so the credential stays
//! with one host.
//!
//! Every refusal is one that git shows. It prints the text of a failed first request
//! (`remote: ...`), but loses the text of any later one: those get status 200 and the refusal
//! in git's own format.

mod body;
pub(crate) mod held;

use std::io;
use std::pin::Pin;
use std::sync::{Arc, PoisonError};
use std::task::{Context, Poll};

use http_body_util::channel::{Channel, Sender};
use http_body_util::{BodyExt, Either, Full};
use hyper::body::{Bytes, Frame, Incoming, SizeHint};
use hyper::header::{
    ACCEPT, ACCEPT_ENCODING, AUTHORIZATION, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, HOST,
    HeaderMap, HeaderValue, USER_AGENT,
};
use hyper::{Request, Response, StatusCode};
use piecrust_policy::git::{self, AnswerReader, Fetch, Forward, MAX_FETCH, PREFIX, Refusal};
use secrecy::{ExposeSecret, SecretString};
use tokio::sync::watch;
use tokio::task::{JoinSet, spawn_blocking};
use tokio::time::timeout;

pub use self::held::{Client, HeldPush};
use crate::{Answer, Shared, base64, sole, tunnel};
use body::{BROKEN, Body};

const LATE: &str = "the request did not come in time";
const UNREACHABLE: &str = "GitHub could not be reached";
const NOT_GIT: &str = "GitHub answered in a form that is not git's";

/// The addresses under which git knows a repository of GitHub, before `owner/name`.
const ADDRESSES: [&str; 3] = [
    "https://github.com/",
    "git@github.com:",
    "ssh://git@github.com/",
];

/// See [`Proxy::git_config`](crate::Proxy::git_config). The header goes with every request, so
/// git never has to ask for a password.
pub(crate) fn config(port: u16, authorization: &str) -> SecretString {
    let here = format!("http://127.0.0.1:{port}{PREFIX}");
    let mut text = format!("[url \"{here}\"]\n");
    for address in ADDRESSES {
        text.push_str(&format!("\tinsteadOf = {address}\n"));
    }
    text.push_str(&format!(
        "[http \"{here}\"]\n\textraHeader = Authorization: {authorization}\n"
    ));
    text.into()
}

/// An answer that goes on after its head. The work for it ends when the client leaves and this
/// is dropped.
pub(crate) struct Stream {
    body: Channel<Bytes, io::Error>,
    _work: JoinSet<()>,
}

impl hyper::body::Body for Stream {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, io::Error>>> {
        Pin::new(&mut self.body).poll_frame(cx)
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

type Writer = Sender<Bytes, io::Error>;

pub(crate) fn stream<Work>(kind: &str, work: impl FnOnce(Writer) -> Work) -> Answer
where
    Work: Future<Output = ()> + Send + 'static,
{
    let (writer, body) = Channel::new(1);
    let mut working = JoinSet::new();
    working.spawn(work(writer));
    answer(
        StatusCode::OK,
        kind,
        Either::Right(Either::Right(Stream {
            body,
            _work: working,
        })),
    )
}

fn answer<Content>(status: StatusCode, kind: &str, content: Content) -> Response<Content> {
    let mut answer = Response::new(content);
    *answer.status_mut() = status;
    // Every kind is a constant of this module.
    if let Ok(kind) = HeaderValue::from_str(kind) {
        answer.headers_mut().insert(CONTENT_TYPE, kind);
    }
    answer
}

fn whole(content: impl Into<Bytes>) -> Either<Full<Bytes>, Either<crate::llm::Relay, Stream>> {
    Either::Left(Full::new(content.into()))
}

/// A refusal of a first request. `reason` is this crate's or the policy's text.
pub(crate) fn text(status: StatusCode, reason: &str) -> Answer {
    let reason = format!("PieCrust: {reason}\n");
    answer(status, "text/plain; charset=utf-8", whole(reason))
}

/// The same for git LFS. Of another kind of answer it only says that access is denied.
fn large_files(refusal: &Refusal) -> Answer {
    // The policy's sentence has nothing in it that JSON would have to escape.
    let content = format!(r#"{{"message":"PieCrust: {refusal}"}}"#);
    let kind = "application/vnd.git-lfs+json";
    answer(StatusCode::FORBIDDEN, kind, whole(content))
}

/// An answer to git's request number two, good or bad.
fn result(service: &str, content: impl Into<Bytes>) -> Answer {
    let kind = format!("application/x-git-{service}-result");
    answer(StatusCode::OK, &kind, whole(content))
}

/// The user's token, or why there is none.
pub(crate) type Authorization = Result<SecretString, String>;

/// Why there is none, if the user has stored none.
pub(crate) const NO_TOKEN: &str = "this session has no token for GitHub";

/// Returns once the user's token is known. The first caller asks for it and everybody waits for
/// that one answer, whatever it is. If each asked, code in the sandbox could put the question of
/// the system before the user until they say yes.
pub(crate) async fn authorize(shared: &Shared) -> Result<(), String> {
    let asked = shared.git_authorization.get_or_init(|| {
        let (tell, told) = watch::channel(None);
        let ask = Arc::clone(&shared.git_token);
        // A client that leaves meanwhile does not take the answer along.
        spawn_blocking(move || {
            let token = ask().and_then(|token| token.ok_or_else(|| NO_TOKEN.to_owned()));
            tell.send_replace(Some(token));
        });
        told
    });
    let mut asked = asked.clone();
    match asked.wait_for(Option::is_some).await.as_deref() {
        Ok(Some(Ok(_))) => Ok(()),
        Ok(Some(Err(reason))) => Err(reason.clone()),
        Ok(None) | Err(_) => Err("the token for GitHub could not be read".to_owned()),
    }
}

pub(crate) async fn forward(
    shared: &Arc<Shared>,
    request: Request<Incoming>,
) -> Result<Answer, Answer> {
    let (head, body) = request.into_parts();
    let unread = |refusal: Refusal| match refusal {
        Refusal::LargeFiles => large_files(&refusal),
        _ => text(StatusCode::FORBIDDEN, &refusal.to_string()),
    };
    let target = head.uri.path_and_query().map_or("", |to| to.as_str());
    let protocol = head.headers.contains_key("git-protocol");
    // One that is not one readable header says nothing, and the policy drops it.
    let protocol = protocol.then(|| {
        let value = sole(&head.headers, "git-protocol").unwrap_or_default();
        std::str::from_utf8(value).unwrap_or_default()
    });
    let request = {
        // After a panic in another thread nothing is known, so nothing is listed.
        let policy = shared.policy.lock();
        let policy = policy.map_err(|_| unread(Refusal::Request))?;
        git::Request::read(head.method.as_str(), target, protocol, &policy).map_err(unread)?
    };
    let body = Body::new(&head.headers, body);
    let body = body.map_err(|problem| text(StatusCode::BAD_REQUEST, problem))?;
    let authorized = authorize(shared).await;
    authorized.map_err(|reason| text(StatusCode::FORBIDDEN, &reason))?;
    match request {
        git::Request::Refs(refs) => {
            let service = refs.path.rsplit_once("service=git-");
            let service = service.map_or("", |(_, service)| service);
            let kind = format!("application/x-git-{service}-advertisement");
            let sent = send(shared, refs, &kind).await;
            sent.map_err(|reason| text(StatusCode::BAD_GATEWAY, &reason))
        }
        git::Request::Fetch(fetch) => {
            let sent = self::fetch(shared, fetch, body).await;
            sent.map_err(|reason| result("upload-pack", Fetch::refuse(&reason)))
        }
        git::Request::Push(reader) => Ok(held::receive(shared, reader, body).await),
    }
}

/// The whole body is read before any of it goes on, so it has a small limit.
async fn fetch(shared: &Arc<Shared>, fetch: Fetch, mut body: Body) -> Result<Answer, String> {
    let read = async {
        let mut whole = Vec::new();
        while let Some(piece) = body.next().await? {
            if whole.len() + piece.len() > MAX_FETCH {
                return Err(Refusal::TooLong.to_string());
            }
            whole.extend_from_slice(&piece);
        }
        Ok(whole)
    };
    let whole = timeout(shared.limits.body_time, read).await;
    let whole = whole.map_err(|_| LATE)??;
    let checked = {
        let advertised = shared.advertised.lock().map_err(|_| BROKEN)?;
        fetch.check(whole, &advertised)
    };
    let forward = checked.map_err(|refusal| refusal.to_string())?;
    send(shared, forward, "application/x-git-upload-pack-result").await
}

/// Sends a request that only reads, and passes on the answer if it is one of this kind.
async fn send(shared: &Arc<Shared>, forward: Forward, kind: &str) -> Result<Answer, String> {
    let mut request = request(shared, &forward.path, Full::new(Bytes::from(forward.body)))?;
    if forward.method == "POST" {
        post(&mut request, "upload-pack")?;
    }
    if let Some(protocol) = forward.git_protocol {
        let protocol = HeaderValue::from_static(protocol);
        request.headers_mut().insert("git-protocol", protocol);
    }
    let connected = tunnel::https(shared, git::HOST).await;
    let (mut sender, connection) = connected.map_err(|_| UNREACHABLE)?;
    let idle = shared.limits.git_idle;
    let answered = timeout(idle, sender.send_request(request)).await;
    let (head, body) = answered
        .map_err(|_| UNREACHABLE)?
        .map_err(|_| UNREACHABLE)?
        .into_parts();
    let problem = match head.status.as_u16() {
        200 if is(&head.headers, kind) => {
            let shared = shared.clone();
            return Ok(stream(kind, move |writer| {
                pass(shared, body, forward.answer, connection, writer)
            }));
        }
        200 => NOT_GIT.to_owned(),
        301 | 302 | 303 | 307 | 308 => "GitHub says that this repository has moved".to_owned(),
        401 | 403 => {
            "GitHub did not accept the token of this session for this repository".to_owned()
        }
        404 => "GitHub shows no such repository to the token of this session".to_owned(),
        status => format!("GitHub answered with status {status}"),
    };
    Err(problem)
}

/// Whether an answer is of this kind, and not encoded.
fn is(headers: &HeaderMap, kind: &str) -> bool {
    sole(headers, CONTENT_TYPE.as_str()) == Some(kind.as_bytes())
        && !headers.contains_key(CONTENT_ENCODING)
}

/// The header made of the token, which nothing shows. `None` before [`authorize`].
pub(crate) fn header(
    shared: &Shared,
    form: impl FnOnce(&str) -> SecretString,
) -> Option<HeaderValue> {
    let known = shared.git_authorization.get()?.borrow();
    let token = known.as_ref()?.as_ref().ok()?;
    let mut value = HeaderValue::from_str(form(token.expose_secret()).expose_secret()).ok()?;
    value.set_sensitive(true);
    Some(value)
}

/// git's form of it. GitHub takes a token of any kind as the password of any user.
fn basic(token: &str) -> SecretString {
    let pair = SecretString::from(format!("x-access-token:{token}"));
    format!("Basic {}", base64(pair.expose_secret().as_bytes())).into()
}

/// A `GET` with what every request to GitHub has.
fn request<Content>(
    shared: &Shared,
    path: &str,
    content: Content,
) -> Result<Request<Content>, &'static str> {
    let authorization = header(shared, basic).ok_or(UNREACHABLE)?;
    let mut request = Request::new(content);
    *request.uri_mut() = path.parse().map_err(|_| UNREACHABLE)?;
    let headers = request.headers_mut();
    headers.insert(HOST, HeaderValue::from_static(git::HOST));
    headers.insert(USER_AGENT, HeaderValue::from_static("git/piecrust"));
    headers.insert(ACCEPT_ENCODING, HeaderValue::from_static("identity"));
    headers.insert(AUTHORIZATION, authorization);
    headers.insert(ACCEPT, HeaderValue::from_static("*/*"));
    Ok(request)
}

/// Makes a `POST` to this service of it.
fn post<Content: hyper::body::Body>(
    request: &mut Request<Content>,
    service: &str,
) -> Result<(), &'static str> {
    let value = |end: &str| {
        let kind = format!("application/x-git-{service}-{end}");
        HeaderValue::from_str(&kind).map_err(|_| UNREACHABLE)
    };
    let (accept, content) = (value("result")?, value("request")?);
    *request.method_mut() = hyper::Method::POST;
    let length = request.body().size_hint().exact();
    let headers = request.headers_mut();
    headers.insert(ACCEPT, accept);
    headers.insert(CONTENT_TYPE, content);
    if let Some(length) = length {
        headers.insert(CONTENT_LENGTH, HeaderValue::from(length));
    }
    Ok(())
}

/// Passes on GitHub's answer as it arrives, and remembers what it lists. A client that stops
/// reading keeps its place, which costs nobody but the next git in the sandbox.
async fn pass(
    shared: Arc<Shared>,
    mut from: Incoming,
    mut reader: AnswerReader,
    _connection: JoinSet<()>,
    mut to: Writer,
) {
    let idle = shared.limits.git_idle;
    let cut = || io::Error::from(io::ErrorKind::UnexpectedEof);
    loop {
        let data = match timeout(idle, from.frame()).await {
            Ok(None) => return,
            Ok(Some(Ok(frame))) => frame.into_data().unwrap_or_default(),
            // Without the last chunk of its body, the client knows that something is missing.
            Ok(Some(Err(_))) | Err(_) => return to.abort(cut()),
        };
        let passed = {
            // What was listed before a panic was listed.
            let advertised = shared.advertised.lock();
            let mut advertised = advertised.unwrap_or_else(PoisonError::into_inner);
            reader.read(&data, &mut advertised)
        };
        let (passed, ends) = match passed {
            Ok(passed) => (passed, false),
            Err(refusal) => (Fetch::refuse(&refusal.to_string()), true),
        };
        if passed.is_empty() {
            continue;
        }
        if to.send_data(passed.into()).await.is_err() || ends {
            return;
        }
    }
}
