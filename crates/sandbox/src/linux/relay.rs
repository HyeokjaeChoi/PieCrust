//! The way out. The network namespace hides the host's loopback, so for each allowed port
//! there is one Unix socket in the sandbox. Inside, `piecrust-inside` listens on the port and
//! passes connections to the socket; outside, the session process passes them on to the port.
//!
//! One more socket leads to the proxy, for the connections that wait for clients of servers in
//! the sandbox. See [`serve`](super::serve).

use std::fmt::Display;
use std::fs::{self, DirBuilder, File, Permissions};
use std::io;
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::{Duration, Instant};

use crate::os;

/// Where the sandbox finds the sockets.
pub(super) const SOCKETS: &str = "/run/piecrust";
/// The name of the socket for servers in the sandbox. Those for ports are called by their number.
pub(super) const SERVE: &str = "serve";
/// Connections that one side serves at once. More are closed as they arrive.
const CONNECTIONS: usize = 256;
/// The same for servers in the sandbox: 32 * 4 that wait and 64 that have a client. They are
/// counted apart, so that no server takes the way out from pi.
pub(super) const SERVED: usize = 192;
/// Pause after `accept` failed, as it does while the process has no descriptor left.
const AFTER_FAILURE: Duration = Duration::from_millis(100);
/// How long this may go on before the way out counts as lost. The proxy waits as long.
const FAILURE: Duration = Duration::from_secs(5);

/// Whether the way out is lost, and who wants to hear of it.
#[derive(Debug)]
struct Lost(Mutex<(bool, Waker)>);

impl Lost {
    fn tell(&self) {
        let mut lost = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        lost.0 = true;
        lost.1.wake_by_ref();
    }

