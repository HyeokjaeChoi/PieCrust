//! The browser that shows pages: what the agent asks of it, and the listeners that its pages get
//! out by.
//!
//! `POST /browser` with the session token brings a [`PageRequest`]. Nothing is opened here: the
//! owner runs the browser and [`tells`](Requester::tell) what became of it.
//!
//! [`Pages`] is a listener of its own, with a password of its own, that the sandbox does not
//! reach. A page of the [`Project`](Way::Project) gets as far as code in the sandbox does, but it
//! **asks nobody**: a host that is neither in the policy nor approved in this session is refused.
//! A page of the [`Web`](Way::Web) gets to every host with a public address, and to nothing in
//! the sandbox. Neither gets to the real loopback, also not on the policy's `loopback_ports`.
//!
//! The first message of a TLS connection is not read here, as it is for the sandbox. It is
//! Chrome that names the host in it, not the page, and Chrome hides the name with what looks like
//! an Encrypted ClientHello.

use std::fmt;
use std::io;
use std::sync::{Arc, Mutex};

use http_body_util::{Either, Full};
use hyper::body::{Bytes, Incoming};
use hyper::header::{CONTENT_TYPE, HeaderValue, PROXY_AUTHORIZATION};
use hyper::{Method, Request, Response, StatusCode};
use piecrust_policy::browser::{self, SIZE_LIMIT, answer};
use piecrust_policy::domain::Host;
use secrecy::{ExposeSecret, SecretString};
use tokio::sync::{Semaphore, mpsc, watch};
use tokio::task::JoinSet;

use crate::host_command::{Requester, body, last_word};
use crate::{
    Answer, Connection, Door, Next, Shared, accept, base64, busy, random, refusal, same, serve,
    sole, tunnel,
};

/// The one request target.
pub(crate) const TARGET: &str = "/browser";
/// Whom the pages come from, for the proxy authentication.
const USER: &str = "page";
const NOBODY: &str = "There is no browser in this session.";
const LOST: &str = "The browser gave no answer.";

/// Something that the agent asks of its browser. Dropping it answers that the browser is gone.
#[derive(Debug)]
#[must_use]
pub struct PageRequest {
    request: browser::Request,
    requester: Requester,
}

impl PageRequest {
    pub fn request(&self) -> &browser::Request {
        &self.request
    }

    /// Returns when whoever asked has left.
    pub async fn gone(&self) {
        self.requester.gone().await;
    }

    /// Answers in words for the model. `picture` is a JPEG in base64.
    pub fn tell(self, failed: bool, text: &str, picture: Option<&str>) {
        self.requester.say(answer(failed, text, picture));
    }
}

pub(crate) async fn ask(
    shared: &Arc<Shared>,
    request: Request<Incoming>,
) -> Result<Answer, Answer> {
    let body = body(shared, request, SIZE_LIMIT).await?;
    // Without a body it was longer than the limit, or cut off, and then nobody hears it.
    let read = body.map_or(Err(browser::Refusal::TooLong), |body| {
        browser::Request::parse(&body)
    });
    let (tell, told) = mpsc::channel(1);
    let requester = Requester(tell);
    match read {
        Ok(request) => {
            let asked = PageRequest { request, requester };
            if let Err(mpsc::error::SendError(asked)) = shared.browser.send(asked).await {
                asked.tell(true, NOBODY, None);
            }
        }
        Err(refused) => requester.say(answer(true, &format!("Not done: {refused}."), None)),
    }
    Ok(last_word(shared, told, || answer(true, LOST, None)))
}

/// What the pages behind a listener reach.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// The servers in the sandbox, and the hosts that the policy opens.
    #[default]
    Project,
    /// Every host outside with a public address. Only pages that the user opened may have it, and
    /// nothing of the agent's: it has no limit that would keep the project's data here.
    Web,
}

/// The way out of the pages. Dropping it closes the listener and every connection.
pub struct Pages {
    shared: Arc<Shared>,
    port: u16,
    pass: Arc<Pass>,
    _accepting: JoinSet<()>,
}

impl fmt::Debug for Pages {
    /// What it shares with the proxy holds the secrets of the session.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let port = &self.port;
        f.debug_struct("Pages")
            .field("port", port)
            .finish_non_exhaustive()
    }
}

