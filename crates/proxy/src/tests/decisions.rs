//! The decisions of the `CONNECT` route that need no network: which target, which address.
//!
//! The oracles here are address blocks as the registries list them, by prefix and length.
//! The crate decides by matching on parts of an address.

use std::fmt::Debug;
use std::net::{Ipv4Addr, Ipv6Addr};

use piecrust_policy::Policy;
use piecrust_policy::domain::{Host, HostDenial};
use piecrust_policy::path::PathFlavor;
use proptest::prelude::{Just, Strategy, any};
use proptest::sample::select;
use proptest::test_runner::{Config, RngSeed, TestCaseError, TestRunner};
use proptest::{prop_assert, prop_assert_eq, prop_oneof};

use crate::tunnel::{Denial, is_public, target};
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
// Addresses
// ---------------------------------------------------------------------------------------

/// IANA IPv4 Special-Purpose Address Registry, without the two anycast blocks inside
/// 192.0.0.0/24 that it calls global, and with multicast and the reserved top.
const NOT_PUBLIC_V4: &[(&str, u32)] = &[
    ("0.0.0.0", 8),
    ("10.0.0.0", 8),
    ("100.64.0.0", 10),
    ("127.0.0.0", 8),
    ("169.254.0.0", 16),
    ("172.16.0.0", 12),
    ("192.0.0.0", 24),
    ("192.0.2.0", 24),
    ("192.88.99.0", 24),
    ("192.168.0.0", 16),
    ("198.18.0.0", 15),
    ("198.51.100.0", 24),
    ("203.0.113.0", 24),
    ("224.0.0.0", 4),
    ("240.0.0.0", 4),
];

/// Inside global unicast, 2000::/3: protocol assignments with Teredo, documentation
/// twice, and 6to4.
const NOT_PUBLIC_V6: &[(&str, u32)] = &[
    ("2001::", 23),
    ("2001:db8::", 32),
    ("2002::", 16),
    ("3fff::", 20),
];

fn v4_block(block: &(&str, u32)) -> (u32, u32) {
    (block.0.parse::<Ipv4Addr>().unwrap().to_bits(), block.1)
}

fn v6_block(block: &(&str, u32)) -> (u128, u32) {
    (block.0.parse::<Ipv6Addr>().unwrap().to_bits(), block.1)
}

fn public_v4(address: u32) -> bool {
    let inside = |(network, length): (u32, u32)| (address ^ network) >> (32 - length) == 0;
    !NOT_PUBLIC_V4.iter().map(v4_block).any(inside)
}

fn public_v6(address: u128) -> bool {
    let inside = |(network, length): (u128, u32)| (address ^ network) >> (128 - length) == 0;
    let nat64 = v6_block(&("64:ff9b::", 96));
    if inside(nat64) {
        // The last 32 bits are the IPv4 address that is reached.
        return public_v4(u32::try_from(address & 0xffff_ffff).unwrap());
    }
    inside(v6_block(&("2000::", 3))) && !NOT_PUBLIC_V6.iter().map(v6_block).any(inside)
}

/// Any address, with the edges of every block as likely as its middle.
fn v4() -> impl Strategy<Value = u32> {
    let block = select(NOT_PUBLIC_V4.iter().map(v4_block).collect::<Vec<_>>());
    prop_oneof![
        any::<u32>(),
        (block, any::<u32>(), -1..=1i64, any::<bool>()).prop_map(
            |((network, length), random, step, last)| {
                let hosts = u32::MAX >> length;
                let inside = if step == 0 {
                    random & hosts
                } else if last {
                    hosts
                } else {
                    0
                };
                // One before the first address, one after the last, or somewhere inside.
                (network | inside).wrapping_add_signed(
                    i32::try_from(step).unwrap() * i32::from(step != 0 && (step > 0) == last),
                )
            }
        ),
    ]
}

