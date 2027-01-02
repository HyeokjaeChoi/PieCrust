//! Everything beyond this machine: names, connections, the trust root and the time of day.

use std::io;
use std::net::{IpAddr, SocketAddr};

use tokio::net::TcpStream;
use tokio_rustls::rustls::RootCertStore;

/// Where names are resolved, where connections go and which certificate authorities are
/// trusted. The product has one: [`Outside::real`]. A test of another crate builds a
/// [`Fake`] with the feature `fake-outside`, from its dev-dependencies only.
///
/// Neither kind can turn TLS off or name another LLM host.
#[derive(Debug, Clone)]
pub struct Outside(Kind);

#[derive(Debug, Clone)]
enum Kind {
    Real,
    #[cfg(any(test, feature = "fake-outside"))]
    Fake(Fake),
}

/// An outside that is all inside the test. A name or an address that is not listed fails,
/// and nothing here reaches the network.
#[cfg(any(test, feature = "fake-outside"))]
#[derive(Debug, Clone, Default)]
pub struct Fake {
    /// Absolute names, as `example.com.`, and what they resolve to.
    pub names: std::collections::BTreeMap<String, Vec<IpAddr>>,
    /// Where a connection to an address goes in truth: a listener of the test.
    pub routes: std::collections::BTreeMap<SocketAddr, SocketAddr>,
    /// The one trusted certificate authority, in DER. Left empty, none is trusted and
    /// the LLM route reaches nothing.
    pub root: Vec<u8>,
    /// Every name that was resolved, in order.
    pub asked: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    /// Every address that was connected to, in order.
    pub dialed: std::sync::Arc<std::sync::Mutex<Vec<SocketAddr>>>,
    /// The seconds since 1970, which stand still until the test moves them. `None` is the clock of
    /// this machine.
    pub clock: Option<std::sync::Arc<std::sync::atomic::AtomicU64>>,
}

#[cfg(any(test, feature = "fake-outside"))]
impl From<Fake> for Outside {
    fn from(fake: Fake) -> Self {
        Self(Kind::Fake(fake))
    }
}

impl Outside {
    /// The system resolver, the network, and the certificate authorities of the public web.
    pub fn real() -> Self {
        Self(Kind::Real)
    }

    /// The addresses of an absolute name, which ends in a dot. The resolver's search list
    /// does not apply to such a name, so it cannot turn it into another host.
    pub(crate) async fn resolve(&self, absolute: &str) -> io::Result<Vec<IpAddr>> {
        match &self.0 {
            Kind::Real => {
                let found = tokio::net::lookup_host((absolute, 443)).await?;
                Ok(found.map(|address| address.ip()).collect())
            }
            #[cfg(any(test, feature = "fake-outside"))]
            Kind::Fake(fake) => {
                if let Ok(mut asked) = fake.asked.lock() {
                    asked.push(absolute.to_owned());
                }
                let found = fake.names.get(absolute).cloned();
                found.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
            }
        }
    }

    pub(crate) async fn dial(&self, address: SocketAddr) -> io::Result<TcpStream> {
        match &self.0 {
            Kind::Real => TcpStream::connect(address).await,
            #[cfg(any(test, feature = "fake-outside"))]
            Kind::Fake(fake) => {
                if let Ok(mut dialed) = fake.dialed.lock() {
                    dialed.push(address);
                }
                let route = fake.routes.get(&address);
                let listener =
                    route.ok_or_else(|| io::Error::from(io::ErrorKind::NetworkUnreachable))?;
                TcpStream::connect(listener).await
            }
        }
    }

    /// The seconds since 1970.
    pub(crate) fn seconds(&self) -> u64 {
        #[cfg(any(test, feature = "fake-outside"))]
        if let Kind::Fake(Fake {
            clock: Some(clock), ..
        }) = &self.0
        {
            return clock.load(std::sync::atomic::Ordering::SeqCst);
        }
        crate::mcp::oauth::seconds()
    }

    pub(crate) fn roots(&self) -> io::Result<RootCertStore> {
        let mut roots = RootCertStore::empty();
        match &self.0 {
            Kind::Real => roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned()),
            #[cfg(any(test, feature = "fake-outside"))]
            Kind::Fake(fake) if fake.root.is_empty() => {}
            #[cfg(any(test, feature = "fake-outside"))]
            Kind::Fake(fake) => roots
                .add(fake.root.clone().into())
                .map_err(io::Error::other)?,
        }
        Ok(roots)
    }
}
