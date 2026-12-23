//! The `CONNECT` route's two decisions that need no network: which target a tunnel may
//! name, and which resolved address it may reach. The proxy carries them out.

use std::net::{IpAddr, Ipv4Addr};

use crate::Policy;
use crate::domain::{Host, HostDenial};
use crate::llm;

/// Why a tunnel is not opened, decided from the request target alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Denial {
    /// The target is not a host, a colon and `443`.
    Port,
    /// Not a host name. An address is not one: the policy names hosts.
    Host,
    /// The LLM API is reached through the LLM route only. A tunnel to it would carry a
    /// key of the caller's own choosing and a body that nothing has read.
    LlmHost,
    /// The policy file denies the host. Never ask.
    DeniedByPolicy,
    /// The user refused the host earlier in this session. Never ask again.
    RefusedThisSession,
    /// Nobody has decided about this host. The only denial that may be put to the user.
    NotListed(Host),
}

/// Decides a `CONNECT` to `authority`, the `host:port` of its request line, before any
/// name is resolved. `Ok` is the only answer that allows, and it holds the name to resolve.
pub fn target(policy: &Policy, authority: &str) -> Result<Host, Denial> {
    let (name, port) = authority.rsplit_once(':').ok_or(Denial::Port)?;
    if port != "443" {
        return Err(Denial::Port);
    }
    let host = Host::parse(name).map_err(|_| Denial::Host)?;
    // Whatever the policy says, and in any spelling `Host` reads as this name.
    if host.to_string().trim_end_matches('.') == llm::HOST {
        return Err(Denial::LlmHost);
    }
    match policy.check_host(&host) {
        Ok(()) => Ok(host),
        Err(HostDenial::DeniedByPolicy) => Err(Denial::DeniedByPolicy),
        Err(HostDenial::RefusedThisSession) => Err(Denial::RefusedThisSession),
        Err(HostDenial::NotListed) => Err(Denial::NotListed(host)),
    }
}

/// Whether an address is on the public internet. A name that resolves to anything else
/// is not connected to, so that an allowed name cannot lead to this machine, its network
/// or a cloud metadata service.
pub fn is_public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => match v6.segments() {
            // NAT64: the IPv4 address in the last 32 bits is the one that is reached.
            [0x64, 0xff9b, 0, 0, 0, 0, high, low] => {
                let ([a, b], [c, d]) = (high.to_be_bytes(), low.to_be_bytes());
                is_public_v4(Ipv4Addr::new(a, b, c, d))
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
