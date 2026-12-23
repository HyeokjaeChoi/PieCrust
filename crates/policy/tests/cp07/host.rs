use piecrust_policy::domain::{Host, HostDenial, HostError};
use piecrust_policy::path::PathFlavor;
use piecrust_policy::{Policy, PolicyError};

use crate::{Fixture, approved, parse, policy};

fn canonical(text: &str) -> Result<String, HostError> {
    Host::parse(text).map(|host| host.to_string())
}

fn host(text: &str) -> Result<Host, String> {
    Host::parse(text).map_err(|error| format!("fixture host {text}: {error:?}"))
}

fn hosts(text: &str) -> Result<Policy, String> {
    policy(PathFlavor::Linux, text)
}

fn domain_error(entry: &str) -> Option<PolicyError> {
    parse(&format!("domains = ['{entry}']"), PathFlavor::Linux).err()
}

#[test]
fn cp07_host_case_gives_a_second_spelling() {
    assert_eq!(canonical("ExAmPlE.COM"), Ok("example.com".to_owned()));
    assert_eq!(canonical("example.com"), Ok("example.com".to_owned()));
}

#[test]
fn cp07_trailing_dot_gives_a_second_spelling() {
    assert_eq!(canonical("example.com."), Ok("example.com".to_owned()));
    assert_eq!(canonical("example.com.."), Err(HostError::EmptyLabel));
}

#[test]
fn cp07_empty_host_is_accepted() {
    assert_eq!(canonical(""), Err(HostError::Empty));
    assert_eq!(canonical("."), Err(HostError::Empty));
}

#[test]
fn cp07_unicode_host_is_converted_instead_of_refused() {
    assert_eq!(
        canonical("b\u{fc}cher.example"),
        Err(HostError::ForbiddenCharacter('\u{fc}'))
    );
    // Full-width letter and ideographic full stop: both map to ASCII under UTS-46.
    assert_eq!(
        canonical("\u{ff45}xample.com"),
        Err(HostError::ForbiddenCharacter('\u{ff45}'))
    );
    assert_eq!(
        canonical("example\u{3002}com"),
        Err(HostError::ForbiddenCharacter('\u{3002}'))
    );
}

#[test]
fn cp07_punycode_label_is_decoded_or_refused() {
    assert_eq!(
        canonical("XN--Bcher-KVA.example"),
        Ok("xn--bcher-kva.example".to_owned())
    );
}

#[test]
fn cp07_port_userinfo_or_url_is_accepted_as_host() {
    assert_eq!(
        canonical("example.com:443"),
        Err(HostError::ForbiddenCharacter(':'))
    );
    assert_eq!(
        canonical("user@example.com"),
        Err(HostError::ForbiddenCharacter('@'))
    );
    assert_eq!(
        canonical("example.com/path"),
        Err(HostError::ForbiddenCharacter('/'))
    );
    assert_eq!(
        canonical("https://example.com"),
        Err(HostError::ForbiddenCharacter(':'))
    );
    assert_eq!(
        canonical("ex%61mple.com"),
        Err(HostError::ForbiddenCharacter('%'))
    );
}

#[test]
fn cp07_ipv4_literal_is_accepted_as_host() {
    for spelling in [
        "127.0.0.1",
        "2130706433",
        "0x7f000001",
        "0X7F000001",
        "0177.0.0.1",
        "127.1",
        "127.0.1",
        "0x7f.0x0.0x0.0x1",
        "127.0.0.1.",
        "example.0x7f",
    ] {
        assert_eq!(
            canonical(spelling),
            Err(HostError::NumericLastLabel),
            "{spelling}"
        );
    }
}

#[test]
fn cp07_ipv6_literal_is_accepted_as_host() {
    for (spelling, first_bad) in [
        ("[::1]", '['),
        ("::1", ':'),
        ("::ffff:127.0.0.1", ':'),
        ("[::ffff:7f00:1]", '['),
        ("0:0:0:0:0:ffff:7f00:1", ':'),
    ] {
        assert_eq!(
            canonical(spelling),
            Err(HostError::ForbiddenCharacter(first_bad)),
            "{spelling}"
        );
    }
}

#[test]
fn cp07_name_with_leading_digits_is_refused_as_ip() {
    assert_eq!(
        canonical("127.0.0.1.example.com"),
        Ok("127.0.0.1.example.com".to_owned())
    );
    assert_eq!(canonical("1password.com"), Ok("1password.com".to_owned()));
}