    fn poll(&self, context: &Context<'_>) -> Poll<()> {
        let mut lost = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        lost.1.clone_from(context.waker());
        if lost.0 {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Connections {
    live: Arc<Mutex<Live>>,
    /// At once.
    most: usize,
}

#[derive(Debug, Default)]
struct Live {
    /// The TCP ends of the connections that are being served.
    served: Vec<Weak<TcpStream>>,
    /// Set for good at the end. One that was accepted just before finds it.
    closed: bool,
}

impl Connections {
    pub(super) fn new(most: usize) -> Self {
        let live = Arc::default();
        Self { live, most }
    }

    /// Passes bytes both ways until both ends are done, on threads of its own.
    pub(super) fn join(&self, tcp: TcpStream, unix: UnixStream) {
        let tcp = Arc::new(tcp);
        {
            let mut live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
            live.served
                .retain(|connection| connection.strong_count() > 0);
            if live.closed || live.served.len() >= self.most {
                return;
            }
            live.served.push(Arc::downgrade(&tcp));
        }
        // After an error nothing more passes that way, so the receiver is closed whole. The
        // other direction then reads its end. A receiver that is gone already is no matter.
        let after = |copied: io::Result<u64>| match copied {
            Ok(_) => Shutdown::Write,
            Err(_) => Shutdown::Both,
        };
        let serve = move || {
            thread::scope(|scope| {
                let back = || drop(tcp.shutdown(after(io::copy(&mut &unix, &mut &*tcp))));
                if thread::Builder::new().spawn_scoped(scope, back).is_ok() {
                    drop(unix.shutdown(after(io::copy(&mut &*tcp, &mut &unix))));
                }
            });
        };
        // Without a thread the closure is dropped, and both ends with it.
        drop(thread::Builder::new().spawn(serve));
    }

    fn close(&self) {
        let mut live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
        live.closed = true;
        for connection in live.served.iter().filter_map(Weak::upgrade) {
            drop(connection.shutdown(Shutdown::Both));
        }
    }
}

/// The outer half, for one session. Dropping it closes every connection and listener.
#[derive(Debug)]
pub(super) struct Relay {
    /// Holds the sockets. The sandbox sees them one by one, never this directory.
    directory: PathBuf,
    listeners: Vec<(Arc<UnixListener>, SyncSender<()>)>,
    connections: [Connections; 2],
    lost: Arc<Lost>,
}

impl Relay {
    /// Listens in `directory`, which it makes anew, on one socket for each port and on
    /// [`SERVE`], which leads to the proxy.
    pub(super) fn start(directory: PathBuf, ports: &[u16], proxy: u16) -> io::Result<Self> {
        // Only an earlier start of this same session can have left something here.
        match fs::remove_dir_all(&directory) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        DirBuilder::new().mode(0o700).create(&directory)?;
        // A socket's address holds 107 bytes. By this name the directory's own length is no matter.
        let opened = File::open(&directory)?;
        let short = format!("/proc/self/fd/{}", opened.as_raw_fd());

        let mut relay = Self {
            directory,
            listeners: Vec::new(),
            connections: [CONNECTIONS, SERVED].map(Connections::new),
            lost: Arc::new(Lost(Mutex::new((false, Waker::noop().clone())))),
        };
        let [for_ports, for_servers] = relay.connections.clone();
        let named = ports
            .iter()
            .map(|port| (port.to_string(), *port, &for_ports));
        let all = named.chain([(SERVE.to_owned(), proxy, &for_servers)]);
        for (name, port, connections) in all {
            let socket = format!("{short}/{}", file(name));
            let listener = Arc::new(UnixListener::bind(&socket)?);
            fs::set_permissions(&socket, Permissions::from_mode(0o600))?;
            // Never used to send: `accept_all` sees that the other end is gone.
            let (stop, stopped) = sync_channel(0);
            relay.listeners.push((Arc::clone(&listener), stop));
            let connections = connections.clone();
            let lost = Arc::clone(&relay.lost);
            thread::Builder::new().spawn(move || {
                accept_all(
                    || listener.accept().map(|(unix, _)| unix),
                    &stopped,
                    |unix| match TcpStream::connect((Ipv4Addr::LOCALHOST, port)) {
                        Ok(tcp) => {
                            connections.join(tcp, unix);
                            Ok(())
                        }
                        Err(error) if os::out_of_descriptors(&error) => Err(error),
                        // Whoever asked for a port of the policy sees that nobody is there.
                        Err(_) => Ok(()),
                    },
                    || lost.tell(),
                );
            })?;
        }
        Ok(relay)
    }

    /// The socket for this port, or [`SERVE`], outside and inside.
    pub(super) fn socket(&self, name: impl Display) -> (PathBuf, PathBuf) {
        (self.directory.join(file(&name)), inside(&name))
    }

    /// Ready once no connection could be taken for a while, as when this process has no
    /// descriptor left. It wakes the last who asked.
    pub(super) fn poll_lost(&self, context: &Context<'_>) -> Poll<()> {
        self.lost.poll(context)
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        for (listener, stop) in self.listeners.drain(..) {
            drop(stop);
            os::stop_listening(&listener);
        }
        self.connections.iter().for_each(Connections::close);
    }
}

/// Serves connections until `stopped` has lost its sender. Calls `lost` when it has failed at
/// that for too long.
fn accept_all<C>(
    accept: impl Fn() -> io::Result<C>,
    stopped: &Receiver<()>,
    serve: impl Fn(C) -> io::Result<()>,
    lost: impl Fn(),
) {
    let mut failing: Option<Instant> = None;
    loop {
        if accept().and_then(&serve).is_ok() {
            failing = None;
            continue;
        }
        if stopped.recv_timeout(AFTER_FAILURE) != Err(RecvTimeoutError::Timeout) {
            return;
        }
        if failing.get_or_insert_with(Instant::now).elapsed() > FAILURE {
            lost();
        }
    }
}

fn file(name: impl Display) -> String {
    format!("{name}.sock")
}

/// Where the sandbox finds the socket for this port, or [`SERVE`].
pub(super) fn inside(name: impl Display) -> PathBuf {
    Path::new(SOCKETS).join(file(name))
}

/// The inner half: listens on each port whose socket is in the sandbox. Returns once every
/// listener is there; the threads end with the process.
pub(super) fn listen_inside(ports: &[u16]) -> io::Result<()> {
    let connections = Connections::new(CONNECTIONS);
    for &port in ports {
        let socket = inside(port);
        // A sandbox without the socket has nothing behind the port, and says so by refusing.
        if !fs::metadata(&socket).is_ok_and(|found| found.file_type().is_socket()) {
            continue;
        }
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        let connections = connections.clone();
        thread::Builder::new().spawn(move || {
            let (_stop, stopped) = sync_channel(0);
            accept_all(
                || listener.accept().map(|(tcp, _)| tcp),
                &stopped,
                |tcp| {
                    if let Ok(unix) = UnixStream::connect(&socket) {
                        connections.join(tcp, unix);
                    }
                    Ok(())
                },
                // The session ends when the outer half says so.
                || {},
            );
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::{self, Read, Write};
    use std::net::{Ipv4Addr, TcpListener, TcpStream};
    use std::os::unix::net::UnixStream;

    use super::{CONNECTIONS, Connections};

    /// What comes out of the other end, after `late` was sent into this one.
    fn passes(connections: &Connections) -> io::Result<String> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let mut client = TcpStream::connect(listener.local_addr()?)?;
        let (outside, mut inside) = UnixStream::pair()?;
        connections.join(listener.accept()?.0, outside);
        // The other end may be closed already, and that is an answer too.
        drop(client.write_all(b"late"));
        drop(client);
        let mut came = String::new();
        inside.read_to_string(&mut came)?;
        Ok(came)
    }

    #[test]
    fn cp08_connection_accepted_just_before_the_end_passes_bytes_after_it() -> io::Result<()> {
        let connections = Connections::new(CONNECTIONS);
        // The twin comes first: until the end, bytes pass.
        assert_eq!(passes(&connections)?, "late");
        connections.close();
        assert_eq!(passes(&connections)?, "");
        Ok(())
    }
}
