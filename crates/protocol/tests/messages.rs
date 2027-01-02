//! CP-11 for what a UI and a session process say to each other. Each name says what is broken
//! when it fails.

use std::path::Path;
use std::time::Duration;

use piecrust_core::cost::Cost;
use piecrust_core::status::{
    Command, CommandOrigin, Compacted, Compacting, Context, Effort, Model, Order, Report, Retry,
    Usage,
};
use piecrust_core::{
    Block, Event, FilePath, Item, MessageEnd, PromptAnswer, Session, Text, Turn, step,
};
use piecrust_protocol::approval::{self, Answer, Directory, Ending, Question, RequestId, What};
use piecrust_protocol::aside::{Aside, AsideAsk, Asides};
use piecrust_protocol::attach::Upload;
use piecrust_protocol::branch::Branch;
use piecrust_protocol::browser::{
    self as panel, Browser, Copied, Engine, Go, Held, Input, Picture, Taken, ToBrowser, Watched,
};
use piecrust_protocol::files::{Change, Entry, File, Files, Folder, Kind};
use piecrust_protocol::git::{Commit, Git, Kept, Place, Push, Pushed, Upstream, Wrote};
use piecrust_protocol::instructions::{
    Agent, Change as Since, Instruction, Instructions, Origin, Part, Skill, Trust,
};
use piecrust_protocol::jobs::{Commands, Job, State};
use piecrust_protocol::mcp::{self, Mcp};
use piecrust_protocol::memory::{Memory, Note, Remember};
use piecrust_protocol::parts::{self, Made, StartParts};
use piecrust_protocol::plugins::{
    Candidate, File as Brings, Hook, Manage, Plugin, Plugins, Server as Brought, Shown, Turned,
    Update, When, Whose, Words,
};
use piecrust_protocol::points::{At, Effect, Listed, Look, Mark, Restore, WayBack, WaysBack};
use piecrust_protocol::pull::{
    Actions, Checks, Form, Job as FailedJob, Mark as Colour, Opening, Pull, PullAsk, PullFound,
    Run as Workflow, Status, Statuses, Trouble, Wanted,
};
use piecrust_protocol::review::{Discard, Discarded, Hunk, Review};
use piecrust_protocol::servers::Server;
use piecrust_protocol::terminal::{BOLD, COLORS, INVERSE, Modes, Run, Screen, TerminalAsk};
use piecrust_protocol::{
    Ask, Attached, Broken, Changes, Environment, Found, Hello, Incoming, MAX_FRAME, MAX_TO_SESSION,
    MAX_TO_UI, NewImage, PROTOCOL, Places, SessionId, ToSession, ToUi, Token, WebSearch, encode,
};
use proptest::collection::vec;
use proptest::prelude::{Just, Strategy, any};
use proptest::test_runner::Config;
use proptest::{prop_assert, prop_assert_eq, prop_oneof, proptest};
use serde::Serialize;
use serde::de::DeserializeOwned;

/// Where what stays lies below the home `/h`.
const KEPT: &str = if cfg!(target_os = "linux") {
    "/h/.local/share/piecrust"
} else {
    "/h/Library/Application Support/PieCrust"
};

fn id() -> SessionId {
    SessionId::new(0x0123_4567_89ab_cdef)
}

fn after(events: &[Event]) -> Session {
    let mut session = Session::default();
    for event in events {
        step(&mut session, event.clone());
    }
    session
}

fn blocks() -> Vec<Block> {
    vec![
        Block::Answer("a".into()),
        Block::Thinking("t".into()),
        Block::Tool {
            call: "c".into(),
            name: "bash".into(),
            input: "{}".into(),
        },
    ]
}

/// One of every kind. The match has no wildcard, so a new kind of event does not compile until
/// it has an example, and with it a new version.
fn events() -> Vec<Event> {
    let call = || "c".to_owned();
    let mut events = Vec::new();
    let mut last = Event::Submit("go".into());
    loop {
        let next = match &last {
            Event::Submit(_) => Event::Steer("가".into()),
            Event::Steer(_) => Event::Unqueue,
            Event::Unqueue => Event::QueueHeld {
                steering: 1,
                follow_up: 2,
            },
            Event::QueueHeld { .. } => Event::Ordered(Order::Model("m".into())),
            Event::Ordered(Order::Model(_)) => Event::Ordered(Order::Effort(Effort::XHigh)),
            Event::Ordered(Order::Effort(_)) => Event::Ordered(Order::Compact),
            Event::Ordered(Order::Compact) => Event::Ordered(Order::Goal {
                text: "가".into(),
                runs: 20,
            }),
            Event::Ordered(Order::Goal { .. }) => Event::Ordered(Order::EndGoal),
            Event::Ordered(Order::EndGoal) => Event::Ordered(Order::Plan(true)),
            Event::Ordered(Order::Plan(_)) => Event::Ordered(Order::RefusePlan),
            Event::Ordered(Order::RefusePlan) => Event::Ordered(Order::Fast {
                model: "m".into(),
                on: true,
            }),
            Event::Ordered(Order::Fast { .. }) => Event::Ordered(Order::Fallback {
                model: "n".into(),
                on: false,
            }),
            Event::Ordered(Order::Fallback { .. }) => Event::Ordered(Order::Limit(Some(1))),
            Event::Ordered(Order::Limit(Some(_))) => Event::Ordered(Order::Limit(None)),
            Event::Ordered(Order::Limit(None)) => {
                Event::Ordered(Order::Search(Some("anthropic".into())))
            }
            Event::Ordered(Order::Search(Some(_))) => Event::Ordered(Order::Search(None)),
            Event::Ordered(Order::Search(None)) => Event::Ordered(Order::Advice(true)),
            Event::Ordered(Order::Advice(_)) => Event::Ordered(Order::Images(Some("xai".into()))),
            Event::Ordered(Order::Images(Some(_))) => Event::Ordered(Order::Images(None)),
            Event::Ordered(Order::Images(None)) => Event::PromptAnswered(1, PromptAnswer::Started),
            Event::PromptAnswered(_, PromptAnswer::Started) => {
                Event::PromptAnswered(1, PromptAnswer::Queued)
            }
            Event::PromptAnswered(_, PromptAnswer::Queued) => {
                Event::PromptAnswered(1, PromptAnswer::Handled)
            }
            Event::PromptAnswered(_, PromptAnswer::Handled) => {
                Event::PromptAnswered(1, PromptAnswer::Refused("no".into()))
            }
            Event::PromptAnswered(_, PromptAnswer::Refused(_)) => Event::RunStarted,
            Event::RunStarted => Event::UserMessage("go".into()),
            Event::UserMessage(_) => Event::Notice("n".into()),
            Event::Notice(_) => Event::Problem("\u{1b}[31m가\r\n\"\\".into()),
            Event::Problem(_) => Event::Announced("a".into()),
            Event::Announced(_) => Event::HarnessStderr("e".into()),
            Event::HarnessStderr(_) => Event::DialogOpened {
                id: "d".into(),
                title: "Sure?".into(),
            },
            Event::DialogOpened { .. } => Event::Asked {
                id: "q".into(),
                question: "Which?".into(),
                choices: vec!["a".into(), "가".into()],
            },
            Event::Asked { .. } => Event::Reply {
                id: "q".into(),
                answer: Some("a".into()),
            },
            Event::Reply { .. } => Event::Shell("ls".into()),
            Event::Shell(_) => Event::ShellDone {
                output: "가".into(),
                failed: false,
                cancelled: false,
            },
            Event::ShellDone { .. } => Event::MessageStarted,
            Event::MessageStarted => Event::MessageFinished {
                blocks: blocks(),
                end: MessageEnd::Complete,
            },
            Event::MessageFinished {
                end: MessageEnd::Complete,
                ..
            } => Event::MessageFinished {
                blocks: Vec::new(),
                end: MessageEnd::Cut,
            },
            Event::MessageFinished {
                end: MessageEnd::Cut,
                ..
            } => Event::MessageFinished {
                blocks: Vec::new(),
                end: MessageEnd::Failed("529".into()),
            },
            Event::MessageFinished {
                end: MessageEnd::Failed(_),
                ..
            } => Event::ToolStarted {
                call: call(),
                name: "bash".into(),
                input: "{}".into(),
            },
            Event::ToolStarted { .. } => Event::ToolOutput {
                call: call(),
                output: "1".into(),
            },
            Event::ToolOutput { .. } => Event::ToolFinished {
                call: call(),
                output: "1".into(),
                failed: true,
            },
            Event::ToolFinished { .. } => Event::BlockStarted {
                block: 0,
                content: Block::Answer("a".into()),
            },
            Event::BlockStarted { .. } => Event::BlockGrew {
                block: 0,
                text: "b".into(),
            },
            Event::BlockGrew { .. } => Event::BlockFinished {
                block: 0,
                content: Block::Answer("ab".into()),
            },
            Event::BlockFinished { .. } => Event::RunSettled,
            Event::RunSettled => Event::Abort,
            Event::Abort => Event::AbortConfirmed,
            Event::AbortConfirmed => Event::Costs(cost()),
            Event::Costs(_) => Event::Searches(None),
            Event::Searches(None) => Event::Searches(Some("Anthropic".into())),
            Event::Searches(Some(_)) => Event::SearchAwaits("Anthropic".into()),
            Event::SearchAwaits(_) => Event::Images(None),
            Event::Images(None) => Event::Images(Some("xAI".into())),
            Event::Images(Some(_)) => Event::ImagesAwait("xAI".into()),
            Event::ImagesAwait(_) => Event::GoalNext,
            Event::GoalNext => Event::HarnessExited,
            // They have a line each, below.
            Event::Reported(_) => return events,
            Event::HarnessExited => {
                events.push(last);
                return events;
            }
        };
        events.push(std::mem::replace(&mut last, next));
    }
}

