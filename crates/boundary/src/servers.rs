//! The servers in the sandbox: what they need there, and what the UIs see of them.
//!
//! On macOS nothing in the sandbox can listen. A file that every Node program loads lets servers
//! wait for clients at the proxy instead, and clients that read `http_proxy` find them there. On
//! Linux they listen, and `piecrust-inside` tells the proxy.

use std::fmt::Write as _;
use std::future::pending;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use piecrust_policy::Policy;
use piecrust_protocol::servers::{MAX_SERVERS, Server};
use piecrust_proxy as proxy;
use tokio::sync::watch;
use tokio::time::{Instant, sleep_until, timeout};

use crate::run_dir::ports;

/// Code inside can change the list as often as it likes. A UI hears of it at most this often.
const PAUSE: Duration = Duration::from_millis(100);
/// How long a server may take from its start until it is known.
const COMING: Duration = Duration::from_secs(2);

/// Below the session directory, where nothing inside writes. It is a part of this program.
const FILE: &str = "ro/serve.cjs";
const FOR_NODE: &str = include_str!("../../../packages/pi-extension/src/serve.cjs");

/// The file for the directory of a new session, if servers inside need one here.
pub(crate) fn file() -> Option<(&'static str, &'static str)> {
    cfg!(target_os = "macos").then_some((FILE, FOR_NODE))
}

/// What pi and all that it starts get in their environment beside [`file`].
pub(crate) fn environment(
    session_dir: &Path,
    https_proxy: &str,
    policy: &Policy,
) -> Vec<(&'static str, String)> {
    if file().is_none() {
        return Vec::new();
    }
    // Node splits the options at spaces, and reads an address here and no path.
    let mut options = "--import=file://".to_owned();
    for byte in session_dir.join(FILE).as_os_str().as_bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' => {
                options.push(char::from(*byte));
            }
            _ => drop(write!(options, "%{byte:02X}")),
        }
    }
    let mut environment = vec![
        ("NODE_OPTIONS", options),
        ("http_proxy", https_proxy.to_owned()),
        // Never one without the other: pi, git and our tool speak to the proxy at this address,
        // and must not ask the proxy for the way to itself.
        ("no_proxy", "127.0.0.1".to_owned()),
    ];
    let ports: Vec<String> = policy
        .loopback_ports()
        .iter()
        .map(ToString::to_string)
        .collect();
    if !ports.is_empty() {
        environment.push(("PIECRUST_LOOPBACK_PORTS", ports.join(",")));
    }
    environment
}

/// It keeps nothing open: once the session has ended, so has every offer.
#[derive(Debug, Clone)]
pub struct Servers {
    pub(crate) proxy: proxy::Servers,
    pub(crate) run_dir: PathBuf,
}

impl Servers {
    /// Opens the server on this port to the user's own browser and says where. **Only the user may
    /// cause this.** Reads a file: call it off the loop, and inside the runtime of the session.
    pub fn offer(&self, port: u16) -> Result<String, String> {
        // One that something inside an earlier sandbox may still know.
        let taken = |port| Ok(ports(&self.run_dir)?.contains(&port));
        self.proxy
            .offer(port, taken)
            .map_err(|error| match error.kind() {
                io::ErrorKind::NotFound => "이 서버는 지금 실행 중이 아닙니다".to_owned(),
                io::ErrorKind::QuotaExceeded => {
                    format!("한꺼번에 {MAX_SERVERS}개까지만 내줄 수 있습니다")
                }
                _ => format!("내 브라우저에 내주지 못했습니다: {error}"),
            })
    }

    /// A way out for the pages of a browser. Reads a file, like [`offer`](Self::offer).
    pub(crate) fn pages(&self, way: proxy::Way, reader: proxy::Reader) -> io::Result<proxy::Pages> {
        let taken = |port| Ok(ports(&self.run_dir)?.contains(&port));
        self.proxy.pages(way, reader, taken)
    }

    /// The ports on which something runs now.
    pub(crate) fn running(&self) -> Vec<u16> {
        let servers = self.proxy.list();
        let running = servers.borrow();
        let running = running.iter().filter(|server| server.running);
        running.map(|server| server.port).collect()
    }

    /// Whether something runs on this port, now or in a moment: on Linux somebody looks for new
    /// ones twice a second only.
    pub(crate) async fn runs(&self, port: u16) -> bool {
        let mut list = self.proxy.list();
        let runs = |servers: &Vec<proxy::Server>| {
            let mut servers = servers.iter();
            servers.any(|server| server.running && server.port == port)
        };
        let there = timeout(COMING, list.wait_for(runs)).await;
        there.is_ok_and(|there| there.is_ok())
    }

    pub fn withdraw(&self, port: u16) {
        self.proxy.withdraw(port);
    }

    pub fn news(&self) -> News {
        News {
            // It has seen nothing since the start, so whoever comes later hears of what runs.
            list: self.proxy.list(),
            earliest: Instant::now(),
        }
    }
}

/// All servers, whenever something about them has changed.
#[derive(Debug)]
pub struct News {
    list: watch::Receiver<Vec<proxy::Server>>,
    earliest: Instant,
}

impl News {
    /// May be dropped anywhere. Waits for ever once the session has ended.
    pub async fn next(&mut self) -> Vec<Server> {
        sleep_until(self.earliest).await;
        if self.list.changed().await.is_err() {
            return pending().await;
        }
        self.earliest = Instant::now() + PAUSE;
        let list = self.list.borrow_and_update();
        let server = |server: &proxy::Server| Server {
            port: server.port,
            running: server.running,
            address: server.address.clone(),
        };
        list.iter().map(server).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cp25_list_of_servers_floods_a_ui() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            let (servers, list) = watch::channel(Vec::new());
            let mut news = News {
                list,
                earliest: Instant::now(),
            };
            let before = Instant::now();
            for port in [5173, 5174] {
                servers.send_replace(vec![proxy::Server {
                    port,
                    running: true,
                    address: None,
                }]);
                assert_eq!(
                    news.next().await.first().map(|server| server.port),
                    Some(port)
                );
            }
            assert!(before.elapsed() >= PAUSE);
        });
    }
}
