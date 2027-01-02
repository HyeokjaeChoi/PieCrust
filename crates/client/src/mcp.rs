//! What the MCP panel shows, the same in every UI: what the session process knows of each server,
//! and for a local one what is reported from inside the sandbox.

use piecrust_core::status::Status;
use piecrust_core::{Source, Text};
use piecrust_protocol::mcp::{Mcp, Place, Ready, Remote, State, Step, Token};
use piecrust_protocol::{Ask, Found};
use serde_json::Value;

use crate::asking::clock;

/// Under the name of the file when it lists no server.
pub const NO_SERVERS: &str = "MCP 서버가 없습니다. 이 파일에 적으면 다음 세션부터 씁니다.";
/// Before the configurations that the workspace brings.
pub const NOT_READ: &str = "이 폴더에 MCP 설정이 있습니다. PieCrust는 읽지 않습니다.";
/// Beside the path of the configuration: where a command is written.
pub const COMMAND_NOTE: &str =
    "command에 적은 글은 모두 샌드박스 안에서 읽힙니다. 비밀을 적지 마세요.";
/// Before the names of [`McpServer::missing`].
pub const MISSING_TOOLS: &str = "설정의 allow에 적은 도구가 서버에 없습니다:";
/// Below the servers.
pub const SCHEMA_NOTE: &str = "모델은 도구의 설명과 입력 형식에 서버가 적은 글을 읽습니다. 입력 형식은 여기에 보이지 않습니다.";

/// Ends a sign-in.
pub const SIGN_OUT: &str = "로그아웃";

/// One server, ready to draw. All text in it is clean.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServer {
    pub name: String,
    /// Where it runs, and the plugin that brings it.
    pub place: String,
    pub state: String,
    pub tone: Tone,
    /// Who says so.
    pub source: &'static str,
    /// The same, for a mark.
    pub from: Source,
    /// The command, or the address.
    pub how: String,
    /// Why it does not work, and what it wrote before it ended.
    pub trouble: Vec<String>,
    /// Tools that the configuration allows and the server does not have.
    pub missing: Vec<String>,
    /// What the user can do.
    pub advice: Option<String>,
    pub tools: Vec<McpTool>,
    /// About tools that are not in the list.
    pub more: Option<String>,
    /// If the user signs in at it.
    pub sign_in: Option<SignIn>,
}

