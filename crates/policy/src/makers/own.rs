//! The servers that the user has written down in `models.toml`, in the folder of PieCrust, where no
//! sandbox reaches (ADR 0019). Each one is a maker with an API of the Chat kind.
//!
//! ```toml
//! [servers.local]
//! url = 'http://127.0.0.1:11434/v1'
//!
//! [servers.local.models.'qwen3:32b']
//! context = 131072
//! answer = 32768
//! # In dollars for a million tokens. Without these two nobody knows the price, and then nothing is
//! # sent while the session has a limit.
//! input = 0
//! output = 0
//! ```
//!
//! A request to it is checked like any other. What such a server does with the conversation nobody
//! here knows, nor whether it searches the web by itself: the user trusts it.

use std::collections::BTreeSet;
use std::fmt;
use std::net::SocketAddr;
use std::sync::OnceLock;

use toml::de::{DeTable, DeValue};

use super::{BEARER, CHAT, MAKERS, Maker, Terms, has_api_at};
use crate::cost::{Model, Price, price};
use crate::mcp::{Address, Name};

const MAX_SERVERS: usize = 4;
/// Of all servers together.
const MAX_MODELS: usize = 16;
const MAX_ID: usize = 128;
const MAX_TOKENS: u64 = 100_000_000;
/// Digits of the dollars, before the point.
const MAX_DOLLARS: usize = 6;

/// What is only known of a server that the user has written down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Own {
    /// `https://host/path` or `http://127.0.0.1:port/path`, without the end that every such API has.
    pub address: &'static str,
    /// A server on this machine itself, which is spoken to without TLS.
    pub local: Option<SocketAddr>,
    /// Whether it gets a key.
    pub key: bool,
}

/// Why the file was not accepted. Each one stops the session from starting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnError {
    Syntax(String),
    /// The line, and the name if it is one of [`SETTINGS`]: another one may be a key that the user
    /// put there.
    UnknownKey(usize, Option<&'static str>),
    /// Not a table, a text, a truth value or a number as it belongs there.
    WrongType(String),
    /// A key that would take a secret into the file.
    Secret,
    Name(String),
    /// Of the server with this name. The text is not repeated: it may hold a secret.
    Address(String),
    /// The address is that of a maker in the table.
    Known(String),
    /// The name of a model.
    Id(String),
    /// A model that another maker has too, so nobody could tell where the conversation goes.
    Taken(String),
    /// A server without a model, or a model without this.
    Missing(String, &'static str),
    /// `context` or `answer` of this model.
    Tokens(String),
    /// Only one of `input` and `output`, or not an amount.
    Price(String),
    TooMany,
}

impl fmt::Display for OwnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax(problem) => write!(f, "TOML이 아닙니다: {problem}"),
            Self::UnknownKey(line, Some(key)) => {
                write!(f, "{line}번째 줄: '{key}'라는 설정은 여기에 없습니다")
            }
            Self::UnknownKey(line, None) => {
                write!(f, "{line}번째 줄: 알 수 없는 이름의 설정이 있습니다")
            }
            Self::WrongType(key) => write!(f, "'{key}'의 형이 틀렸습니다"),
            Self::Secret => f.write_str(
                "'key'에는 true나 false만 적으세요. API key는 이 파일에 적지 않고 시스템의 저장소에 \
                 넣습니다",
            ),
            Self::Name(name) => write!(
                f,
                "서버 이름 '{name}': 소문자와 숫자를 '-' 하나로 이어 32자 안으로 적으세요"
            ),
            Self::Address(name) => write!(
                f,
                "서버 {name}: url은 https://이름/경로나 http://127.0.0.1:port/경로 꼴로 적으세요. \
                 https의 이름은 공개된 이름이어야 하고 port, 사용자 이름, '?', '#'은 쓸 수 없습니다"
            ),
            Self::Known(name) => write!(
                f,
                "서버 {name}: PieCrust가 아는 제공사의 주소입니다. 그 제공사의 API key를 넣고 모델을 \
                 고르세요"
            ),
            Self::Id(id) => write!(
                f,
                "모델 이름 '{}': 공백 없는 영문, 숫자, 기호로 {MAX_ID}자 안으로 적으세요",
                id.escape_debug()
            ),
            Self::Taken(id) => write!(
                f,
                "모델 {id}: 다른 제공사나 서버에 같은 이름이 있습니다. 서버에서 다른 이름을 붙이세요"
            ),
            Self::Missing(of, what) => write!(f, "{of}: {what}을(를) 적으세요"),
            Self::Tokens(id) => write!(
                f,
                "모델 {id}: context와 answer는 1 이상의 token 수이고, answer가 더 클 수 없습니다"
            ),
            Self::Price(id) => write!(
                f,
                "모델 {id}: input과 output은 100만 token의 달러 값이고 둘 다 적거나 둘 다 적지 \
                 않습니다. 0이나 1.25처럼 적으세요"
            ),
            Self::TooMany => write!(
                f,
                "서버는 {MAX_SERVERS}개까지, 모델은 모두 {MAX_MODELS}개까지입니다"
            ),
        }
    }
}

