//! The sandbox policy file: TOML, read once when a session starts.
//!
//! ```toml
//! read_paths = ['/usr/lib']
//! write_paths = ['/home/me/.cache/tool']
//! denied_paths = ['/home/me/.cache/tool/secrets']
//! domains = ['crates.io', '*.crates.io']
//! denied_domains = ['evil.crates.io']
//! git_repositories = ['github.com/owner/name']
//! loopback_ports = [5432]
//! ```
//!
//! Every key may be left out and then lists nothing. Anything else in the file is an
//! error, and an error means the session does not start.
//!
//! Strings go in single quotes, where TOML takes every character as written:
//! `'C:\work'`. In double quotes a backslash starts an escape, and `"C:/build\x64"`
//! is the path `C:\buildd`. A backslash in a double-quoted string is therefore an
//! error.
//!
//! A path is one resolved path, not a pattern, and covers everything under it. A write
//! path can also be read. To keep part of a write path from being written, deny it or
//! list the writable parts one by one: a read path under a write path is an error.
//!
//! An allowed domain is that one host, and `*.` in front makes it the names under the
//! host instead. A denied domain closes the host and every name under it.

use std::collections::BTreeSet;
use std::fmt;
use std::num::NonZeroU16;

use toml::de::{DeTable, DeValue};

use crate::approval::Approved;
use crate::domain::{Host, HostDenial, HostError, HostPattern, HostRules};
use crate::path::{Access, PathDenial, PathError, PathFlavor, PathRules, ResolvedPath};

/// What one session's sandbox may reach.
///
/// It comes from the policy file and from nowhere else. After that only
/// [`approve_host`](Self::approve_host) widens it, and nothing here outlives the session.
#[derive(Debug, Clone)]
pub struct Policy {
    paths: PathRules,
    hosts: HostRules,
    repositories: BTreeSet<Repository>,
    loopback_ports: BTreeSet<NonZeroU16>,
}

/// Why the policy file was not accepted. Each one stops the session from starting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyError {
    /// Not TOML, or a key given twice. Holds the parser's message.
    Syntax(String),
    UnknownKey(String),
    /// The key does not hold a list of strings, or of integers for `loopback_ports`.
    WrongType(String),
    /// A double-quoted string with a backslash in it, as written. TOML reads the
    /// backslash as an escape, so the string is not the text between the quotes. Single
    /// quotes say what they mean.
    Escape(String),
    Path {
        entry: String,
        error: PathError,
    },
    Domain {
        entry: String,
        error: HostError,
    },
    /// Not `github.com/owner/name`.
    Repository(String),
    /// Not a port number from 1 to 65535.
    Port(String),
    /// `allowed` opens what `denied` is there to keep closed.
    ///
    /// For a denied path or domain the deny always wins, so the allowed entry could
    /// never apply. For a read path under a write path, which is what `denied` then
    /// holds, the write path wins and the files would stay writable.
    Conflict {
        allowed: String,
        denied: String,
    },
    /// The path entry is not the path that the disk has for it: `on_disk` is what the
    /// resolver answered. Rules are compared with resolved paths, so the entry would
    /// never apply.
    Unresolved {
        entry: String,
        on_disk: Option<String>,
    },
}

/// One short sentence for the user, about the entry as it stands in the file.
impl fmt::Display for PolicyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax(problem) => write!(f, "TOML 문법에 맞지 않습니다: {}", problem.trim_end()),
            Self::UnknownKey(key) => write!(f, "'{key}'라는 설정은 없습니다"),
            Self::WrongType(key) => {
                write!(f, "'{key}'에는 목록이 와야 합니다. 예: {key} = [...]")
            }
            Self::Escape(entry) => write!(
                f,
                "{entry}: 큰따옴표 안의 역슬래시는 다른 글자로 바뀝니다. 작은따옴표를 쓰세요"
            ),
            Self::Path { entry, error } => write!(f, "경로 '{entry}': {error}"),
            Self::Domain { entry, error } => write!(f, "도메인 '{entry}': {error}"),
            Self::Repository(entry) => {
                write!(f, "저장소 '{entry}': github.com/소유자/이름으로 적으세요")
            }
            Self::Port(entry) => write!(f, "포트 {entry}: 1부터 65535까지의 숫자여야 합니다"),
            Self::Conflict { allowed, denied } => write!(
                f,
                "'{allowed}'와 '{denied}'가 부딪칩니다. 둘 가운데 하나를 지우세요"
            ),
            Self::Unresolved {
                entry,
                on_disk: Some(on_disk),
            } => write!(
                f,
                "경로 '{entry}': 디스크에는 '{on_disk}'입니다. 그대로 적으세요"
            ),
            Self::Unresolved {
                entry,
                on_disk: None,
            } => write!(f, "경로 '{entry}': 디스크에서 찾아갈 수 없습니다"),
        }
    }
}