fn cost() -> Cost {
    Cost {
        limit: Some(9),
        spent: 1,
        held: 2,
        uncounted: 3,
        guessed: 4,
        given: 9,
        fast: vec![Text::new("m")],
        fallbacks: vec![Text::new("n")],
        advice: true,
        last: Some((Text::new("m"), Text::new("n"))),
        over: true,
        busy: true,
        damaged: true,
        unkept: true,
    }
}

/// One of every kind, in the same way, and in an order that leaves something in every field.
fn reports() -> Vec<Report> {
    let model = |id: &str| Model {
        id: Text::new(id),
        name: Text::new("M"),
    };
    let note = |text: Option<&str>| Report::Note {
        key: "todo".into(),
        text: text.map(str::to_owned),
    };
    let mut reports = Vec::new();
    let mut last = Report::Models(vec![model("m"), model("n")]);
    loop {
        let next = match &last {
            Report::Models(_) => Report::Efforts(vec![Effort::Off, Effort::XHigh]),
            Report::Efforts(_) => Report::Uses {
                model: Some(model("m")),
                effort: Effort::Off,
            },
            Report::Uses { .. } => Report::Effort(Effort::XHigh),
            Report::Effort(_) => Report::Switched,
            Report::Switched => Report::Usage(Usage {
                input: 1,
                output: 2,
                cache_read: 3,
                cache_write: 4,
                context: Some(Context {
                    tokens: None,
                    window: 6,
                }),
            }),
            Report::Usage(_) => Report::Compacted(Compacted::Stopped),
            Report::Compacted(Compacted::Stopped) => {
                Report::Compacted(Compacted::Failed("no".into()))
            }
            Report::Compacted(Compacted::Failed(_)) => Report::Compacted(Compacted::Done {
                before: 7,
                after: Some(8),
            }),
            Report::Compacted(Compacted::Done { .. }) => Report::Retried,
            Report::Retried => Report::Commands(vec![Command {
                name: Text::new("skill:s"),
                about: Text::new("d"),
                origin: CommandOrigin::FolderSkill,
            }]),
            Report::Commands(_) => note(None),
            Report::Note { text: None, .. } => note(Some("1/3")),
            Report::Note { text: Some(_), .. } => Report::Compacting(Compacting::Ordered),
            Report::Compacting(Compacting::Ordered) => Report::Compacting(Compacting::Full),
            Report::Compacting(Compacting::Full) => Report::Retrying(Retry {
                attempt: 1,
                most: 3,
                reason: Text::new("529"),
            }),
            Report::Retrying(_) => {
                reports.push(last);
                return reports;
            }
        };
        reports.push(std::mem::replace(&mut last, next));
    }
}

fn request() -> RequestId {
    RequestId {
        session: id(),
        process: u64::MAX,
        number: 2,
    }
}

/// One of every kind, in the same way.
fn approvals() -> Vec<approval::Event> {
    use approval::Event;
    let ended = |ending| Event::Ended {
        id: request(),
        ending,
    };
    let push = |old: Option<&str>| What::Push {
        repository: "github.com/owner/name".into(),
        branch: "main".into(),
        old: old.map(str::to_owned),
        new: "17fbfff1bf27afd44e9a3ae4ecf3bab5cfbe8079".into(),
        bytes: 32,
    };
    let command = |real: Option<&str>, directory| What::Command {
        program: "/bin/echo".into(),
        real: real.map(str::to_owned),
        arguments: vec!["a b".into(), String::new()],
        directory,
    };
    let command = [
        command(None, Directory::Workspace),
        command(Some("/opt/echo"), Directory::Empty),
    ];
    let [here, there] = command.map(|command| (request(), command));
    let call = What::McpCall {
        server: "linear".into(),
        address: "https://a.example/mcp".into(),
        tool: "get".into(),
        arguments: r#"{"id":1}"#.into(),
    };
    let unknown = vec![here, there, (request(), push(None)), (request(), call)];
    let mut events = vec![Event::Unknown(unknown)];
    let mut last = Event::Asked(Question {
        id: request(),
        what: push(Some("9e80398ee0a2b268e1a5d309ad0063926cf797d1")),
        warnings: vec!["가.".into()],
        unknown: 1,
        unanswered: Some(Ending::Expired),
        expires: 1_766_500_000,
        hold: Duration::from_secs(1),
    });
    loop {
        let next = match &last {
            Event::Asked(Question { what, .. }) => match what {
                What::Push { .. } => Event::Asked(Question {
                    id: request(),
                    what: What::Host("example.com".into()),
                    warnings: Vec::new(),
                    unknown: 0,
                    unanswered: None,
                    expires: 1_766_500_000,
                    hold: Duration::from_millis(500),
                }),
                What::Host(_) | What::Command { .. } | What::McpCall { .. } => {
                    Event::Approved(request())
                }
            },
            Event::Approved(_) => ended(Ending::Refused),
            Event::Ended { ending, .. } => match ending {
                Ending::Refused => ended(Ending::Expired),
                Ending::Expired => ended(Ending::Aborted),
                Ending::Aborted => ended(Ending::Left),
                Ending::Left => ended(Ending::NotRecorded),
                Ending::NotRecorded => ended(Ending::Done),
                Ending::Done => ended(Ending::Failed("no".into())),
                Ending::Failed(_) => ended(Ending::AbortedRunning),
                Ending::AbortedRunning => ended(Ending::LeftRunning),
                Ending::LeftRunning => ended(Ending::Unknown),
                Ending::Unknown => Event::TooLate(request()),
            },
            Event::TooLate(_) => Event::Stopping(request()),
            Event::Stopping(_) => Event::NotCounted(request()),
            Event::NotCounted(_) => Event::CannotRecord("disk full".into()),
            Event::CannotRecord(_) => Event::Records,
            Event::Records => Event::Over,
            Event::Unknown(_) | Event::Over => {
                events.push(last);
                return events;
            }
        };
        events.push(std::mem::replace(&mut last, next));
    }
}

/// A session with every kind of item, and with a block and a tool call that are still open.
fn session() -> Session {
    let mut events = events();
    events.truncate(events.len() - 11);
    events.push(Event::BlockStarted {
        block: 7,
        content: Block::Tool {
            call: "open".into(),
            name: "read".into(),
            input: String::new(),
        },
    });
    events.extend(reports().into_iter().map(Event::Reported));
    events.push(Event::Steer("waits".into()));
    let session = after(&events);
    assert_ne!(session.queue().waiting().count(), 0);
    assert!(session.goal().is_some());
    session
}

fn screen() -> Screen {
    let run = Run {
        text: Text::new("가"),
        wide: true,
        ink: COLORS,
        paper: 1,
        style: BOLD | INVERSE,
    };
    Screen {
        version: 7,
        shell: 2,
        typed: 9,
        columns: 80,
        rows: vec![vec![run], Vec::new()],
        cursor: Some((1, 0)),
        modes: Modes {
            arrows: true,
            paste: true,
        },
        back: 3,
        ended: Some(130),
    }
}

/// Every place of a server, and every state of a remote one and of its token.
fn servers() -> Mcp {
    let server = |name, place| mcp::Server {
        name: Text::new(name),
        plugin: (name == "p").then(|| Text::new("fmt")),
        place,
    };
    let signs_in = |token, sign_in, state| {
        let tool = mcp::Tool {
            name: Text::new("get"),
            about: Text::new("읽는다"),
            asks: false,
            sent: 2,
        };
        mcp::Place::Remote(Box::new(mcp::Remote {
            address: Text::new("https://a.example/mcp"),
            token,
            sign_in,
            state,
            tools: vec![tool],
            missing: vec![Text::new("gett")],
            left_out: 1,
        }))
    };
    let remote = |token, state| signs_in(token, None, state);
    let ready = |more: bool| {
        let step = mcp::Step::Ready(Box::new(mcp::Ready {
            at: Text::new("https://b.example"),
            result_to: more.then(|| Text::new("https://c.example")),
            scope: Text::new("read"),
            whole_host: more.then(|| Text::new("https://a.example")),
            lasts: more,
            page: "https://b.example/x?state=1".to_owned(),
        }));
        Some(mcp::SignIn {
            step: Some(step),
            said: None,
            tools_come_later: false,
        })
    };
    let finding = Some(mcp::SignIn {
        step: Some(mcp::Step::FindingOut),
        said: Some(Text::new("가")),
        tools_come_later: true,
    });
    let signed_in = |missing| mcp::Token::SignedIn {
        at: Text::new("https://b.example"),
        scope: Text::new("read"),
        kept: true,
        missing,
    };
    let account = Text::new("mcp https://a.example/mcp");
    let why = Text::new("503");
    let command = vec![Text::new("/bin/docs")];
    Mcp {
        file: Text::new("~/mcp.toml"),
        servers: vec![
            server(
                "docs",
                mcp::Place::Inside {
                    command: command.clone(),
                },
            ),
            server("p", mcp::Place::Inside { command }),
            server("a", remote(mcp::Token::NotUsed, mcp::State::NotCalled)),
            server(
                "b",
                remote(mcp::Token::NotRead, mcp::State::Works { at: 1 }),
            ),
            server(
                "c",
                remote(
                    mcp::Token::Missing { account },
                    mcp::State::TokenRefused { at: 2 },
                ),
            ),
            server(
                "d",
                remote(mcp::Token::Stored, mcp::State::Failed { why, at: 3 }),
            ),
            server(
                "e",
                signs_in(mcp::Token::SignedOut, finding, mcp::State::NotCalled),
            ),
            server(
                "f",
                signs_in(signed_in(None), ready(false), mcp::State::NotCalled),
            ),
            server(
                "g",
                signs_in(
                    signed_in(Some(Text::new("write"))),
                    ready(true),
                    mcp::State::NotCalled,
                ),
            ),
        ],
        not_read: vec![Text::new(".mcp.json")],
        version: 4,
    }
}

