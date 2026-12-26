//! What the MCP panel shows, the same in every UI: what the session process knows of each server,
//! and for a local one what is reported from inside the sandbox.

use piecrust_core::status::Status;
use piecrust_core::{Source, Text};
use piecrust_protocol::mcp::{Mcp, Place, Remote, State, Token};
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
pub const MISSING_TOOLS: &str = "allow에 적었지만 서버에 없는 도구:";
/// Below the servers.
pub const SCHEMA_NOTE: &str = "모델은 도구의 설명과 입력 형식에 서버가 적은 글을 읽습니다. 입력 형식은 여기에 보이지 않습니다.";

/// One server, ready to draw. All text in it is clean.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServer {
    pub name: String,
    pub place: &'static str,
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
    Plain,
    Good,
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
                inside(name, command, note.map(Text::as_str))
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
        place: "로컬",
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
        "running" => (format!("실행 중 · 도구 {count}개"), Tone::Good),
        "stopped" => (
            "꺼졌습니다. 도구를 부르면 다시 띄웁니다".to_owned(),
            Tone::Plain,
        ),
        "failed" => ("시작하지 못했습니다".to_owned(), Tone::Bad),
        _ => ("알 수 없음".to_owned(), Tone::Bad),
    };
    if report.state == "failed" {
        shown.advice = Some(
            "이 세션에는 이 서버의 도구가 없습니다. 프로그램과 그 파일이 정책의 read_paths에 있는지 \
             보세요."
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
        place: "원격",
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
    }
}

#[cfg(test)]
#[expect(clippy::indexing_slicing, reason = "a test may panic")]
mod tests {
    use piecrust_core::status::Report;
    use piecrust_core::{Event, Session, Text, step};
    use piecrust_protocol::mcp::{Mcp, Place, Remote, Server, State, Token, Tool};

    use super::{INSIDE, McpServer, OUTSIDE, Tone, mcp_servers};

    fn mcp(places: Vec<(&str, Place)>) -> Mcp {
        let servers = places.into_iter().map(|(name, place)| Server {
            name: Text::new(name),
            place,
        });
        Mcp {
            file: Text::new("~/mcp.toml"),
            servers: servers.collect(),
            not_read: Vec::new(),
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
            ("running", "실행 중 · 도구 1개", Tone::Good),
            (
                "stopped",
                "꺼졌습니다. 도구를 부르면 다시 띄웁니다",
                Tone::Plain,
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
}