#[test]
fn cp07_localhost_name_is_accepted_as_host() {
    for spelling in [
        "localhost",
        "LOCALHOST",
        "localhost.",
        "app.localhost",
        "a.b.localhost",
    ] {
        assert_eq!(canonical(spelling), Err(HostError::Localhost), "{spelling}");
    }
    assert_eq!(
        canonical("localhost.example.com"),
        Ok("localhost.example.com".to_owned())
    );
    assert_eq!(
        canonical("app.notlocalhost"),
        Ok("app.notlocalhost".to_owned())
    );
}

#[test]
fn cp07_single_label_host_is_accepted() {
    assert_eq!(canonical("intranet"), Err(HostError::SingleLabel));
    assert_eq!(canonical("com."), Err(HostError::SingleLabel));
}

#[test]
fn cp07_malformed_label_is_accepted() {
    assert_eq!(canonical("-a.example"), Err(HostError::HyphenAtLabelEdge));
    assert_eq!(canonical("a-.example"), Err(HostError::HyphenAtLabelEdge));
    assert_eq!(canonical("a..example"), Err(HostError::EmptyLabel));
    assert_eq!(canonical(".example.com"), Err(HostError::EmptyLabel));
    assert_eq!(
        canonical("a_b.example"),
        Err(HostError::ForbiddenCharacter('_'))
    );
    assert_eq!(
        canonical(" example.com"),
        Err(HostError::ForbiddenCharacter(' '))
    );
    assert_eq!(
        canonical("example.com\n"),
        Err(HostError::ForbiddenCharacter('\n'))
    );
    assert_eq!(
        canonical("*.example.com"),
        Err(HostError::ForbiddenCharacter('*'))
    );
}

#[test]
fn cp07_ordinary_label_is_refused() {
    assert_eq!(
        canonical("a-b.r3---sn-x.example"),
        Ok("a-b.r3---sn-x.example".to_owned())
    );
    assert_eq!(canonical("0-9.example"), Ok("0-9.example".to_owned()));
}

#[test]
fn cp07_length_limit_is_off_by_one() {
    let label63 = "a".repeat(63);
    assert_eq!(
        canonical(&format!("{label63}.example")),
        Ok(format!("{label63}.example"))
    );
    assert_eq!(
        canonical(&format!("{label63}a.example")),
        Err(HostError::LabelTooLong)
    );

    // 63 + 1 + 63 + 1 + 63 + 1 + 61 = 253
    let name253 = format!("{label63}.{label63}.{label63}.{}", "d".repeat(61));
    assert_eq!(canonical(&name253), Ok(name253.clone()));
    assert_eq!(canonical(&format!("{name253}.")), Ok(name253.clone()));
    assert_eq!(canonical(&format!("{name253}d")), Err(HostError::TooLong));
}

#[test]
fn cp07_host_outside_the_allow_list_is_open() -> Fixture {
    let policy = hosts("domains = ['example.com']")?;
    assert_eq!(policy.check_host(&host("example.com")?), Ok(()));
    assert_eq!(
        policy.check_host(&host("example.org")?),
        Err(HostDenial::NotListed)
    );
    // An exact entry says nothing about subdomains.
    assert_eq!(
        policy.check_host(&host("www.example.com")?),
        Err(HostDenial::NotListed)
    );
    Ok(())
}

#[test]
fn cp07_wildcard_matches_the_wrong_hosts() -> Fixture {
    let policy = hosts("domains = ['*.example.com']")?;
    assert_eq!(policy.check_host(&host("a.example.com")?), Ok(()));
    assert_eq!(policy.check_host(&host("a.b.example.com")?), Ok(()));
    // The apex is a separate entry.
    assert_eq!(
        policy.check_host(&host("example.com")?),
        Err(HostDenial::NotListed)
    );
    Ok(())
}

#[test]
fn cp07_suffix_trick_matches_allowed_domain() -> Fixture {
    let policy = hosts("domains = ['example.com', '*.example.com']")?;
    for trick in [
        "evilexample.com",
        "example.com.evil.net",
        "a.example.com.evil.net",
        "example.com.co",
        "xample.com",
        "a.evilexample.com",
    ] {
        assert_eq!(
            policy.check_host(&host(trick)?),
            Err(HostDenial::NotListed),
            "{trick}"
        );
    }
    Ok(())
}

