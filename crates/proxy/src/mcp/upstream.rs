//! The client of the real server. Every request is made of constants and of what the policy wrote,
//! goes to the one address in the configuration over a connection of its own, and is sent once.

use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt, Full};
use hyper::body::{Bytes, Incoming};
use hyper::header::{
    ACCEPT, ACCEPT_ENCODING, AUTHORIZATION, CONTENT_ENCODING, CONTENT_TYPE, HOST, HeaderMap,
    HeaderName, HeaderValue, USER_AGENT, WWW_AUTHENTICATE,
};
use hyper::{Method, Request};
use piecrust_policy::mcp::message::{self, Called, Events, Revision, refusal};
use piecrust_policy::mcp::oauth::{Challenge, challenge};
use piecrust_policy::mcp::{Permitted, Tools};
use secrecy::{ExposeSecret, SecretString};
use tokio::task::spawn_blocking;
use tokio::time::{Instant, timeout, timeout_at};

use super::oauth::{self, NoToken};
use super::{Server, Token, lock, not_sent};
use crate::{Shared, sole, tunnel};

const SESSION: HeaderName = HeaderName::from_static("mcp-session-id");
const REVISION: HeaderName = HeaderName::from_static("mcp-protocol-version");
const METHOD: HeaderName = HeaderName::from_static("mcp-method");
const TOOL: HeaderName = HeaderName::from_static("mcp-name");
/// Longest token, and longest ID of a session.
const MAX_VALUE: usize = 4 << 10;
/// Pages of tools, and bytes of everything that is read for them.
const MAX_PAGES: u64 = 10;
const MAX_LIST: usize = 256 << 10;
/// Bytes of an error that are read for its reason, and how long that may take.
const MAX_ERROR: usize = 64 << 10;
const ERROR_TIME: Duration = Duration::from_secs(10);

// For the user.
const UNREACHABLE: &str = "서버에 연결하지 못했습니다";
const MOVED: &str = "서버가 다른 주소를 가리켰고, 따라가지 않았습니다";
const REFUSED: &str = "서버가 token을 받지 않았습니다";
const UNREAD: &str = "서버의 답을 이해하지 못했습니다";
// For the model.
const NO_TOKEN: &str = "the server did not accept the token";
const UNKNOWN: &str = "Nobody knows whether the server has done it: its answer did not arrive or \
                       was not understood. Do not call the tool again before you have looked.";

/// How this session speaks to a server.
#[derive(Default)]
pub(super) enum Speech {
    /// Nothing was agreed on, or the server has forgotten the session. It starts with
    /// `initialize`.
    #[default]
    Unknown,
    Agreed(Revision, Option<HeaderValue>),
}

impl Speech {
    /// It may be somebody else now, and the old session is not theirs. The new revision has none,
    /// and only the one list of tools can find out that a server speaks it.
    pub(super) fn forget_session(&mut self) {
        if !matches!(self, Self::Agreed(Revision::New, _)) {
            *self = Self::Unknown;
        }
    }
}

/// How a call ended. The texts are for the user, and safe to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallEnd {
    Succeeded,
    /// The server says that it did not do it. These are its words, or its status.
    Failed(String),
    /// No byte of the call has left.
    NotSent(String),
    /// It was sent, and nobody can tell.
    Unknown,
}

/// What came of one request.
enum Heard<T> {
    /// No byte has left.
    NotSent,
    /// Something may have left, and no answer came that means anything.
    Unclear,
    /// Any status but 200, with the start of the body and what is said of a token.
    Status(u16, String, Challenge),
    Said(T, HeaderMap),
}

/// Why a server has nothing to offer.
enum Trouble {
    /// 401 or 403.
    Token,
    /// For the user.
    Other(String),
}

impl Trouble {
    fn of<T>(heard: &Heard<T>) -> Self {
        Self::Other(match heard {
            Heard::NotSent => UNREACHABLE.to_owned(),
            Heard::Status(401 | 403, ..) => return Self::Token,
            Heard::Status(300..=399, ..) => MOVED.to_owned(),
            Heard::Status(status, ..) => status_text(*status),
            Heard::Unclear | Heard::Said(..) => UNREAD.to_owned(),
        })
    }
}

