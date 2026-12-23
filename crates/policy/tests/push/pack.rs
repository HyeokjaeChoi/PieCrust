//! The bytes behind the ref updates, while they arrive and after the last one.

use piecrust_policy::git::{Progress, Refusal};
use piecrust_policy::push::PackReader;

use crate::{EMPTY_PACK, body, reader, update};

/// What `git pack-objects --stdout` of git 2.54.0 writes for a blob with "piecrust\n".
const ONE_OBJECT: &[u8] = b"\x50\x41\x43\x4b\x00\x00\x00\x02\x00\x00\x00\x01\x39\x78\x9c\x2b\
    \xc8\x4c\x4d\x2e\x2a\x2d\x2e\xe1\x02\x00\x12\xaf\x03\x7a\xb8\x4d\
    \x06\xdf\x9f\x22\x69\xa7\x3a\x67\xed\x89\x8c\x28\x19\xd5\x16\x87\
    \xb4\xfb";

fn pack() -> PackReader {
    match reader().read(&body([update("refs/heads/main")])) {
        Ok(Progress::Done(Some(commands), _)) => match commands.decide() {
            Ok(pack) => pack,
            Err(refusal) => unreachable!("{refusal}"),
        },
        other => unreachable!("{other:?}"),
    }
}

/// The size that is asked about, or the refusal.
fn size<'a>(pieces: impl IntoIterator<Item = &'a [u8]>) -> Result<u64, Refusal> {
    let mut pack = pack();
    for piece in pieces {
        pack.add(piece)?;
    }
    Ok(pack.finish()?.push().pack_bytes())
}

#[test]
fn cp02_pack_of_git_is_refused_or_has_another_size() {
    for (pack, bytes) in [(EMPTY_PACK.as_slice(), 32), (ONE_OBJECT, 50)] {
        for size_of_a_piece in 1..=pack.len() {
            assert_eq!(size(pack.chunks(size_of_a_piece)), Ok(bytes));
        }
        assert_eq!(size([b"", pack, b""]), Ok(bytes));
    }
}

#[test]
fn cp01_something_else_than_one_whole_pack_is_asked_about() {
    for pack in [EMPTY_PACK.as_slice(), ONE_OBJECT] {
        // Cut short anywhere, or nothing at all.
        for end in 0..pack.len() {
            let (start, _) = pack.split_at(end);
            assert_eq!(size([start]), Err(Refusal::Pack), "{end}");
        }
        for place in 0..pack.len() {
            let mut changed = pack.to_vec();
            changed.splice(place..=place, pack.get(place).map(|byte| byte ^ 1));
            assert_eq!(size([changed.as_slice()]), Err(Refusal::Pack), "{place}");
        }
        // Behind it a byte, a second pack, or a second push.
        let push = [body([update("refs/heads/other")]), pack.to_vec()].concat();
        for more in [b"\0".as_slice(), b"\n", pack, &push] {
            assert_eq!(size([pack, more]), Err(Refusal::Pack));
        }
    }
    // The checksum of each is right. It is from Python's `hashlib`.
    let broken: [&[u8]; 5] = [
        // Version 3.
        b"PACK\0\0\0\x03\0\0\0\0\
          \x2f\xa6\x1e\x7a\xe3\xad\x3d\x91\x01\x55\x34\xaa\xed\xad\xd4\x22\xd4\xa3\x92\x9b",
        // Another byte order.
        b"PACK\x02\0\0\0\0\0\0\0\
          \x41\xee\x28\xe8\x73\xc6\xc0\x9a\x6f\x06\x0a\x53\x96\x80\x95\x94\x31\xa3\xe3\xf7",
        // Another name.
        b"KCAP\0\0\0\x02\0\0\0\0\
          \xad\x4c\x34\x64\x06\xf8\x61\x3e\xcd\x35\x90\xe6\xd8\x34\x36\xe0\x75\xe2\x36\x05",
        // No number of objects.
        b"PACK\0\0\0\x02\
          \xf5\x1a\x06\x60\xd5\x87\xaa\x23\xb0\xf3\x82\xec\x32\x37\x71\x99\xe3\x91\xc5\xa0",
        // Half a number of objects.
        b"PACK\0\0\0\x02\0\0\0\
          \x2d\xd6\xd1\xb5\x77\x1d\xea\x85\xe6\xf9\xfc\x10\x17\x26\xc1\xb6\xd6\x59\x95\x76",
    ];
    for broken in broken {
        assert_eq!(size([broken]), Err(Refusal::Pack), "{broken:?}");
    }
}

/// Nobody has to store 2 GiB to find out that they are refused.
#[test]
fn cp01_refusal_waits_for_the_end_of_the_pack() {
    for start in [b"X".as_slice(), b"PACX", b"PACK\0\0\0\x03", b"0000"] {
        assert_eq!(pack().add(start), Err(Refusal::Pack), "{start:?}");
    }
    // If nothing is counted, stop here and not after a checksum over 2 GiB.
    assert_eq!(size([EMPTY_PACK.as_slice()]), Ok(32));
    // The system gives these bytes without memory behind them until somebody reads them.
    let zeros = vec![0; 2 << 30];
    let mut pack = pack();
    assert_eq!(pack.add(EMPTY_PACK), Ok(()));
    assert_eq!(pack.add(&zeros), Err(Refusal::Pack));
    // A caller who missed that has no push either.
    assert_eq!(pack.finish().map(|_| ()), Err(Refusal::Pack));
}
