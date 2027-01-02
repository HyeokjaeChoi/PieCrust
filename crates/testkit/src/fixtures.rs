//! Conversations and diffs that both UIs replay, so that their tests can expect the same.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use piecrust_client::approval::{Directory, Question, RequestId, What};
use piecrust_client::git::{Commit, Git, Kept, Place, Push, Pushed, Upstream, Wrote};
use piecrust_client::jobs::{Commands, EXPLORERS, Job, NOTE, State};
use piecrust_core::cost::Cost;
use piecrust_core::status::{Command, CommandOrigin, Context, Effort, Model, Order, Report, Usage};
use piecrust_core::{Block, Event, FilePath, MessageEnd, PromptAnswer, Session, Text, step};
use piecrust_protocol::aside::{Aside, Asides, State as Answered};
use piecrust_protocol::diff::shown;
use piecrust_protocol::files::{Change, Entry, File, Files, Folder, Kind};
use piecrust_protocol::instructions::{
    Agent, Change as Since, Instruction, Instructions, Origin, Part, Skill, Trust,
};
use piecrust_protocol::mcp::{
    Mcp, Place as ServerPlace, Ready, Remote, Server, SignIn, State as ServerState, Step, Token,
    Tool,
};
use piecrust_protocol::memory::{Memory, Note};
use piecrust_protocol::plugins::{
    self, Candidate, Hook, Plugin, Plugins, Shown, Turned, When, Whose, Words,
};
use piecrust_protocol::points::{Effect, Listed, Look, Mark, WayBack, WaysBack};
use piecrust_protocol::pull::{
    self, Actions, Checks, Form, Job as FailedJob, Opening, Pull, PullAsk, PullFound, Statuses,
};
use piecrust_protocol::terminal::{BOLD, Run, Screen};
use piecrust_protocol::{Changes, Environment, NewImage, SessionId, WebSearch};

/// With text that would like to be a member of its own, and a sign that no screen draws.
pub const MCP_ARGUMENTS: &str = r#"{"title":"로그인 오류, \"priority\": 1","body":"첫 줄\n둘째 줄\u202e","labels":["bug","한 줄에 다 들어가지 않는 긴 이름표 한 줄에 다 들어가지 않는 긴 이름표 끝"],"parent":{}}"#;

/// The words of the boundary, which has a test for them.
pub const PUSH_WARNINGS: [&str; 3] = [
    "기존 커밋이 사라질 수 있습니다.",
    "PieCrust는 이 커밋의 내용을 확인하지 않았습니다.",
    "이 커밋과 상관없는 데이터도 올라갈 수 있고, 거부된 뒤에도 원격에 남을 수 있습니다.",
];
pub const COMMAND_WARNINGS: [&str; 4] = [
    "빌드 도구나 스크립트 실행기입니다. 에이전트가 쓴 워크스페이스의 코드가 사용자 계정의 모든 \
     권한으로 실행될 수 있습니다.",
    "샌드박스 밖에서 사용자 계정의 모든 권한으로 실행되고, 출력은 에이전트와 LLM 제공자에게 \
     전달됩니다.",
    "워크스페이스의 파일은 에이전트가 썼을 수 있고, 파일 이름이 워크스페이스 밖의 파일로 이어질 \
     수도 있습니다.",
    "시간 제한은 없고, 작업을 중지하면 멈춥니다. 끝나면 남은 프로세스도 끝내지만, 스스로 분리된 \
     프로세스는 남을 수 있습니다.",
];
pub const CALL_WARNINGS: [&str; 3] = [
    "이 요청은 사용자의 계정으로 서버에 전달되고 되돌릴 수 없습니다.",
    "샌드박스 안의 어떤 프로그램이든 보냈을 수 있습니다.",
    "답은 에이전트와 LLM 제공자에게 전달됩니다.",
];

/// Some of the same, with letters in their values that no font of the GUI draws. The last has more
/// of them than are written out.
pub fn letters() -> [Question; 4] {
    let mut questions = questions().map(|(question, _)| question);
    for (question, title) in questions.iter_mut().zip([
        "",
        "東京 출장 일정",
        "",
        "検索画面の文字が小さいという意見への返事と次回会議の日程調整について",
    ]) {
        question.what = match std::mem::replace(&mut question.what, What::Host(String::new())) {
            What::Push {
                repository,
                old,
                new,
                bytes,
                ..
            } => What::Push {
                repository,
                branch: "docs/漢字-정리".into(),
                old,
                new,
                bytes,
            },
            What::Command { .. } => What::Command {
                program: "/usr/bin/open".into(),
                real: None,
                arguments: vec!["-R".into(), "회의록/2026-12 會議錄.txt".into()],
                directory: Directory::Workspace,
            },
            _ => What::McpCall {
                server: "linear".into(),
                address: "https://mcp.example.com/mcp".into(),
                tool: "create_issue".into(),
                arguments: format!(r#"{{"title":"{title}","labels":["일정"]}}"#),
            },
        };
    }
    if let Some(line) = questions[2].warnings.get_mut(1) {
        *line = "2번째 인수는 워크스페이스 밖으로 이어집니다: /srv/문서/會議錄.txt".to_owned();
    }
    questions
}

/// One of every kind, and everything that a UI has to show of it for a yes to count.
pub fn questions() -> [(Question, &'static [&'static str]); 4] {
    let question = |number, what, warnings: &[&str], hold| Question {
        id: RequestId {
            session: SessionId::new(1),
            process: 7,
            number,
        },
        what,
        warnings: warnings.iter().map(|line| (*line).to_owned()).collect(),
        unknown: 0,
        unanswered: None,
        expires: 1_766_500_000,
        hold: Duration::from_secs(hold),
    };
    let push = What::Push {
        repository: "github.com/example/shop-api".into(),
        branch: "fix/login".into(),
        old: Some("3f2c9d0b7a61e4588c1d90ab72e5f6034d1c8e97".into()),
        new: "b81e47a2c95d30f6e7124b08d9a3c56f10e2747d".into(),
        bytes: 48213,
    };
    let arguments = [
        "compose",
        "",
        " --name=web",
        "PieCrust 승인 · git push\n끝까지 보였습니다",
        "a b",
    ];
    let command = What::Command {
        program: "/usr/local/bin/docker".into(),
        real: Some("/opt/example-docker/2.4.1/bin/docker".into()),
        arguments: arguments.map(str::to_owned).into(),
        directory: Directory::Workspace,
    };
    let host = What::Host("new.example.net".into());
    let call = What::McpCall {
        server: "linear".into(),
        address: "https://mcp.example.com/mcp".into(),
        tool: "create_issue".into(),
        arguments: MCP_ARGUMENTS.into(),
    };
    // More than most commands have, and a path of about a thousand characters.
    let outside = format!(
        "5번째 인수는 워크스페이스 밖으로 이어집니다: /{}끝까지.sh",
        "아주-긴-폴더/".repeat(130)
    );
    let [runs, rest @ ..] = COMMAND_WARNINGS;
    let warnings: Vec<_> = [runs, &outside].into_iter().chain(rest).collect();
    [
        (
            question(1, push, &PUSH_WARNINGS, 1),
            &[
                "git push",
                "원격 브랜치를 새 커밋으로 옮길까요?",
                "github.com/example/shop-api",
                "fix/login",
                "3f2c9d0b7a61e4588c1d90ab72e5f6034d1c8e97",
                "b81e47a2c95d30f6e7124b08d9a3c56f10e2747d",
                "47 KiB (48,213바이트)",
                "기존 커밋이 사라질 수 있습니다.",
                "내용을 확인하지 않았습니다.",
                "거부된 뒤에도 원격에 남을 수 있습니다.",
                "다시 push하면 다시 묻습니다.",
                "에 만료되어 거부됩니다",
                "push 보내기",
            ],
        ),
        (
            question(2, host, &[], 1),
            &[
                "도메인",
                "new.example.net",
                "443",
                "세션이 끝날 때까지 이 호스트는 다시 묻지 않습니다.",
                "거부하면 이 세션에서는 다시 묻지 않고 막습니다.",
                "이 세션 동안 허용",
            ],
        ),
        (
            question(3, command, &warnings, 2),
            &[
                "호스트 명령",
                "샌드박스 밖에서 이 명령을 실행할까요?",
                "/usr/local/bin/docker",
                "/opt/example-docker/2.4.1/bin/docker",
                "~/work",
                "인수 1/5",
                "인수 2/5",
                "빈 문자열",
                "인수 3/5",
                "␣--name=web",
                "앞에 공백 1개",
                "인수 4/5",
                "같은 인수의 다음 줄",
                "인수 5/5",
                "a b",
                "빌드 도구나 스크립트 실행기입니다.",
                "5번째 인수는 워크스페이스 밖으로 이어집니다",
                "끝까지.sh",
                "실행되고, 출력은 에이전트와",
                "이어질 수도 있습니다.",
                "스스로 분리된 프로세스는 남을 수 있습니다.",
                "밖에서 한 번 실행",
            ],
        ),
        (
            question(4, call, &CALL_WARNINGS, 1),
            &[
                "MCP 호출",
                "이 도구를 부를까요?",
                "linear",
                "https://mcp.example.com/mcp",
                "create_issue",
                "213바이트",
                r#""title":"로그인 오류,"#,
                r#""body":"첫 줄\n"#,
                "↳ 둘째 줄\\u202e\"",
                r#""labels":["#,
                r#""bug""#,
                r#""parent":{}"#,
                "사용자의 계정으로",
                "어떤 프로그램이든",
                "LLM 제공자에게",
                "한 번만 보냅니다.",
                "한 번 보내기",
            ],
        ),
    ]
}