fn status_text(status: u16) -> String {
    format!("서버가 상태 {status}로 답했습니다")
}

/// How the first request, in the new revision, ended.
enum First {
    Page(Option<String>),
    /// The server speaks the new revision, and has another problem.
    Refused(String),
    /// It speaks another one.
    Old,
}

/// What every request to one server has.
struct Line<'a> {
    shared: &'a Shared,
    server: &'a Server,
    authorization: Option<HeaderValue>,
}

impl Line<'_> {
    /// Sends one request, and hands each message of the answer to `read` until it finds what it
    /// looks for. `room` is how many bytes may still be read.
    async fn ask<T>(
        &self,
        message: &message::Request,
        speech: (Option<Revision>, Option<&HeaderValue>),
        room: &mut usize,
        deadline: Instant,
        mut read: impl FnMut(&str) -> Option<T>,
    ) -> Heard<T> {
        let Some(request) = self.request(message, speech) else {
            return Heard::NotSent;
        };
        let host = self.server.remote.address.host().to_string();
        let connected = tunnel::https::<Full<Bytes>>(self.shared, &host).await;
        let Ok((mut sender, _connection)) = connected else {
            return Heard::NotSent;
        };
        // From here on something may have left.
        let answered = timeout_at(deadline, sender.send_request(request)).await;
        let Ok(Ok(answer)) = answered else {
            return Heard::Unclear;
        };
        let (head, mut body) = answer.into_parts();
        if head.status != 200 {
            let status = head.status.as_u16();
            let said = head.headers.get_all(WWW_AUTHENTICATE).iter();
            let said = challenge(said.filter_map(|value| value.to_str().ok()));
            if let Some(account) = &self.server.account {
                account.refused(status, &said, self.authorization.as_ref());
                if self.authorization.is_some() {
                    self.server.known().token = account.token();
                }
            }
            let mut start = Vec::new();
            let reading = async {
                while let Ok(Some(piece)) = next(&mut body).await {
                    if start.len() + piece.len() > MAX_ERROR {
                        break;
                    }
                    start.extend_from_slice(&piece);
                }
            };
            let _in_time = timeout(ERROR_TIME, reading).await;
            let start = String::from_utf8(start).unwrap_or_default();
            return Heard::Status(status, start, said);
        }
        if let (Some(account), Some(sent)) = (&self.server.account, &self.authorization) {
            account.accepted(sent);
        }
        let kind = sole(&head.headers, CONTENT_TYPE.as_str()).unwrap_or_default();
        let kind = kind.split(|&byte| byte == b';').next().unwrap_or_default();
        let is = |wanted: &str| kind.trim_ascii().eq_ignore_ascii_case(wanted.as_bytes());
        let (whole, events) = (is("application/json"), is("text/event-stream"));
        if head.headers.contains_key(CONTENT_ENCODING) || !(whole || events) {
            return Heard::Unclear;
        }
        let mut stream = Events::default();
        let mut collected = Vec::new();
        let said = async {
            while let Some(piece) = next(&mut body).await.ok()? {
                *room = room.checked_sub(piece.len())?;
                if whole {
                    collected.extend_from_slice(&piece);
                    continue;
                }
                let messages = stream.read(&piece);
                // Whatever else the server says, it is not the answer.
                if let Some(said) = messages.iter().find_map(|message| read(message)) {
                    return Some(said);
                }
            }
            read(std::str::from_utf8(&collected).ok()?)
        };
        match timeout_at(deadline, said).await {
            Ok(Some(said)) => Heard::Said(said, head.headers),
            Ok(None) | Err(_) => Heard::Unclear,
        }
    }

    fn request(
        &self,
        message: &message::Request,
        (revision, session): (Option<Revision>, Option<&HeaderValue>),
    ) -> Option<Request<Full<Bytes>>> {
        let address = &self.server.remote.address;
        let fixed = HeaderValue::from_static;
        let mut request = Request::new(Full::new(Bytes::from(message.body().to_owned())));
        *request.method_mut() = Method::POST;
        *request.uri_mut() = address.path().parse().ok()?;
        let headers = request.headers_mut();
        let host = HeaderValue::from_str(&address.host().to_string()).ok()?;
        headers.insert(HOST, host);
        let agent = concat!("PieCrust/", env!("CARGO_PKG_VERSION"));
        headers.insert(USER_AGENT, fixed(agent));
        headers.insert(ACCEPT_ENCODING, fixed("identity"));
        headers.insert(ACCEPT, fixed("application/json, text/event-stream"));
        headers.insert(CONTENT_TYPE, fixed("application/json"));
        if let Some(authorization) = &self.authorization {
            headers.insert(AUTHORIZATION, authorization.clone());
        }
        if let Some(revision) = revision {
            headers.insert(REVISION, fixed(revision.header()));
        }
        if revision == Some(Revision::New) {
            headers.insert(METHOD, fixed(message.method()));
            if let Some(name) = message.name() {
                headers.insert(TOOL, HeaderValue::from_str(name).ok()?);
            }
        }
        if let Some(session) = session {
            headers.insert(SESSION, session.clone());
        }
        Some(request)
    }

    /// What was agreed on, after an `initialize` if nothing was. Nothing of a call has left by
    /// then.
    async fn agree(&self, deadline: Instant) -> Result<(Revision, Option<HeaderValue>), Trouble> {
        if let Speech::Agreed(revision, session) = &*lock(&self.server.speech) {
            return Ok((*revision, session.clone()));
        }
        let mut room = MAX_LIST;
        let first = message::initialize(1);
        let chosen = |message: &str| message::chosen(message, 1);
        let nothing = (None, None);
        let heard = self.ask(&first, nothing, &mut room, deadline, chosen).await;
        let (revision, headers) = match heard {
            Heard::Said(chosen, headers) => (chosen.map_err(Trouble::Other)?, headers),
            other => return Err(Trouble::of(&other)),
        };
        let mut session = None;
        if headers.contains_key(SESSION) {
            let id = sole(&headers, SESSION.as_str()).filter(|id| is_visible(id));
            let id = id.and_then(|id| HeaderValue::from_bytes(id).ok());
            let strange = || Trouble::Other("서버의 세션 ID를 쓸 수 없습니다".to_owned());
            let mut id = id.ok_or_else(strange)?;
            id.set_sensitive(true);
            session = Some(id);
        }
        // It has no answer. A server that minds says so with the next request.
        let done = message::initialized();
        let speech = (Some(revision), session.as_ref());
        let _heard: Heard<()> = self.ask(&done, speech, &mut room, deadline, |_| None).await;
        *lock(&self.server.speech) = Speech::Agreed(revision, session.clone());
        Ok((revision, session))
    }

    async fn list(&self) -> Result<Tools, Trouble> {
        let deadline = Instant::now() + self.shared.limits.mcp_list_time;
        let mut tools = Tools::default();
        let mut room = MAX_LIST;
        let first = Revision::New.list_tools(1, None);
        let read = |message: &str| {
            Some(match message::page(message, 1, &mut tools)? {
                Ok(next) => First::Page(next),
                Err(why) if message::speaks_new(message, 1) => First::Refused(why),
                Err(_) => First::Old,
            })
        };
        let speech = (Some(Revision::New), None);
        let mut next = match self.ask(&first, speech, &mut room, deadline, read).await {
            Heard::Said(First::Page(next), _) => {
                *lock(&self.server.speech) = Speech::Agreed(Revision::New, None);
                next
            }
            Heard::Said(First::Refused(why), _) => return Err(Trouble::Other(why)),
            Heard::Status(400, body, _) if message::speaks_new(&body, 1) => {
                let why = message::called(&body, 1).and_then(|answer| answer.failed);
                return Err(Trouble::Other(why.unwrap_or_default()));
            }
            heard @ (Heard::NotSent | Heard::Status(300..=399 | 401 | 403, ..)) => {
                return Err(Trouble::of(&heard));
            }
            Heard::Said(First::Old, _) | Heard::Status(..) | Heard::Unclear => {
                self.page(1, None, &mut tools, &mut room, deadline).await?
            }
        };
        for id in 2..=MAX_PAGES {
            let Some(cursor) = next else { break };
            let cursor = Some(cursor.as_str());
            next = self
                .page(id, cursor, &mut tools, &mut room, deadline)
                .await?;
        }
        Ok(tools)
    }

    async fn page(
        &self,
        id: u64,
        cursor: Option<&str>,
        tools: &mut Tools,
        room: &mut usize,
        deadline: Instant,
    ) -> Result<Option<String>, Trouble> {
        let (revision, session) = self.agree(deadline).await?;
        let request = revision.list_tools(id, cursor);
        let speech = (Some(revision), session.as_ref());
        let read = |message: &str| message::page(message, id, tools);
        match self.ask(&request, speech, room, deadline, read).await {
            Heard::Said(page, _) => page.map_err(Trouble::Other),
            other => Err(Trouble::of(&other)),
        }
    }
}