/// A git repository the session may fetch from and push to. Shown as
/// `github.com/owner/name` in lower case, which is how GitHub compares them.
///
/// A value is a name and no permission. [`git::Request::read`](crate::git::Request::read)
/// decides whether a request is for a listed one. Do not compare a URL with the text shown
/// here: `https://github.com/Owner/Name.git` is the same repository and is not that text.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Repository {
    owner: String,
    name: String,
}

impl Repository {
    /// The one place that decides which hosts there are. Before a second one is added, check
    /// for it what holds for GitHub: it compares repositories without case, as this type does,
    /// and branches with case, as [`push::Branch`](crate::push::Branch) does. git's own server
    /// on a disk that knows no case moved `main` after a push to `MAIN`.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('/');
        let (Some(host), Some(owner), Some(name), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return None;
        };
        let repository = Self::new(owner, name)?;
        host.eq_ignore_ascii_case("github.com")
            .then_some(repository)
    }

    /// `name` comes without the `.git` that a URL may add. GitHub compares owner and name
    /// without case, takes `.git` off once and only in lower case (measured 2026-12-23 with
    /// `git/git`). What still ends in it here, in any case, names nothing.
    pub(crate) fn new(owner: &str, name: &str) -> Option<Self> {
        let is_name = |part: &str, longest: usize| {
            !matches!(part, "" | "." | "..")
                && part.len() <= longest
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        };
        let (owner, name) = (owner.to_ascii_lowercase(), name.to_ascii_lowercase());
        // The lengths are GitHub's own limits.
        let accepted = is_name(&owner, 39) && is_name(&name, 100) && !name.ends_with(".git");
        accepted.then_some(Self { owner, name })
    }

    /// The path on github.com of something below this repository.
    pub(crate) fn path(&self, below: &str) -> String {
        format!("/{}/{}.git/{below}", self.owner, self.name)
    }

    pub(crate) fn owner(&self) -> &str {
        &self.owner
    }

    /// `owner/name`, as the API of GitHub calls it.
    pub(crate) fn full_name(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }
}

impl fmt::Display for Repository {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "github.com/{}/{}", self.owner, self.name)
    }
}

impl Policy {
    /// Reads the policy file. `flavor` says how its paths are spelled.
    ///
    /// `resolve` is asked about every path entry and answers with the path as the disk
    /// has it: each symlink followed, each name in the case and form it is stored in.
    /// For an entry that does not exist it resolves the part that does and keeps the
    /// rest. An entry that is not its own answer, or that gets `None`, is an error.
    pub fn parse(
        text: &str,
        flavor: PathFlavor,
        mut resolve: impl FnMut(&str) -> Option<String>,
    ) -> Result<Self, PolicyError> {
        let table = DeTable::parse(text).map_err(|error| PolicyError::Syntax(error.to_string()))?;

        let mut read = BTreeSet::new();
        let mut write = BTreeSet::new();
        let mut denied_paths = BTreeSet::new();
        let mut domains = BTreeSet::new();
        let mut denied_domains = BTreeSet::new();
        let mut repositories = BTreeSet::new();
        let mut loopback_ports = BTreeSet::new();

        for (key, value) in table.get_ref() {
            let (key, value) = (key.get_ref().as_ref(), value.get_ref());
            let strings = || strings(text, key, value);
            match key {
                "read_paths" => read = paths(flavor, &strings()?, &mut resolve)?,
                "write_paths" => write = paths(flavor, &strings()?, &mut resolve)?,
                "denied_paths" => denied_paths = paths(flavor, &strings()?, &mut resolve)?,
                "domains" => domains = patterns(&strings()?)?,
                "denied_domains" => denied_domains = patterns(&strings()?)?,
                "git_repositories" => repositories = repos(&strings()?)?,
                "loopback_ports" => loopback_ports = ports(key, value)?,
                _ => return Err(PolicyError::UnknownKey(key.to_owned())),
            }
        }

        no_conflict(&read, &denied_paths, ResolvedPath::is_under)?;
        no_conflict(&write, &denied_paths, ResolvedPath::is_under)?;
        no_conflict(&write, &read, |write, read| read.is_below(write))?;
        no_conflict(&domains, &denied_domains, HostPattern::is_within)?;

        Ok(Self {
            paths: PathRules::new(flavor, read, write, denied_paths),
            hosts: HostRules::new(domains, denied_domains),
            repositories,
            loopback_ports,
        })
    }