fn environment() -> Environment {
    let one = |text| vec![Text::new(text)];
    Environment {
        sandbox: Text::new("box"),
        workspace: Text::new("/w"),
        write: one("/write"),
        read: one("/read"),
        domains: one("*.listed.example"),
        approved: one("approved.example"),
        repositories: one("github.com/a/b"),
        ports: vec![5432],
        programs: vec![(Text::new("node"), Text::new("24.0.0"))],
        models: vec![Text::new("m"), Text::new("n")],
        instead: vec![Text::new("o")],
        searches: Some(vec![
            WebSearch {
                at: 1_800_000_000,
                words: Text::new("first"),
                left: None,
                instead: Vec::new(),
            },
            WebSearch {
                at: 1_800_000_060,
                words: Text::new("second"),
                left: Some(true),
                instead: vec![Text::new("other"), Text::new("words")],
            },
            WebSearch {
                at: 1_800_000_119,
                words: Text::new("third"),
                left: Some(false),
                instead: Vec::new(),
            },
        ]),
        images: Some(vec![
            image(1_800_000_000, None, Some(40_000)),
            image(1_800_000_060, Some(true), None),
            image(1_800_000_119, Some(false), None),
        ]),
    }
}

fn image(at: u64, left: Option<bool>, cost: Option<u64>) -> NewImage {
    NewImage {
        at,
        words: Text::new("fox · 보내지 않음"),
        by: Text::new("xAI"),
        left,
        cost,
    }
}

#[test]
fn cp15_ui_hides_something_that_is_open() {
    let chosen = Text::new("m");
    let sections = environment().sections(Some(&chosen), 1_800_000_119);
    let lines: Vec<&str> = sections
        .iter()
        .flat_map(|part| &part.lines)
        .map(String::as_str)
        .collect();
    assert_eq!(
        lines,
        [
            "box",
            "/w",
            "/write",
            "/read",
            "*.listed.example",
            "approved.example",
            "방금 · 나가지 않음 · third",
            "방금 · second (검색한 모델이 바꾼 말: other, words)",
            "1분 전 · 나갔는지 모름 · first",
            "방금 · xAI · 보내지 않음 · fox · 보내지 않음",
            "방금 · xAI · 보냄 · 비용 모름 · fox · 보내지 않음",
            "1분 전 · xAI · 보냈는지 모름 · 약 $0.04 · fox · 보내지 않음",
            "github.com/a/b",
            "localhost:5432",
            "node 24.0.0",
            "m (마지막 요청)",
            "n",
            "o (거부할 때 대신 답함)",
        ]
    );
    // Another model than the one that the UI shows is said, and only that.
    let note = |chosen: Option<&str>| {
        let sections = environment().sections(chosen.map(Text::new).as_ref(), 0);
        let models = sections.iter().find(|part| part.title == "요청에 쓴 모델");
        models.unwrap().note
    };
    assert_eq!(note(Some("m")), note(None));
    assert_ne!(note(Some("n")), note(None));
    // A list that cannot be read is not an empty one.
    let mut lost = environment();
    (lost.searches, lost.images) = (None, None);
    let sections = lost.sections(None, 0);
    for list in ["웹 검색", "이미지 만들기"] {
        let list = sections.iter().find(|part| part.title == list);
        assert!(list.unwrap().lines[0].contains("읽지 못했습니다"));
    }
    // New files that the session has hidden are said, and also that nobody could count them.
    let hiding = |hidden| {
        let (diff, paths, cut) = (Text::new(""), Vec::new(), None);
        let changes = Changes {
            diff,
            paths,
            cut,
            hidden,
        };
        changes.hiding()
    };
    assert_eq!(hiding(Some(0)), None);
    assert!(hiding(Some(2)).unwrap().contains("2개"));
    assert!(hiding(None).is_some());
}

fn path(path: &str) -> FilePath {
    FilePath::new(path).unwrap_or_default()
}

#[test]
fn cp04_message_asks_for_a_file_outside_the_workspace() {
    for path in ["/etc/passwd", "../x", "a/../../x"] {
        let asks = format!(
            "{{\"Ask\":{{\"File\":\"{path}\"}}}}\n{{\"Ask\":{{\"Folders\":[\"{path}\"]}}}}"
        );
        for ask in asks.lines() {
            assert!(read::<ToSession>(ask).is_err(), "{ask}");
            assert!(read::<ToSession>(&ask.replace(path, "x")).is_ok());
        }
    }
}

#[expect(clippy::unwrap_used, reason = "the session has items")]
fn branches() -> [Ask; 4] {
    let session = session();
    let (before, _) = session.transcript().iter().next().unwrap();
    let branch = |files| {
        Ask::Branch(Branch {
            id: id(),
            before,
            files,
        })
    };
    [
        branch(None),
        branch(Some(restore())),
        Ask::Points(At::Message(before)),
        Ask::Points(At::Restore(4)),
    ]
}

fn restore() -> Restore {
    Restore {
        then: "1".into(),
        now: "2".into(),
        files: vec![path("d/가")],
    }
}

fn take_back() -> Ask {
    Ask::TakeBack {
        run: 4,
        files: restore(),
    }
}

/// Every answer about how the files were.
fn points() -> Vec<ToUi> {
    let listed = |effect, mark| Listed {
        path: path("d/가"),
        effect,
        mark,
    };
    let look = Look {
        then: "1".into(),
        now: "2".into(),
        files: vec![
            listed(Effect::Changes, Mark::Chosen),
            listed(Effect::Returns, Mark::Offered(Text::new("other"))),
            listed(Effect::Goes, Mark::Stays(Text::new("link"))),
        ],
        nameless: 1,
    };
    let ways = WaysBack {
        ways: vec![WayBack {
            run: 4,
            files: 2,
            at: 5,
            until: 6,
        }],
        bytes: 7,
    };
    let [branch, _, _, at] = branches();
    vec![
        found(branch.clone(), Found::Branch(Ok(id()))),
        failed(branch),
        found(at.clone(), Found::Points(At::Restore(4), Ok(look))),
        failed(at),
        found(Ask::WaysBack, Found::WaysBack(Ok(ways))),
        failed(Ask::WaysBack),
        found(take_back(), Found::TakeBack(Ok(id()))),
        failed(take_back()),
    ]
}

fn folders() -> Ask {
    Ask::Folders(vec![path(""), path("d")])
}

/// Every answer about files.
fn files() -> Vec<ToUi> {
    let changes = [Change::Added, Change::Modified, Change::Deleted];
    let listed = Files {
        names: vec![path("a")],
        changed: changes.map(|change| (path("a"), change)).into(),
        ignored: vec![path("b")],
        note: Some(Text::new("note")),
    };
    let entry = |kind| Entry {
        path: path("a"),
        kind,
    };
    let kinds = [Kind::Folder, Kind::File, Kind::Link, Kind::Other];
    let folder = Folder {
        entries: kinds.map(entry).into(),
        left_out: 3,
    };
    let read = [
        File::Text {
            text: Text::new("1\n"),
            cut: Some(Text::new("long")),
        },
        File::Binary(7),
        File::Link(Text::new("/x")),
        File::Other,
    ];
    let gone = Err(Text::new("gone"));
    let answer = Found::Folders(vec![(path(""), Ok(folder)), (path("d"), gone)]);
    let one = Ask::File(path("a"));
    let read = read.map(|file| found(one.clone(), Found::File(path("a"), Ok(file))));
    let mut answers = vec![
        found(Ask::Files, Found::Files(Ok(listed))),
        failed(Ask::Files),
        found(folders(), answer),
        failed(folders()),
        failed(one),
    ];
    answers.extend(read);
    answers
}

fn served() -> Vec<ToUi> {
    let address = "http://p-00ff.localhost:50000/";
    let server = |port, running, address: Option<&str>| Server {
        port,
        running,
        address: address.map(str::to_owned),
    };
    let withdraw = Ask::Withdraw(5173);
    vec![
        ToUi::Servers(vec![
            server(3000, true, None),
            server(5173, false, Some(address)),
        ]),
        found(
            Ask::Offer(5173),
            Found::Offered(5173, Ok(address.to_owned())),
        ),
        failed(Ask::Offer(5173)),
        found(withdraw.clone(), Found::Withdrawn(5173, Ok(()))),
        failed(withdraw),
    ]
}

const PASSWORD: &str = "MARKER-OF-A-PASSWORD";

/// Everything that a UI can want of the browser. What is typed is always the same.
fn browse() -> impl Iterator<Item = ToBrowser> {
    let typed = || PASSWORD.to_owned();
    let held = Held {
        shift: true,
        ..Held::default()
    };
    let mouse = |does, button| Input::Mouse {
        does,
        x: 1,
        y: 2,
        button,
        clicks: 1,
        held,
    };
    let inputs = [
        mouse(panel::Mouse::Moves, panel::Button::Left),
        mouse(panel::Mouse::Presses, panel::Button::Middle),
        mouse(panel::Mouse::LetsGo, panel::Button::Right),
        Input::Wheel {
            x: 1,
            y: 2,
            right: -3,
            down: 4,
            held,
        },
        Input::Key {
            down: true,
            key: typed(),
            code: typed(),
            text: typed(),
            held,
        },
        Input::Preedit(typed()),
        Input::Commit(typed()),
        Input::LetGo,
    ];
    let go = [Go::Back, Go::Forward, Go::Reload, Go::Stop];
    let orders = [
        ToBrowser::Watch {
            width: 400,
            height: 600,
        },
        ToBrowser::Leave,
        ToBrowser::Open {
            address: typed(),
            new_tab: true,
        },
        ToBrowser::View(path("out/page 1.html")),
        ToBrowser::Show(1),
        ToBrowser::Close(1),
        ToBrowser::Reply(7, Some(typed())),
        ToBrowser::Reply(7, None),
        ToBrowser::Drawn(7),
        ToBrowser::Copy,
        ToBrowser::AskHost(typed()),
        ToBrowser::Pick(true),
    ];
    let orders = orders.into_iter().chain(go.map(ToBrowser::Go));
    orders.chain(inputs.map(ToBrowser::Input))
}

