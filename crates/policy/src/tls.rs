//! The first messages of a tunnel: whether the client asks for the host that was checked.
//!
//! A shared edge serves many hosts behind one address and picks one by the server name in
//! the client's TLS hello. So the name in the `CONNECT` line decides where a tunnel goes,
//! and only the name in the hello decides whom the client talks to. They must be the same.
//!
//! Each function gets every byte that has arrived so far and is asked again when there are
//! more. `Ok(None)` asks for more. Any other answer stays what it is, whatever follows.
//! The structures are those of RFC 9846 (TLS 1.3, which replaces RFC 8446), and they are the
//! same in TLS 1.0 to 1.2. What is not understood is refused.

use crate::domain::Host;

/// The longest hello, as one message. Real ones stay under 2 KiB (`client_hellos.txt`).
const MAX_MESSAGE: usize = 16 << 10;
/// The most that is read before an answer is certain, with the heads of all records. It
/// bounds what the proxy holds, and the work of reading it again for every byte.
const MAX_BYTES: usize = 32 << 10;
/// The longest record of any type, which is an encrypted one.
const MAX_RECORD: usize = (16 << 10) + 256;

/// Types of records.
const CHANGE_CIPHER_SPEC: u8 = 20;
const ALERT: u8 = 21;
const HANDSHAKE: u8 = 22;
const APPLICATION_DATA: u8 = 23;

/// Types of handshake messages.
const CLIENT_HELLO: u8 = 1;
const SERVER_HELLO: u8 = 2;

/// Types of extensions. RFC 6066 and RFC 9849 assign them.
const SERVER_NAME: [u8; 2] = [0, 0];
const ENCRYPTED_CLIENT_HELLO: [u8; 2] = [0xfe, 0x0d];

/// The `random` that makes a ServerHello a HelloRetryRequest (RFC 9846, section 4.2.3).
const RETRY: [u8; 32] = [
    0xcf, 0x21, 0xad, 0x74, 0xe5, 0x9a, 0x61, 0x11, 0xbe, 0x1d, 0x8c, 0x02, 0x1e, 0x65, 0xb8, 0x91,
    0xc2, 0xa2, 0x11, 0x16, 0x7a, 0xbb, 0x8c, 0x5e, 0x07, 0x9e, 0x09, 0xe2, 0xc8, 0xa8, 0x33, 0x9c,
];

/// Why a tunnel ends before it has carried anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Not the message that must come here, or not in its form.
    Malformed,
    TooLarge,
    /// The hello does not say which host it is for.
    NoName,
    /// It says it twice. Two servers could each believe another one.
    RepeatedName,
    /// It is for another host than the one that was checked.
    OtherName,
    /// It has an Encrypted ClientHello (RFC 9849), whose real server name only the server can
    /// read. That name could be any host of the same edge. Browsers based on Chromium and
    /// Firefox send a made-up one, called GREASE, to servers that do not support it. It is
    /// made to look like a real one, so it is refused too, and with it these browsers.
    EncryptedHello,
}

impl Refusal {
    /// A record with the fatal alert that comes nearest to the reason. The client has its
    /// answer to `CONNECT` by now, so this is the only message that it still shows.
    pub fn alert(self) -> [u8; 7] {
        let description = match self {
            Self::Malformed | Self::TooLarge => 50, // decode_error
            Self::RepeatedName => 47,               // illegal_parameter
            Self::NoName => 109,                    // missing_extension
            Self::EncryptedHello => 110,            // unsupported_extension
            Self::OtherName => 112,                 // unrecognized_name
        };
        [ALERT, 3, 3, 0, 2, 2, description]
    }
}

/// Reads the client's first message. `Ok(Some(n))` is the only answer that allows: the first
/// `n` bytes are one ClientHello, and `host` is the one server name in it. What follows them
/// must wait for [`server_retries`].
pub fn client_hello(sent: &[u8], host: &Host) -> Result<Option<usize>, Refusal> {
    within_limit(sent, |sent| hello_at(0, sent, host))
}