    /// For a session whose files lie in `to`, another folder of the repository whose own folder is
    /// `from`: the policy was written for that one. Both paths are resolved.
    ///
    /// What is denied in `from` is denied at the same place in `to` as well, and stays denied where
    /// it was. What is listed in `from` is not opened any more: the session has its own copy.
    pub fn moved(&mut self, from: &str, to: &str) -> Result<(), PathError> {
        self.paths.moved(from, to)
    }

    /// Decides one access to a path that the caller has resolved: absolute, and with no
    /// symlink left in it. `Ok` is the only answer that allows.
    ///
    /// A refusal does not say that the sandbox cannot write there. For that question
    /// see [`certainly_not_writable`](Self::certainly_not_writable).
    pub fn check_path(&self, resolved: &str, access: Access) -> Result<(), PathDenial> {
        self.paths.check(resolved, access)
    }

    /// Whether it is certain that the sandbox can neither write to this resolved path
    /// nor replace it: no write path is the path, holds it or lies under it, in any
    /// spelling.
    ///
    /// `false` means "not certain", never "writable". A path that cannot be read as a
    /// resolved path gets `false`. So does a denied path under a write path, because
    /// this has to hold where the sandbox fails to keep a deny rule.
    pub fn certainly_not_writable(&self, resolved: &str) -> bool {
        self.paths.certainly_not_writable(resolved)
    }

    /// The directories above a denied path that may be written into: those for which
    /// [`check_path`](Self::check_path) answers [`PathDenial::HoldsDenied`].
    ///
    /// The sandbox has to keep each of them from being renamed, removed or replaced.
    /// Otherwise the denied path moves with its parent and its rule stays behind.
    pub fn denied_ancestors(&self) -> BTreeSet<ResolvedPath> {
        self.paths.denied_ancestors()
    }

    /// Decides whether a connection to the host may be opened. `Ok` is the only answer
    /// that allows. Resolve the name in its [`absolute`](Host::absolute) form.
    pub fn check_host(&self, host: &Host) -> Result<(), HostDenial> {
        self.hosts.check(host)
    }

    /// Opens this one host for the rest of the session. A host that the policy denies
    /// or that was refused in this session stays closed.
    pub fn approve_host(&mut self, host: Approved<Host>) {
        let (_, host) = host.into_parts();
        self.hosts.approve(host);
    }

    /// What the policy file allows, for the user to read. [`check_host`](Self::check_host)
    /// decides: a denied entry closes a part of what is here.
    pub fn domains(&self) -> &BTreeSet<HostPattern> {
        self.hosts.allowed()
    }

    /// The hosts that the user has opened for this session.
    pub fn approved_hosts(&self) -> impl Iterator<Item = &Host> {
        self.hosts.approved()
    }

    /// Closes this one host for the rest of the session, whatever allowed it.
    pub fn refuse_host(&mut self, host: Host) {
        self.hosts.refuse(host);
    }

    /// The approval state machine decides about hosts on a copy of its own.
    pub(crate) fn host_rules(&self) -> HostRules {
        self.hosts.clone()
    }

    pub(crate) fn flavor(&self) -> PathFlavor {
        self.paths.flavor
    }

    /// Every path the sandbox may read, the write paths among them.
    pub fn read_paths(&self) -> &BTreeSet<ResolvedPath> {
        &self.paths.readable
    }