/// What a connection has to show, and how the browser's owner sees that it came here.
pub(crate) struct Pass {
    way: Way,
    password: SecretString,
    authorization: SecretString,
    /// The path of a page that this listener answers itself, and what the page says.
    probe: String,
    word: String,
    pub(crate) places: Arc<Semaphore>,
}

impl Pages {
    pub(crate) fn listen(
        shared: Arc<Shared>,
        stalled: watch::Sender<bool>,
        way: Way,
        taken: impl Fn(u16) -> io::Result<bool>,
    ) -> io::Result<Self> {
        let (listeners, port) = serve::listen_apart(&shared, taken)?;
        let password = random::<32>()?;
        let pass = Arc::new(Pass {
            way,
            authorization: format!("Basic {}", base64(format!("{USER}:{password}").as_bytes()))
                .into(),
            password: password.into(),
            probe: random::<16>()?,
            word: random::<16>()?,
            places: Arc::new(Semaphore::new(shared.limits.pages)),
        });
        let mut accepting = JoinSet::new();
        let door = Door::Pages(Arc::clone(&pass));
        accepting.spawn(accept(listeners, stalled, Arc::clone(&shared), door));
        Ok(Self {
            shared,
            port,
            pass,
            _accepting: accepting,
        })
    }

    /// The proxy of the browser. It answers nobody without [`credentials`](Self::credentials).
    pub fn address(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// The name and the password that the browser gives to [`address`](Self::address).
    pub fn credentials(&self) -> (&'static str, &SecretString) {
        (USER, &self.pass.password)
    }

    /// An address, and the text of the page that a browser shows there if it keeps to its proxy
    /// for loopback too. The address is that of the session's own listener, which refuses it: a
    /// browser that goes around this one shows something else.
    pub fn probe(&self) -> (String, &str) {
        let (port, pass) = (self.shared.port, &self.pass);
        (
            format!("http://localhost:{port}/{}", pass.probe),
            &pass.word,
        )
    }

    /// Asks the user about a host, as a connection from the sandbox to it does, and waits for as
    /// long as they take. After `Ok` the policy has to be asked again.
    pub async fn ask(&self, host: Host) -> Result<(), &'static str> {
        tunnel::ask(&self.shared, host).await
    }
}

/// A request of a page, or of the browser itself.
pub(crate) async fn from_page(
    shared: &Arc<Shared>,
    connection: &Mutex<Connection>,
    request: Request<Incoming>,
    pass: &Pass,
) -> Result<Answer, Answer> {
    let given = sole(request.headers(), PROXY_AUTHORIZATION.as_str());
    let expected = pass.authorization.expose_secret().as_bytes();
    if !given.is_some_and(|given| same(given, expected)) {
        let message = "PieCrust shows pages to its own browser only";
        return Err(refusal(StatusCode::PROXY_AUTHENTICATION_REQUIRED, message));
    }
    connection.lock().map_err(|_| busy())?.known = true;

    let probe = format!("http://localhost:{}/{}", shared.port, pass.probe);
    if request.method() == Method::GET && request.uri().to_string() == probe {
        let mut page = Response::new(Either::Left(Full::new(Bytes::from(pass.word.clone()))));
        let kind = HeaderValue::from_static("text/plain");
        page.headers_mut().insert(CONTENT_TYPE, kind);
        return Ok(page);
    }
    if pass.way == Way::Project
        && let Some(port) = serve::target(shared, &request)
    {
        let inside = shared.table.take(port).await;
        return serve::hand(connection, request, inside).await;
    }
    let authority = request.uri().authority().map(ToString::to_string);
    match authority {
        Some(authority) if request.method() == Method::CONNECT => {
            let opened = match pass.way {
                Way::Project => tunnel::decided(shared, &authority).await?,
                Way::Web => tunnel::anywhere(shared, &authority).await?,
            };
            connection.lock().map_err(|_| busy())?.next = Some(Next::Relay(opened));
            Ok(Response::new(Either::Left(Full::default())))
        }
        _ => {
            let message = match pass.way {
                Way::Project => {
                    "PieCrust refused this address: a page reaches servers in the sandbox \
                     and port 443 of the hosts that the sandbox reaches"
                }
                Way::Web => tunnel::NOT_OUTSIDE,
            };
            Err(refusal(StatusCode::FORBIDDEN, message))
        }
    }
}