fn v6() -> impl Strategy<Value = u128> {
    let blocks: Vec<(u128, u32)> = NOT_PUBLIC_V6
        .iter()
        .chain(&[
            ("2000::", 3),
            ("64:ff9b::", 96),
            ("::ffff:0:0", 96),
            ("::", 96),
            ("fc00::", 7),
            ("fe80::", 10),
            ("ff00::", 8),
        ])
        .map(v6_block)
        .collect();
    prop_oneof![
        any::<u128>(),
        (
            select(blocks),
            any::<u128>(),
            -1..=1i128,
            any::<bool>(),
            v4()
        )
            .prop_map(|((network, length), random, step, last, v4)| {
                let hosts = u128::MAX >> length;
                let inside = if step == 0 {
                    random & hosts
                } else if last {
                    hosts
                } else {
                    0
                };
                let address = (network | inside)
                    .wrapping_add_signed(step * i128::from(step != 0 && (step > 0) == last));
                // In the blocks that carry an IPv4 address at the end, any IPv4 address.
                if length == 96 && step == 0 {
                    network | u128::from(v4)
                } else {
                    address
                }
            }),
    ]
}

#[test]
fn cp07_address_in_a_special_block_is_called_public() {
    forall(v4(), |address| {
        prop_assert_eq!(
            is_public(Ipv4Addr::from_bits(address).into()),
            public_v4(address),
            "{}",
            Ipv4Addr::from_bits(address)
        );
        Ok(())
    });
    forall(v6(), |address| {
        prop_assert_eq!(
            is_public(Ipv6Addr::from_bits(address).into()),
            public_v6(address),
            "{}",
            Ipv6Addr::from_bits(address)
        );
        Ok(())
    });
}

#[test]
fn cp07_ipv6_form_of_an_ipv4_address_is_called_public() {
    // Every way to write an IPv4 address into an IPv6 one. Only NAT64 is ever public, and
    // then only when the IPv4 address is.
    forall(v4(), |address| {
        let v4 = u128::from(address);
        let mapped = 0xffff_0000_0000 | v4;
        let translated = 0xffff_0000_0000_0000 | v4;
        let nat64 = v6_block(&("64:ff9b::", 96)).0 | v4;
        let local_nat64 = v6_block(&("64:ff9b:1::", 48)).0 | v4;
        // Beside the NAT64 block: another value in one of the six segments before the
        // address.
        let beside_nat64 = [
            "64:ff9b::1:0:0",
            "64:ff9b:0:0:1::",
            "64:ff9b:0:1::",
            "64:ff9b:1::",
            "64:ff9a::",
            "64:ff9c::",
            "64::",
            "65:ff9b::",
            "0:ff9b::",
        ]
        .map(|beside| v6_block(&(beside, 96)).0 | v4);
        let six_to_four = v6_block(&("2002::", 16)).0 | v4 << 80;
        let teredo = v6_block(&("2001::", 32)).0 | v4 << 64 | u128::from(!address);
        let isatap = v6_block(&("fe80::5efe:0:0", 96)).0 | v4;
        for (form, public) in beside_nat64.map(|form| (form, false)).into_iter().chain([
            (v4, false),
            (mapped, false),
            (translated, false),
            (nat64, public_v4(address)),
            (local_nat64, false),
            (six_to_four, false),
            (teredo, false),
            (isatap, false),
        ]) {
            prop_assert_eq!(
                is_public(Ipv6Addr::from_bits(form).into()),
                public,
                "{}",
                Ipv6Addr::from_bits(form)
            );
        }
        Ok(())
    });
}

#[test]
fn cp07_address_of_this_machine_or_its_network_is_called_public() {
    for inside in [
        "0.0.0.0",
        "0.255.255.255",
        "10.0.0.0",
        "10.255.255.255",
        "100.64.0.0",
        "100.127.255.255",
        "127.0.0.1",
        "127.255.255.255",
        "169.254.0.0",
        "169.254.169.254",
        "172.16.0.0",
        "172.31.255.255",
        "192.0.0.0",
        "192.0.0.255",
        "192.0.2.1",
        "192.88.99.1",
        "192.168.0.0",
        "192.168.255.255",
        "198.18.0.0",
        "198.19.255.255",
        "198.51.100.1",
        "203.0.113.1",
        "224.0.0.0",
        "239.255.255.255",
        "240.0.0.0",
        "255.255.255.255",
        "::",
        "::1",
        "::ffff:127.0.0.1",
        "::ffff:8.8.8.8",
        "::8.8.8.8",
        "64:ff9b::127.0.0.1",
        "64:ff9b::10.0.0.1",
        "64:ff9b:1::8.8.8.8",
        "64:ff9b::1:8.8.8.8",
        "64:ff9b:0:0:1:0:8.8.8.8",
        "64:ff9b:0:1::8.8.8.8",
        "64:ff9a::8.8.8.8",
        "64::8.8.8.8",
        "65:ff9b::8.8.8.8",
        "100::1",
        "2001::1",
        "2001:1ff:ffff::1",
        "2001:db8::1",
        "2002:808:808::1",
        "3fff::1",
        "3fff:fff:ffff::1",
        "4000::1",
        "1fff:ffff::1",
        "fc00::1",
        "fdff:ffff::1",
        "fe80::1",
        "febf::1",
        "fec0::1",
        "ff02::1",
        "ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
    ] {
        assert!(!is_public(inside.parse().unwrap()), "{inside}");
    }
}