/// Every state of the browser. The matches have no wildcard, as above.
fn browsed() -> Vec<ToUi> {
    let text = Text::new;
    let mut all = vec![Browser::default()];
    let mut engine = Engine::Starting;
    loop {
        let (watched, cursor, next) = match &engine {
            Engine::Starting => (Watched::ByNobody, panel::Cursor::Arrow, Engine::Running),
            Engine::Running => (
                Watched::Here,
                panel::Cursor::Hand,
                Engine::Failed(text("no")),
            ),
            Engine::Failed(_) => (Watched::Elsewhere, panel::Cursor::Text, Engine::Off),
            Engine::Off => break,
        };
        all.push(Browser {
            engine: std::mem::replace(&mut engine, next),
            tabs: vec![panel::Tab {
                id: 1,
                of_agent: true,
                web: false,
                title: text("가"),
                address: text("http://localhost:5173/"),
                loading: true,
                back: true,
                forward: false,
            }],
            shown: Some(1),
            watched,
            blocked: vec![text("example.com")],
            errors: vec![text("e")],
            asks: Some(panel::Asks {
                number: 7,
                choice: true,
                field: Some(text("f")),
                text: text("Sure?"),
            }),
            notice: Some(text("n")),
            elsewhere: Some(text("https://example.com/")),
            caret: Some(panel::Caret {
                x: 1,
                y: 2,
                height: 3,
            }),
            cursor,
            picks: true,
            mark: Some(panel::Mark {
                x: 1,
                y: 2,
                width: 3,
                height: 4,
            }),
        });
    }
    let mut all: Vec<_> = all
        .into_iter()
        .map(|one| ToUi::Browser(one.into()))
        .collect();
    all.push(ToUi::Picture(Picture {
        number: 7,
        tab: 1,
        width: 400,
        height: 600,
        jpeg: PASSWORD.into(),
    }));
    all.push(ToUi::Copied(Copied(PASSWORD.into())));
    all.push(ToUi::Taken(Taken {
        address: text("http://localhost:5173/"),
        element: text(PASSWORD),
        jpeg: PASSWORD.into(),
    }));
    all
}

/// What the user types into a page may be a password, and so may what they copy from it.
#[test]
fn cp06_text_typed_into_a_page_is_in_a_log() {
    let to_session = browse().map(|order| format!("{:?}", ToSession::Browser(order)));
    let to_ui = browsed().into_iter().map(|message| format!("{message:?}"));
    for line in to_session.chain(to_ui) {
        assert!(!line.contains(PASSWORD), "{line}");
    }
}

fn found(ask: Ask, found: Found) -> ToUi {
    ToUi::Found { ask, found }
}

fn failed(ask: Ask) -> ToUi {
    let why = Found::failed(&ask, Text::new("no git"));
    found(ask, why)
}

/// Every place of a commit and every end of a push. The matches have no wildcard, as above.
fn git() -> Git {
    let text = Text::new;
    let wrote = |subject| Wrote {
        subject: text(subject),
        time: 1_766_500_000,
        files: vec![text("a b")],
        more_files: 2,
    };
    let (mut commits, mut place) = (Vec::new(), Some(Place::Branch));
    while let Some(now) = place {
        place = match &now {
            Place::Branch => Some(Place::Kept(Some(text("가")))),
            Place::Kept(Some(_)) => Some(Place::Kept(None)),
            Place::Kept(None) => Some(Place::Loose),
            Place::Loose => Some(Place::Session),
            Place::Session => None,
        };
        commits.push(Commit {
            id: text("0a"),
            pushed: now == Place::Branch,
            place: now,
            wrote: wrote("가\n\u{1b}"),
        });
    }
    let (mut pushes, mut ended) = (Vec::new(), Some(Pushed::Running));
    while let Some(now) = ended {
        ended = match now {
            Pushed::Running => Some(Pushed::Done),
            Pushed::Done => Some(Pushed::Refused),
            Pushed::Refused => Some(Pushed::NotSent),
            Pushed::NotSent => Some(Pushed::Unknown),
            Pushed::Unknown => None,
        };
        pushes.push(Push {
            repository: text("github.com/owner/name"),
            branch: text("main"),
            id: text("0b"),
            ended: now,
        });
    }
    Git {
        branch: Some(text("main")),
        head: Some(text("0a")),
        upstream: Some(Upstream {
            name: text("origin/main"),
            apart: Some((1, 2)),
        }),
        commits,
        cut: Some(text("more")),
        stuck: Some(text("no")),
        kept: vec![Kept {
            id: text("0c"),
            ours: false,
            stash: true,
            warning: Some(text("가")),
            wrote: wrote("k"),
        }],
        more_kept: 1,
        pushes,
    }
}

/// Every state of a command. The match has no wildcard, as above.
fn commands() -> Commands {
    let (mut commands, mut state) = (Vec::new(), Some(State::Running));
    while let Some(now) = state {
        state = match now {
            State::Running => Some(State::Exited(3)),
            State::Exited(_) => Some(State::Killed(9)),
            State::Killed(_) => Some(State::Stopped),
            State::Stopped => Some(State::NotStarted),
            State::NotStarted => Some(State::Failed),
            State::Failed => Some(State::Unknown),
            State::Unknown => Some(State::Done),
            State::Done => Some(State::Limit),
            State::Limit => None,
        };
        commands.push(Job {
            command: Text::new("/bin/docker ps"),
            state: now,
            since: Some(1_766_500_000),
            until: (now != State::Running).then_some(1_766_500_007),
            output: Text::new("가\n"),
        });
    }
    Commands { commands, more: 1 }
}

/// Every state of a side question. The match has no wildcard, as above.
fn asides() -> Asides {
    use piecrust_protocol::aside::State;
    let (mut all, mut state) = (Vec::new(), Some(State::Asked));
    while let Some(now) = state {
        state = match &now {
            State::Asked => Some(State::Answers),
            State::Answers => Some(State::Done),
            State::Done => Some(State::Cut),
            State::Cut => Some(State::Stopped),
            State::Stopped => Some(State::Failed(Text::new("no"))),
            State::Failed(_) => None,
        };
        all.push(Aside {
            id: u64::MAX,
            question: Text::new("가\n"),
            answer: Text::new("a"),
            state: now,
        });
    }
    Asides { version: 7, all }
}

fn hunk() -> Hunk {
    Hunk {
        old: (1, 2),
        new: (1, 0),
    }
}

fn discard(hunk: Option<Hunk>) -> Discard {
    Discard {
        path: path("d/가"),
        blobs: Some(("00".into(), "0a".into())),
        mode: Some(0o100_755),
        hunk,
    }
}

fn hello() -> Hello {
    Hello {
        protocol: 7,
        build: "00000000deadbeef".into(),
    }
}

fn token() -> Token {
    Token::new([0xab; 32])
}

fn lines<T: Serialize>(messages: &[T]) -> serde_json::Result<String> {
    let line = |message| Ok(serde_json::to_string(message)? + "\n");
    messages.iter().map(line).collect()
}

fn read<T: DeserializeOwned>(lines: &str) -> serde_json::Result<Vec<T>> {
    lines.lines().map(serde_json::from_str).collect()
}

fn instructions() -> Instructions {
    let file = |origin, change| Instruction {
        origin,
        name: Text::new("AGENTS.md"),
        text: Text::new("가\n"),
        cut: Some(Text::new("c")),
        change,
    };
    Instructions {
        own: Text::new("o"),
        files: vec![
            file(Origin::User, Since::Same),
            file(Origin::User, Since::New),
            file(Origin::Folder, Since::Changed(Text::new("+ 가\n"))),
            file(Origin::Folder, Since::Gone),
        ],
        left_out: vec![Text::new("l")],
        skills: [Trust::On, Trust::Off, Trust::Changed]
            .map(|trust| Skill {
                name: Text::new("s"),
                origin: Origin::Folder,
                text: Text::new("t"),
                others: vec![Part {
                    path: Text::new("a"),
                    runs: true,
                    size: 1,
                    strange: 1,
                    text: (trust == Trust::On).then(|| Text::new("b")),
                }],
                hash: Text::new("h"),
                given: false,
                trust,
            })
            .into(),
        agents: [None, Some(Text::new("m"))]
            .map(|model| Agent {
                name: Text::new("가"),
                about: Text::new("a"),
                model,
                tools: vec![Text::new("read")],
            })
            .into(),
    }
}

fn memory() -> Memory {
    Memory {
        entries: vec![Note {
            text: Text::new("가\n나"),
            session: id(),
            kept: 2,
        }],
        room: 3,
    }
}

/// What this version said when it was new. Another build may speak it, so nobody may change it.
const VERSION: u32 = 5;
const TO_SESSION: &str = include_str!("../messages/v5-to-session.jsonl");
const TO_UI: &str = include_str!("../messages/v5-to-ui.jsonl");