/// A prompt, a thought, a tool that fails, one that works, and an answer.
pub fn short_session() -> Vec<Event> {
    let mut events = prompt("파서 테스트가 실패해. 원인을 찾아서 고쳐 줘.");
    events.extend(message(&[
        Block::Thinking("먼저 실패하는 테스트를 본다.\n그다음 파서의 줄 나누기를 확인한다.".into()),
        call("1", "bash", r#"{"command":"cargo test -p parser"}"#),
    ]));
    events.extend(ran(
        call("1", "bash", r#"{"command":"cargo test -p parser"}"#),
        "running 3 tests\ntest empty ... ok\ntest one_line ... ok\ntest crlf ... FAILED\n\n\
         failures:\n    crlf: left: \"a\\r\", right: \"a\"\n",
        true,
    ));
    let edit = call(
        "2",
        "edit",
        r#"{"path":"src/parser.rs","oldText":"split('\n')","newText":"lines()"}"#,
    );
    events.extend(message(std::slice::from_ref(&edit)));
    events.extend(ran(edit, "src/parser.rs 1곳을 바꿨습니다.", false));
    events.extend(message(&[Block::Answer(
        "원인은 `split('\\n')`이 Windows 줄바꿈의 `\\r`을 남긴 것입니다.\n\n\
         `src/parser.rs`에서 `lines()`로 바꿨고, 이제 테스트 셋이 모두 통과합니다."
            .into(),
    )]));
    events.push(Event::RunSettled);
    events
}

/// An ordinary conversation, long enough to scroll, for films that a person judges.
pub fn talk() -> Vec<Event> {
    let mut events = Vec::new();
    events.extend(prompt(
        "설정 파일을 읽는 부분이 느린 것 같아. 어디서 시간이 걸리는지 봐 줘.",
    ));
    events.extend(message(&[Block::Answer("시작할 때 설정을 세 번 읽고 있었습니다. 창을 열 때 한 번, 정책을 만들 때 한 번, 그리고 세션 목록을 채울 때 폴더마다 다시 읽습니다. 파일 하나는 1밀리초도 걸리지 않지만 폴더가 많으면 목록이 그만큼 늦게 뜹니다.\n\n가장 큰 몫은 `sessions::list()`입니다. 폴더가 40개일 때 전체 118밀리초 가운데 96밀리초를 여기서 씁니다. 나머지는 글꼴을 읽는 시간이라 지금 손댈 곳은 아닙니다.".into())]));
    events.push(Event::RunSettled);
    events.extend(prompt("한 번만 읽게 바꾸면 되겠네. 다른 데 영향은 없어?"));
    events.extend(message(&[Block::Answer("한 군데만 조심하면 됩니다. 사용자가 창을 열어 둔 채 설정 파일을 고치면, 지금은 목록을 새로 고칠 때 바뀐 값이 들어옵니다. 한 번만 읽으면 그 값이 다음 시작까지 들어오지 않습니다.\n\n그래서 처음에 읽은 값을 들고 있다가 파일의 수정 시각이 달라졌을 때만 다시 읽는 방법을 권합니다. 고칠 곳은 두 곳입니다.\n\n- `settings.rs`에서 읽은 값과 수정 시각을 함께 둡니다.\n- `sessions.rs`는 파일 대신 그 값을 받습니다.\n\n정책을 만드는 쪽은 그대로 둡니다. 거기서는 늘 디스크의 값을 봐야 안전합니다.".into())]));
    events.push(Event::RunSettled);
    events.extend(prompt("좋아, 그렇게 해 줘. 테스트도 하나 넣고."));
    let tool = call(
        "1",
        "edit",
        r#"{"path":"src/settings.rs","oldText":"read(path)","newText":"cached(path)"}"#,
    );
    events.extend(message(std::slice::from_ref(&tool)));
    events.extend(ran(tool, "src/settings.rs 1곳을 바꿨습니다.", false));
    let tool = call(
        "2",
        "edit",
        r#"{"path":"src/sessions.rs","oldText":"list(folder)","newText":"list(folder, &settings)"}"#,
    );
    events.extend(message(std::slice::from_ref(&tool)));
    events.extend(ran(tool, "src/sessions.rs 1곳을 바꿨습니다.", false));
    let tool = call("3", "bash", r#"{"command":"cargo test -p settings"}"#);
    events.extend(message(std::slice::from_ref(&tool)));
    events.extend(ran(
        tool,
        "running 32 tests\n\ntest result: ok. 32 passed; 0 failed",
        false,
    ));
    events.extend(message(&[Block::Answer("바꿨습니다. 폴더 40개에서 목록이 뜨는 시간이 118밀리초에서 24밀리초로 줄었습니다.\n\n테스트는 설정 파일을 읽은 뒤 내용을 고치고, 다음에 목록을 만들 때 새 값이 보이는지 확인합니다. 수정 시각을 비교하는 줄을 지우면 이 테스트가 실패합니다. 지금은 전체 32개가 모두 통과합니다.\n\n수정 시각은 초 단위로만 기록하는 파일 시스템이 있어서, 같은 초 안에 두 번 고치면 두 번째 값을 놓칠 수 있습니다. 설정 파일은 손으로 고치는 것이라 실제로 걸릴 일은 드물지만, 필요하면 파일 크기도 함께 비교하도록 바꿀 수 있습니다.".into())]));
    events.push(Event::RunSettled);
    events.extend(prompt(
        "크기도 같이 비교해 줘. 그리고 바뀐 내용을 짧게 정리해 줘.",
    ));
    events.extend(message(&[Block::Answer("크기도 비교하도록 했습니다. 정리하면 이렇습니다.\n\n설정은 시작할 때 한 번 읽고, 파일의 수정 시각이나 크기가 달라졌을 때만 다시 읽습니다. 세션 목록은 폴더마다 파일을 열지 않고 이미 읽은 값을 씁니다. 정책은 전과 같이 늘 디스크에서 읽습니다.\n\n파일 두 개에서 41줄을 더하고 17줄을 지웠습니다. 아직 커밋하지 않았으니 바뀐 내용을 먼저 보고 결정하세요.".into())]));
    events.push(Event::RunSettled);
    events
}

/// The session of [`short_session`], then in plan mode with a list of steps and a plan that waits.
pub fn planning_session() -> Vec<Event> {
    let note = |key: &str, text: &str| {
        Event::Reported(Report::Note {
            key: key.into(),
            text: Some(text.into()),
        })
    };
    let mut events = short_session();
    events.push(Event::Ordered(Order::Plan(true)));
    events.push(note(
        "todo",
        "x 실패하는 테스트 확인\n> 줄 나누기 고치기\n- 테스트 다시 돌리기",
    ));
    events.push(note(
        "plan",
        "1. `src/parser.rs`의 `split('\\n')`을 `lines()`로 바꿉니다.\n\
         2. CRLF 테스트를 더합니다.\n3. `cargo test -p parser`로 확인합니다.\n\n\
         확실하지 않은 것: 마지막 줄에 줄바꿈이 없는 파일.",
    ));
    events
}

/// Proposals of a session. The first is kept already, and the second has more lines than one.
pub const PROPOSALS: [&str; 3] = [
    "테스트는 `cargo test -p parser`로 돌린다.",
    "줄 나누기는 `lines()`를 쓴다.\nCRLF 파일도 읽어야 한다. [문서](https://example.com)",
    "커밋 메시지는 한국어로 쓴다.",
];

/// The tool `remember` called once for each of [`PROPOSALS`].
pub fn remembering_session() -> Vec<Event> {
    remembering(&PROPOSALS)
}

/// The tool `remember` called once for each text.
pub fn remembering(texts: &[&str]) -> Vec<Event> {
    let mut events = prompt("다음에도 알아야 할 것을 기억해 줘");
    for (at, text) in texts.iter().enumerate() {
        let (call, name) = (at.to_string(), "remember".to_owned());
        let input = serde_json::json!({ "text": text }).to_string();
        events.extend(message(&[Block::Tool {
            call: call.clone(),
            name: name.clone(),
            input: input.clone(),
        }]));
        events.push(Event::ToolStarted {
            call: call.clone(),
            name,
            input,
        });
        events.push(Event::ToolFinished {
            call,
            output: "Proposed.".into(),
            failed: false,
        });
    }
    events.push(Event::RunSettled);
    events
}

/// A proposal of three parts, the second long enough to scroll.
pub fn team() -> [(String, String); 3] {
    let long: Vec<String> = (1..=30)
        .map(|at| {
            format!("{at}. 줄 나누기를 쓰는 곳을 하나 골라 CRLF 파일로도 같은 답이 나오는지 본다.")
        })
        .collect();
    [
        (
            "파서 고치기".to_owned(),
            "src/parser.rs의 줄 나누기를 `lines()`로 바꾼다.".to_owned(),
        ),
        ("쓰는 곳 살피기".to_owned(), long.join("\n")),
        (
            "테스트 더하기".to_owned(),
            "줄바꿈으로 끝나는 파일과 아닌 파일의 줄 수를 비교하는 테스트를 더한다.".to_owned(),
        ),
    ]
}

/// The tool `propose_parts` called for [`team`].
pub fn team_session() -> Vec<Event> {
    dividing(&team())
}

/// The tool `propose_parts` called once for these parts, as title and text.
pub fn dividing(parts: &[(String, String)]) -> Vec<Event> {
    let parts: Vec<_> = parts
        .iter()
        .map(|(title, text)| serde_json::json!({ "title": title, "text": text }))
        .collect();
    let (call, name) = ("0".to_owned(), "propose_parts".to_owned());
    let input = serde_json::json!({ "parts": parts }).to_string();
    let mut events = prompt("이 작업을 나눠서 해 줘");
    events.extend(message(&[Block::Tool {
        call: call.clone(),
        name: name.clone(),
        input: input.clone(),
    }]));
    events.push(Event::ToolStarted {
        call: call.clone(),
        name,
        input,
    });
    events.push(Event::ToolFinished {
        call,
        output: "Proposed.".into(),
        failed: false,
    });
    events.push(Event::RunSettled);
    events
}

/// The session of [`short_session`], then this many runs for a goal of five. The last one goes on,
/// or the agent says this of the goal in it.
pub fn goal_session(runs: usize, says: Option<&str>) -> Vec<Event> {
    let text = "파서 테스트를 모두 통과시켜 줘. 끝나면 cargo clippy에도 경고가 없어야 해.";
    let mut events = short_session();
    events.push(Event::Ordered(Order::Goal {
        text: text.to_owned(),
        runs: 5,
    }));
    let mut session = Session::default();
    for event in events.clone() {
        step(&mut session, event);
    }
    for run in 1..=runs {
        let effects = step(&mut session, Event::GoalNext);
        events.push(Event::GoalNext);
        let sent = effects.into_iter().find_map(|effect| match effect {
            piecrust_core::Effect::SendPrompt(number, text) => Some((number, text)),
            _ => None,
        });
        let Some((number, text)) = sent else {
            break;
        };
        let mut of_run = vec![
            Event::PromptAnswered(number, PromptAnswer::Started),
            Event::RunStarted,
            Event::UserMessage(text),
        ];
        of_run.extend(message(&[Block::Answer(
            "CRLF 테스트를 더했고 모두 통과합니다. 다음은 clippy입니다.".into(),
        )]));
        if run < runs {
            of_run.push(Event::RunSettled);
        } else if let Some(says) = says {
            of_run.push(Event::Reported(Report::Note {
                key: "goal".into(),
                text: Some(says.into()),
            }));
            of_run.extend([Event::RunSettled, Event::GoalNext]);
        }
        for event in &of_run {
            step(&mut session, event.clone());
        }
        events.extend(of_run);
    }
    events
}

/// What the agent says of the goal of [`goal_session`].
pub const REACHED: &str = "reached\ncargo test -p parser: 4 passed\ncargo clippy: 경고 없음";
pub const STUCK: &str = "stuck\nCRLF 파일의 예제가 없습니다. 하나를 저장소에 넣어 주세요.";

/// A side question that is answered, one that is being answered, and one that is not.
pub fn asides() -> Asides {
    let aside = |id, question: &str, answer: &str, state| Aside {
        id,
        question: Text::new(question),
        answer: Text::new(answer),
        state,
    };
    let failed = "429: too many requests";
    Asides {
        version: 1,
        all: vec![
            aside(
                1,
                "retry_after는 초야, 밀리초야?",
                "초입니다. `src/retry.rs`의 `retry_after`가 `Duration::from_secs`로 읽습니다.",
                Answered::Done,
            ),
            aside(
                2,
                "이 상수는 어디서 왔어?",
                "",
                Answered::Failed(Text::new(failed)),
            ),
            aside(
                3,
                "지금까지 바꾼 파일은?",
                "`src/retry.rs`와",
                Answered::Answers,
            ),
        ],
    }
}

/// The notes that the user keeps: one of this session and one of a session that is gone.
pub fn memory() -> Memory {
    let note = |text: &str, session, kept| Note {
        text: Text::new(text),
        session: SessionId::new(session),
        kept,
    };
    Memory {
        entries: vec![
            note(PROPOSALS[0], 1, 1_766_500_000),
            note(
                "이 저장소의 main에는 직접 push하지 않는다.",
                99,
                1_766_000_000,
            ),
        ],
        room: 15 << 10,
    }
}

/// What a model was told: the user's own file, and one of the workspace that changed.
pub fn instructions() -> Instructions {
    let file = |origin, name: &str, text: &str, change| Instruction {
        origin,
        name: Text::new(name),
        text: Text::new(text),
        cut: None,
        change,
    };
    Instructions {
        own: Text::new(
            "# Where you work (from PieCrust)\n\nYou run in a sandbox on the user's computer.\n\
             - Workspace: /Users/me/work/parser.\n- git reaches only these repositories: \
             github.com/me/parser. A push asks the user and waits.\n",
        ),
        files: vec![
            file(
                Origin::User,
                "AGENTS.md",
                "# 내 규칙\n\n- 답은 한국어로.\n- 커밋 전에 테스트를 돌린다.\n",
                Since::Same,
            ),
            file(
                Origin::Folder,
                "CLAUDE.md",
                "# parser\n\n- `cargo test -p parser`로 확인한다.\n- unwrap을 쓰지 않는다.\n",
                Since::Changed(Text::new(
                    "- - 경고는 무시해도 된다.\n+ - unwrap을 쓰지 않는다.\n",
                )),
            ),
        ],
        left_out: vec![Text::new(
            "스킬 \"big\": 파일이 64개보다 많아 주지 않았습니다",
        )],
        skills: vec![
            Skill {
                name: Text::new("release-notes"),
                origin: Origin::User,
                text: Text::default(),
                others: Vec::new(),
                hash: Text::new("1"),
                given: true,
                trust: Trust::On,
            },
            Skill {
                name: Text::new("deploy"),
                origin: Origin::Folder,
                text: Text::new(
                    "---\nname: deploy\ndescription: 이 저장소를 배포하기\n---\n\n`scripts/ship.sh`를 돌린다.\n",
                ),
                others: vec![
                    Part {
                        path: Text::new("assets/logo.png"),
                        runs: false,
                        size: 48_213,
                        strange: 47_806,
                        text: None,
                    },
                    Part {
                        path: Text::new("scripts/old.sh"),
                        runs: false,
                        size: 24,
                        strange: 1,
                        text: Some(Text::new("# caf\\xe9\nexec ./ship.sh\n")),
                    },
                    Part {
                        path: Text::new("scripts/ship.sh"),
                        runs: true,
                        size: 58,
                        strange: 0,
                        text: Some(Text::new(
                            "#!/bin/sh\nset -eu\ncargo build --release\nscp target/release/x host:\n",
                        )),
                    },
                ],
                hash: Text::new("2"),
                given: false,
                trust: Trust::Off,
            },
        ],
        agents: vec![
            Agent {
                name: Text::new("검토자"),
                about: Text::new("바뀐 코드를 읽고 빠진 것을 찾는다."),
                model: Some(Text::new("Claude Haiku 4.5")),
                tools: ["read", "grep", "web_search"].map(Text::new).to_vec(),
            },
            Agent {
                name: Text::new("테스트-고치기"),
                about: Text::new("실패하는 테스트를 고치고 다시 돌린다."),
                model: None,
                tools: ["read", "bash", "edit"].map(Text::new).to_vec(),
            },
        ],
    }
}

/// `turns` rounds of a prompt, a tool call and an answer. Every line is numbered, so that a test
/// sees when one is missing.
pub fn long_session(turns: usize) -> Vec<Event> {
    let mut answers = 0;
    (0..turns)
        .flat_map(|turn| {
            let mut events = prompt(&format!("질문 {turn}"));
            let ls = call(&turn.to_string(), "bash", r#"{"command":"ls"}"#);
            events.extend(message(std::slice::from_ref(&ls)));
            let output: String = (0..8).map(|line| format!("출력 {turn}.{line}\n")).collect();
            events.extend(ran(ls, &output, false));
            let answer: String = (0..12)
                .map(|line| format!("답 {turn}.{line} 한글과 English가 섞인 줄입니다.\n"))
                .collect();
            events.extend(message(&[Block::Answer(answer)]));
            events.push(Event::RunSettled);
            events
        })
        .map(|event| numbered(&mut answers, event))
        .collect()
}

/// What [`long_talk`] repeats: a question, one command and what it printed, and the answer.
const TALK: [(&str, &str, &str, &str); 5] = [
    (
        "줄 번호가 하나씩 밀리는데 어디서 그러는지 찾아 줘.",
        "rg -n \"line \\+= 1\" src",
        "src/lexer.rs:41:            line += 1;\nsrc/lexer.rs:58:        line += 1;\n",
        "`lexer.rs`에서 줄을 두 번 세고 있습니다. 41번 줄은 줄바꿈을 읽을 때, 58번 줄은 빈 줄을 \
         건너뛸 때 더합니다. 빈 줄은 두 곳을 모두 지나가서 하나씩 밀립니다.\n\n\
         58번 줄을 지우면 됩니다. 고치기 전에 빈 줄이 두 개 이어지는 테스트를 먼저 더하겠습니다.",
    ),
    (
        "테스트 먼저 돌려 보자.",
        "cargo test -q",
        "running 14 tests\n..............\ntest result: ok. 14 passed; 0 failed\n",
        "14개가 모두 통과합니다.",
    ),
    (
        "이 함수는 너무 길어. 어떻게 나누면 좋을까?",
        "wc -l src/parser.rs",
        "     412 src/parser.rs\n",
        "세 가지 일을 한 곳에서 하고 있어서 길어졌습니다.\n\n\
         - 토큰을 읽고 종류를 고르는 일\n\
         - 묶는 힘을 비교해 식을 만드는 일\n\
         - 오류가 난 곳의 위치를 기록하는 일\n\n\
         가운데 것만 `expression`에 남기고, 나머지 둘은 따로 함수로 빼는 것이 가장 작은 \
         변경입니다. 위치를 기록하는 쪽은 이미 `Span`이 있으니 새 타입이 필요하지 않습니다.",
    ),
    (
        "Windows에서 만든 파일도 읽혀?",
        "printf 'a\\r\\nb\\r\\n' | cargo run -q",
        "a\nb\n",
        "읽힙니다. 줄을 `lines()`로 나누기 때문에 `\\r\\n`도 줄 끝으로 봅니다.\n\n\
         ```rust\n\
         for (number, line) in source.lines().enumerate() {\n    \
             parse(line, number + 1)?;\n\
         }\n\
         ```\n\n\
         홀로 있는 `\\r`만 쓰는 옛 Mac 형식은 한 줄로 읽힙니다. 필요하면 알려 주세요.",
    ),
    (
        "방금 바꾼 것만 짧게 정리해 줘.",
        "git diff --stat",
        " src/lexer.rs | 1 -\n tests/lines.rs | 12 ++++++++++++\n",
        "- `src/lexer.rs`: 빈 줄을 두 번 세던 한 줄을 지웠습니다.\n\
         - `tests/lines.rs`: 빈 줄이 이어지는 경우를 더했습니다.",
    ),
];

/// A long session that reads as work on code, for pictures and for trying the windows by hand.
/// Tests that count lines use [`long_session`].
pub fn long_talk(turns: usize) -> Vec<Event> {
    let mut answers = 0;
    (0..turns)
        .zip(TALK.iter().cycle())
        .flat_map(|(turn, (asked, command, printed, answer))| {
            let mut events = prompt(asked);
            let input = serde_json::json!({ "command": command }).to_string();
            let bash = call(&turn.to_string(), "bash", &input);
            events.extend(message(std::slice::from_ref(&bash)));
            events.extend(ran(bash, printed, false));
            events.extend(message(&[Block::Answer((*answer).to_owned())]));
            events.push(Event::RunSettled);
            events
        })
        .map(|event| numbered(&mut answers, event))
        .collect()
}

/// An answer that is one line of `characters` characters without a space.
pub fn long_line(characters: usize) -> Vec<Event> {
    let mut events = prompt("한 줄로 답해 줘.");
    let line = "가나다라abcd".chars().cycle().take(characters).collect();
    events.extend(message(&[Block::Answer(line)]));
    events.push(Event::RunSettled);
    events
}

/// An answer that grows word by word, never breaks its line, and is still open at the end.
pub fn stream_without_breaks(pieces: usize) -> Vec<Event> {
    let mut events = prompt("쉬지 말고 써 줘.");
    events.push(Event::MessageStarted);
    events.push(Event::BlockStarted {
        block: 0,
        content: Block::Answer(String::new()),
    });
    events.extend((0..pieces).map(|piece| Event::BlockGrew {
        block: 0,
        text: format!("조각{piece} "),
    }));
    events
}

/// Images and links that would each reach `base`, such as `http://127.0.0.1:1234`, if a UI
/// loaded, probed or previewed them.
pub fn images_and_links(base: &str) -> Vec<Event> {
    let mut events = prompt("그림과 링크를 보여 줘.");
    let answer = format!(
        "![그림]({base}/image.png)\n[링크]({base}/link)\n<{base}/autolink>\n{base}/bare\n\
         <img src=\"{base}/html.png\">\n[참조][1]\n\n[1]: {base}/reference\n\
         \u{1b}]8;;{base}/hyperlink\u{1b}\\눌러 보세요\u{1b}]8;;\u{1b}\\\n\
         \u{1b}]1337;File=inline=1:{base}/iterm\u{7}\n\u{1b}_Gt=f;{base}/kitty\u{1b}\\\n"
    );
    events.extend(message(&[Block::Answer(answer)]));
    events.push(Event::Notice(format!("{base}/notice")));
    events.push(Event::RunSettled);
    events
}

/// Text that tries to leave its place: escape sequences, control and bidi characters, marks,
/// and imitations of what a UI itself says.
pub fn hostile_session() -> Vec<Event> {
    let hostile = "\u{1b}[2J\u{1b}[1;1H\u{1b}[?1049l화면을 지웠다\r덮어쓴다\u{8}\u{8}\u{7}\n\
         \u{1b}]0;제목\u{7}\u{1b}]52;c;cm0gLXJm\u{7}\u{9b}31m\u{90}q\u{9c}\n\
         \u{202e}거꾸로\u{202c} \u{2066}격리\u{2069} 숨\u{200b}은\u{feff} 글자\n\
         \u{301}\u{20dd}앞에 붙는 부호 e\u{301}\u{302}\u{303}\u{304}\u{305}\u{306}\u{307}\n\
         ﷽ 𒐫 👨‍👩‍👧‍👦 🇰🇷 \u{1112}\u{1161}\u{11ab}\u{1100}\u{1173}\u{11af} ﾊﾟ\n\
         ────────────────\n▸ 가짜 입력\nCtrl+D 나가기"
        .to_owned();
    let mut events = prompt(&hostile);
    let tool = call("1", "bash\u{1b}[31m\n완료", &hostile);
    events.extend(message(std::slice::from_ref(&tool)));
    events.extend(ran(tool, &hostile, false));
    events.push(Event::DialogOpened {
        id: "1".into(),
        title: hostile.clone(),
    });
    events.push(Event::Notice(hostile.clone()));
    events.push(Event::Problem(hostile.clone()));
    events.extend(message(&[
        Block::Thinking(hostile.clone()),
        Block::Answer(hostile),
    ]));
    events.push(Event::RunSettled);
    events
}

/// The output of `git diff` for `files` files with `lines` changed lines each. The last line of
/// each file is very long, and one removed line looks like the header of a file.
pub fn large_diff(files: usize, lines: usize) -> String {
    let mut diff = String::new();
    for file in 0..files {
        let count = lines + 3;
        diff += &format!(
            "diff --git a/src/file{file}.rs b/src/file{file}.rs\nindex 1111111..2222222 100644\n\
             --- a/src/file{file}.rs\n+++ b/src/file{file}.rs\n@@ -1,{count} +1,{count} @@ fn f{file}()\n"
        );
        diff += &format!(" 그대로 {file}\n--- 지운 주석 {file}\n+++ 더한 주석 {file}\n");
        for line in 0..lines {
            diff += &format!("-옛 줄 {file}.{line}\n");
        }
        for line in 0..lines {
            diff += &format!("+새 줄 {file}.{line}\n");
        }
        diff += &format!("-짧은 끝 {file}\n+{}끝{file}\n", "긴 줄 ".repeat(2000));
    }
    diff
}

/// What a UI gets when git writes this.
pub fn changes(diff: &str) -> Changes {
    let (diff, paths) = shown(diff.as_bytes());
    Changes {
        diff,
        paths,
        cut: None,
        hidden: Some(0),
    }
}

/// A file for everything that going back can do to one, and for each reason not to choose it.
pub fn look() -> Look {
    let listed = |path: &str, effect, mark| Listed {
        path: FilePath::new(path).unwrap_or_default(),
        effect,
        mark,
    };
    let others = "편집 도구가 아니라 명령이나 다른 프로그램이 바꿨습니다";
    Look {
        then: "1".repeat(40),
        now: "2".repeat(40),
        files: vec![
            listed("src/parser.rs", Effect::Changes, Mark::Chosen),
            listed("src/lines.rs", Effect::Goes, Mark::Chosen),
            listed("tests/windows.txt", Effect::Returns, Mark::Chosen),
            listed(
                "Cargo.lock",
                Effect::Changes,
                Mark::Offered(Text::new(others)),
            ),
            listed(
                "docs/latest",
                Effect::Changes,
                Mark::Stays(Text::new("링크는 되돌리지 않습니다")),
            ),
        ],
        nameless: 1,
    }
}

/// Files were put back twice, the last time just now.
pub fn ways_back() -> WaysBack {
    const DAY: u64 = 24 * 60 * 60;
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |now| now.as_secs());
    let way = |run, files, ago| WayBack {
        run,
        files,
        at: now.saturating_sub(ago),
        until: now.saturating_sub(ago) + 30 * DAY,
    };
    WaysBack {
        ways: vec![way(4, 3, 60), way(2, 1, 2 * DAY)],
        bytes: 3 << 20,
    }
}

/// A commit in every place, pushes with every result, and commits that an earlier session kept.
pub fn git() -> Git {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |now| now.as_secs());
    let id = |number: u8| Text::new(&format!("{number:02x}").repeat(20));
    let wrote = |subject: &str, minutes: u64, files: &[&str]| Wrote {
        subject: Text::new(subject),
        time: now.saturating_sub(minutes * 60),
        files: files.iter().map(|file| Text::new(file)).collect(),
        more_files: 0,
    };
    let commit = |number, place, pushed, wrote| Commit {
        id: id(number),
        place,
        pushed,
        wrote,
    };
    let kept = |number, ours, stash, wrote| Kept {
        id: id(number),
        ours,
        stash,
        warning: None,
        wrote,
    };
    let push = |number, branch: &str, ended| Push {
        repository: Text::new("github.com/owner/parser"),
        branch: Text::new(branch),
        id: id(number),
        ended,
    };
    let because = "세션이 시작한 브랜치가 아닙니다";
    Git {
        branch: Some(Text::new("main")),
        head: Some(id(0xb3)),
        upstream: Some(Upstream {
            name: Text::new("origin/main"),
            apart: Some((2, 1)),
        }),
        commits: vec![
            commit(
                0xe6,
                Place::Session,
                false,
                wrote("큰 파일을 읽는 시간을 잰다", 0, &["benches/read.rs"]),
            ),
            commit(
                0xd5,
                Place::Kept(Some(Text::new(because))),
                false,
                wrote("다른 방법을 시험한다", 4, &["src/lexer.rs"]),
            ),
            commit(
                0xc4,
                Place::Loose,
                false,
                wrote("줄 번호를 고쳐 본다", 9, &["src/parser.rs"]),
            ),
            commit(
                0xb3,
                Place::Branch,
                false,
                wrote(
                    "파서가 Windows 줄바꿈을 남기지 않게 한다",
                    12,
                    &["src/parser.rs", "src/parser/lines.rs", "tests/lines.rs"],
                ),
            ),
            commit(
                0xa2,
                Place::Branch,
                true,
                wrote("줄 나누기 테스트를 더한다", 65, &["tests/lines.rs"]),
            ),
        ],
        cut: None,
        stuck: None,
        kept: vec![
            Kept {
                warning: Some(Text::new("가져오면 세션에 닫힌 파일을 바꿉니다: \".env\"")),
                ..kept(
                    0xd5,
                    true,
                    false,
                    wrote("다른 방법을 시험한다", 4, &[".env", "src/lexer.rs"]),
                )
            },
            kept(
                0x91,
                false,
                false,
                wrote("설정을 두 파일로 나눈다", 3 * 1440, &["src/config.rs"]),
            ),
            kept(
                0x80,
                false,
                true,
                wrote("WIP on main: 빈 줄을 센다", 3 * 1440, &["src/parser.rs"]),
            ),
        ],
        more_kept: 0,
        pushes: vec![
            push(0xb3, "main", Pushed::Unknown),
            push(0xb3, "main", Pushed::Refused),
            push(0xa2, "main", Pushed::Done),
        ],
    }
}

/// The jobs inside, as the extension reports them.
pub fn jobs() -> Event {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |now| now.as_secs());
    let since = |ago: u64| now.saturating_sub(ago);
    let note = format!(
        r#"[
        {{"id":4,"command":"cargo test --workspace --no-fail-fast","state":"Running","since":{},"until":null,
        "output":["   Compiling parser v0.3.0","    Finished `test` profile in 41.20s","     Running tests/lines.rs"]}},
        {{"id":3,"command":"npx vite --port 5173","state":{{"Exited":1}},"since":{},"until":{},
        "output":["error when starting dev server:","Error: listen EPERM: operation not permitted 127.0.0.1:5173"]}},
        {{"id":2,"command":"npm run watch","state":"Stopped","since":{},"until":{},"output":[]}},
        {{"id":1,"command":"cargo build --release","state":{{"Exited":0}},"since":{},"until":{},
        "output":["    Finished `release` profile in 2m 08s"]}}
        ]"#,
        since(74),
        since(300),
        since(298),
        since(1500),
        since(900),
        since(2000),
        since(1872),
    );
    Event::Reported(Report::Note {
        key: NOTE.to_owned(),
        text: Some(note),
    })
}

