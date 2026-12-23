//! The first messages of a tunnel: whether the client asks for the host that was checked.
//!
//! The hellos are built here from the structures in RFC 9846 (TLS 1.3), RFC 6066 (the
//! server name) and RFC 9849 (Encrypted ClientHello), or were sent by real programs.
#![expect(
    clippy::unwrap_used,
    reason = "clippy exempts test functions, but not the helpers they share"
)]

use piecrust_policy::domain::Host;
use piecrust_policy::tls::{Refusal, client_hello, second_hello, server_retries};
use proptest::collection::vec;
use proptest::prelude::{Just, Strategy, any};
use proptest::{prop_assert, prop_assert_eq, prop_oneof};

use crate::Fixture;
use crate::properties::forall;

const NAME: &str = "allowed.example";
const SERVER_NAME: u16 = 0;
const PADDING: u16 = 21;
const ENCRYPTED: u16 = 0xfe0d;
/// `printf HelloRetryRequest | shasum -a 256`, and RFC 9846, section 4.2.3.
const RETRY: &str = "cf21ad74e59a6111be1d8c021e65b891c2a211167abb8c5e079e09e2c8a8339c";

fn host() -> Host {
    Host::parse(NAME).unwrap()
}

fn check(sent: &[u8]) -> Result<Option<usize>, Refusal> {
    client_hello(sent, &host())
}

fn bytes(hex: &str) -> Vec<u8> {
    let digit = |c: u8| char::from(c).to_digit(16).unwrap();
    hex.as_bytes()
        .chunks(2)
        .map(|pair| u8::try_from(digit(pair[0]) << 4 | digit(pair[1])).unwrap())
        .collect()
}

/// `content` behind its length in `width` bytes.
fn sized(width: usize, content: &[u8]) -> Vec<u8> {
    let length = u32::try_from(content.len()).unwrap().to_be_bytes();
    [&length[4 - width..], content].concat()
}

fn extension(kind: u16, content: &[u8]) -> Vec<u8> {
    [kind.to_be_bytes().to_vec(), sized(2, content)].concat()
}

/// The server name extension with a list of these entries: type and name.
fn names(entries: &[(u8, &str)]) -> Vec<u8> {
    let entries = entries
        .iter()
        .flat_map(|(kind, name)| [vec![*kind], sized(2, name.as_bytes())].concat());
    extension(SERVER_NAME, &sized(2, &entries.collect::<Vec<_>>()))
}

/// What a ClientHello holds in front of its extensions.
#[derive(Debug, Clone)]
struct Front {
    session: Vec<u8>,
    ciphers: Vec<u8>,
    compression: Vec<u8>,
}

fn front() -> Front {
    Front {
        session: vec![7; 32],
        ciphers: vec![0x13, 0x01],
        compression: vec![0],
    }
}

fn message(kind: u8, body: &[u8]) -> Vec<u8> {
    [vec![kind], sized(3, body)].concat()
}

/// A ClientHello message. `extensions` is the whole block with its length, or nothing.
fn hello_message(front: &Front, extensions: &[u8]) -> Vec<u8> {
    let body = [
        &[3, 3][..],
        &[0xab; 32],
        &sized(1, &front.session),
        &sized(2, &front.ciphers),
        &sized(1, &front.compression),
        extensions,
    ];
    message(1, &body.concat())
}

fn record(kind: u8, content: &[u8]) -> Vec<u8> {
    [vec![kind, 3, 1], sized(2, content)].concat()
}

/// `message` in handshake records of `size` bytes, the last one shorter.
fn records(message: &[u8], size: usize) -> Vec<u8> {
    message
        .chunks(size)
        .flat_map(|part| record(22, part))
        .collect()
}

/// A ClientHello in one record with these extensions.
fn hello(extensions: &[Vec<u8>]) -> Vec<u8> {
    let block = sized(2, &extensions.concat());
    records(&hello_message(&front(), &block), 1 << 14)
}

fn hello_for(name: &str) -> Vec<u8> {
    hello(&[names(&[(0, name)])])
}

