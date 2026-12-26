//! The MCP servers that the user has written down, in `mcp.toml` beside the policy file
//! (ADR 0011). Nothing of a repository comes here.
//!
//! ```toml
//! [servers.docs]
//! command = ['/opt/homebrew/bin/docs-mcp', '--quiet']
//!
//! [servers.linear]
//! url = 'https://mcp.example.com/mcp'
//! token = true
//! allow = ['get_issue']
//! ```
//!
//! No key takes a secret. Whatever stands in `command` can be read inside the sandbox.

mod call;
pub mod message;
mod tools;

use std::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use toml::de::{DeTable, DeValue};

use crate::PolicyError;
use crate::domain::Host;
use crate::file::strings;

pub use call::{AllowedCall, Decision, McpCall, Permitted, Refusal, decide};
pub use tools::{Tool, Tools};

const MAX_SERVERS: usize = 16;
const MAX_NAME: usize = 32;
const MAX_PARTS: usize = 64;
const MAX_PART: usize = 4096;
const MAX_TOOL: usize = 64;

/// The servers of the file, sorted by name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Servers(BTreeMap<Name, Place>);

impl Servers {
    pub fn iter(&self) -> impl Iterator<Item = (&Name, &Place)> {
        self.0.iter()
    }

    /// Those that are called from outside.
    pub fn remote(&self) -> impl Iterator<Item = (&Name, &Remote)> {
        self.iter().filter_map(|(name, place)| match place {
            Place::Remote(remote) => Some((name, remote)),
            Place::Inside { .. } => None,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// pi starts it inside the sandbox. Each part is as written: no shell reads them.
    Inside {
        command: Vec<String>,
    },
    Remote(Remote),
}

/// A server that is called over HTTP, from outside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    pub address: Address,
    /// Whether it gets a token from the credential store.
    pub token: bool,
    /// The tools that are called without a question.
    pub allow: BTreeSet<ToolName>,
}

/// The name of a server: `[a-z0-9]+(-[a-z0-9]+)*`, at most 32. pi takes `-` and `_` for the same,
/// and puts `__` between a server's name and a tool's.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Name(String);

impl Name {
    pub fn parse(text: &str) -> Option<Self> {
        let part = |part: &str| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        };
        (text.len() <= MAX_NAME && text.split('-').all(part)).then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// So that a map by name is asked with a text.
impl Borrow<str> for Name {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The name of a tool: `[A-Za-z0-9_.-]{1,64}`. Compared exactly.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ToolName(String);

impl ToolName {
    pub fn parse(text: &str) -> Option<Self> {
        let named = (1..=MAX_TOOL).contains(&text.len())
            && text
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte));
        named.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ToolName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Where a remote server is: `https`, port 443, and a path. No user name, query or fragment, so
/// nothing that could be a secret or a second meaning.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Address {
    host: Host,
    path: String,
}

impl Address {
    pub fn parse(url: &str) -> Option<Self> {
        let rest = url.strip_prefix("https://")?;
        let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        let path = if path.is_empty() { "/" } else { path };
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"._~/-".contains(&byte);
        if !path.bytes().all(plain) {
            return None;
        }
        Some(Self {
            host: Host::parse(host).ok()?,
            path: path.to_owned(),
        })
    }

    pub fn host(&self) -> &Host {
        &self.host
    }

    /// Begins with `/`.
    pub fn path(&self) -> &str {
        &self.path
    }
}

/// `https://host/path`, as it is shown and as its token is kept under.
impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "https://{}{}", self.host, self.path)
    }
}

/// Why the file was not accepted. Each one stops the session from starting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpError {
    /// What the policy file says of the same mistake.
    File(PolicyError),
    UnknownKey(String),
    /// A key that would take a secret into the sandbox.
    Secret(String),
    /// Not a table, a string or a truth value where one belongs.
    WrongType(String),
    Name(String),
    TooMany,
    /// Not exactly one of `command` and `url`.
    Place(String),
    /// No parts, too many, an empty program, or a part that is too long.
    Command(String),
    /// pi puts the home of the sandbox there, which is not what the user wrote.
    Tilde(String),
    /// Of the server with this name. The text is not repeated: it may hold a secret.
    Address(String),
    Tool(String),
}

