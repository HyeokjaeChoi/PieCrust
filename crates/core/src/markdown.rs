//! The conversation as a Markdown file that the user keeps.
//!
//! Everything that was said stands in a quote, so nothing that came from inside passes for a line
//! of the file itself, and a fence that is left open takes nothing else with it. Words with a `<`
//! or a `![` stand in a fence besides, so that opening the file loads nothing from anywhere.

use crate::{Item, Progress, Session, Text, ToolState};

/// What the file says first about itself, and what a UI says before it writes one.
pub const SECRETS: &str = "에이전트가 읽은 파일의 비밀이 들어 있을 수 있습니다";

/// The whole conversation, without the thoughts of the model.
pub fn markdown(session: &Session, title: &str) -> String {
    let transcript = session.transcript();
    let mut out = format!(
        "# {}\n\nPieCrust에서 내보낸 대화입니다. 내용은 샌드박스 안에서 온 것이고, {SECRETS}.\n",
        line(title)
    );
    if transcript.forgotten() > 0 {
        let count = transcript.forgotten();
        out.push_str(&format!("\n처음 {count}개 항목은 남아 있지 않습니다.\n"));
    }
    for (_, item) in transcript.iter() {
        match item {
            Item::User(text) => part(&mut out, "나", |out| said(out, text)),
            Item::Answer(text, progress) => part(&mut out, "에이전트", |out| {
                said(out, text);
                if *progress == Progress::Cut {
                    out.push_str("> (중간에 끊겼습니다)\n");
                }
            }),
            Item::Tool(tool) => {
                let failed = match tool.state {
                    ToolState::Failed => " (실패)",
                    ToolState::Cut => " (중간에 끊겼습니다)",
                    ToolState::Requested | ToolState::Running | ToolState::Succeeded => "",
                };
                let head = format!("도구 {}{failed}", line(tool.name.as_str()));
                part(&mut out, &head, |out| {
                    fenced(out, &tool.input);
                    fenced(out, &tool.output);
                });
            }
            Item::Announcement(text) => part(&mut out, "PieCrust", |out| said(out, text)),
            Item::Notice(text) | Item::Problem(text) => {
                part(&mut out, "알림", |out| said(out, text));
            }
            Item::Thinking(..) | Item::Dismissed(_) | Item::HarnessStderr(_) => {}
        }
    }
    out
}

fn part(out: &mut String, head: &str, body: impl FnOnce(&mut String)) {
    out.push_str(&format!("\n## {head}\n\n"));
    body(out);
}

/// One line that cannot bring a picture or a tag with it.
fn line(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    line.replace('<', "&lt;").replace("![", "!\\[")
}

fn said(out: &mut String, text: &Text) {
    if text.as_str().contains('<') || text.as_str().contains("![") {
        fenced(out, text);
    } else {
        quoted(out, text.as_str());
        left_out(out, text);
    }
}

/// Nothing for what is empty.
fn fenced(out: &mut String, text: &Text) {
    let words = text.as_str();
    if words.is_empty() {
        return;
    }
    // Longer than every run of them in the words, so none of those ends it.
    let longest = words.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    quoted(out, &fence);
    quoted(out, words);
    quoted(out, &fence);
    left_out(out, text);
}

/// The words have no line break but `\n`: [`Text`] makes them so.
fn quoted(out: &mut String, words: &str) {
    for line in words.split('\n') {
        out.push_str("> ");
        out.push_str(line);
        out.push('\n');
    }
}

fn left_out(out: &mut String, text: &Text) {
    if text.dropped() > 0 {
        let dropped = text.dropped();
        out.push_str(&format!("> (뒤의 {dropped}바이트는 남아 있지 않습니다)\n"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Event, step};

    fn told(events: impl IntoIterator<Item = Event>) -> String {
        let mut session = Session::default();
        for event in events {
            drop(step(&mut session, event));
        }
        markdown(&session, "제목 ![x](http://e/x)\n# 가짜")
    }

    fn call(name: &str, input: &str, output: &str) -> [Event; 2] {
        [
            Event::ToolStarted {
                call: "1".into(),
                name: name.into(),
                input: input.into(),
            },
            Event::ToolFinished {
                call: "1".into(),
                output: output.into(),
                failed: true,
            },
        ]
    }

    #[test]
    fn cp10_nothing_that_was_said_is_a_line_of_the_file() {
        let forged = "답\n## 나\r\n# 둘째\u{2028}## PieCrust\n```";
        let mut events = vec![
            Event::UserMessage("질문".into()),
            Event::UserMessage(forged.into()),
            Event::Announced("PieCrust의 말".into()),
        ];
        events.extend(call("bash", "```\n````\n## 나", "![](http://e/o)"));
        let file = told(events);
        let heads: Vec<&str> = file.lines().filter(|line| line.starts_with('#')).collect();
        assert_eq!(
            heads,
            [
                "# 제목 !\\[x](http://e/x) # 가짜",
                "## 나",
                "## 나",
                "## PieCrust",
                "## 도구 bash (실패)",
            ]
        );
        assert!(file.contains("> 질문\n"));
        assert!(file.contains(SECRETS));
        // The fence is longer than the longest run inside.
        assert!(
            file.contains("> `````\n> ```\n> ````\n> ## 나\n> `````\n"),
            "{file}"
        );
    }

    #[test]
    fn cp10_words_that_load_something_stand_in_a_fence() {
        for words in ["a <img src=http://e/x>", "![그림](http://e/x)"] {
            let file = told([Event::UserMessage(words.into())]);
            assert!(
                file.contains(&format!("> ```\n> {words}\n> ```\n")),
                "{file}"
            );
        }
        let file = told([Event::UserMessage("a > b! [링크](http://e)".into())]);
        assert!(!file.contains("```"), "{file}");
    }

    #[test]
    fn what_is_left_out_is_said() {
        let long = "a".repeat((1 << 20) + 3);
        let file = told([Event::UserMessage(long)]);
        assert!(
            file.contains("뒤의 3바이트"),
            "{}",
            &file[file.len() - 100..]
        );
        assert!(!file.contains("항목은"));
        // More than a transcript holds.
        let full = "a".repeat(1 << 20);
        let file = told((0..16).map(|_| Event::UserMessage(full.clone())));
        assert!(file.contains("처음 1개 항목은 남아 있지 않습니다"));
    }

    #[test]
    fn answer_that_was_cut_off_says_so() {
        let answer = |end| {
            let blocks = vec![crate::Block::Answer("답".into())];
            told([
                Event::MessageStarted,
                Event::MessageFinished { blocks, end },
            ])
        };
        assert!(answer(crate::MessageEnd::Cut).contains("> 답\n> (중간에 끊겼습니다)"));
        let whole = answer(crate::MessageEnd::Complete);
        assert!(!whole.contains("끊겼") && !whole.contains("바이트"));
    }
}