#[test]
fn cp07_hello_that_names_another_host_passes() {
    for same in [NAME, "ALLOWED.example", "Allowed.Example"] {
        let sent = hello_for(same);
        assert_eq!(check(&sent), Ok(Some(sent.len())), "{same}");
    }
    // The host as the policy or the request line may spell it.
    let sent = hello_for(NAME);
    let spelled = Host::parse("ALLOWED.Example.").unwrap();
    assert_eq!(client_hello(&sent, &spelled), Ok(Some(sent.len())));

    for other in [
        "api.anthropic.com",
        "denied.example",
        "sub.allowed.example",
        "example",
        "allowed.exampl",
        "allowed.examples",
        "allowed.example.evil.example",
        "xallowed.example",
        // RFC 6066 wants no dot at the end, and a server may read it as another name.
        "allowed.example.",
        "allowed.example:443",
        "allowed.example\0",
        "allowed.example\0.evil.example",
        " allowed.example",
        "*.example",
        "93.184.216.34",
        "",
    ] {
        assert_eq!(check(&hello_for(other)), Err(Refusal::OtherName), "{other}");
    }
}

#[test]
fn cp07_hello_without_a_server_name_passes() {
    // No block of extensions, an empty one, and others only. 0x0a0a stands for the made-up
    // extensions that browsers send to keep servers tolerant.
    let none = records(&hello_message(&front(), &[]), 1 << 14);
    let others = hello(&[extension(PADDING, &[0; 40]), extension(0x0a0a, &[])]);
    for sent in [none, hello(&[]), others] {
        assert_eq!(check(&sent), Err(Refusal::NoName));
    }
}

#[test]
fn cp07_hello_with_a_repeated_server_name_passes() {
    let (right, wrong) = (names(&[(0, NAME)]), names(&[(0, "denied.example")]));
    let padding = extension(PADDING, &[0; 3]);
    for extensions in [
        vec![right.clone(), right.clone()],
        vec![right.clone(), wrong.clone()],
        vec![wrong.clone(), right.clone()],
        vec![right.clone(), padding, wrong],
        // Two entries in one list, the second of any type.
        vec![names(&[(0, NAME), (0, NAME)])],
        vec![names(&[(0, NAME), (0, "denied.example")])],
        vec![names(&[(0, "denied.example"), (0, NAME)])],
        vec![names(&[(0, NAME), (1, "denied.example")])],
    ] {
        assert_eq!(check(&hello(&extensions)), Err(Refusal::RepeatedName));
    }
}

#[test]
fn cp07_hello_with_an_encrypted_hello_passes() {
    // RFC 9849, section 5: an outer hello has type 0, a cipher suite, a config id, an
    // encapsulated key and a payload. GREASE has the same form with random bytes.
    let outer = [
        vec![0, 0, 1, 0, 1, 42],
        sized(2, &[9; 32]),
        sized(2, &[5; 144]),
    ];
    let name = names(&[(0, NAME)]);
    for content in [outer.concat(), vec![1], Vec::new()] {
        let encrypted = extension(ENCRYPTED, &content);
        for extensions in [
            vec![name.clone(), encrypted.clone()],
            vec![encrypted.clone(), name.clone()],
            // Alone: the reason to give is the one that the user can act on.
            vec![encrypted.clone()],
            vec![encrypted.clone(), names(&[(0, "denied.example")])],
        ] {
            assert_eq!(check(&hello(&extensions)), Err(Refusal::EncryptedHello));
        }
    }
    // Its neighbours are other extensions.
    let sent = hello(&[name, extension(0xfe0c, &[]), extension(0xfe0e, &[])]);
    assert_eq!(check(&sent), Ok(Some(sent.len())));
}

#[test]
fn cp07_first_message_that_is_not_a_client_hello_passes() {
    // Refused at the byte that shows it, without waiting for more.
    for sent in [
        &b"G"[..],
        b"GET / HTTP/1.1\r\n",
        b"SSH-2.0-OpenSSH_10.0\r\n",
        b"PRI * HTTP/2.0\r\n",
        b"\0",
        b"\xff",
        // A hello of SSL 2, an alert, a change of cipher, application data, a heartbeat.
        b"\x80",
        b"\x15",
        b"\x14",
        b"\x17",
        b"\x18",
        // SSL 3 and versions that do not exist.
        b"\x16\x02",
        b"\x16\x04",
        b"\x16\x03\x00",
        b"\x16\x03\x04",
        // An empty record, and one beyond any limit.
        b"\x16\x03\x01\x00\x00",
        b"\x16\x03\x01\x41\x01",
        b"\x16\x03\x01\xff\xff",
    ] {
        assert_eq!(check(sent), Err(Refusal::Malformed), "{sent:x?}");
    }
    for version in 1..=3 {
        assert_eq!(check(&[22, 3, version]), Ok(None));
        let mut sent = hello_for(NAME);
        sent[2] = version;
        assert_eq!(check(&sent), Ok(Some(sent.len())));
    }
    // Other handshake messages, whole and with the right name inside.
    let whole = hello_for(NAME);
    for kind in [0, 2, 4, 11, 254] {
        let mut sent = whole.clone();
        sent[5] = kind;
        assert_eq!(check(&sent), Err(Refusal::Malformed), "{kind}");
    }
    // Another record inside a hello that is cut in two.
    let message = &whole[5..];
    for kind in [20, 21, 23] {
        let parts = [
            record(22, &message[..50]),
            record(kind, &[1]),
            record(22, &message[50..]),
        ];
        assert_eq!(check(&parts.concat()), Err(Refusal::Malformed), "{kind}");
    }
}