impl fmt::Display for McpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(error) => fmt::Display::fmt(error, f),
            Self::UnknownKey(key) => write!(f, "'{key}'라는 설정은 없습니다"),
            Self::Secret(key) => write!(
                f,
                "'{key}'는 쓸 수 없습니다. 비밀은 샌드박스에 넣지 않습니다. command에 적은 글도 \
                 안에서 모두 읽힙니다. 비밀이 필요한 서버는 url로 적으세요"
            ),
            Self::WrongType(key) => write!(f, "'{key}'의 형이 틀렸습니다"),
            Self::Name(name) => write!(
                f,
                "서버 이름 '{name}': 소문자와 숫자를 '-' 하나로 이어 32자 안으로 적으세요"
            ),
            Self::TooMany => write!(f, "서버는 {MAX_SERVERS}개까지입니다"),
            Self::Place(name) => write!(f, "서버 {name}: command와 url 가운데 하나만 적으세요"),
            Self::Command(name) => write!(
                f,
                "서버 {name}: command는 문자열 1개에서 {MAX_PARTS}개까지의 목록이고, 첫 문자열은 \
                 프로그램입니다. 하나는 4 KiB까지입니다"
            ),
            Self::Tilde(part) => write!(
                f,
                "'{part}': '~'는 홈 폴더로 읽지 않습니다. 절대 경로를 적으세요"
            ),
            Self::Address(name) => write!(
                f,
                "서버 {name}: url은 https://이름/경로 꼴로 적으세요. 사용자 이름, port, '?', '#'은 \
                 쓸 수 없습니다"
            ),
            Self::Tool(tool) => write!(
                f,
                "allow의 '{tool}': 도구 이름을 그대로 적으세요. 영문, 숫자, '_', '.', '-'만 \
                 64자까지입니다"
            ),
        }
    }
}

/// Reads the file. No text is no server.
pub fn parse(text: &str) -> Result<Servers, McpError> {
    let table = DeTable::parse(text)
        .map_err(|error| McpError::File(PolicyError::Syntax(error.to_string())))?;
    let mut servers = BTreeMap::new();
    for (key, value) in table.get_ref() {
        let key = key.get_ref().as_ref();
        if key != "servers" {
            return Err(McpError::UnknownKey(key.to_owned()));
        }
        let each = value.get_ref().as_table();
        for (name, value) in each.ok_or_else(|| McpError::WrongType(key.to_owned()))? {
            let name = name.get_ref().as_ref();
            let name = Name::parse(name).ok_or_else(|| McpError::Name(name.to_owned()))?;
            let place = place(text, &name, value.get_ref())?;
            servers.insert(name, place);
        }
    }
    if servers.len() > MAX_SERVERS {
        return Err(McpError::TooMany);
    }
    Ok(Servers(servers))
}

fn place(text: &str, name: &Name, value: &DeValue<'_>) -> Result<Place, McpError> {
    let name = name.as_str();
    let (mut command, mut address, mut token, mut allow) = (None, None, None, None);
    let table = value.as_table();
    for (key, value) in table.ok_or_else(|| McpError::WrongType(name.to_owned()))? {
        let (key, value) = (key.get_ref().as_ref(), value.get_ref());
        let wrong_type = || McpError::WrongType(key.to_owned());
        let list = || strings(text, key, value).map_err(McpError::File);
        match key {
            "command" => command = Some(parts(name, &list()?)?),
            "url" => {
                let url = value.as_str().ok_or_else(wrong_type)?;
                let wrong = || McpError::Address(name.to_owned());
                address = Some(Address::parse(url).ok_or_else(wrong)?);
            }
            // A token is a secret, and lies in the credential store.
            "token" => match value.as_bool() {
                Some(yes) => token = Some(yes),
                None => return Err(McpError::Secret(key.to_owned())),
            },
            "allow" => allow = Some(tools(&list()?)?),
            "env" | "headers" => return Err(McpError::Secret(key.to_owned())),
            _ => return Err(McpError::UnknownKey(key.to_owned())),
        }
    }
    match (command, address) {
        (Some(command), None) => {
            // Both say something of a call from outside, which this server never gets.
            if token.is_some() {
                return Err(McpError::UnknownKey("token".to_owned()));
            }
            if allow.is_some() {
                return Err(McpError::UnknownKey("allow".to_owned()));
            }
            Ok(Place::Inside { command })
        }
        (None, Some(address)) => Ok(Place::Remote(Remote {
            address,
            token: token.unwrap_or(false),
            allow: allow.unwrap_or_default(),
        })),
        _ => Err(McpError::Place(name.to_owned())),
    }
}