#[test]
fn cp11_message_changes_without_a_new_version() {
    let answer = |unknown, answer| ToSession::Answer {
        id: request(),
        unknown,
        answer,
    };
    let mut to_session = vec![
        ToSession::Submit("가\n\"\u{1b}".into()),
        ToSession::Abort(2),
        ToSession::Order(Order::Model("m".into())),
        ToSession::Ask(Ask::Changes),
        ToSession::Ask(Ask::Environment),
        ToSession::Ask(Ask::Files),
        ToSession::Ask(folders()),
        ToSession::Ask(Ask::File(path("d/가"))),
        answer(1, Answer::Approve),
        answer(0, Answer::Deny),
        ToSession::Pong,
        ToSession::Ask(Ask::Git),
        ToSession::Ask(Ask::Instructions),
        ToSession::Ask(Ask::Commands),
        ToSession::Ask(Ask::Review(Review::Discarded)),
        ToSession::Ask(Ask::Review(Review::Discard(Box::new(discard(None))))),
        ToSession::Ask(Ask::Review(Review::Discard(Box::new(discard(
            Some(hunk()),
        ))))),
        ToSession::Ask(Ask::Review(Review::Undo(3))),
        ToSession::Ask(Ask::Memory(Remember::List)),
        ToSession::Ask(Ask::Memory(Remember::Keep("가\n나".into()))),
        ToSession::Ask(Ask::Memory(Remember::Forget("가".into()))),
        ToSession::Ask(Ask::Memory(Remember::ForgetFrom(id()))),
        ToSession::Steer("가".into()),
        ToSession::Unqueue,
        ToSession::Attach {
            text: "가".into(),
            steers: true,
            files: vec![Upload::new("그림.png".into(), b"\x89PNG")],
        },
        ToSession::Reply {
            id: "가".into(),
            answer: None,
        },
        ToSession::Shell("ls 가".into()),
        ToSession::Ask(Ask::Mcp),
        ToSession::Ask(Ask::McpFollow(4)),
        ToSession::Ask(Ask::McpSignIn(Text::new("e"))),
        ToSession::Ask(Ask::McpSignOut(Text::new("e"))),
        ToSession::Ask(Ask::Terminal(TerminalAsk::Open {
            rows: 24,
            columns: 80,
        })),
        ToSession::Ask(Ask::Terminal(TerminalAsk::Size {
            rows: 60,
            columns: 200,
        })),
        ToSession::Ask(Ask::Terminal(TerminalAsk::Close)),
        ToSession::Ask(Ask::Terminal(TerminalAsk::Look { seen: 7, back: 3 })),
        ToSession::Ask(Ask::Terminal(TerminalAsk::Type {
            shell: 2,
            at: 9,
            keys: b"\x1b[A".to_vec(),
        })),
        ToSession::Ask(Ask::Offer(5173)),
        ToSession::Ask(Ask::Withdraw(5173)),
        ToSession::Ask(Ask::Skill(Text::new("s"), true)),
        ToSession::Ask(Ask::Aside(AsideAsk::Look)),
        ToSession::Ask(Ask::Aside(AsideAsk::Follow(4))),
        ToSession::Ask(Ask::Aside(AsideAsk::Put {
            id: u64::MAX,
            question: "가\n".into(),
        })),
        ToSession::Ask(Ask::Aside(AsideAsk::Drop(1))),
        ToSession::Ask(Ask::Plugins(Manage::List)),
        ToSession::Ask(Ask::Plugins(Manage::Turn(Whose::Mine, false))),
        ToSession::Ask(Ask::Plugins(Manage::Turn(
            Whose::Plugin(Text::new("p")),
            true,
        ))),
        ToSession::Ask(Ask::Plugins(Manage::Install {
            from: Text::new("/home/me/fmt"),
            hash: Text::new("00ff"),
        })),
        ToSession::Ask(Ask::Plugins(Manage::Remove(Text::new("p")))),
        ToSession::Ask(Ask::PluginFolder("~/가".into())),
        ToSession::Ask(Ask::PluginFile {
            hash: Text::new("00ff"),
            path: Text::new("bin/가"),
        }),
    ];
    to_session.extend(branches().map(ToSession::Ask));
    to_session.extend([Ask::WaysBack, take_back()].map(ToSession::Ask));
    to_session.extend([asked_parts(), start_parts()].map(ToSession::Ask));
    to_session.extend(browse().map(ToSession::Browser));
    to_session.extend(pulls().map(ToSession::Ask));
    let changes = |cut, hidden| {
        let changes = Changes {
            diff: Text::new("+가\n"),
            paths: vec![Some(path("d/가")), None],
            cut,
            hidden,
        };
        found(Ask::Changes, Found::Changes(Ok(changes)))
    };
    let mut to_ui = vec![
        ToUi::Attached(Box::new(Attached {
            id: id(),
            workspace: Text::new("/w"),
            next: 3,
            session: session(),
        })),
        ToUi::Events {
            first: 3,
            events: events(),
        },
        ToUi::Returned("later".into()),
        changes(Some(Text::new("long")), Some(1)),
        changes(None, None),
        failed(Ask::Changes),
        found(
            Ask::Environment,
            Found::Environment(Ok(Box::new(environment()))),
        ),
        failed(Ask::Environment),
    ];
    to_ui.extend(files());
    let report = |report| ToUi::Events {
        first: 3,
        events: vec![Event::Reported(report)],
    };
    to_ui.extend(reports().into_iter().map(report));
    to_ui.extend(approvals().into_iter().map(ToUi::Approval));
    to_ui.push(ToUi::Refused(Text::new("no key")));
    to_ui.push(ToUi::Ping);
    to_ui.push(found(Ask::Git, Found::Git(Ok(Box::new(git())))));
    to_ui.push(found(Ask::Git, Found::Git(Ok(Box::default()))));
    to_ui.push(failed(Ask::Git));
    to_ui.push(found(
        Ask::Instructions,
        Found::Instructions(Ok(Box::new(instructions()))),
    ));
    to_ui.push(failed(Ask::Instructions));
    to_ui.push(found(Ask::Commands, Found::Commands(Ok(commands()))));
    to_ui.push(failed(Ask::Commands));
    let discarded = Discarded {
        id: 3,
        path: path("d/가"),
        hunk: Some(hunk()),
    };
    let asked = Ask::Review(Review::Discarded);
    to_ui.push(found(asked.clone(), Found::Review(Ok(vec![discarded]))));
    to_ui.push(failed(asked));
    let asked = Ask::Memory(Remember::List);
    to_ui.push(found(asked.clone(), Found::Memory(Ok(memory()))));
    to_ui.push(failed(asked));
    to_ui.push(found(Ask::Mcp, Found::Mcp(Ok(Box::new(servers())))));
    to_ui.push(failed(Ask::Mcp));
    let asked = Ask::Terminal(TerminalAsk::Look { seen: 0, back: 0 });
    for screen in [screen(), Screen::default()] {
        let screen = Found::Terminal(Ok(Box::new(screen)));
        to_ui.push(found(asked.clone(), screen));
    }
    to_ui.push(failed(asked));
    to_ui.extend(points());
    to_ui.extend(served());
    to_ui.extend(browsed());
    let asked = Ask::Aside(AsideAsk::Look);
    to_ui.push(found(asked.clone(), Found::Asides(Ok(asides()))));
    to_ui.push(failed(asked));
    let asked = Ask::Plugins(Manage::List);
    to_ui.push(found(
        asked.clone(),
        Found::Plugins(Ok(Box::new(plugins()))),
    ));
    to_ui.push(failed(asked));
    to_ui.extend(team());
    to_ui.extend(pulls_found());
    to_ui.extend(looked_at());
    for kind in &to_session {
        // The same trick as above: a new kind needs an example.
        match kind {
            ToSession::Hello { .. } | ToSession::End => {}
            ToSession::Submit(_) | ToSession::Abort(_) | ToSession::Order(_) => {}
            ToSession::Steer(_) | ToSession::Unqueue | ToSession::Attach { .. } => {}
            ToSession::Reply { .. } | ToSession::Shell(_) => {}
            ToSession::Browser(_) => {}
            ToSession::Ask(Ask::Files | Ask::Folders(_) | Ask::File(_)) => {}
            ToSession::Ask(Ask::Changes | Ask::Environment | Ask::Git | Ask::Mcp) => {}
            ToSession::Ask(Ask::McpFollow(_) | Ask::McpSignIn(_) | Ask::McpSignOut(_)) => {}
            ToSession::Ask(Ask::Instructions | Ask::Commands) => {}
            ToSession::Ask(Ask::Review(_) | Ask::Branch(_) | Ask::Skill(..) | Ask::Memory(_)) => {}
            ToSession::Ask(Ask::Points(_) | Ask::WaysBack | Ask::TakeBack { .. }) => {}
            ToSession::Ask(Ask::Terminal(_)) => {}
            ToSession::Ask(Ask::Offer(_) | Ask::Withdraw(_) | Ask::Aside(_) | Ask::Plugins(_)) => {}
            ToSession::Ask(Ask::PluginFolder(_) | Ask::PluginFile { .. }) => {}
            ToSession::Ask(Ask::Parts(_) | Ask::StartParts(_)) => {}
            ToSession::Ask(Ask::Pull(
                PullAsk::Form { .. }
                | PullAsk::Open(_)
                | PullAsk::Checks { .. }
                | PullAsk::Log { .. },
            )) => {}
            ToSession::Answer { .. } | ToSession::Pong => {}
        }
    }
    for kind in &to_ui {
        match kind {
            ToUi::Hello(_) => {}
            ToUi::Attached(_) | ToUi::Events { .. } | ToUi::Returned(_) | ToUi::Refused(_) => {}
            ToUi::Approval(_) | ToUi::Servers(_) | ToUi::Ping => {}
            ToUi::Browser(_) | ToUi::Picture(_) => {}
            ToUi::Copied(_) | ToUi::Taken(_) => {}
            ToUi::Found { found, .. } => match found {
                Found::Files(_) | Found::Folders(_) | Found::File(..) => {}
                Found::Changes(_) | Found::Environment(_) | Found::Git(_) | Found::Mcp(_) => {}
                Found::Instructions(_) | Found::Commands(_) => {}
                Found::Review(_) | Found::Branch(_) | Found::Memory(_) => {}
                Found::Points(..) | Found::WaysBack(_) | Found::TakeBack(_) => {}
                Found::Terminal(_) => {}
                Found::Offered(..)
                | Found::Withdrawn(..)
                | Found::Asides(_)
                | Found::Plugins(_) => {}
                Found::PluginFolder(_) | Found::PluginFile(..) => {}
                Found::Parts(_) | Found::PartsStarted(_) => {}
                Found::Pull(
                    PullFound::Form(_)
                    | PullFound::Open(_)
                    | PullFound::Checks(_)
                    | PullFound::Log(_),
                ) => {}
            },
        }
    }
    assert_eq!(PROTOCOL, VERSION, "commit the messages of the new version");
    // While no release carries the version, whatever branch it is on, what is printed here goes
    // into its files: a UI and its session always come from the same build.
    let now = lines(&to_session).unwrap();
    assert!(now == TO_SESSION, "raise PROTOCOL\n{now}");
    let now = lines(&to_ui).unwrap();
    assert!(now == TO_UI, "raise PROTOCOL\n{now}");
    assert_eq!(read::<ToSession>(TO_SESSION).unwrap(), to_session);
    assert_eq!(read::<ToUi>(TO_UI).unwrap(), to_ui);

    // Every state of an item is in the example.
    let items = session();
    let seen = |wanted: fn(&Item) -> bool| items.transcript().iter().any(|(_, item)| wanted(item));
    assert!(seen(|item| matches!(item, Item::User(_))));
    assert!(seen(|item| matches!(item, Item::Answer(..))));
    assert!(seen(|item| matches!(item, Item::Thinking(..))));
    assert!(seen(|item| matches!(item, Item::Dismissed(_))));
    assert!(seen(|item| matches!(item, Item::Notice(_))));
    assert!(seen(|item| matches!(item, Item::Problem(_))));
    assert!(seen(|item| matches!(item, Item::Announcement(_))));
    assert!(seen(|item| matches!(item, Item::HarnessStderr(_))));
    assert!(seen(
        |item| matches!(item, Item::Tool(tool) if item.is_open() && tool.output.as_str().is_empty())
    ));
}