#[test]
fn cp07_hello_that_cannot_be_parsed_passes() {
    let name = names(&[(0, NAME)]);
    let malformed = |sent: &[u8], what: &str| {
        assert_eq!(check(sent), Err(Refusal::Malformed), "{what}");
    };

    // More in the record than the message: a second message, or one byte.
    let block = sized(2, &name);
    let good = hello_message(&front(), &block);
    for more in [&[0][..], &good] {
        malformed(&records(&[&good[..], more].concat(), 1 << 14), "more");
        let split = [
            record(22, &good[..9]),
            record(22, &[&good[9..], more].concat()),
        ];
        malformed(&split.concat(), "more in a later record");
    }
    // The block of extensions ends before the message or after it.
    malformed(
        &records(
            &hello_message(&front(), &[&block[..], &[0]].concat()),
            1 << 14,
        ),
        "a byte behind the extensions",
    );
    for (cut, what) in [(1, "a cut block"), (block.len() - 1, "half a length")] {
        let block = &block[..block.len() - cut];
        malformed(&records(&hello_message(&front(), block), 1 << 14), what);
    }
    // An extension that is longer than the block, or that is cut in its head.
    for cut in 1..name.len() {
        let block = sized(2, &name[..name.len() - cut]);
        malformed(&records(&hello_message(&front(), &block), 1 << 14), "cut");
    }
    // The fields in front.
    for (front, what) in [
        (
            Front {
                session: vec![7; 33],
                ..front()
            },
            "a long session id",
        ),
        (
            Front {
                ciphers: vec![],
                ..front()
            },
            "no cipher",
        ),
        (
            Front {
                ciphers: vec![0x13, 0x01, 0x13],
                ..front()
            },
            "half a cipher",
        ),
        (
            Front {
                compression: vec![],
                ..front()
            },
            "no compression method",
        ),
    ] {
        malformed(&records(&hello_message(&front, &block), 1 << 14), what);
    }
    // Every shorter message with a length that is right for it.
    let body = &good[4..];
    for length in 0..body.len() {
        let refused = check(&records(&message(1, &body[..length]), 1 << 14));
        let without_extensions = body.len() - block.len();
        let expected = if length == without_extensions {
            Refusal::NoName
        } else {
            Refusal::Malformed
        };
        assert_eq!(refused, Err(expected), "{length}");
    }
    // The list of names.
    let entry = [vec![0], sized(2, NAME.as_bytes())].concat();
    for (content, what) in [
        (vec![], "nothing"),
        (vec![0], "half a length"),
        (sized(2, &[]), "an empty list"),
        (sized(2, &entry[..2]), "an entry without its length"),
        (sized(2, &entry[..entry.len() - 1]), "a cut name"),
        ([sized(2, &entry), vec![0]].concat(), "a byte behind"),
        (sized(2, &[&[1], &entry[1..]].concat()), "another type"),
    ] {
        malformed(&hello(&[extension(SERVER_NAME, &content)]), what);
    }
    // An empty session id, more ciphers and more compression methods are fine.
    let other = Front {
        session: vec![],
        ciphers: vec![0x13; 200],
        compression: vec![1, 0],
    };
    let sent = records(&hello_message(&other, &block), 1 << 14);
    assert_eq!(check(&sent), Ok(Some(sent.len())));
}

/// A hello for the right host whose message is `length` bytes long.
fn hello_message_of(length: usize) -> Vec<u8> {
    let name = names(&[(0, NAME)]);
    let bare = hello_message(&front(), &sized(2, &name)).len();
    let padding = extension(PADDING, &vec![0; length - bare - 4]);
    let message = hello_message(&front(), &sized(2, &[name, padding].concat()));
    assert_eq!(message.len(), length);
    message
}