#[test]
fn cp07_allow_wins_over_deny_for_hosts() -> Fixture {
    let policy = hosts(
        "domains = ['*.example.com', 'example.com']\n\
         denied_domains = ['bad.example.com', '*.evil.example.com']",
    )?;
    assert_eq!(policy.check_host(&host("good.example.com")?), Ok(()));
    assert_eq!(
        policy.check_host(&host("bad.example.com")?),
        Err(HostDenial::DeniedByPolicy)
    );
    assert_eq!(
        policy.check_host(&host("BAD.Example.COM.")?),
        Err(HostDenial::DeniedByPolicy)
    );
    assert_eq!(
        policy.check_host(&host("a.evil.example.com")?),
        Err(HostDenial::DeniedByPolicy)
    );
    assert_eq!(
        policy.check_host(&host("a.b.evil.example.com")?),
        Err(HostDenial::DeniedByPolicy)
    );
    // The denied wildcard does not name its own apex, and the allowed one does.
    assert_eq!(policy.check_host(&host("evil.example.com")?), Ok(()));
    Ok(())
}

#[test]
fn cp07_name_under_a_denied_host_is_open() -> Fixture {
    let mut policy = hosts(
        "domains = ['*.example.com']\n\
         denied_domains = ['internal.example.com', 'tracker.example']",
    )?;
    // A denied name closes itself and every name under it.
    for closed in [
        "internal.example.com",
        "a.internal.example.com",
        "a.b.internal.example.com",
        "tracker.example",
        "cdn.tracker.example",
    ] {
        assert_eq!(
            policy.check_host(&host(closed)?),
            Err(HostDenial::DeniedByPolicy),
            "{closed}"
        );
    }
    // A name that only ends in the same letters is another host.
    assert_eq!(policy.check_host(&host("notinternal.example.com")?), Ok(()));
    assert_eq!(
        policy.check_host(&host("nottracker.example")?),
        Err(HostDenial::NotListed)
    );
    // Approval does not reopen a name under a denied one.
    policy.approve_host(approved(host("a.internal.example.com")?)?);
    assert_eq!(
        policy.check_host(&host("a.internal.example.com")?),
        Err(HostDenial::DeniedByPolicy)
    );
    Ok(())
}

#[test]
fn cp07_approval_does_not_open_the_host() -> Fixture {
    let mut policy = hosts("")?;
    let wanted = host("crates.io")?;
    assert_eq!(policy.check_host(&wanted), Err(HostDenial::NotListed));
    policy.approve_host(approved(wanted.clone())?);
    assert_eq!(policy.check_host(&wanted), Ok(()));
    Ok(())
}

#[test]
fn cp15_shown_hosts_are_not_those_that_are_open() -> Fixture {
    let text = "domains = ['*.b.example', 'a.example']\ndenied_domains = ['denied.example']";
    let mut policy = hosts(text)?;
    let shown = |policy: &Policy| -> [Vec<String>; 2] {
        let domains = policy.domains().iter().map(ToString::to_string);
        let approved = policy.approved_hosts().map(ToString::to_string);
        [domains.collect(), approved.collect()]
    };
    let mut before = shown(&policy);
    before[0].sort_unstable();
    assert_eq!(
        before,
        [
            vec!["*.b.example".to_owned(), "a.example".to_owned()],
            vec![]
        ]
    );
    for name in ["new.example", "denied.example", "refused.example"] {
        policy.approve_host(approved(host(name)?)?);
    }
    policy.refuse_host(host("refused.example")?);
    assert_eq!(shown(&policy)[1], ["new.example"]);
    Ok(())
}

#[test]
fn cp07_approval_opens_more_than_one_host() -> Fixture {
    let mut policy = hosts("")?;
    policy.approve_host(approved(host("crates.io")?)?);
    assert_eq!(
        policy.check_host(&host("static.crates.io")?),
        Err(HostDenial::NotListed)
    );
    assert_eq!(
        policy.check_host(&host("crates.io.evil.net")?),
        Err(HostDenial::NotListed)
    );
    assert_eq!(
        policy.check_host(&host("example.com")?),
        Err(HostDenial::NotListed)
    );
    Ok(())
}

#[test]
fn cp07_approval_opens_a_host_the_policy_denies() -> Fixture {
    let mut policy = hosts("denied_domains = ['evil.example', '*.evil.example']")?;
    policy.approve_host(approved(host("evil.example")?)?);
    policy.approve_host(approved(host("cdn.evil.example")?)?);
    assert_eq!(
        policy.check_host(&host("evil.example")?),
        Err(HostDenial::DeniedByPolicy)
    );
    assert_eq!(
        policy.check_host(&host("cdn.evil.example")?),
        Err(HostDenial::DeniedByPolicy)
    );
    Ok(())
}