/// The names that mean something somewhere in the file.
const SETTINGS: [&str; 8] = [
    "servers", "url", "key", "models", "context", "answer", "input", "output",
];

fn line(text: &str, at: usize) -> usize {
    1 + text.get(..at).unwrap_or_default().matches('\n').count()
}

fn unknown(text: &str, at: usize, name: &str) -> OwnError {
    let ours = SETTINGS.into_iter().find(|ours| *ours == name);
    OwnError::UnknownKey(line(text, at), ours)
}

static OWN: OnceLock<&'static [Maker]> = OnceLock::new();

/// Those of this process.
pub(super) fn servers() -> &'static [Maker] {
    OWN.get().copied().unwrap_or_default()
}

/// Puts the servers of the file into the table of this process, for as long as it lives. They stay as
/// they were when it was first called: a change of the file is for the next process.
pub fn add(text: &str) -> Result<(), OwnError> {
    let servers = parse(text)?;
    let _the_first_ones_stay = OWN.set(servers.leak());
    Ok(())
}

/// ponytail: the texts live as long as the process, which reads one small file once.
fn keep(text: String) -> &'static str {
    text.leak()
}

/// Reads the file. No text is no server.
pub fn parse(text: &str) -> Result<Vec<Maker>, OwnError> {
    // Not the line itself, which may hold a key that the user put there.
    let table = DeTable::parse(text).map_err(|error| {
        let line = line(text, error.span().map_or(0, |span| span.start));
        OwnError::Syntax(format!("{line}번째 줄: {}", error.message()))
    })?;
    let mut servers = Vec::new();
    for (key, value) in table.get_ref() {
        let (at, key) = (key.span().start, key.get_ref().as_ref());
        if key != "servers" {
            return Err(unknown(text, at, key));
        }
        let each = value.get_ref().as_table();
        for (name, value) in each.ok_or_else(|| OwnError::WrongType(key.to_owned()))? {
            let (at, name) = (name.span().start, name.get_ref().as_ref());
            // A line `x = 1` here is no server, whatever it is.
            if value.get_ref().as_table().is_none() {
                return Err(unknown(text, at, name));
            }
            let name = Name::parse(name).ok_or_else(|| OwnError::Name(name.to_owned()))?;
            servers.push(server(text, name.as_str(), value.get_ref())?);
        }
    }
    let models = servers.iter().map(|server| server.models.len());
    if servers.len() > MAX_SERVERS || models.sum::<usize>() > MAX_MODELS {
        return Err(OwnError::TooMany);
    }
    // A model stands for the maker that gets the conversation.
    let mut ids = BTreeSet::new();
    for id in servers.iter().flat_map(|server| server.models) {
        let known = MAKERS.iter().any(|maker| maker.model(id.id).is_some());
        if known || !ids.insert(id.id) {
            return Err(OwnError::Taken(id.id.to_owned()));
        }
    }
    Ok(servers)
}