fn proposed() -> Vec<parts::Part> {
    vec![parts::Part::new("a", "b\nc"), parts::Part::new("가", "d")]
}

fn parts_look() -> parts::Look {
    parts::Look {
        commit: Text::new("0123"),
        uncommitted: Some(2),
        model: Text::new("m"),
        effort: Some(Effort::High),
        fast: vec![Text::new("m")],
        fallbacks: vec![Text::new("n")],
        advice: true,
        share: Some(1_250_000),
        missing: vec![0, 1],
    }
}

fn asked_parts() -> Ask {
    Ask::Parts(proposed())
}

fn start_parts() -> Ask {
    Ask::StartParts(Box::new(StartParts {
        parts: proposed(),
        shown: parts_look(),
    }))
}

/// What comes back to who wants to start a team.
fn team() -> Vec<ToUi> {
    let started = |made| found(start_parts(), Found::PartsStarted(Ok(Box::new(made))));
    vec![
        found(asked_parts(), Found::Parts(Ok(Box::new(parts_look())))),
        failed(asked_parts()),
        started(Made::Sessions(vec![id(), SessionId::new(2)])),
        started(Made::Changed(parts_look())),
        failed(start_parts()),
    ]
}

fn pulls() -> [Ask; 4] {
    let (repository, branch) = (Text::new("github.com/o/n"), Text::new("fix"));
    let of = || (repository.clone(), branch.clone());
    let (form, checks, log) = (of(), of(), of());
    [
        PullAsk::Form {
            repository: form.0,
            branch: form.1,
        },
        PullAsk::Open(Box::new(Wanted {
            form: "f".to_owned(),
            base: "main".to_owned(),
            title: "가".to_owned(),
            body: "a\nb".to_owned(),
            draft: true,
        })),
        PullAsk::Checks {
            repository: checks.0,
            branch: checks.1,
            pressed: true,
        },
        PullAsk::Log {
            repository: log.0,
            branch: log.1,
            job: 9,
        },
    ]
    .map(Ask::Pull)
}

/// Every answer to each of them, and what it is when the session cannot give one.
fn pulls_found() -> Vec<ToUi> {
    let text = Text::new;
    let trouble = || Trouble {
        why: text("no"),
        token_page: Some("https://github.com/t".to_owned()),
        pull_page: Some("https://github.com/o/n/pull/new/fix".to_owned()),
        until: Some(7),
    };
    let pull = || Pull {
        number: 7,
        title: text("가"),
        base: text("main"),
        draft: false,
        page: "https://github.com/o/n/pull/7".to_owned(),
    };
    let form = || Form {
        id: "f".to_owned(),
        repository: text("github.com/o/n"),
        branch: text("fix"),
        base: text("main"),
        public: true,
        commit: text("1c"),
        pushed: Some(text("0c")),
        open: Some(pull()),
    };
    let run = |mark, failed| Workflow {
        name: text("CI (push)"),
        standing: text("실패"),
        mark,
        page: "https://github.com/o/n/actions/runs/5".to_owned(),
        failed,
    };
    let job = FailedJob {
        id: 9,
        name: text("test"),
        step: Some(text("run")),
        page: "https://github.com/o/n/actions/runs/5/job/9".to_owned(),
    };
    let checks = Checks {
        commit: text("1c"),
        pushed: None,
        open: Ok(Some(pull())),
        actions: Ok(Actions {
            line: text("1개 실패"),
            runs: vec![
                run(Colour::Bad, Ok(vec![job])),
                run(Colour::Good, Ok(vec![])),
                run(Colour::Other, Err(trouble())),
            ],
            left_out: Some(text("more")),
        }),
        statuses: Ok(Statuses {
            line: text("1개 통과"),
            all: vec![Status {
                name: text("deploy"),
                standing: text("통과"),
                mark: Colour::Good,
                about: text("done"),
                link: Some("https://ci.example.com/1".to_owned()),
            }],
        }),
        at: 5,
        paused: Some(7),
        goes_on: true,
    };
    let unread = Checks {
        open: Err(trouble()),
        actions: Err(trouble()),
        statuses: Err(trouble()),
        ..checks.clone()
    };
    let [for_form, for_open, for_checks, for_log] = pulls();
    let openings = [
        Opening::NotSent(trouble()),
        Opening::Changed(Box::new(form())),
        Opening::Opened {
            pull: pull(),
            moved: true,
        },
        Opening::Refused(trouble()),
        Opening::Unknown {
            page: Some("https://github.com/o/n/pulls".to_owned()),
        },
    ];
    let mut all = vec![
        (&for_form, PullFound::Form(Ok(Box::new(form())))),
        (&for_checks, PullFound::Checks(Ok(Box::new(checks)))),
        (&for_checks, PullFound::Checks(Ok(Box::new(unread)))),
        (&for_log, PullFound::Log(Ok("log".to_owned()))),
    ];
    all.extend(openings.map(|opening| (&for_open, PullFound::Open(opening))));
    let all = all.into_iter();
    let found = all.map(|(ask, answer)| found(ask.clone(), Found::Pull(answer)));
    let mut found: Vec<ToUi> = found.collect();
    found.extend([&for_form, &for_open, &for_checks, &for_log].map(|ask| failed(ask.clone())));
    found
}

/// What the user reads before and after they press the button.
#[test]
fn cp33_sentence_about_a_pull_request_is_missing_or_false() {
    let text = Text::new;
    let form = |public, pushed| Form {
        id: String::new(),
        repository: text("github.com/o/n"),
        branch: text("fix"),
        base: text("main"),
        public,
        commit: text("1c"),
        pushed,
        open: None,
    };
    let closed = form(false, None);
    assert_eq!(
        closed.notices(),
        [
            "`github.com/o/n`에 PR이 열리고, 이 저장소를 볼 수 있는 사람이 모두 봅니다.",
            "본문의 `@이름`은 그 사람에게 알림을 보냅니다. `Closes #번호`는 병합될 때 그 이슈를 닫습니다.",
            "PR이 열리면 이 저장소의 workflow가 돌 수 있습니다.",
            "PieCrust는 커밋의 내용을 확인하지 않았습니다.",
        ]
    );
    let open = form(true, Some(text("0c"))).notices();
    assert_eq!(
        open[..2],
        [
            "`github.com/o/n`에 PR이 열리고, 누구나 봅니다.",
            "이 브랜치는 지금 GitHub에서 1c에 있고, 이 세션이 push한 것은 0c입니다.",
        ]
    );
    assert_eq!(open[2..], closed.notices()[1..]);

    let pull = Pull {
        number: 7,
        title: text("a"),
        base: text("main"),
        draft: false,
        page: String::new(),
    };
    let why = || Trouble {
        why: text("왜"),
        token_page: None,
        pull_page: None,
        until: None,
    };
    let taken = Form {
        open: Some(pull.clone()),
        ..closed.clone()
    };
    let opened = |moved| Opening::Opened {
        pull: pull.clone(),
        moved,
    };
    for (opening, has, has_not) in [
        (Opening::NotSent(why()), "보내지 않았습니다. 왜", "열었"),
        (
            Opening::Changed(closed.into()),
            "브랜치가 움직였습니다",
            "이미",
        ),
        (Opening::Changed(taken.into()), "열린 PR이 이미", "움직"),
        (opened(false), "PR을 열었습니다: #7.", "다른 커밋"),
        (opened(true), "본 것과 다른 커밋", "않았"),
        (Opening::Refused(why()), "열리지 않았습니다. 왜", "모릅"),
        (
            Opening::Unknown { page: None },
            "열렸는지 모릅니다",
            "열었습니다",
        ),
    ] {
        let words = opening.words();
        assert!(words.contains(has) && !words.contains(has_not), "{words}");
    }
}

fn plugins() -> Plugins {
    let when = [
        When::SessionStart,
        When::UserPromptSubmit,
        When::PreToolUse,
        When::PostToolUse,
        When::Stop,
    ];
    let hook = |(when, number)| Hook {
        number: Some(number),
        when,
        matcher: (when == When::PreToolUse).then(|| Text::new("Edit|Write")),
        command: Text::new("fmt 가"),
        seconds: 60,
        blocks_on_failure: when == When::PreToolUse,
    };
    let plugin = |whose, turned| Plugin {
        turned,
        hooks: when.into_iter().zip(0..).map(hook).collect(),
        unused: vec![Text::new("\"SessionEnd\"")],
        ..Plugin::new(whose)
    };
    Plugins {
        file: Text::new("~/hooks.json"),
        each: vec![
            plugin(Whose::Mine, Turned::On),
            installed(),
            plugin(Whose::Plugin(Text::new("q")), Turned::Next),
            plugin(Whose::Plugin(Text::new("r")), Turned::Leaving),
            plugin(Whose::Plugin(Text::new("s")), Turned::Renewed),
        ],
        of_the_folder: vec![Text::new(".codex/hooks.json")],
    }
}