#[test]
fn cp07_hello_larger_than_the_limit_is_waited_for() {
    // 16 KiB for the message.
    let largest = records(&hello_message_of(16 << 10), 1 << 14);
    assert_eq!(check(&largest), Ok(Some(largest.len())));
    let larger = records(&hello_message_of((16 << 10) + 1), 1 << 14);
    assert_eq!(check(&larger), Err(Refusal::TooLarge));
    // Told from the length that it announces, before the rest arrives.
    assert_eq!(check(&record(22, &[1, 0, 0x3f, 0xfc])), Ok(None));
    assert_eq!(
        check(&record(22, &[1, 0, 0x3f, 0xfd])),
        Err(Refusal::TooLarge)
    );
    assert_eq!(
        check(&record(22, &[1, 0xff, 0xff, 0xff])),
        Err(Refusal::TooLarge)
    );

    // 32 KiB for its records. One byte in each makes six of every byte.
    let message = hello_message_of(6003);
    let (small, large) = message.split_at(5352);
    let exactly = [records(small, 1), record(22, large)].concat();
    assert_eq!(exactly.len(), 32 << 10);
    assert_eq!(check(&exactly), Ok(Some(32 << 10)));
    let endless = records(&message, 1);
    assert_eq!(check(&endless[..(32 << 10) - 1]), Ok(None));
    assert_eq!(check(&endless[..32 << 10]), Err(Refusal::TooLarge));
    assert_eq!(check(&endless), Err(Refusal::TooLarge));
}

/// Any hello whose verdict is known from how it was made, and that verdict.
fn known() -> impl Strategy<Value = (Vec<u8>, Result<(), Refusal>)> {
    let front = (vec(any::<u8>(), 0..=32), 1..80usize, vec(any::<u8>(), 1..9)).prop_map(
        |(session, ciphers, compression)| Front {
            session,
            ciphers: vec![0x13; 2 * ciphers],
            compression,
        },
    );
    let decided = prop_oneof![
        Just((vec![names(&[(0, NAME)])], Ok(()))),
        Just((
            vec![names(&[(0, "other.example")])],
            Err(Refusal::OtherName)
        )),
        Just((vec![], Err(Refusal::NoName))),
        Just((vec![names(&[(0, NAME)]); 2], Err(Refusal::RepeatedName))),
        Just((
            vec![names(&[(0, NAME)]), extension(ENCRYPTED, &[0; 9])],
            Err(Refusal::EncryptedHello)
        )),
    ];
    // Extensions that say nothing here, in front of, between and behind the others.
    let kind = any::<u16>().prop_filter("decides", |kind| ![SERVER_NAME, ENCRYPTED].contains(kind));
    let other =
        (kind, vec(any::<u8>(), 0..60)).prop_map(|(kind, content)| extension(kind, &content));
    let others = vec((any::<usize>(), other), 0..8);
    (front, decided, others).prop_map(|(front, (mut extensions, verdict), others)| {
        for (place, other) in others {
            extensions.insert(place % (extensions.len() + 1), other);
        }
        let block = sized(2, &extensions.concat());
        (hello_message(&front, &block), verdict)
    })
}

#[test]
fn cp07_hello_split_into_records_is_read_differently() -> Fixture {
    let sizes = prop_oneof![1..40usize, 1..2000usize];
    forall(
        (known(), sizes, vec(any::<u8>(), 0..40)),
        |((message, verdict), size, more)| {
            let mut sent = records(&message, size);
            let length = sent.len();
            sent.extend(more);
            prop_assert_eq!(check(&sent), verdict.map(|()| Some(length)));
            Ok(())
        },
    )
}

#[test]
fn cp07_unfinished_hello_passes() -> Fixture {
    // Every beginning of a hello, wherever its records are cut. Also of one that will be
    // refused: its name is not known yet.
    let sizes = prop_oneof![1..40usize, 1..2000usize];
    forall(
        (known(), sizes, any::<usize>()),
        |((message, _), size, cut)| {
            let sent = records(&message, size);
            prop_assert_eq!(check(&sent[..cut % sent.len()]), Ok(None));
            Ok(())
        },
    )?;
    for (tool, sent) in recorded() {
        for cut in 0..sent.len() {
            assert_eq!(check(&sent[..cut]), Ok(None), "{tool} {cut}");
        }
    }
    Ok(())
}

