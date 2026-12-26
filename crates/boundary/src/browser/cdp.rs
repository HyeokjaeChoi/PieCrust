//! The two pipes to Chrome. Each message on them is one JSON object with a NUL behind it.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{ChildStdin, ChildStdout};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::{io, thread};

use serde_json::{Value, json};
use tokio::sync::mpsc;

/// The bytes of one message. The largest are pictures and the text of a long page.
const LONGEST: u64 = 16 << 20;
/// Orders that Chrome has not taken yet. It takes them at once, unless it hangs.
const ORDERS: usize = 256;
/// What Chrome has said and nobody has read yet.
const MESSAGES: usize = 16;

/// Chrome has ended, hangs, or says what is no message. There is nothing to do but to let it go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Gone;

/// Dropping it closes the pipes, and Chrome ends.
#[derive(Debug)]
pub(super) struct Orders {
    to: SyncSender<String>,
    last: u64,
}

/// What Chrome says. Dropping it closes the pipes too.
#[derive(Debug)]
pub(super) struct Messages(mpsc::Receiver<Value>);

/// Both directions block, so each has a thread of its own.
pub(super) fn open(mut to: ChildStdin, from: ChildStdout) -> io::Result<(Orders, Messages)> {
    let (orders, written) = sync_channel::<String>(ORDERS);
    thread::Builder::new()
        .name("piecrust-to-browser".to_owned())
        .spawn(move || {
            for order in written {
                if to.write_all(order.as_bytes()).is_err() {
                    break;
                }
            }
        })?;
    let (heard, messages) = mpsc::channel(MESSAGES);
    thread::Builder::new()
        .name("piecrust-browser".to_owned())
        .spawn(move || {
            let mut from = BufReader::new(from);
            while let Some(message) = read(&mut from) {
                if heard.blocking_send(message).is_err() {
                    break;
                }
            }
        })?;
    let orders = Orders {
        to: orders,
        last: 0,
    };
    Ok((orders, Messages(messages)))
}

impl Orders {
    /// Tells Chrome to do something, in this tab or as a whole. The number comes back with its
    /// answer.
    pub(super) fn order(
        &mut self,
        session: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<u64, Gone> {
        self.last += 1;
        let mut order = json!({ "id": self.last, "method": method, "params": params });
        if let (Some(session), Some(order)) = (session, order.as_object_mut()) {
            order.insert("sessionId".to_owned(), json!(session));
        }
        // JSON has no NUL in it.
        let sent = self.to.try_send(format!("{order}\0"));
        sent.map(|()| self.last).map_err(|_| Gone)
    }
}

impl Messages {
    /// The next message. May be dropped anywhere.
    pub(super) async fn next(&mut self) -> Result<Value, Gone> {
        self.0.recv().await.ok_or(Gone)
    }
}

/// `None` at the end, and for what is longer than any message or none at all.
fn read(from: &mut impl BufRead) -> Option<Value> {
    let mut message = Vec::new();
    from.take(LONGEST).read_until(0, &mut message).ok()?;
    let (0, message) = message.split_last()? else {
        return None;
    };
    serde_json::from_slice(message).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cp24_message_of_chrome_has_no_end() {
        let mut two: &[u8] = b"{\"id\":1}\0{\"id\":2}\0{\"id\":3}";
        assert_eq!(read(&mut two), Some(json!({ "id": 1 })));
        assert_eq!(read(&mut two), Some(json!({ "id": 2 })));
        // Cut off, and then nothing.
        assert_eq!(read(&mut two), None);
        assert_eq!(read(&mut two), None);
        let mut endless = BufReader::new(io::repeat(b' '));
        assert_eq!(read(&mut endless), None);
        assert_eq!(read(&mut &b"[1\0"[..]), None);
    }
}