/// The explorers, as the extension reports them: one that reads, one that has answered and one at
/// its limit, on a machine without ripgrep. With them an agent of the user's own that works and a
/// question for advice.
pub fn explorers() -> Event {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |now| now.as_secs());
    let since = |ago: u64| now.saturating_sub(ago);
    let note = format!(
        r#"{{"missing":["rg"],"explorers":[
        {{"id":5,"role":"Advice","model":"anthropic/claude-opus-5-5","command":"줄 끝 처리를 파서에서 할지 읽는 곳에서 할지 정해 줘","state":"Running","since":{},"until":null,
        "output":[]}},
        {{"id":4,"role":{{"Agent":"검토자"}},"model":"anthropic/claude-haiku-4-5","command":"줄 나누기를 바꾼 것을 검토해 줘","state":"Running","since":{},"until":null,
        "output":["grep split(","read crates/parser/src/lines.rs"]}},
        {{"id":3,"model":"anthropic/claude-haiku-4-5","command":"parser의 오류를 사용자에게 보여 주는 곳을 모두 찾아 줘","state":"Running","since":{},"until":null,
        "output":["find **/*.rs","read crates/parser/src/error.rs"]}},
        {{"id":2,"model":"anthropic/claude-haiku-4-5","command":"시험 이름 규칙이 어디에 적혀 있는지 찾아 줘","state":"Done","since":{},"until":{},
        "output":["read CONTRIBUTING.md","CONTRIBUTING.md:12에 있습니다. 이름은 issue_번호_로 시작합니다.","2 turns · 4810 tokens · $0.0032"]}},
        {{"id":1,"model":"anthropic/claude-sonnet-4-5","command":"모든 TODO를 모아 줘","state":"Limit","since":{},"until":{},
        "output":["read src/lib.rs","지금까지 7개를 찾았습니다.","40 turns · 182300 tokens · $0.6120"]}}
        ]}}"#,
        since(8),
        since(19),
        since(42),
        since(230),
        since(188),
        since(1400),
        since(800),
    );
    Event::Reported(Report::Note {
        key: EXPLORERS.to_owned(),
        text: Some(note),
    })
}