fn texts(all: &[&str]) -> Vec<Text> {
    all.iter().map(|text| Text::new(text)).collect()
}

/// A plugin with all that one can bring.
fn installed() -> Plugin {
    Plugin {
        version: Some(Text::new("1.0")),
        from: Some(Text::new("/home/me/fmt")),
        hooks: vec![Hook {
            number: None,
            when: When::Stop,
            matcher: None,
            command: Text::new("fmt 가"),
            seconds: 60,
            blocks_on_failure: false,
        }],
        servers: vec![Brought {
            name: Text::new("docs"),
            command: Text::new("\"node\" \"가\""),
        }],
        skills: texts(&["s"]),
        commands: texts(&["c"]),
        ..Plugin::new(Whose::Plugin(Text::new("p")))
    }
}

fn candidate() -> Candidate {
    let words = |path, text| Words {
        path: Text::new(path),
        text,
    };
    let file = |changed: Option<&str>| Brings {
        path: Text::new("bin/가"),
        runs: changed.is_none(),
        size: 3,
        changed: changed.map(Text::new),
    };
    Candidate {
        plugin: installed(),
        hash: Text::new("00ff"),
        words: vec![
            words("skills/s/SKILL.md", Shown::Whole(Text::new("가\n"))),
            words("commands/c.md", Shown::Changed(Text::new("-가\n+나"))),
        ],
        files: vec![file(None), file(Some("+가"))],
        update: Some(Update {
            gone: texts(&["파일 \"가\""]),
            same: 2,
        }),
    }
}

/// What asks for a folder and a file of a plugin, and the answers.
fn looked_at() -> Vec<ToUi> {
    let folder = Ask::PluginFolder("~/가".into());
    let file = Ask::PluginFile {
        hash: Text::new("00ff"),
        path: Text::new("bin/가"),
    };
    let text = Ok(Text::new("가"));
    vec![
        found(
            folder.clone(),
            Found::PluginFolder(Ok(Box::new(candidate()))),
        ),
        failed(folder),
        found(file.clone(), Found::PluginFile(Text::new("bin/가"), text)),
        failed(file),
    ]
}

