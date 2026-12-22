//! The `CONNECT` route: a tunnel to port 443 of a host that the policy opens.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use hyper::StatusCode;
use hyper::upgrade::OnUpgrade;
use hyper_util::rt::TokioIo;
use piecrust_policy::Policy;
use piecrust_policy::domain::{Host, HostDenial};
use piecrust_policy::llm;
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::{Answer, Shared, refusal};

/// Why a tunnel is not opened, decided from the request target alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Denial {
    /// The target is not a host, a colon and `443`.
    Port,
    /// Not a host name. An address is not one: the policy names hosts.
    Host,
    /// The LLM API is reached through the LLM route only. A tunnel to it would carry a
    /// key of the caller's own choosing and a body that nothing has read.
    LlmHost,
    /// `NotListed` is where the user is asked from M3 on. Until then it refuses at once.
    Closed(HostDenial),
}

/// Decides a `CONNECT` to `authority`, the `host:port` of its request line, before any
/// name is resolved. `Ok` is the only answer that allows, and it holds the name to resolve.
pub(crate) fn target(policy: &Policy, authority: &str) -> Result<Host, Denial> {
    let (name, port) = authority.rsplit_once(':').ok_or(Denial::Port)?;
    if port != "443" {
        return Err(Denial::Port);
    }
    let host = Host::parse(name).map_err(|_| Denial::Host)?;
    // Whatever the policy says, and in any spelling `Host` reads as this name.
    if host.to_string().trim_end_matches('.') == llm::HOST {
        return Err(Denial::LlmHost);
    }
    policy.check_host(&host).map_err(Denial::Closed)?;
    Ok(host)
}

/// Whether an address is on the public internet. A name that resolves to anything else
/// is not connected to, so that an allowed name cannot lead to this machine, its network
/// or a cloud metadata service.
pub(crate) fn is_public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => match v6.segments() {
            // NAT64: the IPv4 address in the last 32 bits is the one that is reached.
            [0x64, 0xff9b, 0, 0, 0, 0, high, low] => {
                is_public_v4(Ipv4Addr::from_bits(u32::from(high) << 16 | u32::from(low)))
            }
            // Protocol assignments (2001::/23, Teredo among them), 6to4, and the two
            // documentation blocks. Teredo and 6to4 carry an IPv4 address inside.
            [0x2001, 0..=0x1ff | 0xdb8, ..] | [0x2002, ..] | [0x3fff, 0..=0xfff, ..] => false,
            // Global unicast. Everything outside it is closed: loopback, IPv4-mapped and
            // IPv4-compatible addresses, unique local, link-local, multicast.
            [first, ..] => (0x2000..=0x3fff).contains(&first),
        },
    }
}

/// The special-purpose blocks of the IANA registry, and multicast.
fn is_public_v4(address: Ipv4Addr) -> bool {
    let [a, b, c, _] = address.octets();
    !matches!(
        (a, b, c),
        (0 | 10 | 127 | 224..=255, _, _)
            | (100, 64..=127, _)
            | (169, 254, _)
            | (172, 16..=31, _)
            | (192, 0, 0 | 2)
            | (192, 88, 99)
            | (192, 168, _)
            | (198, 18 | 19, _)
            | (198, 51, 100)
            | (203, 0, 113)
    )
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

/// Both ends of a tunnel, once the client has been told that it is open.
pub(crate) struct Tunnel {
    pub(crate) client: OnUpgrade,
    pub(crate) host: TcpStream,
}

impl Tunnel {
    /// Carries bytes both ways until either side closes. What is inside is the client's
    /// TLS with the host, and is not read.
    pub(crate) async fn run(mut self) {
        if let Ok(client) = self.client.await {
            // An error here is one side going away, which is how every tunnel ends.
            let _ended =
                tokio::io::copy_bidirectional(&mut TokioIo::new(client), &mut self.host).await;
        }
    }
}

/// The answer to an authenticated `CONNECT`.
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