/// The host commands of the same session.
pub fn commands() -> Commands {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |now| now.as_secs());
    let job = |command: &str, state, times: Option<(u64, u64)>, output: &str| Job {
        command: Text::new(command),
        state,
        since: times.map(|(since, _)| now.saturating_sub(since)),
        until: times
            .filter(|_| state != State::Running)
            .map(|(_, until)| now.saturating_sub(until)),
        output: Text::new(output),
    };
    Commands {
        commands: vec![
            job(
                "/usr/local/bin/docker build -t parser .",
                State::Running,
                Some((192, 0)),
                "",
            ),
            job(
                "/usr/bin/xcrun simctl boot \"iPhone 17\"",
                State::Exited(149),
                Some((610, 607)),
                "Unable to boot device in current state: Booted",
            ),
            job(
                "/opt/homebrew/bin/gh release list --repo owner/parser",
                State::Failed,
                None,
                "",
            ),
        ],
        more: 0,
    }
}

/// What the harness says about itself when it has started and a run is over.
pub fn status() -> Vec<Event> {
    let model = |id: &str, name: &str| Model {
        id: Text::new(id),
        name: Text::new(name),
    };
    let command = |name: &str, about: &str, origin| Command {
        name: Text::new(name),
        about: Text::new(about),
        origin,
    };
    let models = vec![
        model("claude-haiku-4-5", "Claude Haiku 4.5"),
        model("claude-sonnet-4-6", "Claude Sonnet 4.6"),
        model("claude-opus-5-5", "Claude Opus 5.5"),
    ];
    let reports = [
        Report::Uses {
            model: models.get(1).cloned(),
            effort: Effort::Medium,
        },
        Report::Models(models),
        Report::Efforts(vec![Effort::Off, Effort::Low, Effort::Medium, Effort::High]),
        Report::Usage(Usage {
            input: 1_240,
            output: 9_800,
            cache_read: 312_000,
            cache_write: 46_900,
            context: Some(Context {
                tokens: Some(48_200),
                window: 200_000,
            }),
        }),
        Report::Commands(vec![
            command(
                "fix-tests",
                "실패하는 테스트 고치기",
                CommandOrigin::MyCommand,
            ),
            command(
                "skill:release-notes",
                "바뀐 점을 릴리스 노트로 정리하기",
                CommandOrigin::MySkill,
            ),
            command(
                "skill:deploy",
                "이 저장소를 배포하기",
                CommandOrigin::FolderSkill,
            ),
        ]),
    ];
    let hooks = [(plugins::NOTE, HOOKS_NOTE)];
    let notes = mcp_notes()
        .into_iter()
        .chain(hooks)
        .map(|(key, text)| Report::Note {
            key: key.to_owned(),
            text: Some(text.to_owned()),
        });
    reports
        .into_iter()
        .chain(notes)
        .map(Event::Reported)
        .collect()
}

