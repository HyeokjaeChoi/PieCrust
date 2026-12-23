//! Messages as JSON in frames. A frame is its length in four bytes, big-endian, and as many bytes
//! of the message. The top bit of the length says that the message goes on in the next frame.

use std::marker::PhantomData;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Bytes of one frame, without its length.
pub const MAX_FRAME: usize = 1 << 20;
const MORE: u32 = 1 << 31;

/// Why a connection must end. Nothing after it can be understood.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Broken {
    /// A frame or a message is longer than it may be, or a frame is empty.
    Length,
    /// It is not a message of this protocol, or none that JSON can hold.
    Message,
}

impl std::fmt::Display for Broken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Length => "a message of a length that is not allowed",
            Self::Message => "a message that is not understood",
        })
    }
}

impl std::error::Error for Broken {}

/// The bytes of one message, ready to be written.
pub fn encode(message: &impl Serialize) -> Result<Vec<u8>, Broken> {
    let json = serde_json::to_vec(message).map_err(|_| Broken::Message)?;
    let mut frames = Vec::with_capacity(json.len() + 4 * (json.len() / MAX_FRAME + 1));
    let mut chunks = json.chunks(MAX_FRAME).peekable();
    while let Some(chunk) = chunks.next() {
        let length = u32::try_from(chunk.len()).map_err(|_| Broken::Length)?;
        let more = if chunks.peek().is_some() { MORE } else { 0 };
        frames.extend((length | more).to_be_bytes());
        frames.extend(chunk);
    }
    Ok(frames)
}

/// Puts messages together from reads that cut them anywhere. It holds what has arrived of one
/// message, never what a length only promises.
#[derive(Debug)]
pub struct Incoming<T> {
    limit: usize,
    /// The bytes of the length that have arrived.
    head: Vec<u8>,
    /// Bytes of the frame that are missing, and whether another frame follows it. `None` while the
    /// length itself is not whole.
    frame: Option<(usize, bool)>,
    message: Vec<u8>,
    kind: PhantomData<fn() -> T>,
}

impl<T: DeserializeOwned> Incoming<T> {
    /// `limit` is in bytes for one message, over all its frames.
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            head: Vec::new(),
            frame: None,
            message: Vec::new(),
            kind: PhantomData,
        }
    }

    /// Holds from the next message on.
    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
    }

    /// Takes bytes off the front of `read` until a message is whole. `None` when `read` is used up.
    pub fn next(&mut self, read: &mut &[u8]) -> Result<Option<T>, Broken> {
        loop {
            let Some((missing, more)) = self.frame else {
                self.head.extend(take(read, 4 - self.head.len()));
                let Ok(head) = <[u8; 4]>::try_from(&*self.head) else {
                    return Ok(None);
                };
                self.head.clear();
                let head = u32::from_be_bytes(head);
                let length = usize::try_from(head & !MORE).map_err(|_| Broken::Length)?;
                let fits = length <= MAX_FRAME && self.message.len() + length <= self.limit;
                if length == 0 || !fits {
                    return Err(Broken::Length);
                }
                self.frame = Some((length, head & MORE != 0));
                continue;
            };
            let arrived = take(read, missing);
            self.message.extend(arrived);
            if arrived.len() < missing {
                self.frame = Some((missing - arrived.len(), more));
                return Ok(None);
            }
            self.frame = None;
            if !more {
                let message = std::mem::take(&mut self.message);
                let message = serde_json::from_slice(&message);
                return message.map(Some).map_err(|_| Broken::Message);
            }
        }
    }
}

/// The first `count` bytes, or all there are.
fn take<'a>(read: &mut &'a [u8], count: usize) -> &'a [u8] {
    let (taken, rest) = read.split_at_checked(count).unwrap_or((read, &[]));
    *read = rest;
    taken
}