    pub fn write_paths(&self) -> &BTreeSet<ResolvedPath> {
        &self.paths.writable
    }

    pub fn denied_paths(&self) -> &BTreeSet<ResolvedPath> {
        &self.paths.denied
    }

    /// Whether a request is for one of these is decided by
    /// [`git::Request::read`](crate::git::Request::read).
    pub fn repositories(&self) -> &BTreeSet<Repository> {
        &self.repositories
    }

    pub fn loopback_ports(&self) -> &BTreeSet<NonZeroU16> {
        &self.loopback_ports
    }
}

pub(crate) fn strings<'a>(
    text: &str,
    key: &str,
    value: &'a DeValue<'_>,
) -> Result<Vec<&'a str>, PolicyError> {
    let wrong_type = || PolicyError::WrongType(key.to_owned());
    let items = value.as_array().ok_or_else(wrong_type)?;
    items
        .iter()
        .map(|item| {
            let written = text.get(item.span()).ok_or_else(wrong_type)?;
            if written.starts_with('"') && written.contains('\\') {
                return Err(PolicyError::Escape(written.to_owned()));
            }
            item.get_ref().as_str().ok_or_else(wrong_type)
        })
        .collect()
}

fn paths(
    flavor: PathFlavor,
    entries: &[&str],
    resolve: &mut impl FnMut(&str) -> Option<String>,
) -> Result<BTreeSet<ResolvedPath>, PolicyError> {
    let mut paths = BTreeSet::new();
    for &entry in entries {
        let refused = |error| PolicyError::Path {
            entry: entry.to_owned(),
            error,
        };
        let path = ResolvedPath::parse(flavor, entry).map_err(refused)?;
        let text = path.to_string();
        if let Some(pattern) = text.chars().find(|c| "*?[".contains(*c)) {
            return Err(refused(PathError::ForbiddenCharacter(pattern)));
        }
        if path.has_short_name() {
            return Err(refused(PathError::ShortName));
        }
        let on_disk = resolve(&text);
        let answer = on_disk.as_deref();
        if answer
            .and_then(|answer| ResolvedPath::parse(flavor, answer).ok())
            .as_ref()
            != Some(&path)
        {
            return Err(PolicyError::Unresolved {
                entry: entry.to_owned(),
                on_disk,
            });
        }
        paths.insert(path);
    }
    Ok(paths)
}

fn patterns(entries: &[&str]) -> Result<BTreeSet<HostPattern>, PolicyError> {
    let parse = |entry: &&str| {
        HostPattern::parse(entry).map_err(|error| PolicyError::Domain {
            entry: (*entry).to_owned(),
            error,
        })
    };
    entries.iter().map(parse).collect()
}

fn repos(entries: &[&str]) -> Result<BTreeSet<Repository>, PolicyError> {
    let parse = |entry: &&str| {
        Repository::parse(entry).ok_or_else(|| PolicyError::Repository((*entry).to_owned()))
    };
    entries.iter().map(parse).collect()
}

fn ports(key: &str, value: &DeValue<'_>) -> Result<BTreeSet<NonZeroU16>, PolicyError> {
    let wrong_type = || PolicyError::WrongType(key.to_owned());
    let items = value.as_array().ok_or_else(wrong_type)?;
    items
        .iter()
        .map(|item| {
            let number = item.get_ref().as_integer().ok_or_else(wrong_type)?;
            u16::from_str_radix(number.as_str(), number.radix())
                .ok()
                .and_then(NonZeroU16::new)
                .ok_or_else(|| PolicyError::Port(number.to_string()))
        })
        .collect()
}

/// Two entries of which one could never do what it says are a mistake in the file.
fn no_conflict<T: fmt::Display>(
    allowed: &BTreeSet<T>,
    denied: &BTreeSet<T>,
    conflicts_with: impl Fn(&T, &T) -> bool,
) -> Result<(), PolicyError> {
    for allowed in allowed {
        if let Some(denied) = denied.iter().find(|denied| conflicts_with(allowed, denied)) {
            return Err(PolicyError::Conflict {
                allowed: allowed.to_string(),
                denied: denied.to_string(),
            });
        }
    }
    Ok(())
}