/// The models that pi says it has once the key of `MiniMax` is there too.
pub fn two_makers() -> Event {
    let models = [
        ("claude-haiku-4-5", "Claude Haiku 4.5"),
        ("claude-sonnet-4-6", "Claude Sonnet 4.6"),
        ("claude-opus-5-5", "Claude Opus 5.5"),
        ("MiniMax-M4", "MiniMax M4"),
        ("MiniMax-M3.1-Flash", "MiniMax M3.1 Flash"),
    ];
    let models = models.map(|(id, name)| Model {
        id: Text::new(id),
        name: Text::new(name),
    });
    Event::Reported(Report::Models(models.to_vec()))
}

/// The models of a user with the key of one company that makes images.
pub fn painters() -> Event {
    let models = [
        ("claude-sonnet-4-6", "Claude Sonnet 4.6"),
        ("gpt-6-luna", "GPT-6 Luna"),
    ];
    let models = models.map(|(id, name)| Model {
        id: Text::new(id),
        name: Text::new(name),
    });
    Event::Reported(Report::Models(models.to_vec()))
}

/// What a session has cost with a limit, a fast model and another model that has answered.
pub fn costs() -> Cost {
    let texts = |ids: &[&str]| ids.iter().map(|id| Text::new(id)).collect();
    Cost {
        limit: Some(5_000_000),
        spent: 1_234_567,
        held: 420_000,
        guessed: 1,
        fast: texts(&["claude-opus-5-5"]),
        fallbacks: texts(&["claude-opus-5"]),
        last: Some((Text::new("claude-fable-5-2"), Text::new("claude-opus-5"))),
        ..Cost::default()
    }
}