fn server(text: &str, name: &str, value: &DeValue<'_>) -> Result<Maker, OwnError> {
    let wrong_type = |key: &str| OwnError::WrongType(key.to_owned());
    let (mut place, mut with_key, mut models) = (None, false, Vec::new());
    for (key, value) in value.as_table().ok_or_else(|| wrong_type(name))? {
        let (at, key, value) = (key.span().start, key.get_ref().as_ref(), value.get_ref());
        match key {
            "url" => {
                place = Some(address(
                    name,
                    value.as_str().ok_or_else(|| wrong_type(key))?,
                )?)
            }
            // A key is a secret, and lies in the credential store.
            "key" => with_key = value.as_bool().ok_or(OwnError::Secret)?,
            "models" => {
                for (id, value) in value.as_table().ok_or_else(|| wrong_type(key))? {
                    if value.get_ref().as_table().is_none() {
                        return Err(unknown(text, id.span().start, id.get_ref()));
                    }
                    models.push(model(text, id.get_ref(), value.get_ref())?);
                }
            }
            _ => return Err(unknown(text, at, key)),
        }
    }
    let missing = |what| OwnError::Missing(format!("서버 {name}"), what);
    let (host, path, local) = place.ok_or_else(|| missing("url"))?;
    if models.is_empty() {
        return Err(missing("models"));
    }
    let scheme = if local.is_some() { "http" } else { "https" };
    Ok(Maker {
        // No maker of the table or of pi has such a name.
        id: keep(format!("own-{name}")),
        name: keep(format!("{name} ({host})")),
        family: "",
        target: keep(format!("{path}/chat/completions")),
        own: Some(Own {
            address: keep(format!("{scheme}://{host}{path}")),
            local,
            key: with_key,
        }),
        host: keep(host),
        others: &[],
        key: BEARER,
        way: CHAT,
        models: models.leak(),
        tried: true,
        refusal_fee: None,
        terms: Terms::NONE,
    })
}

/// The host, the path before the end that every such API has, and the address if it is on this
/// machine.
///
/// Nothing else is taken: a name of the local network or a plain `http` over it would show the
/// conversation and the key to whoever is there, and a way around the check of
/// [`is_public`](crate::tunnel::is_public) would let the proxy reach what no sandbox may.
fn address(name: &str, url: &str) -> Result<(String, String, Option<SocketAddr>), OwnError> {
    let wrong = || OwnError::Address(name.to_owned());
    let (address, local) = match url.strip_prefix("http://") {
        None => (Address::parse(url).ok_or_else(wrong)?, None),
        Some(rest) => {
            let (at, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
            let at: SocketAddr = at.parse().map_err(|_| wrong())?;
            // The rules for a path are the same, whoever is there.
            let address = Address::parse(&format!("https://this.machine{path}"));
            let address = address.filter(|_| at.ip().is_loopback() && at.port() > 0);
            (address.ok_or_else(wrong)?, Some(at))
        }
    };
    if local.is_none() && has_api_at(address.host()) {
        return Err(OwnError::Known(name.to_owned()));
    }
    let host = local.map_or_else(|| address.host().to_string(), |at| at.to_string());
    let path = address.path();
    // Some copy the whole of it.
    let path = path.strip_suffix("/chat/completions").unwrap_or(path);
    Ok((host, path.trim_end_matches('/').to_owned(), local))
}

fn model(text: &str, id: &str, value: &DeValue<'_>) -> Result<Model, OwnError> {
    let plain = (1..=MAX_ID).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_graphic());
    if !plain {
        return Err(OwnError::Id(id.to_owned()));
    }
    let (mut context, mut answer, mut input, mut output) = (None, None, None, None);
    let table = value.as_table();
    for (key, value) in table.ok_or_else(|| OwnError::WrongType(id.to_owned()))? {
        let (at, key, value) = (key.span().start, key.get_ref().as_ref(), value.get_ref());
        let tokens = || tokens(value).ok_or_else(|| OwnError::Tokens(id.to_owned()));
        let dollars = || thousandths(value).ok_or_else(|| OwnError::Price(id.to_owned()));
        match key {
            "context" => context = Some(tokens()?),
            "answer" => answer = Some(tokens()?),
            "input" => input = Some(dollars()?),
            "output" => output = Some(dollars()?),
            _ => return Err(unknown(text, at, key)),
        }
    }
    let missing = |what| OwnError::Missing(format!("모델 {id}"), what);
    let context = context.ok_or_else(|| missing("context"))?;
    let answer = answer.ok_or_else(|| missing("answer"))?;
    if answer > context {
        return Err(OwnError::Tokens(id.to_owned()));
    }
    let price: Option<Price> = match (input, output) {
        // What comes out of a cache is not dearer than what does not.
        (Some(input), Some(output)) => Some(price(input, input, input, output)),
        (None, None) => None,
        _ => return Err(OwnError::Price(id.to_owned())),
    };
    let id = keep(id.to_owned());
    Ok(Model {
        id,
        name: id,
        price,
        image: Some(0),
        window: context,
        // Nobody knows whether the number in a request bounds what the model thinks.
        longest: answer,
        long: None,
        server: None,
        // The price is the one that the user wrote.
        binds: false,
    })
}