fn parts(name: &str, parts: &[&str]) -> Result<Vec<String>, McpError> {
    let program = parts.first().is_some_and(|program| !program.is_empty());
    let sized = parts.len() <= MAX_PARTS && parts.iter().all(|part| part.len() <= MAX_PART);
    if !program || !sized {
        return Err(McpError::Command(name.to_owned()));
    }
    if let Some(part) = parts.iter().find(|part| part.starts_with('~')) {
        return Err(McpError::Tilde((*part).to_owned()));
    }
    Ok(parts.iter().map(|&part| part.to_owned()).collect())
}

fn tools(names: &[&str]) -> Result<BTreeSet<ToolName>, McpError> {
    let tool =
        |name: &&str| ToolName::parse(name).ok_or_else(|| McpError::Tool((*name).to_owned()));
    names.iter().map(tool).collect()
}

#[cfg(test)]
mod tests {
    use super::{Address, McpError, Place, Remote, ToolName, parse};
    use crate::PolicyError;

    #[test]
    fn cp18_server_of_mcp_toml_is_read_otherwise_than_written() {
        let text = "[servers.docs]\ncommand = ['/bin/docs', '--quiet']\n\n\
                    [servers.linear-2]\nurl = 'https://MCP.example.com./mcp'\ntoken = true\n\
                    allow = ['get_issue', 'list.issues']\n\n\
                    [servers.open]\nurl = 'https://open.example.com'\n";
        let remote = |url: &str, token, allow: &[&str]| {
            let tools = allow.iter().map(|tool| ToolName::parse(tool).unwrap());
            Place::Remote(Remote {
                address: Address::parse(url).unwrap(),
                token,
                allow: tools.collect(),
            })
        };
        let command = vec!["/bin/docs".to_owned(), "--quiet".to_owned()];
        let servers = parse(text).unwrap();
        let read: Vec<_> = servers
            .iter()
            .map(|(name, place)| (name.as_str(), place.clone()))
            .collect();
        let linear = remote(
            "https://mcp.example.com/mcp",
            true,
            &["get_issue", "list.issues"],
        );
        assert_eq!(
            read,
            [
                ("docs", Place::Inside { command }),
                ("linear-2", linear),
                ("open", remote("https://open.example.com/", false, &[])),
            ]
        );
        let remote: Vec<String> = servers
            .remote()
            .map(|(name, remote)| format!("{name} {}", remote.address))
            .collect();
        assert_eq!(
            remote,
            [
                "linear-2 https://mcp.example.com/mcp",
                "open https://open.example.com/"
            ]
        );
        assert!(parse("").unwrap().is_empty());
        assert!(parse("[servers]\n").unwrap().is_empty());
        // As the other crates name them.
        assert!(!servers.is_empty() && parse("").unwrap().is_empty());
        let name = super::Name::parse("docs").unwrap();
        assert_eq!(std::borrow::Borrow::<str>::borrow(&name), "docs");
        let tool = ToolName::parse("list.issues").unwrap();
        let text = "list.issues".to_owned();
        assert_eq!((tool.as_str(), tool.to_string()), ("list.issues", text));
    }

    #[test]
    fn cp18_address_says_more_than_a_host_and_a_path() {
        for url in [
            "http://a.example/",
            "HTTPS://a.example/",
            "https://user@a.example/",
            "https://user:secret@a.example/",
            "https://a.example:443/",
            "https://a.example?q=1",
            "https://a.example/?q=1",
            "https://a.example/#x",
            "https://a.example/a b",
            "https://a.example/%2e",
            "https://127.0.0.1/",
            "https://[::1]/",
            "https://localhost/",
            "https://intranet/",
            "https:///mcp",
        ] {
            assert_eq!(Address::parse(url), None, "{url}");
            let text = format!("[servers.a]\nurl = '{url}'\n");
            let refused = Err(McpError::Address("a".to_owned()));
            assert_eq!(parse(&text), refused, "{url}");
        }
        let address = Address::parse("https://a.example/v1/mcp_~.x-/").unwrap();
        assert_eq!(address.host().to_string(), "a.example");
        assert_eq!(address.path(), "/v1/mcp_~.x-/");
    }

    #[test]
    fn cp18_secret_has_a_place_in_the_configuration() {
        for (line, key) in [
            ("env = { TOKEN = 'abc' }", "env"),
            ("headers = { Authorization = 'Bearer abc' }", "headers"),
            ("token = 'abc'", "token"),
        ] {
            for place in ["command = ['x']", "url = 'https://a.example/'"] {
                let text = format!("[servers.a]\n{place}\n{line}\n");
                assert_eq!(
                    parse(&text),
                    Err(McpError::Secret(key.to_owned())),
                    "{text}"
                );
            }
        }
        let message = McpError::Secret("env".to_owned()).to_string();
        assert!(
            message.contains("비밀은 샌드박스에 넣지 않습니다"),
            "{message}"
        );
    }

