//! Tells the proxy which servers listen in the sandbox, and brings each its clients.
//!
//! The sandbox has a network of its own, so nobody outside reaches them. The first process looks
//! at what listens there and holds a few connections to the proxy for each port, as the proxy's
//! `serve.rs` says: `GET /serve/<port>` is answered with `101` and waits, and one byte says that
//! a client is on it. They go through a socket of their own, so that they take no place of pi's.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, Shutdown, TcpStream};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use super::relay::{self, Connections, SERVED};

/// From one look at the ports to the next, and from one try to reach the proxy to the next.
const LOOK: Duration = Duration::from_millis(500);
/// How much of a list is read. The sockets that listen come first in it.
const LIST: u64 = 1 << 20;
/// Ports at once, as many as the proxy takes, and connections that wait for each.
const PORTS: usize = 32;
const WAITING: usize = 4;
/// The ports below belong to the system.
const FIRST_PORT: u16 = 1024;
/// Bytes of the proxy's answer.
const HEAD: usize = 4 << 10;
/// What the proxy sends when a client is there.
const JOINED: [u8; 1] = [1];

/// One connection after the other that waits for a client of a port.
#[derive(Debug, Default)]
struct Line(Mutex<Held>);

#[derive(Debug, Default)]
struct Held {
    waiting: Option<Arc<UnixStream>>,
    /// Nothing listens on the port any more.
    closed: bool,
}

impl Line {
    fn lock(&self) -> MutexGuard<'_, Held> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps what waits now, for [`close`](Self::close) to end it. False if that was called.
    fn hold(&self, waiting: Option<Arc<UnixStream>>) -> bool {
        let mut held = self.lock();
        held.waiting = waiting;
        !held.closed
    }

    fn close(&self) {
        let mut held = self.lock();
        held.closed = true;
        if let Some(waiting) = &held.waiting {
            drop(waiting.shutdown(Shutdown::Both));
        }
    }

    /// Brings clients to the port until the line is closed.
    fn serve(&self, port: u16, request: &str, connections: &Connections) {
        while self.hold(None) {
            let Ok(client) = self.client(request) else {
                // The proxy has no place left, or the line was closed.
                pause();
                continue;
            };
            let server = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
                .or_else(|_| TcpStream::connect((Ipv6Addr::LOCALHOST, port)));
            // Without one the client sees its connection close.
            if let Ok(server) = server {
                connections.join(server, client);
            }
        }
    }

    /// Waits for the next client.
    fn client(&self, request: &str) -> io::Result<UnixStream> {
        let stream = Arc::new(UnixStream::connect(relay::inside(relay::SERVE))?);
        if !self.hold(Some(Arc::clone(&stream))) {
            return Err(io::ErrorKind::NotConnected.into());
        }
        let joined = until_joined(&stream, request);
        self.hold(None);
        joined?;
        Arc::into_inner(stream).ok_or_else(|| io::ErrorKind::NotConnected.into())
    }
}

fn until_joined(mut stream: &UnixStream, request: &str) -> io::Result<()> {
    stream.write_all(request.as_bytes())?;
    let mut head = Vec::new();
    let mut byte = [0];
    // One by one: what follows the answer is the client's.
    while !head.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte)?;
        head.extend(byte);
        if head.len() > HEAD {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    if !head.starts_with(b"HTTP/1.1 101 ") {
        return Err(io::ErrorKind::ConnectionRefused.into());
    }
    stream.read_exact(&mut byte)?;
    if byte == JOINED {
        Ok(())
    } else {
        Err(io::ErrorKind::InvalidData.into())
    }
}

/// Starts to look, if the program gets the way to a proxy with its [`order`](super::inside::order).
/// `own` are the ports that the first process listens on itself. `sandbox` tells the sandbox of
/// the terminal from pi's.
pub(super) fn announce(own: Vec<u16>, order: &[OsString], sandbox: u8) {
    // The variables come last.
    let mut words = order.iter().rev().filter_map(|word| word.to_str());
    let proxy = words.find_map(|word| word.strip_prefix("HTTPS_PROXY=http://piecrust:"));
    let Some((token, host)) = proxy.and_then(|proxy| proxy.split_once('@')) else {
        return;
    };
    // All ports of the sandbox are this process's for the proxy: two cannot listen on one here.
    // In the other sandbox they can, and a client must not get now the one and now the other.
    let headers = format!(
        " HTTP/1.1\r\nHost: {host}\r\nx-api-key: {token}\r\nx-piecrust-owner: {:032}\r\n\
         Connection: Upgrade\r\nUpgrade: piecrust-serve\r\n\r\n",
        sandbox
    );
    // Without a thread nobody outside sees a server, and the session goes on.
    drop(thread::Builder::new().spawn(move || look(&own, &headers)));
}

#[expect(
    clippy::disallowed_methods,
    reason = "nothing tells of a port that somebody begins to listen on"
)]
fn pause() {
    thread::sleep(LOOK);
}

fn look(own: &[u16], headers: &str) {
    let connections = Connections::new(SERVED);
    let mut served: BTreeMap<u16, Vec<Arc<Line>>> = BTreeMap::new();
    loop {
        let listening = listening();
        served.retain(|port, lines| {
            let stays = listening.contains(port);
            if !stays {
                lines.iter().for_each(|line| line.close());
            }
            stays
        });
        for port in listening {
            let ours = port < FIRST_PORT || own.contains(&port);
            if ours || served.contains_key(&port) || served.len() >= PORTS {
                continue;
            }
            let request = format!("GET /serve/{port}{headers}");
            let lines: Vec<Arc<Line>> = (0..WAITING).map(|_| Arc::default()).collect();
            for line in &lines {
                let (line, request) = (Arc::clone(line), request.clone());
                let connections = connections.clone();
                let serve = move || line.serve(port, &request, &connections);
                drop(thread::Builder::new().spawn(serve));
            }
            served.insert(port, lines);
        }
        pause();
    }
}

/// The ports that somebody in this network listens on.
fn listening() -> BTreeSet<u16> {
    let mut found = BTreeSet::new();
    for list in ["/proc/net/tcp", "/proc/net/tcp6"] {
        let mut text = String::new();
        let read = File::open(list).and_then(|list| list.take(LIST).read_to_string(&mut text));
        if read.is_ok() {
            found.extend(text.lines().filter_map(listens));
        }
    }
    found
}

/// The port of a line in one of these lists, if its socket listens.
fn listens(line: &str) -> Option<u16> {
    let mut fields = line.split_ascii_whitespace();
    // Its number, its own address, the other one, and what it does.
    let (own, state) = (fields.nth(1)?, fields.nth(1)?);
    let (_, port) = own.rsplit_once(':')?;
    (state == "0A").then(|| u16::from_str_radix(port, 16).ok())?
}

#[cfg(test)]
mod tests {
    use super::listens;

    #[test]
    fn cp25_socket_that_does_not_listen_is_taken_for_a_server() {
        let list = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:1435 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 1 1 0
   1: 0100007F:1435 0100007F:C350 01 00000000:00000000 00:00000000 00000000  1000        0 2 1 0
   2: 0100007F:C350 0100007F:1435 01 00000000:00000000 00:00000000 00000000  1000        0 3 1 0
   0: 00000000000000000000000001000000:0BB8 00000000000000000000000000000000:0000 0A 0:0 0:0 0
   1: 0100007F";
        let found: Vec<u16> = list.lines().filter_map(listens).collect();
        assert_eq!(found, [5173, 3000]);
    }
}