/// `None` at the announced end. An error is an end that nobody announced.
async fn next(body: &mut Incoming) -> Result<Option<Bytes>, hyper::Error> {
    while let Some(frame) = body.frame().await {
        if let Ok(data) = frame?.into_data() {
            return Ok(Some(data));
        }
    }
    Ok(None)
}

fn is_visible(value: &[u8]) -> bool {
    (1..=MAX_VALUE).contains(&value.len()) && value.iter().all(u8::is_ascii_graphic)
}

/// The value of the header, if the server gets a token. What is known of the token now is with the
/// server.
async fn authorization(
    shared: &Arc<Shared>,
    server: &Arc<Server>,
) -> Result<Option<HeaderValue>, NoToken> {
    if server.account.is_some() {
        return oauth::authorization(shared, server).await;
    }
    if let Some(authorization) = server.authorization.get() {
        return Ok(authorization.clone());
    }
    let none = |token: Token, user: &str, model| NoToken {
        token,
        user: user.to_owned(),
        model,
    };
    if !server.remote.token {
        return Ok(None);
    }
    let (ask, address) = (shared.mcp_token.clone(), server.remote.address.clone());
    let token = match spawn_blocking(move || ask(&address)).await {
        Ok(Ok(Some(token))) => token,
        Ok(Ok(None)) => {
            let model = "the user has stored no token for this server";
            return Err(none(Token::Missing, "이 서버의 token이 없습니다", model));
        }
        Ok(Err(_)) | Err(_) => {
            let model = "the token for this server could not be read";
            let user = "이 서버의 token을 읽지 못했습니다";
            return Err(none(Token::NotRead, user, model));
        }
    };
    let bearer: SecretString = format!("Bearer {}", token.expose_secret()).into();
    let value = HeaderValue::from_str(bearer.expose_secret()).ok();
    let visible = is_visible(token.expose_secret().as_bytes());
    let unfit = || {
        let user = "저장된 token에 쓸 수 없는 글자가 있거나 너무 깁니다";
        none(
            Token::Stored,
            user,
            "the token for this server cannot be used",
        )
    };
    let mut value = value.filter(|_| visible).ok_or_else(unfit)?;
    value.set_sensitive(true);
    server.known().token = Token::Stored;
    // Kept for the calls, so that nobody asks for the token again.
    let _only_time = server.authorization.set(Some(value.clone()));
    Ok(Some(value))
}