#[test]
fn cp07_address_on_the_public_internet_is_refused() {
    for public in [
        "1.0.0.0",
        "1.1.1.1",
        "8.8.8.8",
        "9.255.255.255",
        "11.0.0.0",
        "100.63.255.255",
        "100.128.0.0",
        "126.255.255.255",
        "128.0.0.0",
        "160.79.104.10",
        "169.253.255.255",
        "169.255.0.0",
        "172.15.255.255",
        "172.32.0.0",
        "191.255.255.255",
        "192.0.1.0",
        "192.0.3.0",
        "192.88.98.255",
        "192.88.100.0",
        "192.167.255.255",
        "192.169.0.0",
        "198.17.255.255",
        "198.20.0.0",
        "198.51.99.255",
        "198.51.101.0",
        "203.0.112.255",
        "203.0.114.0",
        "223.255.255.255",
        "2000::1",
        "2001:200::1",
        "2001:4860:4860::8888",
        "2001:db7:ffff::1",
        "2001:db9::1",
        "2003::1",
        "2606:4700:4700::1111",
        "2a00:1450:4001::1",
        "3ffe:ffff::1",
        "3fff:1000::1",
        "64:ff9b::8.8.8.8",
        "64:ff9b::1.1.1.1",
    ] {
        assert!(is_public(public.parse().unwrap()), "{public}");
    }
}

// ---------------------------------------------------------------------------------------
// Targets
// ---------------------------------------------------------------------------------------

fn policy() -> Policy {
    let text =
        "domains = ['allowed.example', '*.wild.example']\ndenied_domains = ['denied.example']";
    let mut policy = Policy::parse(text, PathFlavor::Linux).unwrap();
    // The user said yes to the LLM host. It stays closed to tunnels.
    policy.approve_host(Host::parse("api.anthropic.com").unwrap());
    policy.approve_host(Host::parse("approved.example").unwrap());
    policy.refuse_host(Host::parse("refused.example").unwrap());
    policy
}