    #[test]
    fn cp18_unreadable_configuration_starts_a_session() {
        let server = |body: &str| format!("[servers.a]\n{body}\n");
        let error = |text: &str| parse(text).expect_err(text);
        assert!(matches!(
            error("servers = ["),
            McpError::File(PolicyError::Syntax(_))
        ));
        assert!(matches!(
            error("[servers.a]\ncommand=['x']\n[servers.a]\ncommand=['y']"),
            McpError::File(PolicyError::Syntax(_))
        ));
        for (text, key) in [
            ("server = 1".to_owned(), "server"),
            (server("command = ['x']\ncwd = '/'"), "cwd"),
            (server("command = ['x']\nallow = []"), "allow"),
            (server("command = ['x']\ntoken = false"), "token"),
        ] {
            assert_eq!(error(&text), McpError::UnknownKey(key.to_owned()), "{text}");
        }
        for (text, key) in [
            ("servers = 1".to_owned(), "servers"),
            ("servers.a = 1".to_owned(), "a"),
            (server("url = 1"), "url"),
        ] {
            assert_eq!(error(&text), McpError::WrongType(key.to_owned()), "{text}");
        }
        assert_eq!(
            error(&server("command = 'x'")),
            McpError::File(PolicyError::WrongType("command".to_owned()))
        );
        assert_eq!(
            error(&server("command = [\"a\\tb\"]")),
            McpError::File(PolicyError::Escape("\"a\\tb\"".to_owned()))
        );
        for body in ["", "command = ['x']\nurl = 'https://a.example/'"] {
            assert_eq!(error(&server(body)), McpError::Place("a".to_owned()));
        }
        for tool in ["'*'", "' get'", "''", "'a/b'"] {
            let text = server(&format!("url = 'https://a.example/'\nallow = [{tool}]"));
            assert!(matches!(error(&text), McpError::Tool(_)), "{text}");
        }
        let tool = |length| {
            server(&format!(
                "url = 'https://a.example/'\nallow = ['{}']",
                "t".repeat(length)
            ))
        };
        assert!(parse(&tool(64)).is_ok());
        assert!(parse(&tool(65)).is_err());
    }

    #[test]
    fn cp18_name_is_read_by_pi_as_another() {
        let named = |name: &str| parse(&format!("[servers.'{name}']\ncommand = ['x']\n"));
        for name in ["a", "0", "a-b-0", &"a".repeat(32)] {
            assert!(named(name).is_ok(), "{name}");
        }
        for name in [
            "",
            "a_b",
            "a--b",
            "-a",
            "a-",
            "A",
            "a.b",
            "가",
            &"a".repeat(33),
        ] {
            assert_eq!(named(name), Err(McpError::Name(name.to_owned())), "{name}");
        }
        let many = |count| {
            let servers = (0..count).map(|at| format!("[servers.s{at}]\ncommand = ['x']\n"));
            parse(&servers.collect::<String>())
        };
        assert_eq!(many(16).unwrap().iter().count(), 16);
        assert_eq!(many(17), Err(McpError::TooMany));
    }

    #[test]
    fn cp18_command_runs_otherwise_than_written() {
        let command = |parts: &[String]| {
            let parts: Vec<String> = parts.iter().map(|part| format!("'{part}'")).collect();
            parse(&format!("[servers.a]\ncommand = [{}]\n", parts.join(",")))
        };
        let of = |parts: &[&str]| {
            command(
                &parts
                    .iter()
                    .map(|&part| part.to_owned())
                    .collect::<Vec<_>>(),
            )
        };
        let refused = Err(McpError::Command("a".to_owned()));
        assert_eq!(of(&[]), refused);
        assert_eq!(of(&[""]), refused);
        assert!(of(&["x", ""]).is_ok());
        assert!(command(&vec!["x".to_owned(); 64]).is_ok());
        assert_eq!(command(&vec!["x".to_owned(); 65]), refused);
        assert!(command(&["x".repeat(4096)]).is_ok());
        assert_eq!(command(&["x".repeat(4097)]), refused);
        for part in ["~", "~/bin/x", "~me/x"] {
            assert_eq!(of(&["x", part]), Err(McpError::Tilde(part.to_owned())));
            assert_eq!(of(&[part]), Err(McpError::Tilde(part.to_owned())));
        }
        assert!(of(&["a~b"]).is_ok());
    }
}