#[test]
fn cp07_host_refused_in_this_session_is_opened() -> Fixture {
    let mut policy = hosts("domains = ['allowed.example']")?;
    let refused = host("tracker.example")?;
    policy.refuse_host(refused.clone());
    assert_eq!(
        policy.check_host(&refused),
        Err(HostDenial::RefusedThisSession)
    );
    // A later approval does not reopen it.
    policy.approve_host(approved(refused.clone())?);
    assert_eq!(
        policy.check_host(&refused),
        Err(HostDenial::RefusedThisSession)
    );
    // Refusing one host leaves the others alone.
    assert_eq!(policy.check_host(&host("allowed.example")?), Ok(()));
    assert_eq!(
        policy.check_host(&host("other.example")?),
        Err(HostDenial::NotListed)
    );
    Ok(())
}

#[test]
fn cp07_refusal_loses_to_an_earlier_allowance() -> Fixture {
    let mut policy = hosts("domains = ['allowed.example']")?;
    policy.approve_host(approved(host("approved.example")?)?);
    policy.refuse_host(host("allowed.example")?);
    policy.refuse_host(host("approved.example")?);
    assert_eq!(
        policy.check_host(&host("allowed.example")?),
        Err(HostDenial::RefusedThisSession)
    );
    assert_eq!(
        policy.check_host(&host("approved.example")?),
        Err(HostDenial::RefusedThisSession)
    );
    Ok(())
}

#[test]
fn cp07_wildcard_in_the_wrong_place_is_accepted() {
    for (entry, error) in [
        ("*", HostError::ForbiddenCharacter('*')),
        ("*.", HostError::Empty),
        ("*.com", HostError::SingleLabel),
        ("*example.com", HostError::ForbiddenCharacter('*')),
        ("a.*.example.com", HostError::ForbiddenCharacter('*')),
        ("*.*.example.com", HostError::ForbiddenCharacter('*')),
        ("example.*", HostError::ForbiddenCharacter('*')),
        ("*.127.0.0.1", HostError::NumericLastLabel),
    ] {
        assert_eq!(
            domain_error(entry),
            Some(PolicyError::Domain {
                entry: entry.to_owned(),
                error
            }),
            "{entry}"
        );
    }
}

#[test]
fn cp07_allowed_domain_that_deny_always_beats_starts_a_session() {
    for (allowed, denied, shown) in [
        ("example.com", "example.com", "example.com"),
        ("EXAMPLE.com.", "example.com", "example.com"),
        ("a.example.com", "*.example.com", "a.example.com"),
        ("*.example.com", "*.example.com", "*.example.com"),
        ("*.a.example.com", "*.example.com", "*.a.example.com"),
        // A denied name closes everything under it too.
        ("a.example.com", "example.com", "a.example.com"),
        ("*.example.com", "example.com", "*.example.com"),
        ("*.a.example.com", "example.com", "*.a.example.com"),
    ] {
        let text = format!("domains = ['{allowed}']\ndenied_domains = ['{denied}']");
        assert_eq!(
            parse(&text, PathFlavor::Linux).err(),
            Some(PolicyError::Conflict {
                allowed: shown.to_owned(),
                denied: denied.to_owned()
            }),
            "{allowed} / {denied}"
        );
    }
}

#[test]
fn cp07_deny_inside_an_allowed_domain_is_called_a_conflict() -> Fixture {
    for (allowed, denied) in [
        ("*.example.com", "bad.example.com"),
        ("*.example.com", "*.bad.example.com"),
        ("example.com", "*.example.com"),
        ("example.com", "a.example.com"),
        ("example.com", "example.org"),
        ("*.badexample.com", "*.example.com"),
        ("*.badexample.com", "example.com"),
        ("badexample.com", "example.com"),
    ] {
        hosts(&format!(
            "domains = ['{allowed}']\ndenied_domains = ['{denied}']"
        ))?;
    }
    Ok(())
}

#[test]
fn cp07_host_is_resolved_through_the_search_list() -> Fixture {
    // Without the dot at the end a resolver may try `example.com.corp.internal` first,
    // and the connection goes to a host that no rule was asked about.
    assert_eq!(host("example.com")?.absolute(), "example.com.");
    assert_eq!(host("A.B.Example.COM.")?.absolute(), "a.b.example.com.");
    // The name that is stored, compared and shown has none.
    assert_eq!(host("example.com.")?.to_string(), "example.com");
    Ok(())
}
