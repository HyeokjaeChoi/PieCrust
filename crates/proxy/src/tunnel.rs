//! The `CONNECT` route: a tunnel to port 443 of a host that the policy opens, for a TLS
//! connection that names the same host.

use std::error::Error;
use std::net::SocketAddr;
use std::sync::Arc;

use hyper::StatusCode;
use hyper::body::Body;
use hyper::client::conn::http1::{self, SendRequest};
use hyper_util::rt::TokioIo;
use piecrust_policy::browser::{self, Address, Place};
use piecrust_policy::domain::{Host, HostDenial};
use piecrust_policy::tls::{self, Refusal};
use piecrust_policy::tunnel::{Denial, is_public, target};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::{oneshot, watch};
use tokio::task::JoinSet;
use tokio::time::{Instant, timeout, timeout_at};
use tokio_rustls::rustls::pki_types::ServerName;

use crate::{Answer, Question, Shared, leave, refusal};

/// Whether the user has closed this host in their policy, for a request of this process itself.
pub(crate) fn is_denied(shared: &Shared, host: &Host) -> bool {
    let policy = shared.policy.lock();
    match policy.map(|policy| policy.check_host(host)) {
        Ok(Ok(()) | Err(HostDenial::NotListed | HostDenial::RefusedThisSession)) => false,
        // After a panic in another thread nothing is known.
        Ok(Err(HostDenial::DeniedByPolicy)) | Err(_) => true,
    }
}

/// A connection to port 443 of `host`: resolved here, every address checked, and the
/// connection made to an address that was checked, not to the name again.
pub(crate) async fn open(shared: &Shared, host: &str) -> Result<TcpStream, Answer> {
    let unreachable = || refusal(StatusCode::BAD_GATEWAY, "PieCrust could not reach the host");
    let connected = async {
        let absolute = format!("{}.", host.trim_end_matches('.'));
        let addresses = shared
            .outside
            .resolve(&absolute)
            .await
            .map_err(|_| unreachable())?;
        if addresses.is_empty() {
            return Err(unreachable());
        }
        // One address inside is enough to refuse: the next answer could hold only that one.
        if !addresses.iter().all(|address| is_public(*address)) {
            let message =
                "PieCrust refused this host: it resolves to an address that is not public";
            return Err(refusal(StatusCode::FORBIDDEN, message));
        }
        for address in addresses {
            if let Ok(stream) = shared.outside.dial(SocketAddr::new(address, 443)).await {
                return Ok(stream);
            }
        }
        Err(unreachable())
    };
    let in_time = timeout(shared.limits.dial_time, connected).await;
    in_time.unwrap_or_else(|_| {
        Err(refusal(
            StatusCode::GATEWAY_TIMEOUT,
            "PieCrust could not reach the host in time",
        ))
    })
}

/// HTTP/1.1 inside TLS with `host`, which has proved its name. The connection ends when the
/// set is dropped. An error holds an answer if there is more to say than that it failed.
pub(crate) async fn https<Content>(
    shared: &Shared,
    host: &str,
) -> Result<(SendRequest<Content>, JoinSet<()>), Option<Answer>>
where
    Content: Body<Data: Send, Error: Into<Box<dyn Error + Send + Sync>>> + Send + 'static,
{
    let stream = open(shared, host).await?;
    let name = ServerName::try_from(host.to_owned()).map_err(|_| None)?;
    let secured = timeout(shared.limits.dial_time, shared.tls.connect(name, stream)).await;
    speak(secured.map_err(|_| None)?.map_err(|_| None)?).await
}

/// HTTP/1.1 with a server on this machine that the user has written down. Nothing is looked up, and
/// nothing leaves the machine, so there is no TLS.
pub(crate) async fn local<Content>(
    shared: &Shared,
    address: SocketAddr,
) -> Result<(SendRequest<Content>, JoinSet<()>), Option<Answer>>
where
    Content: Body<Data: Send, Error: Into<Box<dyn Error + Send + Sync>>> + Send + 'static,
{
    if !address.ip().is_loopback() {
        return Err(None);
    }
    let dialed = timeout(shared.limits.dial_time, shared.outside.dial(address)).await;
    speak(dialed.map_err(|_| None)?.map_err(|_| None)?).await
}

/// The connection ends when the set is dropped.
async fn speak<Content, Stream>(
    stream: Stream,
) -> Result<(SendRequest<Content>, JoinSet<()>), Option<Answer>>
where
    Content: Body<Data: Send, Error: Into<Box<dyn Error + Send + Sync>>> + Send + 'static,
    Stream: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (sender, connection) = http1::handshake(TokioIo::new(stream))
        .await
        .map_err(|_| None)?;
    let mut driver = JoinSet::new();
    driver.spawn(async move {
        // How the connection ended shows in the answer or in its absence.
        let _ended = connection.await;
    });
    Ok((sender, driver))
}

