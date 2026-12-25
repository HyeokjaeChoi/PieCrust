//! The socket of a served session: who may come in.
//!
//! Three things are between the code in the sandbox and the session, and each of them stops it
//! alone: the sandbox may not connect to a Unix socket, the directory of the socket is out of its
//! reach, and whoever connects must show a token from a file in that directory. The user of the
//! other side is checked too, but the code in the sandbox runs as the same user.
//!
//! Connections have a runtime with a thread of its own. pi can keep the loop of the session busy
//! for seconds, and that must not keep a UI out.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use piecrust_protocol::{
    Hello, Incoming, MAX_HELLO, Places, SessionId, ToSession, ToUi, Token, encode,
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};

/// Connections that have not shown the token yet. More wait in the system's queue.
const MAX_GREETED: usize = 8;
/// One read of a connection.
const READ: usize = 16 << 10;
/// From the connection to the hello. A UI has it ready before it connects.
const HELLO_PATIENCE: Duration = Duration::from_secs(5);

/// A UI that has shown the token.
pub(crate) struct Arrival {
    pub(crate) stream: UnixStream,
    /// Otherwise it understands nothing but the end of the session.
    pub(crate) same_build: bool,
}

/// An open door. Dropping it closes it and takes the token away, unless this process is breaking:
/// a token without a process says so to the UIs.
pub(crate) struct Door {
    socket: PathBuf,
    token: PathBuf,
    /// The one task that accepts. It owns the connections that have not shown the token.
    accepting: JoinSet<()>,
    pub(crate) arrivals: mpsc::Receiver<Arrival>,
    /// The runtime on whose thread everything happens that has to do with a connection.
    pub(crate) sockets: Handle,
}

struct Key {
    token: Token,
    hello: Hello,
    /// The user of this process.
    user: u32,
}

impl Door {
    /// Only for the holder of the session's lock: it removes what a killed process left here.
    pub(crate) fn open(
        places: &Places,
        id: &SessionId,
        hello: Hello,
        sockets: Handle,
    ) -> io::Result<Self> {
        let (socket, token) = (places.socket(id), places.token(id));
        for left in [&socket, &token] {
            match fs::remove_file(left) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        let mut random = [0; 32];
        File::open("/dev/urandom")?.read_exact(&mut random)?;
        let secret = Token::new(random);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&token)?;
        file.write_all(secret.as_str().as_bytes())?;
        let key = Key {
            token: secret,
            hello,
            user: file.metadata()?.uid(),
        };
        let listener = {
            let _context = sockets.enter();
            UnixListener::bind(&socket)?
        };
        let (arrivals_in, arrivals) = mpsc::channel(MAX_GREETED);
        let mut accepting = JoinSet::new();
        accepting.spawn_on(accept(listener, Arc::new(key), arrivals_in), &sockets);
        Ok(Self {
            socket,
            token,
            accepting,
            arrivals,
            sockets,
        })
    }

    /// Nobody comes in any more. Who was still showing the token is turned away.
    pub(crate) fn close(&mut self) {
        self.accepting.abort_all();
        drop(fs::remove_file(&self.socket));
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        self.close();
        if !std::thread::panicking() {
            drop(fs::remove_file(&self.token));
        }
    }
}

async fn accept(listener: UnixListener, key: Arc<Key>, arrivals: mpsc::Sender<Arrival>) {
    let mut greeted = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept(), if greeted.len() < MAX_GREETED => match accepted {
                Ok((stream, _)) => {
                    greeted.spawn(timeout(HELLO_PATIENCE, greet(stream, Arc::clone(&key))));
                }
                Err(_) => no_descriptor().await,
            },
            Some(done) = greeted.join_next() => {
                if let Ok(Ok(Some(arrival))) = done && arrivals.send(arrival).await.is_err() {
                    return;
                }
            }
        }
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "nothing says when a file descriptor is free again"
)]
async fn no_descriptor() {
    sleep(Duration::from_millis(100)).await;
}

/// Lets in who runs as this user and shows the token. The others learn nothing.
async fn greet(mut stream: UnixStream, key: Arc<Key>) -> Option<Arrival> {
    if stream.peer_cred().ok()?.uid() != key.user {
        return None;
    }
    let mut incoming = Incoming::new(MAX_HELLO);
    let mut left = Vec::new();
    let first = receive(&mut stream, &mut incoming, &mut left).await?;
    let ToSession::Hello { hello, token } = first else {
        return None;
    };
    if token != key.token || !left.is_empty() {
        return None;
    }
    let answer = encode(&ToUi::Hello(key.hello.clone())).ok()?;
    stream.write_all(&answer).await.ok()?;
    Some(Arrival {
        stream,
        same_build: hello == key.hello,
    })
}

/// The next message. `None` when the other side has left or sends what is not understood.
/// `left` holds what was read beyond the message, for the next call.
pub(crate) async fn receive(
    stream: &mut (impl AsyncRead + Unpin),
    incoming: &mut Incoming<ToSession>,
    left: &mut Vec<u8>,
) -> Option<ToSession> {
    loop {
        let mut read = &left[..];
        let message = incoming.next(&mut read).ok()?;
        let used = left.len() - read.len();
        left.drain(..used);
        if message.is_some() {
            return message;
        }
        // Nothing is left now, so this holds one read at most.
        left.reserve(READ);
        if stream.read_buf(left).await.ok()? == 0 {
            return None;
        }
    }
}
