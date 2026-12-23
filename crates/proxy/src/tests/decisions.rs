//! The proxy credential: how it is encoded and how it is compared.

use std::fmt::Debug;

use proptest::prelude::{Strategy, any};
use proptest::prop_assert;
use proptest::test_runner::{Config, RngSeed, TestCaseError, TestRunner};

use crate::{base64, same};

fn forall<S: Strategy>(strategy: S, property: impl Fn(S::Value) -> Result<(), TestCaseError>)
where
    S::Value: Debug,
{
    // The same run every time. To search further, raise `PROPTEST_CASES` or set another
    // `PROPTEST_RNG_SEED`; proptest reads both into its default configuration.
    let from_environment = Config::default();
    let config = Config {
        cases: from_environment.cases.max(4096),
        rng_seed: match from_environment.rng_seed {
            RngSeed::Random => RngSeed::Fixed(0x0C07),
            RngSeed::Fixed(seed) => RngSeed::Fixed(seed),
        },
        failure_persistence: None,
        ..from_environment
    };
    TestRunner::new(config).run(&strategy, property).unwrap();
}

// ---------------------------------------------------------------------------------------
// The token
// ---------------------------------------------------------------------------------------

#[test]
fn cp07_proxy_credential_is_not_the_one_a_tool_computes() {
    // RFC 4648, section 10, and the example of RFC 7617.
    for (bytes, encoded) in [
        ("", ""),
        ("f", "Zg=="),
        ("fo", "Zm8="),
        ("foo", "Zm9v"),
        ("foob", "Zm9vYg=="),
        ("fooba", "Zm9vYmE="),
        ("foobar", "Zm9vYmFy"),
        ("Aladdin:open sesame", "QWxhZGRpbjpvcGVuIHNlc2FtZQ=="),
    ] {
        assert_eq!(base64(bytes.as_bytes()), encoded);
    }
    // All sixty-four symbols.
    assert_eq!(
        base64(&[
            0x00, 0x10, 0x83, 0x10, 0x51, 0x87, 0x20, 0x92, 0x8b, 0x30, 0xd3, 0x8f
        ]),
        "ABCDEFGHIJKLMNOP"
    );
    assert_eq!(
        base64(&[
            0x41, 0x14, 0x93, 0x51, 0x55, 0x97, 0x61, 0x96, 0x9b, 0x71, 0xd7, 0x9f
        ]),
        "QRSTUVWXYZabcdef"
    );
    assert_eq!(
        base64(&[
            0x82, 0x18, 0xa3, 0x92, 0x59, 0xa7, 0xa2, 0x9a, 0xab, 0xb2, 0xdb, 0xaf
        ]),
        "ghijklmnopqrstuv"
    );
    assert_eq!(
        base64(&[
            0xc3, 0x1c, 0xb3, 0xd3, 0x5d, 0xb7, 0xe3, 0x9e, 0xbb, 0xf3, 0xdf, 0xbf
        ]),
        "wxyz0123456789+/"
    );
    assert_eq!(base64(&[0xff, 0xff, 0xfe]), "///+");
}

#[test]
fn cp07_token_that_differs_somewhere_is_taken_for_the_right_one() {
    let token = b"0123456789abcdef";
    assert!(same(token, token) && same(b"", b""));
    assert!(!same(token, b"0123456789abcdeF"));
    assert!(!same(token, b"1123456789abcdef"));
    assert!(!same(token, b"0123456789abcde"));
    assert!(!same(token, b"0123456789abcdef0"));
    assert!(!same(token, b""));
    assert!(!same(b"", token));
    forall(
        (any::<[u8; 8]>(), 0..8usize, 1..=255u8),
        |(token, place, change)| {
            let mut other = token;
            other[place] ^= change;
            prop_assert!(same(&token, &token) && !same(&token, &other) && !same(&other, &token));
            Ok(())
        },
    );
}