/// A connection to a host, and the name that was checked for it.
pub(crate) struct Tunnel {
    name: Host,
    host: TcpStream,
    /// The policy opens it, and can close it again.
    by_policy: bool,
}

pub(crate) const NOT_OUTSIDE: &str =
    "PieCrust refused this address: a page of the web reaches port 443 of public hosts only";

/// A host that nobody has decided about. It is asked about, and the connection that needs it
/// waits meanwhile.
#[derive(Debug)]
#[must_use]
pub struct HostQuestion {
    host: Host,
    answer: oneshot::Sender<Result<(), &'static str>>,
}

impl HostQuestion {
    pub fn host(&self) -> &Host {
        &self.host
    }

    /// Whether the connection that asked has left.
    pub fn is_gone(&self) -> bool {
        self.answer.is_closed()
    }

    /// Lets the connection go on. After `Ok` the proxy looks at the policy again, which must
    /// open the host by then: the answer itself opens nothing. An error is the reason that the
    /// tool in the sandbox gets. The connection may be long gone, which changes nothing.
    pub fn answer(self, answer: Result<(), &'static str>) {
        let _gone = self.answer.send(answer);
    }
}

fn decide(shared: &Shared, authority: &str) -> Result<Host, Denial> {
    match shared.policy.lock() {
        Ok(policy) => target(&policy, authority),
        // A thread died while it held the policy. Nothing is known, so nothing is open.
        Err(_) => Err(Denial::DeniedByPolicy),
    }
}

/// Waits for the answer about this host, for as long as whoever asks takes.
pub(crate) async fn ask(shared: &Shared, host: Host) -> Result<(), &'static str> {
    let (answer, answered) = oneshot::channel();
    let question = Question::Host(HostQuestion { host, answer });
    let not_listed = "it is not in the policy's domains";
    shared
        .questions
        .send(question)
        .await
        .map_err(|_| not_listed)?;
    answered.await.unwrap_or(Err("nobody can be asked now"))
}

/// The host's end of the tunnel that an authenticated `CONNECT` asks for.
pub(crate) async fn connect(shared: &Shared, authority: &str) -> Result<Tunnel, Answer> {
    if let Err(Denial::NotListed(host)) = decide(shared, authority) {
        ask(shared, host).await.map_err(|reason| {
            let message = format!("PieCrust refused this host: {reason}");
            refusal(StatusCode::FORBIDDEN, &message)
        })?;
    }
    decided(shared, authority).await
}

/// The same for a host that is open already. Nobody is asked about another one.
pub(crate) async fn decided(shared: &Shared, authority: &str) -> Result<Tunnel, Answer> {
    let name = decide(shared, authority).map_err(|denial| {
        let message = match denial {
            Denial::Port => "PieCrust refused this tunnel: only port 443 of a host is tunnelled",
            Denial::Host => "PieCrust refused this tunnel: the target is not a host name",
            Denial::LlmHost => "PieCrust refused this tunnel: the LLM API is not tunnelled",
            Denial::DeniedByPolicy => "PieCrust refused this host: the policy denies it",
            Denial::RefusedThisSession => {
                "PieCrust refused this host: it was refused earlier in this session"
            }
            Denial::NotListed(_) => "PieCrust refused this host: it is not in the policy's domains",
        };
        refusal(StatusCode::FORBIDDEN, message)
    })?;
    let host = open(shared, &name.to_string()).await?;
    Ok(Tunnel {
        name,
        host,
        by_policy: true,
    })
}

/// The same for a page of the user's own, in which the policy of the sandbox has no say.
pub(crate) async fn anywhere(shared: &Shared, authority: &str) -> Result<Tunnel, Answer> {
    let address = browser::address(&format!("https://{authority}/"));
    let name = match address.as_ref().map(Address::place) {
        Ok(Place::Outside(host)) => host.clone(),
        _ => return Err(refusal(StatusCode::FORBIDDEN, NOT_OUTSIDE)),
    };
    let host = open(shared, &name.to_string()).await?;
    Ok(Tunnel {
        name,
        host,
        by_policy: false,
    })
}

impl Tunnel {
    /// Carries bytes both ways until the tunnel ends. `early` is what the client sent right
    /// behind its request. Inside is the client's TLS with the host, unread but for its
    /// first messages.
    pub(crate) async fn carry(mut self, shared: &Arc<Shared>, mut client: TcpStream, early: &[u8]) {
        let greeting = self.greet(&mut client, early.to_vec());
        match timeout(shared.limits.dial_time, greeting).await {
            Ok(Ok(())) => self.relay(shared, client).await,
            refused => {
                drop(self.host);
                if let Ok(Err(Some(refusal))) = refused {
                    let _told = client.write_all(&refusal.alert()).await;
                }
                leave(&shared.limits, client).await;
            }
        }
    }