fn tokens(value: &DeValue<'_>) -> Option<u64> {
    let number = value.as_integer().filter(|number| number.radix() == 10)?;
    let number = number.as_str().parse().ok()?;
    (1..=MAX_TOKENS).contains(&number).then_some(number)
}

/// Dollars in thousandths, and never less than what is written.
fn thousandths(value: &DeValue<'_>) -> Option<u64> {
    let whole = value.as_integer().filter(|number| number.radix() == 10);
    let text = whole.map(|number| number.as_str());
    let text = text.or_else(|| value.as_float().map(|number| number.as_str()))?;
    let (dollars, parts) = text.split_once('.').unwrap_or((text, "0"));
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    if !digits(dollars) || !digits(parts) || dollars.len() > MAX_DOLLARS {
        return None;
    }
    let (exact, rest) = parts.split_at_checked(3).unwrap_or((parts, ""));
    let exact: u64 = format!("{exact:0<3}").parse().ok()?;
    let rest = u64::from(rest.bytes().any(|digit| digit != b'0'));
    Some(dollars.parse::<u64>().ok()? * 1_000 + exact + rest)
}

#[cfg(test)]
mod tests {
    use super::{Maker, OwnError, parse};
    use crate::cost::price;
    use crate::makers::{MAKERS, Way};

    /// The file with this address and a model without a price.
    fn at(url: &str) -> String {
        format!("[servers.a]\nurl = '{url}'\n[servers.a.models.m]\ncontext = 1000\nanswer = 100\n")
    }

    fn with_model(id: &str, lines: &str) -> String {
        format!("[servers.a]\nurl = 'http://127.0.0.1:1/'\n[servers.a.models.{id}]\n{lines}\n")
    }

    #[test]
    fn cp30_own_server_is_read_otherwise_than_written() {
        let text = "[servers.local]\nurl = 'http://127.0.0.1:11434/v1'\n\
                    [servers.local.models.'qwen3:32b']\ncontext = 131072\nanswer = 32768\n\
                    input = 0\noutput = 0\n\
                    [servers.team-2]\nurl = 'https://LLM.example.com./v1/chat/completions'\n\
                    key = true\n\
                    [servers.team-2.models.big]\ncontext = 1000\nanswer = 1000\n";
        let servers = parse(text).unwrap();
        let [local, team] = &*servers else {
            panic!("{servers:?}");
        };
        let placed = |maker: &Maker| {
            let own = maker.own.unwrap();
            let local = own.local.map(|address| address.to_string());
            (own.address, maker.host, maker.target, local, own.key)
        };
        assert_eq!((local.id, team.id), ("own-local", "own-team-2"));
        assert_eq!(
            placed(local),
            (
                "http://127.0.0.1:11434/v1",
                "127.0.0.1:11434",
                "/v1/chat/completions",
                Some("127.0.0.1:11434".to_owned()),
                false,
            )
        );
        assert_eq!(
            placed(team),
            (
                "https://llm.example.com/v1",
                "llm.example.com",
                "/v1/chat/completions",
                None,
                true,
            )
        );
        // The user reads where it is. The key belongs to the address, and one of the two has none.
        assert_eq!(local.name, "local (127.0.0.1:11434)");
        assert_eq!(team.account(), "llm:https://llm.example.com/v1");
        assert!(local.is_keyless() && !team.is_keyless());
        assert_eq!(team.key, ("authorization", "Bearer "));
        for server in &servers {
            assert!(matches!(server.way, Way::Chat { .. }) && server.others.is_empty());
        }
        let model = local.model("qwen3:32b").unwrap();
        assert_eq!((model.window, model.longest), (131_072, 32_768));
        assert_eq!(
            (model.price, model.image),
            (Some(price(0, 0, 0, 0)), Some(0))
        );
        assert_eq!(team.model("big").unwrap().price, None);
        // It has what is written down, and not what is named like it.
        assert_eq!(team.model("big-20260101"), None);
        assert_eq!(team.name_of("big").as_deref(), Some("big"));
        assert_eq!(parse("").unwrap(), []);
        assert_eq!(parse("[servers]\n").unwrap(), []);
        let root = parse(&at("http://[::1]:8080")).unwrap();
        let root = root.first().map(|server| (server.host, server.target));
        assert_eq!(root, Some(("[::1]:8080", "/chat/completions")));
    }

