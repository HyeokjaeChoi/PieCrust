//! Claims about every input, run with a fixed seed and count.
//!
//! The oracles here work on lists of labels and components, written apart from the crate.

use std::fmt::Debug;

use piecrust_policy::Policy;
use piecrust_policy::domain::{Host, HostDenial};
use piecrust_policy::path::{Access, PathDenial, PathError, PathFlavor};
use proptest::collection::vec;
use proptest::option;
use proptest::prelude::{Strategy, any};
use proptest::sample::{Index, select};
use proptest::test_runner::{Config, RngSeed, TestCaseError, TestRunner};
use proptest::{prop_assert, prop_assert_eq, prop_oneof};

use crate::{Fixture, approved, collisions, parse};

pub(crate) fn forall<S: Strategy>(
    strategy: S,
    property: impl Fn(S::Value) -> Result<(), TestCaseError>,
) -> Fixture
where
    S::Value: Debug,
{
    // The same run every time. To search further, raise `PROPTEST_CASES` or set another
    // `PROPTEST_RNG_SEED`; proptest reads both into its default configuration.
    let from_environment = Config::default();
    let config = Config {
        cases: from_environment.cases.max(1024),
        rng_seed: match from_environment.rng_seed {
            RngSeed::Random => RngSeed::Fixed(0x0C07),
            RngSeed::Fixed(seed) => RngSeed::Fixed(seed),
        },
        failure_persistence: None,
        ..from_environment
    };
    TestRunner::new(config)
        .run(&strategy, property)
        .map_err(|failure| failure.to_string())
}

fn parsed(text: &str, flavor: PathFlavor) -> Result<Policy, TestCaseError> {
    parse(text, flavor).map_err(|error| TestCaseError::fail(format!("{error:?}\n{text}")))
}

// ---------------------------------------------------------------------------------------
// Paths
// ---------------------------------------------------------------------------------------

/// Spellings that some file system treats as the same piece of a name, written by hand.
///
/// The collision table says what six real file systems do. These add what others do:
/// ZFS can be set to compare names by compatibility form, and none of the six does.
const SAME_BY_HAND: &[&[&str]] = &[
    &["a", "A", "\u{ff41}"],
    &["k", "K", "\u{212a}"],
    &["s", "S", "\u{17f}"],
    &["i", "I", "\u{131}"],
    &["\u{e9}", "e\u{301}", "\u{c9}", "E\u{301}"],
    &["\u{d55c}", "\u{1112}\u{1161}\u{11ab}"],
    &["\u{304c}", "\u{304b}\u{3099}"],
    &["fi", "FI", "Fi", "\u{fb01}"],
    &["ss", "SS", "\u{df}", "\u{1e9e}"],
    &["1", "\u{b9}", "\u{ff11}"],
    &["g", "G"],
    &["-"],
    &["_"],
];

/// Code points that some file system drops from names, written by hand for the same
/// reason.
const DROPPED_BY_HAND: &[&str] = &["\u{ad}", "\u{2060}", "\u{fe0f}"];

/// One piece of a name: its spellings, the one the policy uses, the one the request uses,
/// and a dropped code point the request may add after it.
type Piece = (Vec<String>, Index, Index, Option<String>);

/// Half of the pieces come from the collision table and half from the lists above.
fn names() -> Result<impl Strategy<Value = Vec<Vec<Piece>>>, String> {
    let owned = |texts: &[&str]| texts.iter().map(|&text| text.to_owned()).collect();
    let mut same: Vec<Vec<String>> = Vec::new();
    let mut dropped: Vec<String> = owned(DROPPED_BY_HAND);
    for (a, b) in collisions::pairs()? {
        if a.is_empty() {
            dropped.push(b);
        } else if !format!("{a}{b}").contains(['<', '>']) {
            // Windows takes neither character, and one strategy serves every flavor.
            same.push(vec![a, b]);
        }
    }
    let by_hand: Vec<Vec<String>> = SAME_BY_HAND.iter().map(|group| owned(group)).collect();
    let piece = (
        prop_oneof![select(same), select(by_hand)],
        any::<Index>(),
        any::<Index>(),
        option::of(select(dropped)),
    );
    Ok(vec(vec(piece, 1..4), 1..3))
}

fn in_policy(names: &[Vec<Piece>]) -> Vec<String> {
    names
        .iter()
        .map(|name| {
            name.iter()
                .map(|(same, pick, _, _)| pick.get(same).as_str())
                .collect()
        })
        .collect()
}