/// Written out here and not kept in a file with a version, because no version may change them.
#[test]
fn cp11_hello_or_end_changes_with_the_version() {
    let hello_to_session = ToSession::Hello {
        hello: hello(),
        token: token(),
    };
    let first = format!(
        r#"{{"Hello":{{"hello":{{"protocol":7,"build":"00000000deadbeef"}},"token":"{}"}}}}"#,
        "ab".repeat(32)
    );
    assert_eq!(serde_json::to_string(&hello_to_session).unwrap(), first);
    assert_eq!(read::<ToSession>(&first).unwrap(), [hello_to_session]);
    assert_eq!(serde_json::to_string(&ToSession::End).unwrap(), r#""End""#);
    assert_eq!(read::<ToSession>(r#""End""#).unwrap(), [ToSession::End]);
    let answer = r#"{"Hello":{"protocol":7,"build":"00000000deadbeef"}}"#;
    let hello_to_ui = ToUi::Hello(hello());
    assert_eq!(serde_json::to_string(&hello_to_ui).unwrap(), answer);
    assert_eq!(read::<ToUi>(answer).unwrap(), [hello_to_ui]);

    // The frame around them: four bytes of length, the top bit for "more follows".
    let end = encode(&ToSession::End).unwrap();
    assert_eq!(end, *b"\x00\x00\x00\x05\"End\"");
}

#[test]
fn cp11_message_beyond_its_limit_is_kept_in_memory() {
    let refused = |limit: usize, bytes: &[u8]| {
        let mut incoming = Incoming::<ToSession>::new(limit);
        incoming.next(&mut { bytes })
    };
    let framed = |length: u32, bytes: &[u8]| [&length.to_be_bytes(), bytes].concat();
    let json = br#"{"Submit":"0123456789"}"#;
    let length = u32::try_from(json.len()).unwrap();
    let submit = ToSession::Submit("0123456789".into());
    // The twin: exactly as long as it may be.
    assert_eq!(
        refused(json.len(), &framed(length, json)),
        Ok(Some(submit.clone()))
    );
    // Refused by the length alone, before a byte of it has come.
    let too_long = Err(Broken::Length);
    assert_eq!(refused(json.len() - 1, &framed(length, b"")), too_long);
    let frame = u32::try_from(MAX_FRAME).unwrap();
    assert_eq!(refused(usize::MAX, &framed(frame + 1, b"")), too_long);
    assert_eq!(refused(usize::MAX, &framed(frame, b"")), Ok(None));
    // Frames that say "more" add up. Empty ones would come without end.
    let more = 1 << 31;
    let two = [
        framed(more | 12, &json[..12]),
        framed(length - 12, &json[12..]),
    ]
    .concat();
    assert_eq!(refused(json.len(), &two), Ok(Some(submit)));
    assert_eq!(refused(json.len() - 1, &two), too_long);
    assert_eq!(refused(usize::MAX, &framed(0, b"")), too_long);
    assert_eq!(refused(usize::MAX, &framed(more, b"")), too_long);

    // The longest prompt fits.
    let prompt = ToSession::Submit("\u{1}".repeat(piecrust_protocol::MAX_PROMPT));
    let sent = encode(&prompt).unwrap();
    let mut incoming = Incoming::<ToSession>::new(MAX_TO_SESSION);
    assert_eq!(incoming.next(&mut &*sent), Ok(Some(prompt)));
    // A transcript holds 16 MiB, and a quote is what JSON makes longest of all it can hold.
    let largest = after(&[Event::Notice("\"".repeat(1 << 20))]);
    let sent = encode(&attached(&largest, 1)).unwrap();
    assert!(sent.len() > 2 << 20, "{}", sent.len());
    assert!(16 * sent.len() < MAX_TO_UI, "{}", sent.len());
}

#[test]
fn cp11_message_that_is_not_understood_is_guessed_at() {
    for json in [
        "",
        "null",
        "\"Quit\"",
        "\"End\" \"End\"",
        r#"{"End":null,"Abort":1}"#,
        r#"{"Submit":1}"#,
        "\"Abort\"",
        r#"{"Abort":-1}"#,
        r#"{"Submit":"a","Submit":"b"}"#,
        r#"{"Answer":{"id":{"process":1,"number":2},"unknown":0}}"#,
        r#"{"Answer":{"id":{"process":1,"number":2},"unknown":0,"answer":"Yes"}}"#,
        r#"{"Answer":{"id":{"process":1,"number":2},"unknown":-1,"answer":"Approve"}}"#,
        r#"{"Answer":{"id":{"process":1,"number":2},"unknown":0,"answer":"Approve","more":1}}"#,
        r#"{"Hello":{"hello":{"protocol":1,"build":""}}}"#,
        r#"{"Hello":{"hello":{"protocol":1,"build":""},"token":"","more":1}}"#,
        r#"{"Hello":{"hello":{"protocol":-1,"build":""},"token":""}}"#,
        "\"\u{fffd}",
    ] {
        let length = u32::try_from(json.len()).unwrap().to_be_bytes();
        let sent = [&length, json.as_bytes()].concat();
        let read = Incoming::<ToSession>::new(1 << 10).next(&mut &*sent);
        assert!(read.is_err(), "{json}: {read:?}");
    }
}

#[test]
fn cp11_session_id_or_token_names_something_else() {
    for bad in [
        "",
        "0123456789abcde",
        "0123456789abcdef0",
        "0123456789ABCDEF",
        "../../../../etc/",
        "0123456789abcde/",
        "0123456789abcde\0",
        "0123456789abcde가",
    ] {
        assert!(bad.parse::<SessionId>().is_err(), "{bad}");
        let json = serde_json::to_string(bad).unwrap();
        assert!(serde_json::from_str::<SessionId>(&json).is_err(), "{bad}");
    }
    let places = Places::new(Path::new("/h"));
    let lock = Path::new(KEPT).join("sessions/0123456789abcdef/lock");
    assert_eq!(places.lock(&id()), lock);
    let socket = "/h/.piecrust/0123456789abcdef.sock";
    assert_eq!(places.socket(&id()), Path::new(socket));
    let token = "/h/.piecrust/0123456789abcdef.token";
    assert_eq!(places.token(&id()), Path::new(token));

    // A file that is not written to its end is no token, and nothing prints one.
    let whole = Token::new([7; 32]);
    assert_eq!(Token::read(whole.as_str()), Some(whole.clone()));
    assert_eq!(Token::read(""), None);
    assert_eq!(Token::read(&"0".repeat(63)), None);
    assert_ne!(whole, Token::new([8; 32]));
    let empty: Token = serde_json::from_str("\"\"").unwrap();
    assert_ne!(whole, empty);
    assert_eq!(format!("{whole:?}"), "Token");
}

fn attached(session: &Session, next: usize) -> ToUi {
    ToUi::Attached(Box::new(Attached {
        id: id(),
        workspace: Text::new("/w"),
        next: next as u64,
        session: session.clone(),
    }))
}

/// Text as code in the sandbox would choose it: what the conversion for display changes, and
/// what it treats differently at the beginning and the end of a piece.
fn hostile_text() -> impl Strategy<Value = String> {
    let piece = prop_oneof![
        Just("a"),
        Just("가"),
        Just("\n"),
        Just("\r"),
        Just("␍"),
        Just("\t"),
        Just("\u{1b}[2J"),
        Just("\u{301}"),
        Just("\u{202e}"),
        Just("\u{200d}"),
        Just("👩"),
        Just("\""),
        Just("\\"),
        Just("\u{2028}"),
        Just("\u{0}"),
    ];
    vec(piece, 0..8).prop_map(|pieces| pieces.concat())
}

fn any_block() -> impl Strategy<Value = Block> {
    prop_oneof![
        hostile_text().prop_map(Block::Answer),
        hostile_text().prop_map(Block::Thinking),
        ("[x-z]", hostile_text()).prop_map(|(call, input)| Block::Tool {
            call,
            name: "t".into(),
            input
        }),
    ]
}

fn any_report() -> impl Strategy<Value = Report> {
    let text = || hostile_text().prop_map(|text| Text::new(&text));
    let model = || (text(), text()).prop_map(|(id, name)| Model { id, name });
    prop_oneof![
        Just(Report::Compacting(Compacting::Full)),
        Just(Report::Compacted(Compacted::Stopped)),
        vec(model(), 0..3).prop_map(Report::Models),
        ("[x-z]", proptest::option::of(hostile_text()))
            .prop_map(|(key, text)| Report::Note { key, text }),
    ]
}

/// Any event in any order, as code inside the sandbox can forge them.
fn any_event() -> impl Strategy<Value = Event> {
    let call = || "[x-z]";
    let block = 0..3_u32;
    prop_oneof![
        Just(Event::Submit("p".into())),
        Just(Event::Abort),
        Just(Event::Steer("s".into())),
        Just(Event::Unqueue),
        (0..3_u32, 0..3_u32).prop_map(|(steering, follow_up)| Event::QueueHeld {
            steering,
            follow_up
        }),
        Just(Event::AbortConfirmed),
        Just(Event::RunStarted),
        Just(Event::RunSettled),
        Just(Event::MessageStarted),
        (0..4_u64, any::<bool>()).prop_map(|(number, queued)| {
            let answer = if queued {
                PromptAnswer::Queued
            } else {
                PromptAnswer::Started
            };
            Event::PromptAnswered(number, answer)
        }),
        hostile_text().prop_map(Event::Notice),
        Just(Event::Ordered(Order::Compact)),
        any::<bool>().prop_map(|plans| Event::Ordered(Order::Plan(plans))),
        any_report().prop_map(Event::Reported),
        Just(Event::Costs(cost())),
        Just(Event::Costs(Cost::default())),
        (hostile_text(), 0..3_u32)
            .prop_map(|(text, runs)| Event::Ordered(Order::Goal { text, runs })),
        Just(Event::GoalNext),
        proptest::option::of(hostile_text()).prop_map(Event::Searches),
        proptest::option::of(hostile_text()).prop_map(Event::Images),
        (block.clone(), any_block())
            .prop_map(|(block, content)| Event::BlockStarted { block, content }),
        (block.clone(), hostile_text()).prop_map(|(block, text)| Event::BlockGrew { block, text }),
        (block, any_block()).prop_map(|(block, content)| Event::BlockFinished { block, content }),
        vec(any_block(), 0..3).prop_map(|blocks| Event::MessageFinished {
            blocks,
            end: MessageEnd::Cut
        }),
        (call(), hostile_text()).prop_map(|(call, input)| Event::ToolStarted {
            call,
            name: "t".into(),
            input
        }),
        (call(), hostile_text()).prop_map(|(call, output)| Event::ToolOutput { call, output }),
        (call(), any::<bool>()).prop_map(|(call, failed)| Event::ToolFinished {
            call,
            output: "done".into(),
            failed
        }),
    ]
}

proptest! {
    #![proptest_config(Config { failure_persistence: None, ..Config::default() })]

    /// One UI is there from the beginning. The other attaches after any number of events, and
    /// the bytes for it arrive in any pieces.
    #[test]
    fn cp11_ui_that_attaches_late_holds_another_state(
        events in vec(any_event(), 0..60),
        at in any::<proptest::sample::Index>(),
        batch in 1..5_usize,
        cuts in vec(1..200_usize, 1..20),
    ) {
        let at = at.index(events.len() + 1);
        let (before, rest) = events.split_at(at);
        let mut stayed = after(before);

        let mut sent = encode(&attached(&stayed, at)).unwrap();
        for (number, events) in rest.chunks(batch).enumerate() {
            let first = (at + number * batch) as u64;
            sent.extend(encode(&ToUi::Events { first, events: events.to_vec() }).unwrap());
        }

        let mut incoming = Incoming::<ToUi>::new(MAX_TO_UI);
        let (mut copy, mut next) = (Session::default(), None);
        let mut cuts = cuts.iter().cycle();
        let mut left = &*sent;
        while !left.is_empty() {
            let (mut read, rest) = left.split_at((*cuts.next().unwrap()).min(left.len()));
            left = rest;
            while let Some(message) = incoming.next(&mut read).unwrap() {
                match message {
                    ToUi::Attached(attached) => {
                        (copy, next) = (attached.session, Some(attached.next));
                    }
                    ToUi::Events { first, events } => {
                        prop_assert_eq!(Some(first), next);
                        next = next.map(|next| next + events.len() as u64);
                        for event in events {
                            step(&mut copy, event);
                        }
                    }
                    other => prop_assert!(false, "{:?}", other),
                }
            }
        }
        for event in rest {
            step(&mut stayed, event.clone());
        }
        prop_assert_eq!(next, Some(events.len() as u64));
        prop_assert_eq!(copy.turn() == Turn::Ended, false);
        prop_assert_eq!(copy, stayed);
    }

    #[test]
    fn cp11_forged_bytes_stop_the_reader(bytes in vec(any::<u8>(), 0..64)) {
        let mut incoming = Incoming::<ToSession>::new(1 << 10);
        let mut read = &*bytes;
        // It ends: every message uses up bytes.
        while let Ok(Some(_)) = incoming.next(&mut read) {}
    }
}

#[test]
fn cp07_policy_of_one_workspace_lies_where_another_looks() {
    let places = Places::new(Path::new("/h"));
    let policies = &*Path::new(KEPT).join("workspaces");
    // Each could be taken for its neighbour, or lies in it.
    let workspaces = [
        "/w",
        "/w/sub",
        "/w/sub/policy.toml",
        "/w%2Fsub",
        "/w:sub",
        "/w%3Asub",
        r"/w\sub",
        "/w/..",
        "/",
    ];
    let policies_of = workspaces.map(|workspace| places.policy(Path::new(workspace)));
    for (at, policy) in policies_of.iter().enumerate() {
        assert_eq!(policy.parent(), Some(policies), "{policy:?}");
        assert!(!policies_of[..at].contains(policy), "{policy:?} twice");
    }
    assert_eq!(policies_of[1], policies.join("%2Fw%2Fsub"));
}

/// What a user pastes into a shell.
#[test]
fn cp04_command_for_a_kept_commit_is_another_one() {
    let kept = |stash| Kept {
        id: Text::new("0c"),
        ours: false,
        stash,
        warning: None,
        wrote: Wrote::default(),
    };
    assert_eq!(kept(false).look(), "git diff --merge-base HEAD 0c");
    assert_eq!(kept(false).take(), "git merge --no-overwrite-ignore 0c");
    assert_eq!(kept(true).look(), "git stash show -p -u 0c");
    assert_eq!(kept(true).take(), "git stash apply 0c");
}

#[test]
fn cp12_git_panel_tells_another_time_or_place_than_there_is() {
    let wrote = Wrote {
        time: 1_000_000,
        ..Wrote::default()
    };
    for (later, expected) in [
        (0, "방금"),
        (59, "방금"),
        (60, "1분 전"),
        (3599, "59분 전"),
        (3600, "1시간 전"),
        (86_399, "23시간 전"),
        (86_400, "1일 전"),
    ] {
        assert_eq!(wrote.age(1_000_000 + later), expected, "{later}");
    }
    // Whoever made the commit chose its time.
    assert_eq!(wrote.age(0), "방금");
    let mut git = git();
    let upstream = |apart| {
        Some(Upstream {
            name: Text::new("origin/main"),
            apart,
        })
    };
    let head = Some(Text::new("0123456789abcdef"));
    for (branch, head, upstream, expected) in [
        (
            true,
            None,
            None,
            "main · 아직 커밋이 없습니다/따라가는 원격 브랜치가 없습니다",
        ),
        (
            false,
            head.clone(),
            None,
            "브랜치 없이 0123456789에 있습니다 (detached HEAD)",
        ),
        (true, head.clone(), upstream(None), "이제 없습니다"),
        (true, head.clone(), upstream(Some((0, 0))), "같습니다"),
        (true, head.clone(), upstream(Some((1, 0))), "1개 앞섬"),
        (true, head.clone(), upstream(Some((0, 2))), "2개 뒤처짐"),
        (
            true,
            head.clone(),
            upstream(Some((1, 2))),
            "1개 앞섬, 2개 뒤처짐",
        ),
    ] {
        git.branch = branch.then(|| Text::new("main"));
        (git.head, git.upstream) = (head, upstream);
        let expected = match git.upstream {
            Some(_) => format!("main · 0123456789/origin/main: {expected} (마지막 fetch 기준)"),
            None => expected.to_owned(),
        };
        assert_eq!(git.standing().join("/"), expected);
    }
    let mut wrote = git.commits.remove(0).wrote;
    assert_eq!(wrote.changed(), "a b 외 2개");
    wrote.files.push(Text::new("c"));
    wrote.more_files = 0;
    assert_eq!(wrote.changed(), "a b, c");
    assert_eq!(Wrote::default().changed(), "바뀐 파일 없음");
    assert!(git.rest().is_some_and(|rest| rest.starts_with("1개 더")));
    git.more_kept = 0;
    assert_eq!(git.rest(), None);
    let push = git.pushes[1].to_string();
    assert_eq!(push, "완료 · 0b · github.com/owner/name · main");
    let mut kept = git.kept.remove(0);
    assert_eq!(kept.to_string(), "0c · 이전 세션 · stash");
    (kept.ours, kept.stash) = (true, false);
    assert_eq!(kept.to_string(), "0c · 이 세션");
    // No two of them read alike.
    let mut words: Vec<String> = Vec::new();
    let git = self::git();
    assert!(
        git.commits
            .iter()
            .all(|one| one.to_string().ends_with(" · push됨") == one.pushed)
    );
    words.extend(git.commits.iter().map(|commit| commit.place.to_string()));
    words.extend(git.pushes.iter().map(|push| push.ended.to_string()));
    words.sort();
    words.dedup();
    assert_eq!(words.len(), 4 + 5, "{words:?}");
}