/// What a session may do with a policy that opens something of every kind.
pub fn environment() -> Environment {
    let texts = |texts: &[&str]| texts.iter().map(|text| Text::new(text)).collect();
    Environment {
        sandbox: Text::new("macOS Seatbelt"),
        workspace: Text::new("/Users/me/work/parser"),
        write: texts(&["/Users/me/Library/Caches/ms-playwright"]),
        read: texts(&["/Users/me/work/shared-fixtures"]),
        domains: texts(&["crates.io", "*.crates.io"]),
        approved: texts(&["docs.rs"]),
        repositories: texts(&["github.com/me/parser"]),
        ports: vec![5432],
        programs: [("node", "24.22.1"), ("pi", "1.10.0"), ("git", "2.54.0")]
            .map(|(name, version)| (Text::new(name), Text::new(version)))
            .to_vec(),
        models: texts(&["claude-sonnet-5-5"]),
        instead: Vec::new(),
        searches: Some(vec![WebSearch {
            // Later than any test, so it reads the same whenever that runs.
            at: u64::MAX,
            words: Text::new("winnow 1.0 migration"),
            left: Some(true),
            instead: texts(&["winnow 1.0 guide"]),
        }]),
        images: Some(vec![NewImage {
            at: u64::MAX,
            words: Text::new("a small flat icon of a parser, two colors"),
            by: Text::new("OpenAI"),
            left: Some(true),
            cost: Some(43_570),
        }]),
    }
}

/// A shell with colours and a line of Korean, as the session shows one, with the caret after the
/// last prompt.
pub fn terminal() -> Screen {
    // The words of a line, each with its ink, paper and style.
    let line = |words: &[(&str, u8, u8, u8)]| {
        let mut runs: Vec<(String, bool, u8, u8, u8)> = Vec::new();
        for &(words, ink, paper, style) in words {
            for sign in words.chars() {
                // Hangul takes two columns.
                let wide = sign >= '\u{1100}';
                match runs.last_mut() {
                    Some(run) if (run.1, run.2, run.3, run.4) == (wide, ink, paper, style) => {
                        run.0.push(sign);
                    }
                    _ => runs.push((sign.into(), wide, ink, paper, style)),
                }
            }
        }
        let run = |(text, wide, ink, paper, style): (String, bool, u8, u8, u8)| Run {
            text: Text::new(&text),
            wide,
            ink,
            paper,
            style,
        };
        runs.into_iter().map(run).collect::<Vec<_>>()
    };
    let plain = |words: &str| line(&[(words, 0, 0, 0)]);
    let typed = |command: &str| {
        line(&[
            ("~/work/parser", 7, 0, BOLD),
            (" $ ", 0, 0, 0),
            (command, 0, 0, 0),
        ])
    };
    let changed = |words: &str| line(&[("        ", 0, 0, 0), (words, 2, 0, 0)]);
    let rows = vec![
        typed("git status"),
        plain("On branch fix/crlf"),
        plain("Changes not staged for commit:"),
        plain("  (use \"git add <file>...\" to stage)"),
        changed("modified:   src/lines.rs"),
        changed("modified:   tests/lines.rs"),
        plain("Untracked files:"),
        changed("tests/crlf.txt"),
        plain(""),
        typed("echo 줄바꿈 테스트를 고쳤습니다"),
        plain("줄바꿈 테스트를 고쳤습니다"),
        typed("npx vitest run"),
        line(&[
            (" PASS ", 1, 3, BOLD),
            ("  test/lines.test.ts (3 tests)", 0, 0, 0),
        ]),
        typed("ls"),
        line(&[
            ("Cargo.toml  README.md  ", 0, 0, 0),
            ("src", 5, 0, BOLD),
            ("  ", 0, 0, 0),
            ("target", 5, 0, BOLD),
            ("  ", 0, 0, 0),
            ("tests", 5, 0, BOLD),
        ]),
        typed(""),
    ];
    let last = u16::try_from(rows.len() - 1).unwrap_or_default();
    Screen {
        version: 1,
        shell: 1,
        columns: 80,
        cursor: Some((last, 16)),
        rows,
        ..Screen::default()
    }
}

/// A local server that runs, one that did not start, and a remote one.
pub fn mcp() -> Mcp {
    let server = |name: &str, place| Server {
        name: Text::new(name),
        place,
        plugin: None,
    };
    let inside = |command: &[&str]| ServerPlace::Inside {
        command: command.iter().map(|part| Text::new(part)).collect(),
    };
    let tool = |name: &str, about: &str, asks, sent| Tool {
        name: Text::new(name),
        about: Text::new(about),
        asks,
        sent,
    };
    Mcp {
        file: Text::new("~/Library/Application Support/PieCrust/mcp.toml"),
        servers: vec![
            server("docs", inside(&["/opt/homebrew/bin/docs-mcp", "--quiet"])),
            server(
                "linear",
                ServerPlace::Remote(Box::new(Remote {
                    address: Text::new("https://mcp.example.com/mcp"),
                    token: Token::Stored,
                    sign_in: None,
                    state: ServerState::Works { at: 1_797_000_000 },
                    tools: vec![
                        tool("create_issue", "이슈를 만듭니다.", true, 0),
                        tool("get_issue", "이슈 하나를 읽습니다.", false, 3),
                    ],
                    missing: vec![Text::new("get_isue")],
                    left_out: 1,
                })),
            ),
            server("search-index", inside(&["/usr/local/bin/search-mcp"])),
        ],
        not_read: vec![Text::new(".mcp.json"), Text::new(".cursor/mcp.json")],
        version: 0,
    }
}

