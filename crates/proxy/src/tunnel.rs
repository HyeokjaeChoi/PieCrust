//! The `CONNECT` route: a tunnel to port 443 of a host that the policy opens.

use std::net::SocketAddr;

use hyper::StatusCode;
use piecrust_policy::domain::HostDenial;
use piecrust_policy::tunnel::{Denial, is_public, target};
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

/// The host's end of the tunnel that an authenticated `CONNECT` asks for.
pub(crate) async fn connect(shared: &Shared, authority: &str) -> Result<TcpStream, Answer> {
    let decision = match shared.policy.lock() {
        Ok(policy) => target(&policy, authority),
        // A thread died while it held the policy. Nothing is known, so nothing is open.
        Err(_) => Err(Denial::Closed(HostDenial::NotListed)),
    };
    let host = decision.map_err(|denial| {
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
    open(shared, &host.to_string()).await
}
