//! Hosts: one canonical ASCII spelling, and the rules that open or close them.

use std::collections::BTreeSet;
use std::fmt;

/// A DNS host name in its one canonical spelling: ASCII, lower case, no trailing dot.
///
/// The same text is stored, compared and shown. An internationalised name exists only in
/// its `xn--` form, which is kept as written, so look-alike letters stay visible.
///
/// Whoever looks the name up must use [`absolute`](Self::absolute), not the shown text.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Host(String);

/// Why a text is not a host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostError {
    Empty,
    /// More than 253 characters.
    TooLong,
    /// A dot at the start, two dots in a row, or two at the end.
    EmptyLabel,
    /// More than 63 characters.
    LabelTooLong,
    /// Anything but a letter, a digit, `-` and `.`. That covers a port or an IPv6
    /// address (`:`), userinfo (`@`), a path (`/`), a wildcard, and every non-ASCII
    /// character: an internationalised name must be given in its `xn--` form.
    ForbiddenCharacter(char),
    HyphenAtLabelEdge,
    /// The last label starts with a digit. No domain ends that way, and every spelling
    /// of an IPv4 address does: dotted, shortened, decimal, octal or hexadecimal.
    NumericLastLabel,
    /// `localhost` or a name under it.
    Localhost,
    /// A name without a dot depends on the resolver's search list.
    SingleLabel,
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Empty => "비어 있습니다",
            Self::TooLong => "253자보다 깁니다",
            Self::EmptyLabel => "점이 겹치거나 처음에 있습니다",
            Self::LabelTooLong => "점 사이의 이름이 63자보다 깁니다",
            Self::ForbiddenCharacter(character) => {
                return write!(
                    f,
                    "'{character}' 글자는 쓸 수 없습니다. 이름만 적고, 한글 도메인은 xn--로 적으세요"
                );
            }
            Self::HyphenAtLabelEdge => "점 사이의 이름이 '-'로 시작하거나 끝납니다",
            Self::NumericLastLabel => "IP 주소는 쓸 수 없습니다",
            Self::Localhost => "이 컴퓨터의 포트는 loopback_ports에 적으세요",
            Self::SingleLabel => "점이 있는 전체 이름으로 적으세요",
        })
    }
}

/// Why a host is not open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostDenial {
    /// The policy file denies it. Never ask.
    DeniedByPolicy,
    /// The user refused it earlier in this session. Never ask again.
    RefusedThisSession,
    /// Neither allowed nor refused. The only denial that may be put to the user.
    NotListed,
}

impl Host {
    pub fn parse(text: &str) -> Result<Self, HostError> {
        let name = text.strip_suffix('.').unwrap_or(text).to_ascii_lowercase();
        if name.is_empty() {
            return Err(HostError::Empty);
        }
        if name.len() > 253 {
            return Err(HostError::TooLong);
        }
        for label in name.split('.') {
            check_label(label)?;
        }
        let last = name
            .rsplit_once('.')
            .map_or(name.as_str(), |(_, last)| last);
        if last.starts_with(|c: char| c.is_ascii_digit()) {
            return Err(HostError::NumericLastLabel);
        }
        if last == "localhost" {
            return Err(HostError::Localhost);
        }
        if !name.contains('.') {
            return Err(HostError::SingleLabel);
        }
        Ok(Self(name))
    }

    /// The name with the dot at the end, which is the form to hand to a resolver.
    /// Without the dot a resolver may put its search list behind the name and connect
    /// to `example.com.corp.internal`, a host that no rule was asked about.
    pub fn absolute(&self) -> String {
        format!("{}.", self.0)
    }
}

impl Host {
    /// Whether `self` is a name below `base`: `a.b.example` is under `b.example`.
    fn is_under(&self, base: &Self) -> bool {
        self.0
            .strip_suffix(base.0.as_str())
            .is_some_and(|front| front.ends_with('.'))
    }
}

fn check_label(label: &str) -> Result<(), HostError> {
    if label.is_empty() {
        return Err(HostError::EmptyLabel);
    }
    let allowed = |c: &char| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-';
    if let Some(forbidden) = label.chars().find(|c| !allowed(c)) {
        return Err(HostError::ForbiddenCharacter(forbidden));
    }
    if label.len() > 63 {
        return Err(HostError::LabelTooLong);
    }
    if label.starts_with('-') || label.ends_with('-') {
        return Err(HostError::HyphenAtLabelEdge);
    }
    Ok(())
}

impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A policy file entry: a host, or `*.` and a host for the names under it at any depth.
///
/// The two lists read a plain host differently. Allowed, it opens that one host. Denied,
/// it closes that host and every name under it, so that denying a name is never undone
/// by a longer one.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum HostPattern {
    Exact(Host),
    /// Written `*.host`: the names under the host, not the host itself.
    Under(Host),
}

impl HostPattern {
    pub(crate) fn parse(text: &str) -> Result<Self, HostError> {
        match text.strip_prefix("*.") {
            Some(base) => Host::parse(base).map(Self::Under),
            None => Host::parse(text).map(Self::Exact),
        }
    }

    /// As an allowed entry.
    fn opens(&self, host: &Host) -> bool {
        match self {
            Self::Exact(exact) => exact == host,
            Self::Under(base) => host.is_under(base),
        }
    }

    /// As a denied entry.
    fn closes(&self, host: &Host) -> bool {
        match self {
            Self::Exact(name) => name == host || host.is_under(name),
            Self::Under(base) => host.is_under(base),
        }
    }

    /// Whether `denied` closes every host that `self` opens.
    pub(crate) fn is_within(&self, denied: &Self) -> bool {
        match self {
            Self::Exact(host) => denied.closes(host),
            Self::Under(base) => self == denied || denied.closes(base),
        }
    }
}

impl fmt::Display for HostPattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exact(host) => write!(f, "{host}"),
            Self::Under(base) => write!(f, "*.{base}"),
        }
    }
}

/// The host lists of one policy, and what the user decided during this session.
#[derive(Debug, Clone)]
pub(crate) struct HostRules {
    allowed: BTreeSet<HostPattern>,
    denied: BTreeSet<HostPattern>,
    approved: BTreeSet<Host>,
    refused: BTreeSet<Host>,
}

impl HostRules {
    pub(crate) fn new(allowed: BTreeSet<HostPattern>, denied: BTreeSet<HostPattern>) -> Self {
        Self {
            allowed,
            denied,
            approved: BTreeSet::new(),
            refused: BTreeSet::new(),
        }
    }

    pub(crate) fn check(&self, host: &Host) -> Result<(), HostDenial> {
        if self.denied.iter().any(|pattern| pattern.closes(host)) {
            Err(HostDenial::DeniedByPolicy)
        } else if self.refused.contains(host) {
            Err(HostDenial::RefusedThisSession)
        } else if self.approved.contains(host)
            || self.allowed.iter().any(|pattern| pattern.opens(host))
        {
            Ok(())
        } else {
            Err(HostDenial::NotListed)
        }
    }

    pub(crate) fn allowed(&self) -> &BTreeSet<HostPattern> {
        &self.allowed
    }

    /// Those of them that are still open.
    pub(crate) fn approved(&self) -> impl Iterator<Item = &Host> {
        self.approved.iter().filter(|host| self.check(host).is_ok())
    }

    pub(crate) fn approve(&mut self, host: Host) {
        self.approved.insert(host);
    }

    pub(crate) fn refuse(&mut self, host: Host) {
        self.refused.insert(host);
    }
}
