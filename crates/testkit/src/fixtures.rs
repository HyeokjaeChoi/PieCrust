//! Conversations and diffs that both UIs replay, so that their tests can expect the same.

use piecrust_core::{Block, Event, MessageEnd, PromptAnswer};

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

/// `turns` rounds of a prompt, a tool call and an answer. Every line is numbered, so that a test
/// sees when one is missing.
pub fn long_session(turns: usize) -> Vec<Event> {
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

/// A run that has begun with this prompt.
pub fn prompt(text: &str) -> Vec<Event> {
    vec![
        Event::Submit(text.into()),
        Event::PromptAnswered(PromptAnswer::Started),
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