    /// The conversation and the key would go over the local network, or to whoever has a name there.
    #[test]
    fn cp30_own_address_is_taken_that_leads_into_the_local_network() {
        for url in [
            "http://192.168.0.9:11434/v1",
            "http://10.0.0.1:80/v1",
            "http://0.0.0.0:11434/v1",
            "http://169.254.169.254:80/v1",
            "http://[fe80::1]:80/v1",
            "http://[::ffff:127.0.0.1]:80/v1",
            "http://llm.example.com/v1",
            "http://localhost:11434/v1",
            "http://127.0.0.1/v1",
            "http://127.0.0.1:0/v1",
            "http://user:secret@127.0.0.1:80/v1",
            "http://127.0.0.1:80/v1?key=secret",
            "http://127.0.0.1:80/%2e",
            "https://127.0.0.1/v1",
            "https://192.168.0.9/v1",
            "https://localhost/v1",
            "https://intranet/v1",
            "https://llm.example.com:8443/v1",
            "https://user:secret@llm.example.com/v1",
            "ftp://llm.example.com/v1",
            "llm.example.com/v1",
            "",
        ] {
            let refused = OwnError::Address("a".to_owned());
            assert!(!refused.to_string().contains("secret"));
            assert_eq!(parse(&at(url)), Err(refused), "{url}");
        }
        // A maker of the table has rules that a server of the user's own has not.
        for maker in MAKERS {
            for host in [maker.host, &format!("eu.{}", maker.host)] {
                let known = OwnError::Known("a".to_owned());
                assert_eq!(parse(&at(&format!("https://{host}/v1"))), Err(known));
            }
        }
    }

    /// Nobody could tell who gets the conversation.
    #[test]
    fn cp30_own_model_is_named_like_another_one() {
        let taken = |id: &str| Err(OwnError::Taken(id.to_owned()));
        let lines = "context = 1000\nanswer = 100\n";
        for maker in MAKERS {
            let id = maker.models.first().unwrap().id;
            assert_eq!(parse(&with_model(&format!("'{id}'"), lines)), taken(id));
        }
        // A snapshot of a model of the table.
        let dated = "claude-opus-5-5-20260101";
        assert_eq!(parse(&with_model(dated, lines)), taken(dated));
        let two = at("http://127.0.0.1:1/");
        let two = format!("{two}{}", two.replace("servers.a", "servers.b"));
        assert_eq!(parse(&two), taken("m"));
    }

    /// Too little would let a session pass its limit.
    #[test]
    fn cp26_own_price_is_less_than_what_is_written() {
        let read = |input: &str| {
            let lines = format!("context = 1000\nanswer = 100\ninput = {input}\noutput = 2.5");
            let servers = parse(&with_model("m", &lines))?;
            Ok(servers.first().unwrap().models.first().unwrap().price)
        };
        for (written, thousandths) in [
            ("0", 0),
            ("0.0", 0),
            ("1", 1_000),
            ("0.15", 150),
            ("0.07", 70),
            ("1.234", 1_234),
            ("1.2340", 1_234),
            ("1.2341", 1_235),
            ("0.00000001", 1),
            ("999999.9999", 1_000_000_000),
        ] {
            let expected = price(thousandths, thousandths, thousandths, 2_500);
            assert_eq!(read(written), Ok(Some(expected)), "{written}");
        }
        let wrong = Err(OwnError::Price("m".to_owned()));
        for written in [
            "-1", "-0.5", "+1", "inf", "nan", "1e3", "0x10", "'1'", "true", "1000000", "[1]",
        ] {
            assert_eq!(read(written), wrong, "{written}");
        }
        for lines in ["input = 1", "output = 1"] {
            let lines = format!("context = 1000\nanswer = 100\n{lines}");
            assert_eq!(
                parse(&with_model("m", &lines)).map(drop),
                wrong.clone().map(drop)
            );
        }
    }