/// Asks for the tools without a token, only to hear what the server says of one. It does nothing
/// at the server. An error is for the user.
pub(super) async fn probe(shared: &Shared, server: &Server) -> Result<Challenge, String> {
    let line = Line {
        shared,
        server,
        authorization: None,
    };
    let request = Revision::New.list_tools(1, None);
    let speech = (Some(Revision::New), None);
    let (mut room, deadline) = (MAX_LIST, Instant::now() + shared.limits.sign_in_request);
    let heard = line.ask(&request, speech, &mut room, deadline, |_| Some(()));
    match heard.await {
        Heard::NotSent => Err(UNREACHABLE.to_owned()),
        Heard::Status(300..=399, ..) => Err(MOVED.to_owned()),
        Heard::Status(.., said) => Ok(said),
        // Where to sign in may be known all the same.
        Heard::Said(..) | Heard::Unclear => Ok(Challenge::default()),
    }
}

/// Asks the server for its tools, and finds out on the way how to speak to it. An error is for the
/// model; the user sees the reason in the panel.
pub(super) async fn list(shared: &Arc<Shared>, server: &Arc<Server>) -> Result<Tools, String> {
    // To ask for the list does nothing at the server, so it is asked for once more with a new
    // token if the first was refused.
    let mut again = server.account.is_some();
    loop {
        let authorization = match authorization(shared, server).await {
            Ok(authorization) => authorization,
            Err(none) => {
                server.known().token = none.token;
                server.failed(&none.user);
                return Err(none.model.to_owned());
            }
        };
        let line = Line {
            shared,
            server,
            authorization,
        };
        match line.list().await {
            Ok(tools) => {
                server.works();
                return Ok(tools);
            }
            Err(Trouble::Token) if again => again = false,
            Err(Trouble::Token) => {
                server.refused_token();
                return Err(NO_TOKEN.to_owned());
            }
            Err(Trouble::Other(why)) => {
                server.failed(&why);
                return Err("the server did not list its tools".to_owned());
            }
        }
    }
}