/// Bytes that are nearly a hello: some changed, some taken out, some put behind.
fn damaged() -> impl Strategy<Value = Vec<u8>> {
    let changes = vec((any::<usize>(), any::<u8>()), 0..4);
    let cut = proptest::option::weighted(0.3, any::<usize>());
    let near = (known(), 1..200usize, changes, cut, vec(any::<u8>(), 0..20)).prop_map(
        |((message, _), size, changes, cut, more)| {
            let mut sent = records(&message, size);
            for (place, byte) in changes {
                // The front is where every length and type of the records is.
                let place = if place % 2 == 0 {
                    place % sent.len().min(60)
                } else {
                    place % sent.len()
                };
                sent[place] = byte;
            }
            if let Some(cut) = cut {
                sent.remove(cut % sent.len());
            }
            sent.extend(more);
            sent
        },
    );
    prop_oneof![1 => vec(any::<u8>(), 0..300), 6 => near]
}

#[test]
fn cp07_refused_hello_passes_once_more_bytes_arrive() -> Fixture {
    // The proxy asks again after every read, so an answer must stay what it was. It must
    // not depend on how the bytes arrive either, and never claim bytes that are not there.
    let first: fn(&[u8]) -> Result<Option<usize>, Refusal> = check;
    let second: fn(&[u8]) -> Result<Option<usize>, Refusal> = |sent| second_hello(sent, &host());
    let retries: fn(&[u8]) -> Result<Option<usize>, Refusal> =
        |sent| server_retries(sent).map(|retries| retries.map(usize::from));
    for ask in [first, second, retries] {
        forall((damaged(), any::<usize>()), |(sent, cut)| {
            let (before, after) = (ask(&sent[..cut % (sent.len() + 1)]), ask(&sent));
            prop_assert!(
                before == Ok(None) || before == after,
                "{before:?} {after:?}"
            );
            prop_assert!(after.is_err() || after.unwrap() <= Some(sent.len().max(1)));
            Ok(())
        })?;
    }
    Ok(())
}