    #[test]
    fn cp30_mistake_in_the_file_of_own_servers_is_not_said() {
        let model = |id: &str| with_model(id, "context = 1000\nanswer = 100");
        let many = |servers: usize, models: usize| {
            let server = |server: usize| {
                let models = (0..models).map(|model| {
                    format!(
                        "[servers.a{server}.models.m{server}-{model}]\ncontext = 1\nanswer = 1\n"
                    )
                });
                let models: String = models.collect();
                format!("[servers.a{server}]\nurl = 'http://127.0.0.1:1/'\n{models}")
            };
            (0..servers).map(server).collect::<String>()
        };
        let long = format!("'{}'", "a".repeat(129));
        for (text, word) in [
            ("[".to_owned(), "TOML"),
            ("url = 1".to_owned(), "'url'라는"),
            ("servers = 1".to_owned(), "'servers'의 형"),
            ("[servers]\na = 1".to_owned(), "2번째 줄: 알 수 없는"),
            ("[servers.A]".to_owned(), "서버 이름 'A'"),
            ("[servers.a]\nurl = 1".to_owned(), "'url'의 형"),
            ("[servers.a]\nkey = 'secret'".to_owned(), "true나 false"),
            (
                "[servers.a]\nheaders = {}".to_owned(),
                "2번째 줄: 알 수 없는",
            ),
            ("[servers.a]\nmodels = 1".to_owned(), "'models'의 형"),
            (
                "[servers.a.models]\nm = 1".to_owned(),
                "2번째 줄: 알 수 없는",
            ),
            ("[servers.a]\n".to_owned(), "서버 a: url"),
            (
                "[servers.a]\nurl = 'http://127.0.0.1:1/'".to_owned(),
                "서버 a: models",
            ),
            (model("'a b'"), "모델 이름 'a b'"),
            (model("''"), "모델 이름 ''"),
            (model("\"a\\u202e\""), "모델 이름 'a\\u{202e}'"),
            (model(&long), "128자"),
            (with_model("m", "answer = 1"), "모델 m: context"),
            (with_model("m", "context = 1"), "모델 m: answer"),
            (with_model("m", "images = true"), "알 수 없는"),
            (with_model("m", "context = 1\nanswer = 2"), "더 클 수 없"),
            (with_model("m", "context = 0\nanswer = 1"), "더 클 수 없"),
            (
                with_model("m", "context = 100_000_001\nanswer = 1"),
                "더 클 수 없",
            ),
            (with_model("m", "context = 0x10\nanswer = 1"), "더 클 수 없"),
            (with_model("m", "context = 1.5\nanswer = 1"), "더 클 수 없"),
            (
                with_model("m", "context = 1\nanswer = 1\ninput = 'a'"),
                "달러",
            ),
            (many(5, 1), "4개까지"),
            (many(1, 17), "16개까지"),
            (many(2, 9), "16개까지"),
            (at("https://api.openai.com/v1"), "아는 제공사"),
            (at("ftp://a"), "서버 a: url은"),
            (model("claude-opus-5-5"), "같은 이름"),
        ] {
            let refused = parse(&text).unwrap_err().to_string();
            assert!(refused.contains(word), "{text}: {refused}");
        }
        for text in [
            many(4, 4),
            many(1, 16),
            model(&long.replacen('a', "", 1)),
            with_model("m", "context = 100_000_000\nanswer = 100_000_000"),
        ] {
            assert!(parse(&text).is_ok(), "{text}");
        }
    }
}