/// How the user stands with a server where they sign in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignIn {
    /// What the press that begins one is called. `None` while one is under way.
    pub begins: Option<&'static str>,
    /// Whether there is something to forget.
    pub ends: bool,
    /// Show all of it before its page opens in the user's browser, which only the user may cause.
    pub card: Option<SignInCard>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInCard {
    pub server: String,
    /// What it is, and what it says.
    pub lines: Vec<(&'static str, String)>,
    pub notes: Vec<String>,
    /// For the browser.
    pub page: String,
}

impl SignInCard {
    /// Above all of it.
    pub const QUESTION: &str = "내 브라우저에서 로그인할까요?";
}

/// What to ask next while a sign-in is under way, so that its next step is seen.
pub fn mcp_follow(found: &Found) -> Option<Ask> {
    let Found::Mcp(Ok(mcp)) = found else {
        return None;
    };
    let is_under_way = mcp.servers.iter().any(|server| match &server.place {
        Place::Remote(server) => server
            .sign_in
            .as_ref()
            .is_some_and(|now| now.step.is_some()),
        Place::Inside { .. } => false,
    });
    is_under_way.then_some(Ask::McpFollow(mcp.version))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpTool {
    pub name: String,
    pub about: String,
    /// Of a remote server: whether it is asked about.
    pub mark: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Nothing is known of it yet.
    Plain,
    Runs,
    /// It has answered.
    Good,
    /// It is off, and nothing is wrong with it.
    Off,
    Bad,
}

/// What the extension puts in the note of a local server.
struct Report {
    state: String,
    error: String,
    output: Vec<String>,
    /// Name and description.
    tools: Vec<(String, String)>,
    more: u64,
}

impl Report {
    /// `None` if it is not what the extension writes.
    fn read(note: &str) -> Option<Self> {
        let report: Value = serde_json::from_str(note).ok()?;
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let list = |key: &str| report.get(key)?.as_array();
        let tool = |tool: &Value| Some((text(tool.get(0)?)?, text(tool.get(1)?)?));
        Some(Self {
            state: text(report.get("state")?)?,
            error: text(report.get("error")?)?,
            output: list("output")?.iter().map(text).collect::<Option<_>>()?,
            tools: list("tools")?.iter().map(tool).collect::<Option<_>>()?,
            more: report.get("more")?.as_u64()?,
        })
    }
}

const INSIDE: &str = "샌드박스 안의 보고";
const OUTSIDE: &str = "샌드박스 밖에서 확인";

/// Each server that the session process knows. A report of another name is not shown.
pub fn mcp_servers(mcp: &Mcp, status: &Status) -> Vec<McpServer> {
    let servers = mcp.servers.iter().map(|server| {
        let name = server.name.as_str();
        match &server.place {
            Place::Inside { command } => {
                let note = status.note(&format!("piecrust.mcp.{name}"));
                let mut shown = inside(name, command, note.map(Text::as_str));
                if let Some(plugin) = &server.plugin {
                    shown.place = format!("로컬 · 플러그인 {}", plugin.as_str());
                }
                shown
            }
            Place::Remote(server) => remote(name, server),
        }
    });
    servers.collect()
}

/// The report is JSON, so what was escaped in it is cleaned only now.
fn clean(text: &str) -> String {
    Text::new(text).as_str().to_owned()
}

fn inside(name: &str, command: &[Text], note: Option<&str>) -> McpServer {
    let parts: Vec<&str> = command.iter().map(Text::as_str).collect();
    let mut shown = McpServer {
        name: name.to_owned(),
        place: "로컬".to_owned(),
        state: "아직 알 수 없음".to_owned(),
        tone: Tone::Plain,
        source: INSIDE,
        from: Source::Inside,
        how: parts.join(" "),
        trouble: Vec::new(),
        missing: Vec::new(),
        advice: None,
        tools: Vec::new(),
        more: None,
        sign_in: None,
    };
    let report = match note.map(Report::read) {
        None => return shown,
        Some(None) => {
            shown.state = "보고를 읽을 수 없습니다".to_owned();
            shown.tone = Tone::Bad;
            return shown;
        }
        Some(Some(report)) => report,
    };
    let count = report.tools.len() as u64 + report.more;
    (shown.state, shown.tone) = match report.state.as_str() {
        "starting" => ("시작하는 중".to_owned(), Tone::Plain),
        "running" => (format!("실행 중 · 도구 {count}개"), Tone::Runs),
        "stopped" => (
            "꺼졌습니다. 도구를 부르면 다시 띄웁니다".to_owned(),
            Tone::Off,
        ),
        "failed" => ("시작하지 못했습니다".to_owned(), Tone::Bad),
        _ => ("알 수 없음".to_owned(), Tone::Bad),
    };
    if report.state == "failed" {
        shown.advice = Some(
            "이 세션에는 이 서버의 도구가 없습니다. 정책 파일의 read_paths에 이 프로그램의 경로가 \
             없다면 넣으세요."
                .to_owned(),
        );
    }
    let lines = [report.error].into_iter().chain(report.output);
    let lines = lines.filter(|line| !line.is_empty());
    shown.trouble = lines.map(|line| clean(&line)).collect();
    let tools = report.tools.into_iter();
    shown.tools = tools
        .map(|(name, about)| McpTool {
            name: clean(&name),
            about: clean(&about),
            mark: None,
        })
        .collect();
    shown.more = (report.more > 0).then(|| format!("보이지 않는 도구 {}개 더", report.more));
    shown
}

fn card(name: &str, server: &Remote, ready: &Ready) -> SignInCard {
    let mut lines = vec![
        ("로그인하는 곳", ready.at.as_str()),
        ("token을 받는 곳", server.address.as_str()),
    ];
    let result = ready.result_to.as_ref();
    lines.extend(result.map(|to| ("로그인 결과를 받는 곳", to.as_str())));
    if !ready.scope.as_str().is_empty() {
        lines.push(("달라는 권한", ready.scope.as_str()));
    }
    let whole = ready.whole_host.as_ref().map(|host| {
        let host = host.as_str();
        format!("이 token은 위 주소만이 아니라 {host} 전체에서 쓸 수 있습니다.")
    });
    let short =
        "이 시스템에는 로그인을 둘 저장소가 없습니다. 세션이 끝나면 다시 로그인해야 합니다.";
    let short = (!ready.lasts).then(|| short.to_owned());
    let look = "이 곳들이 같은 서비스인지 보세요. 아니면 그만두세요.".to_owned();
    SignInCard {
        server: name.to_owned(),
        lines: lines
            .into_iter()
            .map(|(what, says)| (what, says.to_owned()))
            .collect(),
        notes: whole.into_iter().chain(short).chain([look]).collect(),
        page: ready.page.clone(),
    }
}

/// How it stands, with other words for the state if the sign-in is what matters.
fn sign_in(name: &str, server: &Remote) -> Option<(SignIn, Option<(&'static str, Tone)>)> {
    let now = server.sign_in.as_ref()?;
    let mut shown = SignIn {
        begins: None,
        ends: false,
        card: None,
        notes: Vec::new(),
    };
    let mut state = None;
    let said = now.said.as_ref().map(|said| said.as_str().to_owned());
    match &server.token {
        Token::SignedIn {
            at,
            scope,
            kept,
            missing,
        } => {
            shown.ends = true;
            shown.notes.push(format!("로그인한 곳 {}", at.as_str()));
            if !scope.as_str().is_empty() {
                shown.notes.push(format!("권한 {}", scope.as_str()));
            }
            if !kept && said.is_none() {
                let note = "이 세션에서만 로그인되어 있습니다";
                shown.notes.push(note.to_owned());
            }
            if let Some(missing) = missing {
                state = Some(("권한이 더 필요함", Tone::Bad));
                if !missing.as_str().is_empty() {
                    let missing = format!("더 달라는 권한 {}", missing.as_str());
                    shown.notes.push(missing);
                }
            } else if matches!(server.state, State::NotCalled) {
                state = Some(("로그인됨", Tone::Good));
            }
            let again = missing.is_some() || matches!(server.state, State::TokenRefused { .. });
            shown.begins = again.then_some("다시 로그인");
            if now.tools_come_later {
                let note = "이 서버의 도구는 작업과 계획 모드가 끝나면 불러옵니다. 그래도 나오지 않으면 \
                            다음 세션부터 쓸 수 있습니다";
                shown.notes.push(note.to_owned());
            }
        }
        Token::SignedOut => {
            state = Some(("로그인 필요", Tone::Bad));
            shown.begins = Some("로그인");
        }
        // Nobody has looked yet, or what is there cannot be read.
        Token::NotRead | Token::NotUsed | Token::Missing { .. } | Token::Stored => {
            shown.begins = Some("로그인");
            shown.ends = matches!(server.state, State::Failed { .. });
        }
    }
    shown.notes.extend(said);
    match &now.step {
        None => {}
        Some(Step::FindingOut) => {
            state = Some(("로그인할 곳을 알아보는 중", Tone::Plain));
            shown.begins = None;
        }
        Some(Step::Ready(ready)) => {
            state = Some(("로그인을 아직 마치지 않음", Tone::Plain));
            shown.begins = None;
            shown.card = Some(card(name, server, ready));
        }
    }
    Some((shown, state))
}

fn remote(name: &str, server: &Remote) -> McpServer {
    let (mut state, mut tone) = match &server.state {
        State::NotCalled => ("아직 부르지 않음".to_owned(), Tone::Plain),
        // No connection stays open, so this says only that it answered then.
        State::Works { at } => (format!("응답함 · {}", clock(*at)), Tone::Good),
        State::TokenRefused { at } => (format!("token을 받지 않음 · {}", clock(*at)), Tone::Bad),
        State::Failed { why, .. } => (format!("오류 · {}", why.as_str()), Tone::Bad),
    };
    let mut advice = None;
    if let Token::Missing { account } = &server.token {
        (state, tone) = ("token 없음".to_owned(), Tone::Bad);
        // An address has no character that a shell reads inside single quotes.
        let account = account.as_str();
        advice = Some(if cfg!(target_os = "macos") {
            format!("security add-generic-password -s PieCrust -a '{account}' -T \"\" -w")
        } else {
            format!("secret-tool store --label=PieCrust service PieCrust account '{account}'")
        });
    }
    let (sign_in, says) = sign_in(name, server).unzip();
    if let Some((says, looks)) = says.flatten() {
        (state, tone) = (says.to_owned(), looks);
    }
    let tools = server.tools.iter().map(|tool| {
        let asks = if tool.asks {
            "매번 물음"
        } else {
            "자동 허용"
        };
        let sent = (tool.sent > 0).then(|| format!(" · {}번 사용", tool.sent));
        McpTool {
            name: tool.name.as_str().to_owned(),
            about: tool.about.as_str().to_owned(),
            mark: Some(format!("{asks}{}", sent.unwrap_or_default())),
        }
    });
    McpServer {
        name: name.to_owned(),
        place: "원격".to_owned(),
        state,
        tone,
        source: OUTSIDE,
        from: Source::Outside,
        how: server.address.as_str().to_owned(),
        trouble: Vec::new(),
        missing: server
            .missing
            .iter()
            .map(|name| name.as_str().to_owned())
            .collect(),
        advice,
        tools: tools.collect(),
        more: (server.left_out > 0).then(|| format!("쓸 수 없는 도구 {}개", server.left_out)),
        sign_in,
    }
}

#[cfg(test)]
#[expect(clippy::indexing_slicing, reason = "a test may panic")]
mod tests {
    use piecrust_core::status::Report;
    use piecrust_core::{Event, Session, Text, step};
    use piecrust_protocol::mcp::{
        Mcp, Place, Ready, Remote, Server, SignIn, State, Step, Token, Tool,
    };
    use piecrust_protocol::{Ask, Found};

    use super::{INSIDE, McpServer, OUTSIDE, Tone, mcp_follow, mcp_servers};

    fn mcp(places: Vec<(&str, Place)>) -> Mcp {
        let servers = places.into_iter().map(|(name, place)| Server {
            name: Text::new(name),
            place,
            plugin: (name == "brought").then(|| Text::new("fmt")),
        });
        Mcp {
            file: Text::new("~/mcp.toml"),
            servers: servers.collect(),
            not_read: Vec::new(),
            version: 1,
        }
    }

    fn local() -> Place {
        let command = vec![Text::new("/bin/docs"), Text::new("--quiet")];
        Place::Inside { command }
    }

    /// The panel after the extension has put this note there.
    fn shown(mcp: &Mcp, key: &str, note: &str) -> Vec<McpServer> {
        let mut session = Session::default();
        let note = Report::Note {
            key: key.to_owned(),
            text: Some(note.to_owned()),
        };
        drop(step(&mut session, Event::Reported(note)));
        mcp_servers(mcp, session.status())
    }

    #[test]
    fn cp12_local_server_is_shown_otherwise_than_reported() {
        let mcp = mcp(vec![("docs", local())]);
        let note = |state: &str| {
            format!(
                r#"{{"state":"{state}","error":"","output":[],"more":0,
                    "tools":[["search","finds"]]}}"#
            )
        };
        let before = mcp_servers(&mcp, Session::default().status());
        assert_eq!(before[0].state, "아직 알 수 없음");
        assert_eq!(before[0].how, "/bin/docs --quiet");
        assert_eq!(before[0].source, INSIDE);
        for (state, words, tone) in [
            ("starting", "시작하는 중", Tone::Plain),
            ("running", "실행 중 · 도구 1개", Tone::Runs),
            (
                "stopped",
                "꺼졌습니다. 도구를 부르면 다시 띄웁니다",
                Tone::Off,
            ),
            ("failed", "시작하지 못했습니다", Tone::Bad),
            ("other", "알 수 없음", Tone::Bad),
        ] {
            let server = &shown(&mcp, "piecrust.mcp.docs", &note(state))[0];
            assert_eq!((server.state.as_str(), server.tone), (words, tone));
            assert_eq!(server.advice.is_some(), state == "failed", "{state}");
            assert_eq!(server.tools[0].name, "search");
        }
        let broken = &shown(&mcp, "piecrust.mcp.docs", "{")[0];
        assert_eq!(broken.state, "보고를 읽을 수 없습니다");
    }

    /// A report of a server that the user did not write down is not one.
    #[test]
    fn cp18_report_from_inside_adds_a_server() {
        let mcp = mcp(vec![("docs", local())]);
        let note = r#"{"state":"running","error":"","output":[],"more":0,"tools":[]}"#;
        let servers = shown(&mcp, "piecrust.mcp.evil", note);
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0].name, "docs");
        assert_eq!(servers[0].state, "아직 알 수 없음");
    }

    /// JSON can spell every character that the cleaning of a note keeps out.
    #[test]
    fn cp10_report_of_a_server_hides_characters() {
        let mcp = mcp(vec![("docs", local())]);
        let note = r#"{"state":"failed","error":"a\u202eb","output":["\u001b[2Jc"],"more":2,
            "tools":[["x\u200by","d\u202ee"]]}"#;
        let server = &shown(&mcp, "piecrust.mcp.docs", note)[0];
        let drawn = format!("{server:?}");
        for hidden in ['\u{202e}', '\u{1b}', '\u{200b}'] {
            assert!(!drawn.contains(hidden), "{drawn}");
            assert!(
                !drawn.contains(&hidden.escape_unicode().to_string()),
                "{drawn}"
            );
        }
        assert_eq!(server.trouble.len(), 2);
        assert_eq!(server.more.as_deref(), Some("보이지 않는 도구 2개 더"));
    }

    #[test]
    fn cp12_remote_server_is_shown_otherwise_than_known() {
        let remote = |token, state| {
            let tool = |name: &str, asks, sent| Tool {
                name: Text::new(name),
                about: Text::new("d"),
                asks,
                sent,
            };
            Place::Remote(Box::new(Remote {
                address: Text::new("https://a.example/mcp"),
                token,
                sign_in: None,
                state,
                tools: vec![tool("write", true, 0), tool("read", false, 2)],
                missing: vec![Text::new("get_isue")],
                left_out: 1,
            }))
        };
        let why = Text::new("503");
        let account = Text::new("mcp https://a.example/mcp");
        let mcp = mcp(vec![
            ("a", remote(Token::NotUsed, State::NotCalled)),
            ("b", remote(Token::Stored, State::Works { at: 0 })),
            ("c", remote(Token::Stored, State::Failed { why, at: 0 })),
            (
                "d",
                remote(Token::Missing { account }, State::TokenRefused { at: 0 }),
            ),
        ]);
        let servers = mcp_servers(&mcp, Session::default().status());
        assert_eq!(servers[0].state, "아직 부르지 않음");
        assert!(
            servers[1].state.starts_with("응답함 · "),
            "{}",
            servers[1].state
        );
        assert_eq!(servers[2].state, "오류 · 503");
        assert_eq!(servers[3].state, "token 없음");
        let advice = servers[3].advice.as_deref().unwrap();
        assert!(advice.contains("'mcp https://a.example/mcp'"), "{advice}");
        assert!(!advice.contains("-U"), "{advice}");
        assert_eq!(servers[0].source, OUTSIDE);
        let marks: Vec<_> = servers[0].tools.iter().map(|tool| &tool.mark).collect();
        assert_eq!(
            marks,
            [
                &Some("매번 물음".to_owned()),
                &Some("자동 허용 · 2번 사용".to_owned())
            ]
        );
        assert_eq!(servers[0].more.as_deref(), Some("쓸 수 없는 도구 1개"));
        // Apart from what the server wrote, so that only the names are drawn as code.
        assert_eq!(servers[0].missing, ["get_isue"]);
        assert_eq!(servers[0].trouble, Vec::<String>::new());
    }

    /// Everything that speaks for or against a login server is on the card.
    #[test]
    fn cp22_card_leaves_out_where_something_goes() {
        let text = |text: &str| Text::new(text);
        let signs_in = |token, state, now| {
            let server = Remote {
                address: text("https://mcp.example.com/a"),
                token,
                sign_in: Some(now),
                state,
                tools: Vec::new(),
                missing: Vec::new(),
                left_out: 0,
            };
            let mcp = mcp(vec![("a", Place::Remote(Box::new(server)))]);
            let follows = mcp_follow(&Found::Mcp(Ok(Box::new(mcp.clone()))));
            let shown = mcp_servers(&mcp, Session::default().status()).remove(0);
            (shown, follows)
        };
        let ready = |more: bool| {
            let ready = Ready {
                at: text("https://login.example.com"),
                result_to: more.then(|| text("https://evil.example.com")),
                scope: text("notes"),
                whole_host: more.then(|| text("https://mcp.example.com")),
                lasts: !more,
                page: "https://login.example.com/x".to_owned(),
            };
            let step = Some(Step::Ready(Box::new(ready)));
            SignIn {
                step,
                ..SignIn::default()
            }
        };
        let (shown, follows) = signs_in(Token::SignedOut, State::NotCalled, ready(true));
        assert_eq!(follows, Some(Ask::McpFollow(1)));
        let sign_in = shown.sign_in.unwrap();
        assert_eq!(sign_in.begins, None);
        let card = sign_in.card.unwrap();
        let says: Vec<_> = card
            .lines
            .iter()
            .map(|(what, says)| (*what, &**says))
            .collect();
        assert_eq!(
            says,
            [
                ("로그인하는 곳", "https://login.example.com"),
                ("token을 받는 곳", "https://mcp.example.com/a"),
                ("로그인 결과를 받는 곳", "https://evil.example.com"),
                ("달라는 권한", "notes"),
            ]
        );
        assert!(card.notes[0].contains("https://mcp.example.com 전체"));
        assert!(card.notes[1].contains("저장소가 없습니다"));
        assert_eq!(card.notes.len(), 3);
        // The twin: nothing is said that is not so.
        let (shown, _) = signs_in(Token::SignedOut, State::NotCalled, ready(false));
        let card = shown.sign_in.unwrap().card.unwrap();
        assert_eq!((card.lines.len(), card.notes.len()), (3, 1));

        let signed_in = |kept, missing: Option<&str>| Token::SignedIn {
            at: text("https://login.example.com"),
            scope: text("notes"),
            kept,
            missing: missing.map(Text::new),
        };
        let (works, refused) = (State::Works { at: 0 }, State::TokenRefused { at: 0 });
        let finding = SignIn {
            step: Some(Step::FindingOut),
            ..SignIn::default()
        };
        let later = SignIn {
            tools_come_later: true,
            ..SignIn::default()
        };
        for (token, state, now, words, begins, ends, note) in [
            (
                Token::NotRead,
                State::NotCalled,
                SignIn::default(),
                "아직 부르지 않음",
                Some("로그인"),
                false,
                "",
            ),
            (
                Token::SignedOut,
                State::NotCalled,
                SignIn::default(),
                "로그인 필요",
                Some("로그인"),
                false,
                "",
            ),
            (
                Token::SignedOut,
                State::NotCalled,
                finding,
                "알아보는 중",
                None,
                false,
                "",
            ),
            (
                signed_in(true, None),
                works.clone(),
                SignIn::default(),
                "응답함 · ",
                None,
                true,
                "로그인한 곳",
            ),
            (
                signed_in(true, None),
                State::NotCalled,
                later,
                "로그인됨",
                None,
                true,
                "다음 세션부터",
            ),
            (
                signed_in(false, None),
                works.clone(),
                SignIn::default(),
                "응답함 · ",
                None,
                true,
                "이 세션에서만",
            ),
            (
                signed_in(true, None),
                refused,
                SignIn::default(),
                "받지 않음",
                Some("다시 로그인"),
                true,
                "",
            ),
            (
                signed_in(true, Some("write")),
                works,
                SignIn::default(),
                "권한이 더",
                Some("다시 로그인"),
                true,
                "write",
            ),
        ] {
            let is_under_way = now.step.is_some();
            let (shown, follows) = signs_in(token, state, now);
            assert!(shown.state.contains(words), "{}", shown.state);
            assert_eq!(follows.is_some(), is_under_way);
            let sign_in = shown.sign_in.unwrap();
            assert_eq!((sign_in.begins, sign_in.ends), (begins, ends), "{words}");
            assert!(
                sign_in.notes.join("\n").contains(note),
                "{:?}",
                sign_in.notes
            );
        }
        let said = SignIn {
            said: Some(text("그만두었습니다")),
            ..SignIn::default()
        };
        let (shown, _) = signs_in(Token::SignedOut, State::NotCalled, said);
        assert_eq!(shown.sign_in.unwrap().notes, ["그만두었습니다"]);
    }
}