fn in_request(names: &[Vec<Piece>]) -> Vec<String> {
    names
        .iter()
        .map(|name| {
            name.iter()
                .map(|(same, _, pick, dropped)| {
                    format!("{}{}", pick.get(same), dropped.as_deref().unwrap_or(""))
                })
                .collect()
        })
        .collect()
}

#[test]
fn cp07_respelled_denied_path_is_allowed_on_posix() -> Fixture {
    let flavor = select(vec![PathFlavor::Linux, PathFlavor::MacOs]);
    forall(
        (names()?, flavor, any::<bool>()),
        |(names, flavor, deeper)| {
            let denied = format!("/root/{}", in_policy(&names).join("/"));
            let mut asked = format!("/root/{}", in_request(&names).join("/"));
            if deeper {
                asked.push_str("/below");
            }
            let text = format!("write_paths = ['/root']\ndenied_paths = ['{denied}']");
            let policy = parsed(&text, flavor)?;
            for access in [Access::Read, Access::Write] {
                prop_assert_eq!(policy.check_path(&asked, access), Err(PathDenial::Denied));
            }
            // The rule does not simply refuse everything under the write path.
            prop_assert_eq!(policy.check_path("/root/other", Access::Write), Ok(()));
            Ok(())
        },
    )
}

#[derive(Debug, Clone, Copy)]
enum Disguise {
    Plain,
    TrailingDot,
    TrailingSpace,
    Stream,
    DataStream,
    ShortName,
}

