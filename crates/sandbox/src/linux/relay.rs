//! The way out. The network namespace hides the host's loopback, so for each allowed port
//! there is one Unix socket in the sandbox. Inside, `piecrust-inside` listens on the port and
//! passes connections to the socket; outside, the session process passes them on to the port.

use std::fs::{self, DirBuilder, File};
use std::io;
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::thread;
use std::time::Duration;

use crate::os;

/// Where the sandbox finds the sockets.
pub(super) const SOCKETS: &str = "/run/piecrust";
/// Connections that one side serves at once. More are closed as they arrive.
const CONNECTIONS: usize = 256;
/// Pause after `accept` failed, as it does while the process has no descriptor left.
const AFTER_FAILURE: Duration = Duration::from_millis(100);

/// The TCP ends of the connections that are being served.
#[derive(Debug, Clone, Default)]
struct Connections(Arc<Mutex<Vec<Weak<TcpStream>>>>);

impl Connections {
    /// Passes bytes both ways until both ends are done, on threads of its own.
    fn join(&self, tcp: TcpStream, unix: UnixStream) {
        let tcp = Arc::new(tcp);
        {
            let mut live = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            live.retain(|connection| connection.strong_count() > 0);
            if live.len() >= CONNECTIONS {
                return;
            }
            live.push(Arc::downgrade(&tcp));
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
        let live = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for connection in live.iter().filter_map(Weak::upgrade) {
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
    connections: Connections,
}

impl Relay {
    /// Listens in `directory`, which it makes anew, on one socket for each port.
    pub(super) fn start(directory: PathBuf, ports: &[u16]) -> io::Result<Self> {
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
            connections: Connections::default(),
        };
        for &port in ports {
            let listener = Arc::new(UnixListener::bind(format!("{short}/{port}.sock"))?);
            // Never used to send: `accept_all` sees that the other end is gone.
            let (stop, stopped) = sync_channel(0);
            relay.listeners.push((Arc::clone(&listener), stop));
            let connections = relay.connections.clone();
            thread::Builder::new().spawn(move || {
                accept_all(
                    || listener.accept().map(|(unix, _)| unix),
                    &stopped,
                    |unix| {
                        if let Ok(tcp) = TcpStream::connect((Ipv4Addr::LOCALHOST, port)) {
                            connections.join(tcp, unix);
                        }
                    },
                );
            })?;
        }
        Ok(relay)
    }

    /// The socket for this port, outside and inside.
    pub(super) fn socket(&self, port: u16) -> (PathBuf, PathBuf) {
        let name = format!("{port}.sock");
        (self.directory.join(&name), Path::new(SOCKETS).join(name))
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        for (listener, stop) in self.listeners.drain(..) {
            drop(stop);
            os::stop_listening(&listener);
        }
        self.connections.close();
    }
}

/// Serves connections until `stopped` has lost its sender.
fn accept_all<C>(accept: impl Fn() -> io::Result<C>, stopped: &Receiver<()>, serve: impl Fn(C)) {
    loop {
        match accept() {
            Ok(connection) => serve(connection),
            Err(_) => {
                if stopped.recv_timeout(AFTER_FAILURE) != Err(RecvTimeoutError::Timeout) {
                    return;
                }
            }
        }
    }
}

/// The inner half: listens on each port whose socket is in the sandbox. Returns once every
/// listener is there; the threads end with the process.
pub(super) fn listen_inside(ports: &[u16]) -> io::Result<()> {
    let connections = Connections::default();
    for &port in ports {
        let socket = Path::new(SOCKETS).join(format!("{port}.sock"));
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
                },
            );
        })?;
    }
    Ok(())
}