/// The first record of each program, by name and version.
fn recorded() -> Vec<(&'static str, Vec<u8>)> {
    include_str!("../fixtures/client_hellos.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| line.split_once('\t').unwrap())
        .map(|(tool, hex)| (tool, bytes(hex)))
        .collect()
}

#[test]
fn cp07_hello_that_a_real_tool_sends_is_refused() {
    let recorded = recorded();
    assert_eq!(recorded.len(), 14);
    for (tool, sent) in recorded {
        // Chrome sends a made-up Encrypted ClientHello to every server.
        let expected = if tool.contains("Chrome") {
            Err(Refusal::EncryptedHello)
        } else {
            Ok(Some(sent.len()))
        };
        assert_eq!(check(&sent), expected, "{tool}");
        let elsewhere = Host::parse("other.example").unwrap();
        assert!(client_hello(&sent, &elsewhere).is_err(), "{tool}");
    }
}

#[test]
fn cp07_second_hello_after_a_retry_names_another_host() {
    let second = |sent: &[u8]| second_hello(sent, &host());
    let good = hello_for(NAME);
    // What RFC 9846 lets come first: the change of cipher of the compatibility mode, and
    // early data, which the server drops.
    let (change, early) = (record(20, &[1]), record(23, &[0xee; 700]));
    for before in [
        vec![],
        change.clone(),
        early.clone(),
        [&change[..], &early, &early, &change].concat(),
    ] {
        let sent = [&before[..], &good].concat();
        assert_eq!(second(&sent), Ok(Some(sent.len())));
        // Behind it anything may follow.
        assert_eq!(second(&[&sent[..], b"any"].concat()), Ok(Some(sent.len())));
        for cut in 0..sent.len() {
            assert_eq!(second(&sent[..cut]), Ok(None), "{cut}");
        }
        for (hello, refusal) in [
            (hello_for("api.anthropic.com"), Refusal::OtherName),
            (hello(&[]), Refusal::NoName),
            (
                hello(&[names(&[(0, NAME)]), extension(ENCRYPTED, &[1])]),
                Refusal::EncryptedHello,
            ),
            (record(21, &[2, 0]), Refusal::Malformed),
            (b"GET / HTTP/1.1".to_vec(), Refusal::Malformed),
            (record(22, &[20, 0, 0, 1, 0]), Refusal::Malformed),
        ] {
            assert_eq!(second(&[&before[..], &hello].concat()), Err(refusal));
        }
    }
    // Any other change of cipher, and one inside the hello.
    for change in [&[0][..], &[2], &[1, 1]] {
        assert_eq!(second(&record(20, change)), Err(Refusal::Malformed));
    }
    let cut = [record(22, &good[5..50]), change, record(22, &good[50..])].concat();
    assert_eq!(second(&cut), Err(Refusal::Malformed));
    // The largest record of early data is read, and the next size is not.
    assert_eq!(second(&record(23, &vec![0; (16 << 10) + 256])), Ok(None));
    assert_eq!(second(&[23, 3, 3, 0x41, 1]), Err(Refusal::Malformed));
    // Early data without an end, up to the same limit as the first hello.
    let endless = record(23, &[0; 1019]).repeat(33);
    assert_eq!(second(&endless[..(32 << 10) - 1]), Ok(None));
    assert_eq!(second(&endless[..32 << 10]), Err(Refusal::TooLarge));
    // None of this may come before the first hello.
    for first in [record(20, &[1]), early] {
        assert_eq!(
            check(&[&first[..], &good].concat()),
            Err(Refusal::Malformed)
        );
    }
}

/// A ServerHello message with this `random`: a version, the random, an empty session id,
/// a cipher suite and no compression.
fn server_hello(random: &[u8]) -> Vec<u8> {
    message(2, &[&[3, 3][..], random, &[0, 0x13, 0x01, 0]].concat())
}

#[test]
fn cp07_server_that_asks_for_a_second_hello_is_not_noticed() {
    let retry = server_hello(&bytes(RETRY));
    let mut nearly = bytes(RETRY);
    nearly[31] ^= 1;
    let mut other = bytes(RETRY);
    other[0] ^= 1;
    for (message, retries) in [
        (&retry, true),
        (&server_hello(&nearly), false),
        (&server_hello(&other), false),
        (&server_hello(&[0xab; 32]), false),
    ] {
        for size in [1, 5, 37, 38, 39, 1 << 14] {
            // A warning may come first, as from a TLS 1.2 server that does not know the name.
            for before in [
                vec![],
                record(21, &[1, 112]),
                record(21, &[1, 112]).repeat(2),
            ] {
                let received = [&before[..], &records(message, size)].concat();
                assert_eq!(server_retries(&received), Ok(Some(retries)), "{size}");
                let answer = [&received[..], b"any"].concat();
                assert_eq!(server_retries(&answer), Ok(Some(retries)), "{size}");
            }
        }
        // Known once the random is there, whatever the rest of the message is.
        let received = record(22, message);
        for cut in 0..received.len() {
            assert_eq!(server_retries(&received[..cut]), Ok(None), "{cut}");
        }
        assert_eq!(server_retries(&record(22, &message[..37])), Ok(None));
        assert_eq!(
            server_retries(&record(22, &message[..38])),
            Ok(Some(retries))
        );
        // TLS 1.2 puts its next messages into the same record.
        let more = [&message[..], &retry].concat();
        assert_eq!(server_retries(&record(22, &more)), Ok(Some(retries)));
    }
    // Anything else could hide the question from this module, so the tunnel ends.
    let alerts = record(21, &[1, 112]);
    for received in [
        b"HTTP/1.1 400 Bad Request\r\n".to_vec(),
        record(20, &[1]),
        record(23, &[0; 60]),
        record(22, &[&[1], &retry[1..]].concat()),
        record(22, &[&[11], &retry[1..]].concat()),
        [alerts.clone(), record(23, &[0; 60])].concat(),
    ] {
        assert_eq!(server_retries(&received), Err(Refusal::Malformed));
    }
    let endless = alerts.repeat(5000);
    assert_eq!(server_retries(&endless[..(32 << 10) - 1]), Ok(None));
    assert_eq!(server_retries(&endless), Err(Refusal::TooLarge));
}

#[test]
fn cp07_client_is_not_told_why_its_hello_was_refused() {
    // A fatal alert of RFC 9846, section 6: type 21, version 3.3, two bytes, level 2, and
    // the number that RFC 9846 gives the description.
    for (refusal, description) in [
        (Refusal::Malformed, 50),
        (Refusal::TooLarge, 50),
        (Refusal::RepeatedName, 47),
        (Refusal::NoName, 109),
        (Refusal::EncryptedHello, 110),
        (Refusal::OtherName, 112),
    ] {
        assert_eq!(refusal.alert(), [21, 3, 3, 0, 2, 2, description]);
    }
}
