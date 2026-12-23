//! The `CONNECT` route: a tunnel to port 443 of a host that the policy opens, for a TLS
//! connection that names the same host.

use std::net::SocketAddr;

use hyper::StatusCode;
use piecrust_policy::domain::{Host, HostDenial};
use piecrust_policy::tls::{self, Refusal};
use piecrust_policy::tunnel::{Denial, is_public, target};
use tokio::io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional};
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::{Answer, Shared, refusal};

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

/// A connection to a host, and the name that was checked for it.
pub(crate) struct Tunnel {
    name: Host,
    host: TcpStream,
}

/// The host's end of the tunnel that an authenticated `CONNECT` asks for.
pub(crate) async fn connect(shared: &Shared, authority: &str) -> Result<Tunnel, Answer> {
    let decision = match shared.policy.lock() {
        Ok(policy) => target(&policy, authority),
        // A thread died while it held the policy. Nothing is known, so nothing is open.
        Err(_) => Err(Denial::Closed(HostDenial::NotListed)),
    };
    let name = decision.map_err(|denial| {
        let message = match denial {
            Denial::Port => "PieCrust refused this tunnel: only port 443 of a host is tunnelled",
            Denial::Host => "PieCrust refused this tunnel: the target is not a host name",
            Denial::LlmHost => "PieCrust refused this tunnel: the LLM API is not tunnelled",
            Denial::Closed(HostDenial::DeniedByPolicy) => {
                "PieCrust refused this host: the policy denies it"
            }
            Denial::Closed(HostDenial::RefusedThisSession) => {
                "PieCrust refused this host: it was refused earlier in this session"
            }
            Denial::Closed(HostDenial::NotListed) => {
                "PieCrust refused this host: it is not in the policy's domains"
            }
        };
        refusal(StatusCode::FORBIDDEN, message)
    })?;
    let host = open(shared, &name.to_string()).await?;
    Ok(Tunnel { name, host })
}

impl Tunnel {
    /// Carries bytes both ways until either side closes. `early` is what the client sent
    /// right behind its request. Inside is the client's TLS with the host, unread but for
    /// its first messages.
    pub(crate) async fn carry(mut self, shared: &Shared, client: &mut TcpStream, early: &[u8]) {
        let greeting = self.greet(client, early.to_vec());
        match timeout(shared.limits.dial_time, greeting).await {
            // An error here is one side going away, which is how every tunnel ends.
            Ok(Ok(())) => drop(copy_bidirectional(client, &mut self.host).await),
            Ok(Err(Some(refusal))) => drop(client.write_all(&refusal.alert()).await),
            Ok(Err(None)) | Err(_) => {}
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