/// Sends a call. The text is the result for the sandbox.
pub(super) async fn call(
    shared: &Arc<Shared>,
    server: &Arc<Server>,
    permitted: &impl Permitted,
) -> (CallEnd, String) {
    let nothing = |user: &str, model: &str| (CallEnd::NotSent(user.to_owned()), not_sent(model));
    let failed = |user: &str, model: &str| {
        let model = refusal(&format!("The server did not do it: {model}."));
        (CallEnd::Failed(user.to_owned()), model)
    };
    let unreachable = "the server could not be reached";
    // Whatever has to be done for a token is done before the call goes out. After a 401 the next
    // call gets a new one, and this one is over.
    let authorization = match authorization(shared, server).await {
        Ok(authorization) => authorization,
        Err(none) => {
            server.known().token = none.token;
            server.failed(&none.user);
            return nothing(&none.user, none.model);
        }
    };
    let line = Line {
        shared,
        server,
        authorization,
    };
    let agreed = line.agree(Instant::now() + shared.limits.mcp_list_time);
    let (revision, session) = match agreed.await {
        Ok(agreed) => agreed,
        Err(Trouble::Token) => {
            server.refused_token();
            return nothing(REFUSED, NO_TOKEN);
        }
        Err(Trouble::Other(why)) => {
            server.failed(&why);
            return nothing(&why, unreachable);
        }
    };
    let request = revision.call(2, permitted);
    let speech = (Some(revision), session.as_ref());
    let mut room = shared.limits.mcp_answer;
    let deadline = Instant::now() + shared.limits.mcp_call_time;
    let read = |message: &str| message::called(message, 2);
    match line.ask(&request, speech, &mut room, deadline, read).await {
        Heard::NotSent => {
            server.failed(UNREACHABLE);
            nothing(UNREACHABLE, unreachable)
        }
        Heard::Said(Called { failed, result }, _) => {
            server.works();
            (failed.map_or(CallEnd::Succeeded, CallEnd::Failed), result)
        }
        // What it did can be told at the address that it names, which is not followed.
        Heard::Status(300..=399, ..) => {
            server.failed(MOVED);
            (CallEnd::Unknown, refusal(UNKNOWN))
        }
        Heard::Status(401, ..) => {
            server.refused_token();
            failed(REFUSED, NO_TOKEN)
        }
        // 408 can come from something in front of the server, which waited for it in vain.
        Heard::Status(status @ 400..=499, body, _) if status != 408 => {
            // The session is over. This call was not carried out, and is not sent again.
            if status == 404 && revision != Revision::New {
                *lock(&server.speech) = Speech::Unknown;
            }
            let answer = message::called(&body, 2);
            let words = answer.and_then(|answer| answer.failed);
            let why = words.unwrap_or_else(|| status_text(status));
            server.failed(&why);
            failed(&why, &format!("it answered with status {status}"))
        }
        // Whatever is not listed above. The server may have done it.
        Heard::Status(..) | Heard::Unclear => {
            server.failed("호출의 결과를 알 수 없습니다");
            (CallEnd::Unknown, refusal(UNKNOWN))
        }
    }
}