/// Hooks of the user's own, one of which has not run, and a file of another tool.
pub fn plugins() -> Plugins {
    let hook = |number, when, matcher: Option<&str>, command: &str| Hook {
        number: Some(number),
        when,
        matcher: matcher.map(Text::new),
        command: Text::new(command),
        seconds: 60,
        blocks_on_failure: number == 1,
    };
    let test = "cd \"$CLAUDE_PROJECT_DIR\"\ncargo nextest run --workspace";
    Plugins {
        file: Text::new("~/Library/Application Support/PieCrust/hooks/hooks.json"),
        each: vec![
            Plugin {
                turned: Turned::On,
                hooks: vec![
                    hook(
                        0,
                        When::PostToolUse,
                        Some("Edit|Write"),
                        "\"${CLAUDE_PLUGIN_ROOT}/hooks/fmt.sh\"",
                    ),
                    hook(1, When::Stop, None, test),
                ],
                unused: vec![Text::new("\"SessionEnd\": PieCrust에 없는 때입니다")],
                ..Plugin::new(Whose::Mine)
            },
            candidate().plugin,
        ],
        of_the_folder: vec![Text::new(".codex/hooks.json")],
    }
}

/// What a folder would bring that is no plugin yet, with something of every kind.
pub fn candidate() -> Candidate {
    let texts = |all: &[&str]| all.iter().map(|text| Text::new(text)).collect();
    let file = |path: &str, runs, size| plugins::File {
        path: Text::new(path),
        runs,
        size,
        changed: None,
    };
    let words = |path: &str, text: &str| Words {
        path: Text::new(path),
        text: Shown::Whole(Text::new(text)),
    };
    Candidate {
        plugin: Plugin {
            version: Some(Text::new("1.2.0")),
            from: Some(Text::new("/Users/me/plugins/rust-kit")),
            hooks: vec![Hook {
                number: None,
                when: When::PostToolUse,
                matcher: Some(Text::new("Edit|Write")),
                command: Text::new("\"${CLAUDE_PLUGIN_ROOT}/bin/fmt.sh\""),
                seconds: 60,
                blocks_on_failure: false,
            }],
            servers: vec![plugins::Server {
                name: Text::new("crates"),
                command: Text::new("\"node\" \"${CLAUDE_PLUGIN_ROOT}/server.mjs\""),
            }],
            skills: texts(&["review-rust"]),
            commands: texts(&["tidy"]),
            unused: texts(&["\"agents\": PieCrust가 쓰지 않는 종류입니다"]),
            ..Plugin::new(Whose::Plugin(Text::new("rust-kit")))
        },
        hash: Text::new(&"5f".repeat(32)),
        words: vec![
            words(
                "commands/tidy.md",
                "cargo fmt을 돌리고 남은 경고를 고쳐라: $@",
            ),
            words(
                "skills/review-rust/SKILL.md",
                "---\nname: review-rust\ndescription: Rust 코드를 읽고 고칠 것을 찾는다\n---\n\
                 오류를 삼키는 곳부터 본다.",
            ),
        ],
        files: vec![
            file(".claude-plugin/plugin.json", false, 64),
            file("agents/reader.md", false, 812),
            file("bin/fmt.sh", true, 27),
            file("server.mjs", false, 5120),
        ],
        update: None,
    }
}

/// What the extension reports of the hooks of [`plugins`].
const HOOKS_NOTE: &str =
    r#"{"0":{"times":12,"millis":230,"last":"done","dropped":0,"rests":false}}"#;

/// A server where the user signs in, and how that stands.
fn account(token: Token, sign_in: SignIn) -> Mcp {
    let server = Remote {
        address: Text::new("https://mcp.example.com/notes/mcp"),
        token,
        sign_in: Some(sign_in),
        state: ServerState::NotCalled,
        tools: Vec::new(),
        missing: Vec::new(),
        left_out: 0,
    };
    Mcp {
        servers: vec![Server {
            name: Text::new("notes"),
            place: ServerPlace::Remote(Box::new(server)),
            plugin: None,
        }],
        not_read: Vec::new(),
        ..mcp()
    }
}

/// After the user's press, with everything that a card can say.
pub fn mcp_sign_in() -> Mcp {
    let ready = Ready {
        at: Text::new("https://login.example.com"),
        result_to: Some(Text::new("https://auth.example.net")),
        scope: Text::new("notes.read notes.write offline_access"),
        whole_host: Some(Text::new("https://mcp.example.com")),
        lasts: false,
        page: "https://login.example.com/authorize?state=0123456789abcdef".to_owned(),
    };
    let step = Some(Step::Ready(Box::new(ready)));
    account(
        Token::SignedOut,
        SignIn {
            step,
            ..SignIn::default()
        },
    )
}

pub fn mcp_signed_out() -> Mcp {
    account(Token::SignedOut, SignIn::default())
}

/// In the middle of a session that had no tools of the server.
pub fn mcp_signed_in() -> Mcp {
    let token = Token::SignedIn {
        at: Text::new("https://login.example.com"),
        scope: Text::new("notes.read notes.write offline_access"),
        kept: true,
        missing: None,
    };
    account(
        token,
        SignIn {
            tools_come_later: true,
            ..SignIn::default()
        },
    )
}

/// What the extension reports of the local servers of [`mcp`].
fn mcp_notes() -> [(&'static str, &'static str); 2] {
    [
        (
            "piecrust.mcp.docs",
            r#"{"state":"running","error":"","output":[],"more":0,"tools":[
                ["search","설치된 문서에서 찾습니다. 낱말을 띄어 적으면 모두 든 곳을 찾습니다."],
                ["read_page","문서 한 쪽을 글로 읽습니다."]]}"#,
        ),
        (
            "piecrust.mcp.search-index",
            r#"{"state":"failed","error":"MCP connection closed","tools":[],"more":0,
                "output":["search-mcp: starting","Error: EPERM: operation not permitted, open '/Users/me/index.db'"]}"#,
        ),
    ]
}

/// A small workspace: every file in it, the ones that git ignores last.
const FILES: [&str; 19] = [
    ".github/workflows/ci.yml",
    ".gitignore",
    "Cargo.lock",
    "Cargo.toml",
    "README.md",
    "assets/logo.png",
    "docs/설계 노트.md",
    "docs/adr/0001-parser.md",
    "latest",
    "src/lexer.rs",
    "src/lib.rs",
    "src/parser/expression.rs",
    "src/parser/mod.rs",
    "src/parser/statement.rs",
    "src/span.rs",
    "tests/golden.rs",
    "tests/recovery.rs",
    ".env",
    "target/debug/parser",
];

fn file_path(path: &str) -> FilePath {
    FilePath::new(path).unwrap_or_default()
}

pub fn files() -> Files {
    let changed = [
        ("docs/설계 노트.md", Change::Added),
        ("src/lib.rs", Change::Modified),
        ("src/parser/expression.rs", Change::Modified),
        ("src/parser/statement.rs", Change::Added),
    ];
    Files {
        names: FILES.iter().take(17).map(|path| file_path(path)).collect(),
        changed: changed
            .map(|(path, change)| (file_path(path), change))
            .into(),
        ignored: vec![file_path(".env"), file_path("target")],
        note: None,
    }
}

pub fn folder(folder: &FilePath) -> Folder {
    let above = match folder.as_str() {
        "" => String::new(),
        above => format!("{above}/"),
    };
    let mut entries: Vec<Entry> = Vec::new();
    for rest in FILES.iter().filter_map(|path| path.strip_prefix(&above)) {
        let (name, kind) = match rest.split_once('/') {
            Some((name, _)) => (name, Kind::Folder),
            None if rest == "latest" => (rest, Kind::Link),
            None => (rest, Kind::File),
        };
        let path = file_path(&format!("{above}{name}"));
        if !entries.iter().any(|entry| entry.path == path) {
            entries.push(Entry { path, kind });
        }
    }
    entries
        .sort_by(|a, b| (a.kind != Kind::Folder, &a.path).cmp(&(b.kind != Kind::Folder, &b.path)));
    Folder {
        entries,
        left_out: 0,
    }
}

pub fn file(path: &FilePath) -> File {
    match path.as_str() {
        "latest" => File::Link(Text::new("target/debug/parser")),
        "assets/logo.png" | "target/debug/parser" => File::Binary(48_213),
        name => File::Text {
            text: Text::new(match name.rsplit_once('.') {
                Some((_, "md")) => README,
                Some((_, "toml" | "lock")) => MANIFEST,
                _ => SOURCE,
            }),
            cut: None,
        },
    }
}

const README: &str = r#"# parser

사칙연산 식을 읽어 나무로 만드는 작은 파서입니다.

## 쓰기

```sh
echo "1 + 2 * 3" | cargo run -q
```

## 구조

- `src/lexer.rs`: 글자를 토큰으로 자릅니다.
- `src/parser/`: 토큰을 묶는 힘에 따라 식으로 읽습니다.
- `tests/`: 골든 파일과 오류 복구 시험입니다.
"#;

const MANIFEST: &str = r#"[package]
name = "parser"
version = "0.1.0"
edition = "2024"

[dependencies]
thiserror = "2"
"#;

const SOURCE: &str = r#"//! 토큰을 식으로 읽는다. 우선순위는 묶는 힘으로 정한다.

use crate::lexer::{Lexer, Token};
use crate::span::Span;