/// Reads what the client sends after the server asked for a second hello. A server is not
/// bound to compare the two, so the second one could name another host. `Ok(Some(n))` as in
/// [`client_hello`], and with it anything may follow: TLS 1.3 has no third hello.
///
/// Two things may come first: the change of cipher that means nothing in TLS 1.3, and early
/// data, which the server drops because it asked for a second hello.
pub fn second_hello(sent: &[u8], host: &Host) -> Result<Option<usize>, Refusal> {
    within_limit(sent, |sent| {
        let mut rest = sent;
        while let Some(&(CHANGE_CIPHER_SPEC | APPLICATION_DATA)) = rest.first() {
            let Some(record) = record(rest, &[CHANGE_CIPHER_SPEC, APPLICATION_DATA])? else {
                return Ok(None);
            };
            if record.kind == CHANGE_CIPHER_SPEC && record.content != [1] {
                return Err(Refusal::Malformed);
            }
            rest = record.rest;
        }
        hello_at(sent.len() - rest.len(), rest, host)
    })
}

/// Reads the server's answer to the first hello: whether it asks for a second one. Any other
/// ServerHello means that the client says no more in clear that the server takes for a hello.
/// `Err` if it is no answer at all, and then nobody knows.
pub fn server_retries(received: &[u8]) -> Result<Option<bool>, Refusal> {
    within_limit(received, |received| {
        let mut rest = received;
        // A TLS 1.2 server may send a warning first.
        while let Some(&ALERT) = rest.first() {
            let Some(record) = record(rest, &[ALERT])? else {
                return Ok(None);
            };
            rest = record.rest;
        }
        // Type, length and version, and then `random`.
        let Some(Joined { message, .. }) = handshake(rest, 4 + 2 + RETRY.len())? else {
            return Ok(None);
        };
        let mut hello = Fields(&message);
        if hello.take(1)? != [SERVER_HELLO] {
            return Err(Refusal::Malformed);
        }
        hello.take(3 + 2)?;
        Ok(Some(hello.take(RETRY.len())? == RETRY))
    })
}

/// Lets `read` see no more than the limit. If that is not enough for it, nothing is.
fn within_limit<T>(
    bytes: &[u8],
    read: impl FnOnce(&[u8]) -> Result<Option<T>, Refusal>,
) -> Result<Option<T>, Refusal> {
    let seen = bytes.get(..MAX_BYTES).unwrap_or(bytes);
    let answer = read(seen)?;
    if answer.is_none() && seen.len() == MAX_BYTES {
        return Err(Refusal::TooLarge);
    }
    Ok(answer)
}

/// A ClientHello for `host` at the start of `bytes`, and where it ends, with `before` added.
fn hello_at(before: usize, bytes: &[u8], host: &Host) -> Result<Option<usize>, Refusal> {
    let Some(head) = handshake(bytes, 4)? else {
        return Ok(None);
    };
    let mut head = Fields(&head.message);
    if head.take(1)? != [CLIENT_HELLO] {
        return Err(Refusal::Malformed);
    }
    let length = 4 + number(head.take(3)?);
    if length > MAX_MESSAGE {
        return Err(Refusal::TooLarge);
    }
    let Some(Joined { message, rest }) = handshake(bytes, length)? else {
        return Ok(None);
    };
    // The keys can change behind a hello, so it must end with its record.
    if message.len() != length {
        return Err(Refusal::Malformed);
    }
    names(&message, host)?;
    Ok(Some(before + bytes.len() - rest.len()))
}