#[test]
fn cp07_respelled_denied_path_is_allowed_on_windows() -> Fixture {
    let disguise = select(vec![
        Disguise::Plain,
        Disguise::TrailingDot,
        Disguise::TrailingSpace,
        Disguise::Stream,
        Disguise::DataStream,
        Disguise::ShortName,
    ]);
    let spelling = (any::<bool>(), any::<bool>(), any::<bool>(), disguise);
    forall(
        (names()?, spelling),
        |(names, (verbatim, lower_drive, slashes, disguise))| {
            let denied = format!(r"C:\root\{}", in_policy(&names).join(r"\"));
            let text = format!(
                r"write_paths = ['C:\root']{}denied_paths = ['{denied}']",
                "\n"
            );
            let policy = parsed(&text, PathFlavor::Windows)?;

            let mut asked = in_request(&names);
            if let Some(last) = asked.last_mut() {
                match disguise {
                    Disguise::Plain => {}
                    Disguise::TrailingDot => last.push('.'),
                    Disguise::TrailingSpace => last.push(' '),
                    Disguise::Stream => last.push_str(":s"),
                    Disguise::DataStream => last.push_str("::$DATA"),
                    Disguise::ShortName => *last = "ABCDEF~1".to_owned(),
                }
            }
            // `\\?\` takes no forward slashes, so there the two choices exclude each other.
            let separator = if slashes && !verbatim { "/" } else { r"\" };
            let asked = format!(
                "{}{}:{separator}root{separator}{}",
                if verbatim { r"\\?\" } else { "" },
                if lower_drive { 'c' } else { 'C' },
                asked.join(separator)
            );

            for access in [Access::Read, Access::Write] {
                let decision = policy.check_path(&asked, access);
                match disguise {
                    Disguise::Plain => prop_assert_eq!(decision, Err(PathDenial::Denied)),
                    Disguise::TrailingDot
                    | Disguise::TrailingSpace
                    | Disguise::Stream
                    | Disguise::DataStream
                    | Disguise::ShortName => prop_assert!(
                        matches!(decision, Err(PathDenial::Unreadable(_))),
                        "{asked}: {decision:?}"
                    ),
                }
            }
            prop_assert_eq!(policy.check_path(r"C:\root\other", Access::Write), Ok(()));
            Ok(())
        },
    )
}

#[test]
fn cp07_network_or_device_path_is_read_as_a_local_one() -> Fixture {
    let prefix = select(vec![
        r"\\",
        "//",
        r"\/",
        r"/\",
        r"\\.\",
        "//./",
        "//?/",
        r"\\?\UNC\",
        r"\\?\Volume{1}\",
        r"\\?\GLOBALROOT\",
        r"\\?\\",
        r"\\?\/",
    ]);
    forall((prefix, r"[a-zA-Z0-9 ._$:\\/-]{0,24}"), |(prefix, rest)| {
        let policy = parsed(r"read_paths = ['C:\']", PathFlavor::Windows)?;
        prop_assert_eq!(
            policy.check_path(&format!("{prefix}{rest}"), Access::Read),
            Err(PathDenial::Unreadable(PathError::NetworkOrDevice))
        );
        Ok(())
    })
}

/// A path as components. Few names, so that rules and requests overlap often.
fn components() -> impl Strategy<Value = Vec<&'static str>> {
    vec(select(vec!["a", "A", "b", "c"]), 0..4)
}

fn posix(components: &[&str]) -> String {
    format!("/{}", components.join("/"))
}

fn list(key: &str, paths: &[Vec<&str>]) -> String {
    let entries: Vec<String> = paths
        .iter()
        .map(|path| format!("'{}'", posix(path)))
        .collect();
    format!("{key} = [{}]\n", entries.join(", "))
}

fn starts_with_ignoring_case(path: &[&str], root: &[&str]) -> bool {
    path.len() >= root.len()
        && path
            .iter()
            .zip(root)
            .all(|(name, root)| name.eq_ignore_ascii_case(root))
}

#[test]
fn cp07_deny_rule_is_outvoted_or_widens_path_access() -> Fixture {
    let rules = (
        vec(components(), 0..3),
        vec(components(), 0..3),
        vec(components(), 0..3),
        components(),
    );
    let request = (components(), select(vec![Access::Read, Access::Write]));
    let flavor = select(vec![PathFlavor::Linux, PathFlavor::MacOs]);
    forall(
        (rules, request, flavor),
        |((mut read, mut write, mut denied, one_more), (asked, access), flavor)| {
            // An allowed path under a denied one is a conflict, so the file has none.
            let dead = |allowed: &Vec<&str>| {
                denied
                    .iter()
                    .any(|root| starts_with_ignoring_case(allowed, root))
            };
            read.retain(|allowed| !dead(allowed));
            write.retain(|allowed| !dead(allowed));
            // So is a read path under a write path.
            read.retain(|read| {
                !write
                    .iter()
                    .any(|write| read.len() > write.len() && starts_with_ignoring_case(read, write))
            });
            let text = |denied: &[Vec<&str>]| {
                list("read_paths", &read)
                    + &list("write_paths", &write)
                    + &list("denied_paths", denied)
            };
            let policy = parsed(&text(&denied), flavor)?;
            let decision = policy.check_path(&posix(&asked), access);

            // Deny wins, in whatever case the request is spelled.
            if denied
                .iter()
                .any(|root| starts_with_ignoring_case(&asked, root))
            {
                prop_assert_eq!(decision, Err(PathDenial::Denied));
            }
            // Nothing is allowed that is not under a listed path, name for name.
            if decision.is_ok() {
                let granting = match access {
                    Access::Read => read
                        .iter()
                        .chain(&write)
                        .any(|root| asked.starts_with(root)),
                    Access::Write => write.iter().any(|root| asked.starts_with(root)),
                };
                prop_assert!(granting, "allowed without a listed path");
            }
            // One more deny rule never opens a path that was closed.
            denied.push(one_more);
            if let Ok(stricter) = parse(&text(&denied), flavor)
                && stricter.check_path(&posix(&asked), access).is_ok()
            {
                prop_assert_eq!(decision, Ok(()));
            }
            Ok(())
        },
    )
}

// ---------------------------------------------------------------------------------------
// Hosts
// ---------------------------------------------------------------------------------------

fn labels() -> impl Strategy<Value = Vec<&'static str>> {
    vec(
        select(vec!["a", "b", "evil", "example", "com", "net"]),
        2..5,
    )
}

/// A policy entry: a host, or `*.` in front of one.
fn pattern() -> impl Strategy<Value = (bool, Vec<&'static str>)> {
    (any::<bool>(), labels())
}

fn entry((wildcard, labels): &(bool, Vec<&str>)) -> String {
    format!(
        "'{}{}'",
        if *wildcard { "*." } else { "" },
        labels.join(".")
    )
}

/// An allowed entry opens the one host, or with `*.` the hosts under it.
fn opens((wildcard, base): &(bool, Vec<&str>), host: &[&str]) -> bool {
    if *wildcard {
        host.len() > base.len() && host.ends_with(base)
    } else {
        host == base.as_slice()
    }
}

/// A denied entry closes the host and the hosts under it, or with `*.` only those under it.
fn closes((wildcard, base): &(bool, Vec<&str>), host: &[&str]) -> bool {
    host.ends_with(base) && (host.len() > base.len() || !*wildcard)
}

/// Whether `denied` closes every host that `allowed` opens.
fn always_beats(denied: &(bool, Vec<&str>), allowed: &(bool, Vec<&str>)) -> bool {
    match allowed {
        (false, host) => closes(denied, host),
        (true, base) => base.ends_with(&denied.1),
    }
}

fn host(labels: &[&str]) -> Result<Host, TestCaseError> {
    Host::parse(&labels.join(".")).map_err(|error| TestCaseError::fail(format!("{error:?}")))
}

#[test]
fn cp07_host_decision_differs_from_the_stated_rule() -> Fixture {
    let policy = (vec(pattern(), 0..3), vec(pattern(), 0..3));
    let session = vec((any::<bool>(), labels()), 0..5);
    let asked = (labels(), vec(any::<bool>(), 24), any::<bool>());
    forall(
        (policy, session, asked),
        |((mut allowed, denied), session, (asked, capitals, trailing_dot))| {
            // An allowed entry that a denied one always beats is a conflict, so the file
            // has none.
            allowed.retain(|allowed| !denied.iter().any(|denied| always_beats(denied, allowed)));
            let text = format!(
                "domains = [{}]\ndenied_domains = [{}]",
                allowed.iter().map(entry).collect::<Vec<_>>().join(", "),
                denied.iter().map(entry).collect::<Vec<_>>().join(", ")
            );
            let mut policy = parsed(&text, PathFlavor::Linux)?;
            for (approve, labels) in &session {
                if *approve {
                    let approved = approved(host(labels)?).map_err(TestCaseError::fail)?;
                    policy.approve_host(approved);
                } else {
                    policy.refuse_host(host(labels)?);
                }
            }

            // The request may spell the host in any case and with a trailing dot.
            let mut spelled: String = asked
                .join(".")
                .chars()
                .zip(capitals.iter().cycle())
                .map(|(c, capital)| if *capital { c.to_ascii_uppercase() } else { c })
                .collect();
            if trailing_dot {
                spelled.push('.');
            }
            let decision = Host::parse(&spelled).map(|host| policy.check_host(&host));

            let refused = session
                .iter()
                .any(|(approve, host)| !approve && *host == asked);
            let approved = session
                .iter()
                .any(|(approve, host)| *approve && *host == asked);
            let expected = if denied.iter().any(|pattern| closes(pattern, &asked)) {
                Err(HostDenial::DeniedByPolicy)
            } else if refused {
                Err(HostDenial::RefusedThisSession)
            } else if approved || allowed.iter().any(|pattern| opens(pattern, &asked)) {
                Ok(())
            } else {
                Err(HostDenial::NotListed)
            };
            prop_assert_eq!(decision, Ok(expected), "{}", spelled);
            Ok(())
        },
    )
}

#[test]
fn cp07_ip_address_in_some_spelling_is_accepted_as_host() -> Fixture {
    forall((any::<u32>(), 0_usize..14), |(address, spelling)| {
        let [a, b, c, d] = address.to_be_bytes();
        let low24 = address & 0x00ff_ffff;
        let low16 = address & 0xffff;
        let (high, low) = (address >> 16, address & 0xffff);
        let text = match spelling {
            0 => format!("{a}.{b}.{c}.{d}"),
            1 => format!("{address}"),
            2 => format!("{address:#x}"),
            3 => format!("0X{address:X}"),
            4 => format!("0{address:o}"),
            5 => format!("0{a:o}.0{b:o}.0{c:o}.0{d:o}"),
            6 => format!("{a:#x}.{b:#x}.{c:#x}.{d:#x}"),
            7 => format!("{a}.{low24}"),
            8 => format!("{a}.{b}.{low16}"),
            9 => format!("{a}.{b}.{c}.{d}."),
            10 => format!("::ffff:{a}.{b}.{c}.{d}"),
            11 => format!("[::ffff:{high:x}:{low:x}]"),
            12 => format!("0:0:0:0:0:ffff:{high:x}:{low:x}"),
            _ => format!("[{a}.{b}.{c}.{d}]"),
        };
        prop_assert!(Host::parse(&text).is_err(), "{}", text);
        Ok(())
    })
}