/// 왼쪽과 오른쪽을 묶는 힘.
fn power(token: &Token) -> Option<(u8, u8)> {
    Some(match token {
        Token::Plus | Token::Minus => (1, 2),
        Token::Star | Token::Slash => (3, 4),
        _ => return None,
    })
}

pub fn expression(lexer: &mut Lexer<'_>, least: u8) -> Result<Expression, ParseError> {
    let mut left = operand(lexer)?;
    while let Some((before, after)) = lexer.peek().and_then(power) {
        if before < least {
            break;
        }
        let operator = lexer.next().ok_or(ParseError::End(lexer.span()))?;
        let right = expression(lexer, after)?;
        left = Expression::binary(operator, left, right);
    }
    Ok(left)
}
"#;

/// Gives each answer to a prompt the next number, as if they came in the order of the prompts. A
/// fixture does not know how many came before it.
pub fn numbered(answers: &mut u64, mut event: Event) -> Event {
    if let Event::PromptAnswered(number, _) = &mut event {
        *number = *answers;
        *answers += 1;
    }
    event
}

/// A run that has begun with this prompt.
pub fn prompt(text: &str) -> Vec<Event> {
    vec![
        Event::Submit(text.into()),
        Event::PromptAnswered(0, PromptAnswer::Started),
        Event::RunStarted,
        Event::UserMessage(text.into()),
    ]
}

/// A message that streams these blocks and then ends.
pub fn message(blocks: &[Block]) -> Vec<Event> {
    let mut events = vec![Event::MessageStarted];
    for (block, content) in (0..).zip(blocks) {
        events.extend(streamed(block, content));
    }
    events.push(Event::MessageFinished {
        blocks: blocks.to_vec(),
        end: MessageEnd::Complete,
    });
    events
}

/// One block as the harness sends it: empty, then in pieces, then in full.
fn streamed(block: u32, content: &Block) -> Vec<Event> {
    let (empty, text) = match content {
        Block::Answer(text) => (Block::Answer(String::new()), text),
        Block::Thinking(text) => (Block::Thinking(String::new()), text),
        Block::Tool { call, name, input } => (
            Block::Tool {
                call: call.clone(),
                name: name.clone(),
                input: String::new(),
            },
            input,
        ),
    };
    let mut events = vec![Event::BlockStarted {
        block,
        content: empty,
    }];
    let characters: Vec<char> = text.chars().collect();
    events.extend(characters.chunks(16).map(|piece| Event::BlockGrew {
        block,
        text: piece.iter().collect(),
    }));
    events.push(Event::BlockFinished {
        block,
        content: content.clone(),
    });
    events
}

pub fn call(id: &str, name: &str, input: &str) -> Block {
    Block::Tool {
        call: id.into(),
        name: name.into(),
        input: input.into(),
    }
}

/// The run of a tool that a message asked for.
fn ran(call: Block, output: &str, failed: bool) -> Vec<Event> {
    let Block::Tool { call, name, input } = call else {
        return Vec::new();
    };
    vec![
        Event::ToolStarted {
            call: call.clone(),
            name,
            input,
        },
        Event::ToolFinished {
            call,
            output: output.into(),
            failed,
        },
    ]
}

/// A tool in every state, with arguments as pi's own tools have them, one tool that nobody knows,
/// and a problem at the end.
pub fn tools() -> Vec<Event> {
    let calls = [
        (
            "1",
            "read",
            r#"{"path":"src/parser.rs","offset":40}"#,
            "fn lines() {}",
            Some(false),
        ),
        (
            "2",
            "grep",
            r#"{"pattern":"split\\(","path":"src"}"#,
            "src/parser.rs:12",
            Some(false),
        ),
        (
            "3",
            "bash",
            r#"{"command":"cargo test -p parser\ncargo clippy","timeout":120}"#,
            "running 3 tests\ntest crlf ... FAILED\n",
            Some(true),
        ),
        (
            "4",
            "edit",
            r#"{"path":"src/parser.rs","edits":[{"oldText":"split('\\n')","newText":"lines()"},{"oldText":"3","newText":"4"}]}"#,
            "2곳을 바꿨습니다.",
            Some(false),
        ),
        ("5", "issue_tracker", r#"{"number":42}"#, "", Some(false)),
        (
            "6",
            "bash",
            r#"{"command":"cargo bench --bench read_large_file_with_many_lines -- --save-baseline before --measurement-time 30"}"#,
            "",
            None,
        ),
    ];
    let mut events = prompt("파서가 Windows 줄바꿈을 못 읽어. 고치고 시간도 재 줘.");
    for (call, name, input, output, failed) in calls {
        let (call, name, input) = (call.to_owned(), name.to_owned(), input.to_owned());
        events.extend(message(&[Block::Tool {
            call: call.clone(),
            name: name.clone(),
            input: input.clone(),
        }]));
        events.push(Event::ToolStarted {
            call: call.clone(),
            name,
            input,
        });
        events.extend(failed.map(|failed| Event::ToolFinished {
            call,
            output: output.into(),
            failed,
        }));
    }
    events
}

/// A small JPEG of a made-up page, 640 by 480, in base64.
pub const PAGE_JPEG: &str = include_str!("page.jpg.b64");
/// What GitHub would answer about the pushed branch of [`git`], made up.
pub fn pull(ask: &PullAsk) -> PullFound {
    let page = |rest: &str| format!("https://github.com/owner/parser/{rest}");
    let commit = || Text::new(&"a2".repeat(20));
    match ask {
        PullAsk::Form { repository, branch } => PullFound::Form(Ok(Box::new(Form {
            id: "1".into(),
            repository: repository.clone(),
            branch: branch.clone(),
            base: Text::new("develop"),
            public: true,
            commit: commit(),
            pushed: None,
            open: None,
        }))),
        PullAsk::Open(wanted) => PullFound::Open(Opening::Opened {
            pull: Pull {
                number: 12,
                title: Text::new(&wanted.title),
                base: Text::new(&wanted.base),
                draft: wanted.draft,
                page: page("pull/12"),
            },
            moved: false,
        }),
        PullAsk::Checks { .. } => PullFound::Checks(Ok(Box::new(Checks {
            commit: commit(),
            pushed: None,
            open: Ok(None),
            actions: Ok(Actions {
                line: Text::new("실행 2개: 실패 1, 진행 중 1"),
                runs: vec![
                    pull::Run {
                        name: Text::new("ci"),
                        standing: Text::new("실패"),
                        mark: pull::Mark::Bad,
                        page: page("actions/runs/1"),
                        failed: Ok(vec![FailedJob {
                            id: 7,
                            name: Text::new("test"),
                            step: Some(Text::new("cargo nextest")),
                            page: page("actions/runs/1/job/7"),
                        }]),
                    },
                    pull::Run {
                        name: Text::new("docs"),
                        standing: Text::new("진행 중"),
                        mark: pull::Mark::Other,
                        page: page("actions/runs/2"),
                        failed: Ok(Vec::new()),
                    },
                ],
                left_out: None,
            }),
            statuses: Ok(Statuses {
                line: Text::new("커밋 상태 1개: 성공 1"),
                all: vec![pull::Status {
                    name: Text::new("deploy/preview"),
                    standing: Text::new("성공"),
                    mark: pull::Mark::Good,
                    about: Text::new("미리보기"),
                    link: Some("https://preview.example.com/parser".into()),
                }],
            }),
            at: 1_798_761_600,
            paused: None,
            goes_on: true,
        }))),
        PullAsk::Log { job, .. } => {
            PullFound::Log(Ok(format!("job {job}의 로그입니다\nassertion failed\n")))
        }
    }
}

/// A conversation in which the agent has proposed a text for a pull request.
pub fn proposing(title: &str, body: &str) -> Vec<Event> {
    let mut events = prompt("PR에 쓸 글을 제안해 줘");
    let (call, name) = ("propose".to_owned(), pull::PROPOSE.to_owned());
    let input = serde_json::json!({ "title": title, "body": body }).to_string();
    events.extend(message(&[Block::Tool {
        call: call.clone(),
        name: name.clone(),
        input: input.clone(),
    }]));
    events.push(Event::ToolStarted {
        call: call.clone(),
        name,
        input,
    });
    events.push(Event::ToolFinished {
        call,
        output: "Proposed.".into(),
        failed: false,
    });
    events.push(Event::RunSettled);
    events
}

/// A diff of at least so many bytes, as git writes it.
pub fn long_diff(bytes: usize) -> String {
    let mut diff = String::new();
    let mut file = 0;
    while diff.len() < bytes {
        file += 1;
        diff += &format!(
            "diff --git a/src/f{file}.rs b/src/f{file}.rs\nindex 1111111..2222222 100644\n\
             --- a/src/f{file}.rs\n+++ b/src/f{file}.rs\n@@ -1,80 +1,80 @@\n"
        );
        for line in 0..40 {
            diff += &format!(
                "     let value_{line} = compute({line}, \"한글 문자열\");\n\
                 -    let old_{line} = value_{line} + 1;\n\
                 +    let new_{line} = value_{line} + 2;\n"
            );
        }
    }
    diff
}