/// Whether the one server name in a whole ClientHello message is `host`.
fn names(message: &[u8], host: &Host) -> Result<(), Refusal> {
    let mut hello = Fields(message);
    // Type and length, version, and `random`.
    hello.take(4 + 2 + 32)?;
    let session = hello.sized(1)?;
    let ciphers = hello.sized(2)?;
    let compression = hello.sized(1)?;
    if session.len() > 32 || ciphers.is_empty() || ciphers.len() % 2 != 0 || compression.is_empty()
    {
        return Err(Refusal::Malformed);
    }
    if hello.end().is_ok() {
        return Err(Refusal::NoName);
    }
    let mut extensions = Fields(hello.sized(2)?);
    hello.end()?;

    let mut name = None;
    while extensions.end().is_err() {
        let kind = extensions.take(2)?;
        let content = extensions.sized(2)?;
        if kind == ENCRYPTED_CLIENT_HELLO {
            return Err(Refusal::EncryptedHello);
        }
        if kind == SERVER_NAME && name.replace(content).is_some() {
            return Err(Refusal::RepeatedName);
        }
    }
    let mut extension = Fields(name.ok_or(Refusal::NoName)?);
    let mut entries = Fields(extension.sized(2)?);
    extension.end()?;
    // `host_name`, the one type there is.
    if entries.take(1)? != [0] {
        return Err(Refusal::Malformed);
    }
    let name = entries.sized(2)?;
    entries.end().map_err(|_| Refusal::RepeatedName)?;
    if name.eq_ignore_ascii_case(host.to_string().as_bytes()) {
        Ok(())
    } else {
        Err(Refusal::OtherName)
    }
}

struct Record<'a> {
    kind: u8,
    content: &'a [u8],
    rest: &'a [u8],
}

/// The record at the start of `bytes`, which must be of one of these `kinds`. A wrong byte in
/// its head is refused at once, and `None` means that it has not arrived whole.
fn record<'a>(bytes: &'a [u8], kinds: &[u8]) -> Result<Option<Record<'a>>, Refusal> {
    let right = match bytes {
        [] => true,
        [kind, version @ ..] => {
            kinds.contains(kind) && matches!(version, [] | [3] | [3, 1..=3, ..])
        }
    };
    if !right {
        return Err(Refusal::Malformed);
    }
    let Some(([kind, _, _, length @ ..], rest)) = bytes.split_first_chunk::<5>() else {
        return Ok(None);
    };
    let length = number(length);
    if length == 0 || length > MAX_RECORD {
        return Err(Refusal::Malformed);
    }
    let whole = rest.split_at_checked(length);
    Ok(whole.map(|(content, rest)| Record {
        kind: *kind,
        content,
        rest,
    }))
}

/// The contents of some records, and the bytes behind them.
struct Joined<'a> {
    message: Vec<u8>,
    rest: &'a [u8],
}

/// What handshake records at the start of `bytes` hold together, up to the end of the first
/// one that brings it to `least` bytes, and what follows that record.
fn handshake(bytes: &[u8], least: usize) -> Result<Option<Joined<'_>>, Refusal> {
    let (mut message, mut rest) = (Vec::new(), bytes);
    while message.len() < least {
        let Some(record) = record(rest, &[HANDSHAKE])? else {
            return Ok(None);
        };
        message.extend_from_slice(record.content);
        rest = record.rest;
    }
    Ok(Some(Joined { message, rest }))
}

/// Bytes that are read from the front.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], Refusal> {
        let (field, rest) = self.0.split_at_checked(count).ok_or(Refusal::Malformed)?;
        self.0 = rest;
        Ok(field)
    }

    /// A field behind its length, which takes `width` bytes.
    fn sized(&mut self, width: usize) -> Result<&'a [u8], Refusal> {
        let length = number(self.take(width)?);
        self.take(length)
    }

    fn end(&self) -> Result<(), Refusal> {
        self.0.is_empty().then_some(()).ok_or(Refusal::Malformed)
    }
}

/// A number of at most three bytes, the first one highest.
fn number(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .fold(0, |number, byte| (number << 8) + usize::from(*byte))
}