#[test]
fn cp07_tunnel_target_is_decided_differently_than_its_rule_says() {
    let policy = policy();
    let open = |name: &str| Ok(Host::parse(name).unwrap());
    for (authority, decision) in [
        ("allowed.example:443", open("allowed.example")),
        ("ALLOWED.Example:443", open("allowed.example")),
        ("allowed.example.:443", open("allowed.example")),
        ("a.wild.example:443", open("a.wild.example")),
        ("b.a.wild.example:443", open("b.a.wild.example")),
        ("approved.example:443", open("approved.example")),
        ("allowed.example", Err(Denial::Port)),
        ("allowed.example:", Err(Denial::Port)),
        ("allowed.example:80", Err(Denial::Port)),
        ("allowed.example:8443", Err(Denial::Port)),
        ("allowed.example:0443", Err(Denial::Port)),
        ("allowed.example:443 ", Err(Denial::Port)),
        ("allowed.example: 443", Err(Denial::Port)),
        ("allowed.example:+443", Err(Denial::Port)),
        ("allowed.example:4430", Err(Denial::Port)),
        ("allowed.example:65979", Err(Denial::Port)),
        ("allowed.example:https", Err(Denial::Port)),
        ("allowed.example:\u{664}\u{664}\u{663}", Err(Denial::Port)),
        ("allowed.example:443:80", Err(Denial::Port)),
        ("", Err(Denial::Port)),
        (":443", Err(Denial::Host)),
        ("allowed.example:80:443", Err(Denial::Host)),
        ("allowed.example..:443", Err(Denial::Host)),
        ("user@allowed.example:443", Err(Denial::Host)),
        ("allowed.example@evil.example:443", Err(Denial::Host)),
        ("allowed.example/x:443", Err(Denial::Host)),
        ("allowed.example#:443", Err(Denial::Host)),
        ("allowed.example%2e:443", Err(Denial::Host)),
        (" allowed.example:443", Err(Denial::Host)),
        ("allow\u{435}d.example:443", Err(Denial::Host)),
        ("93.184.216.34:443", Err(Denial::Host)),
        ("127.0.0.1:443", Err(Denial::Host)),
        ("2130706433:443", Err(Denial::Host)),
        ("0x7f.0.0.1:443", Err(Denial::Host)),
        ("[::1]:443", Err(Denial::Host)),
        ("[2606:4700::1111]:443", Err(Denial::Host)),
        ("::1:443", Err(Denial::Host)),
        ("localhost:443", Err(Denial::Host)),
        ("intranet:443", Err(Denial::Host)),
        ("api.anthropic.com:443", Err(Denial::LlmHost)),
        ("API.Anthropic.COM:443", Err(Denial::LlmHost)),
        ("api.anthropic.com.:443", Err(Denial::LlmHost)),
        ("API.ANTHROPIC.COM.:443", Err(Denial::LlmHost)),
        ("api.anthropic.com:80", Err(Denial::Port)),
        (
            "unlisted.example:443",
            Err(Denial::Closed(HostDenial::NotListed)),
        ),
        (
            "sub.allowed.example:443",
            Err(Denial::Closed(HostDenial::NotListed)),
        ),
        (
            "wild.example:443",
            Err(Denial::Closed(HostDenial::NotListed)),
        ),
        (
            "console.anthropic.com:443",
            Err(Denial::Closed(HostDenial::NotListed)),
        ),
        (
            "denied.example:443",
            Err(Denial::Closed(HostDenial::DeniedByPolicy)),
        ),
        (
            "sub.denied.example:443",
            Err(Denial::Closed(HostDenial::DeniedByPolicy)),
        ),
        (
            "refused.example:443",
            Err(Denial::Closed(HostDenial::RefusedThisSession)),
        ),
    ] {
        assert_eq!(target(&policy, authority), decision, "{authority}");
    }
}

#[test]
fn cp07_tunnel_opens_to_a_target_outside_its_rule() {
    let policy = policy();
    let name = prop_oneof![
        select(vec![
            "allowed.example",
            "a.wild.example",
            "approved.example",
            "unlisted.example",
            "denied.example",
            "refused.example",
            "api.anthropic.com",
            "anthropic.com",
            "x.api.anthropic.com",
            "127.0.0.1",
            "[::1]",
            "localhost",
            "",
        ])
        .prop_map(str::to_owned),
        "[a-zA-Z0-9.:@\\[\\]-]{0,12}",
    ];
    let spelled = (name, any::<bool>(), any::<bool>()).prop_map(|(name, upper, dot)| {
        let name = if upper { name.to_uppercase() } else { name };
        if dot { format!("{name}.") } else { name }
    });
    let port = prop_oneof![
        Just(":443".to_owned()),
        Just(String::new()),
        select(vec![
            ":80", ":0443", ":4430", ":8443", ":443 ", ": 443", ":+443", ":", ":443:443"
        ])
        .prop_map(str::to_owned),
        any::<u16>().prop_map(|port| format!(":{port}")),
    ];
    forall((spelled, port), |(name, port)| {
        let authority = format!("{name}{port}");
        let Ok(host) = target(&policy, &authority) else {
            return Ok(());
        };
        // Open means: port 443 exactly, a host name, one the policy opens, not the LLM host.
        prop_assert_eq!(port, ":443", "{}", authority);
        prop_assert_eq!(Host::parse(&name), Ok(host.clone()), "{}", authority);
        prop_assert_eq!(policy.check_host(&host), Ok(()), "{}", authority);
        let plain = name.to_lowercase();
        let llm = plain.trim_end_matches('.') == "api.anthropic.com";
        prop_assert!(!llm, "{}", authority);
        Ok(())
    });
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