    /// The same for a client that is trusted to name the host it was given: nothing is read.
    pub(crate) async fn carry_unread(
        mut self,
        shared: &Arc<Shared>,
        client: TcpStream,
        early: &[u8],
    ) {
        if self.host.write_all(early).await.is_ok() {
            self.relay(shared, client).await;
        }
    }

    /// Each direction in a task of its own. Once a side has finished, the other gets a little
    /// time for what is on its way: a side that has left looks the same as one that only
    /// sends no more, and the tunnel holds a place.
    async fn relay(self, shared: &Arc<Shared>, client: TcpStream) {
        let (from_client, to_client) = client.into_split();
        let (from_host, to_host) = self.host.into_split();
        let open = Arc::new(Open {
            shared: shared.clone(),
            name: self.name,
            by_policy: self.by_policy,
            moved: watch::Sender::new(Instant::now()),
        });
        // Dropping the set stops what is left in it and closes both connections.
        let mut directions = JoinSet::new();
        directions.spawn(open.clone().pump(from_client, to_host));
        directions.spawn(open.pump(from_host, to_client));
        if let Some(Ok(true)) = directions.join_next().await {
            let _finished = timeout(shared.limits.tunnel_grace, directions.join_next()).await;
        }
    }

    /// Passes on the messages that open the TLS connection, once each has been checked. The
    /// host gets no byte before the client has named it. An error holds what to tell the
    /// client, or nothing when a side has gone.
    async fn greet(
        &mut self,
        client: &mut TcpStream,
        mut sent: Vec<u8>,
    ) -> Result<(), Option<Refusal>> {
        let gone = |_| None;
        let first = |sent: &[u8]| tls::client_hello(sent, &self.name);
        let end = hello(client, &mut sent, first).await?;
        // What came behind the hello waits, and nothing more is read, until the host's
        // answer shows that it cannot be a second hello.
        let mut waiting = sent.split_off(end);
        self.host.write_all(&sent).await.map_err(gone)?;

        let mut received = Vec::new();
        let retries = loop {
            let known = received.len();
            more(&mut self.host, &mut received).await?;
            // The client hears all of it, and so also why a host refuses the connection.
            let new = received.get(known..).unwrap_or_default();
            client.write_all(new).await.map_err(gone)?;
            match tls::server_retries(&received) {
                Ok(Some(retries)) => break retries,
                Ok(None) => {}
                // The client is not to blame, and could not read an alert behind this.
                Err(_) => return Err(None),
            }
        };
        if retries {
            let second = |sent: &[u8]| tls::second_hello(sent, &self.name);
            hello(client, &mut waiting, second).await?;
        }
        self.host.write_all(&waiting).await.map_err(gone)
    }
}

/// What the two directions of an open tunnel share.
struct Open {
    shared: Arc<Shared>,
    name: Host,
    by_policy: bool,
    /// When bytes last went through, in either direction.
    moved: watch::Sender<Instant>,
}

impl Open {
    /// Carries what one side sends. `true` if that side has finished or the other one takes
    /// no more, and `false` if the whole tunnel is to end now.
    async fn pump(self: Arc<Self>, mut from: OwnedReadHalf, mut to: OwnedWriteHalf) -> bool {
        let idle = self.shared.limits.tunnel_idle;
        let mut buffer = vec![0; 16 << 10];
        loop {
            let last = *self.moved.borrow();
            let count = match timeout_at(last + idle, from.read(&mut buffer)).await {
                Ok(Ok(count)) => count,
                Ok(Err(_)) => return false,
                // Quiet here, but not in the other direction.
                Err(_) if *self.moved.borrow() > last => continue,
                Err(_) => return false,
            };
            let bytes = buffer.get(..count).unwrap_or_default();
            if bytes.is_empty() {
                return true;
            }
            // The user may have refused the host since the tunnel was opened.
            let policy = self.shared.policy.lock();
            let opens = policy.is_ok_and(|policy| policy.check_host(&self.name).is_ok());
            if self.by_policy && !opens {
                return false;
            }
            match timeout(idle, to.write_all(bytes)).await {
                Ok(Ok(())) => drop(self.moved.send_replace(Instant::now())),
                Ok(Err(_)) => return true,
                Err(_) => return false,
            }
        }
    }
}

/// Reads from the client until `check` has found its hello at the start of `sent`, and says
/// where the hello ends.
async fn hello(
    client: &mut TcpStream,
    sent: &mut Vec<u8>,
    check: impl Fn(&[u8]) -> Result<Option<usize>, Refusal>,
) -> Result<usize, Option<Refusal>> {
    loop {
        if let Some(end) = check(sent).map_err(Some)? {
            return Ok(end);
        }
        more(client, sent).await?;
    }
}

/// Reads what has arrived, a few KiB at most.
async fn more(from: &mut TcpStream, into: &mut Vec<u8>) -> Result<(), Option<Refusal>> {
    into.reserve(4 << 10);
    match from.read_buf(into).await {
        Ok(1..) => Ok(()),
        Ok(0) | Err(_) => Err(None),
    }
}
