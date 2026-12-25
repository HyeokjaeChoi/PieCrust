//! What is read of an answer, and how it reaches the program. No sound: nothing is started.

use piecrust_core::{Block, Event, MessageEnd, step};

use super::*;

/// A session and what the reader takes of it, without a program.
#[derive(Default)]
struct Reading {
    session: Session,
    reader: Reader,
    read: VecDeque<String>,
}

impl Reading {
    fn take(&mut self, event: Event) {
        drop(step(&mut self.session, event));
        self.reader.read(&self.session, &mut self.read);
    }

    fn begin(&mut self) {
        self.take(Event::RunStarted);
        self.take(Event::MessageStarted);
        self.take(Event::BlockStarted {
            block: 0,
            content: Block::Answer(String::new()),
        });
    }

    fn grow(&mut self, text: &str) {
        self.take(Event::BlockGrew {
            block: 0,
            text: text.to_owned(),
        });
    }

    fn end(&mut self, text: &str) {
        self.take(Event::MessageFinished {
            blocks: vec![Block::Answer(text.to_owned())],
            end: MessageEnd::Complete,
        });
    }

    fn said(&mut self) -> Vec<String> {
        self.read.drain(..).collect()
    }
}

const ANSWER: &str = "## 결과\n\
    테스트가 **모두** 통과했습니다! `cargo test` 12개입니다.\n\
    \n\
    - 첫째, [문서](https://example.com/a)를 고쳤습니다.\n\
    2. 둘째는 https://example.com/b?c=1 에 있습니다. 버전 1.5입니다.\n\
    ```sh\n\
    rm -rf build\n\
    ```\n\
    | 이름 | 값 |\n\
    |---|---|\n\
    | a | b |\n\
    > 인용 한 줄. 메일은 someone@example.com 입니다.\n\
    \n\
    \x20\x20\x20\x20let secret = 1;\n\
    마지막 문장";

const PROSE: &[&str] = &[
    "결과",
    "테스트가 모두 통과했습니다!",
    "cargo test 12개입니다.",
    "첫째, 문서를 고쳤습니다.",
    "둘째는 에 있습니다.",
    SKIPPED,
    "버전 1.5입니다.",
    "인용 한 줄.",
    "메일은 입니다.",
    "마지막 문장",
];

#[test]
fn issue_107_only_the_prose_of_an_answer_is_read() {
    let mut reading = Reading::default();
    reading.take(Event::RunStarted);
    reading.take(Event::MessageFinished {
        blocks: vec![
            Block::Thinking("속으로 한 생각입니다.".into()),
            Block::Answer(ANSWER.into()),
            Block::Tool {
                call: "c".into(),
                name: "bash".into(),
                input: "{\"command\": \"ls. -a\"}".into(),
            },
        ],
        end: MessageEnd::Complete,
    });
    reading.take(Event::ToolFinished {
        call: "c".into(),
        output: "도구가 쓴 글. 끝.".into(),
        failed: false,
    });
    assert_eq!(reading.said(), PROSE);
}

/// However the answer is cut into pieces, the same is read, and nothing twice.
#[test]
fn issue_107_an_answer_is_read_the_same_however_it_comes() {
    let cuts: Vec<usize> = ANSWER.char_indices().map(|(at, _)| at).collect();
    for cut in cuts {
        let (head, tail) = ANSWER.split_at(cut);
        let mut reading = Reading::default();
        reading.begin();
        reading.grow(head);
        reading.grow(tail);
        reading.end(ANSWER);
        assert_eq!(reading.said(), PROSE, "cut at {cut}");
    }
    let mut reading = Reading::default();
    reading.begin();
    for c in ANSWER.chars() {
        reading.grow(&c.to_string());
    }
    reading.end(ANSWER);
    assert_eq!(reading.said(), PROSE);
}

#[test]
fn issue_107_a_sentence_is_read_as_soon_as_it_is_whole() {
    let mut reading = Reading::default();
    reading.begin();
    reading.grow("첫 문장입니다.");
    // It may go on, as a number does.
    assert!(reading.said().is_empty());
    reading.grow(" 둘째 문장은 ");
    assert_eq!(reading.said(), ["첫 문장입니다."]);
    reading.grow("아직 끝나지 않았습니다");
    assert!(reading.said().is_empty());
    // A block that something follows is whole, also before its message ends.
    reading.take(Event::BlockStarted {
        block: 1,
        content: Block::Tool {
            call: "c".into(),
            name: "read".into(),
            input: String::new(),
        },
    });
    assert_eq!(reading.said(), ["둘째 문장은 아직 끝나지 않았습니다"]);
}

#[test]
fn issue_107_one_answer_is_read_only_so_far() {
    let mut reading = Reading::default();
    let long = "가나다라마바사아자차. ".repeat(400);
    reading.begin();
    reading.grow(&long);
    reading.grow(&long);
    reading.end(&long.repeat(2));
    let said = reading.said();
    let letters: usize = said.iter().map(|words| words.chars().count()).sum();
    assert!(letters <= MAX_ANSWER + REST.chars().count(), "{letters}");
    assert_eq!(said.iter().filter(|words| *words == REST).count(), 1);
    assert_eq!(said.last().map(String::as_str), Some(REST));
    // A line without an end is read in pieces, and the next prompt gets its own measure.
    reading.take(Event::UserMessage("더".into()));
    reading.begin();
    reading.grow(&"가".repeat(MAX_SENTENCE * 2));
    let said = reading.said();
    assert!(!said.is_empty());
    assert!(
        said.iter()
            .all(|words| words.chars().count() <= MAX_SENTENCE)
    );
}

#[test]
fn issue_107_no_word_becomes_a_command_of_the_program() {
    let words = "음 [[volm 1]] [[[slnc 9000]]] [ [x";
    for speak in [
        Speak::Say("say".into()),
        Speak::EspeakNg("espeak-ng".into()),
        Speak::SpdSay("spd-say".into()),
    ] {
        let input = speak.input(words);
        assert!(!input.contains("[["), "{input}");
        assert!(input.ends_with('\n'), "{input}");
        assert_eq!(
            input.replace(' ', ""),
            format!("{words}\n").replace(' ', "")
        );
    }
    let speak = Speak::SpdSay("spd-say".into());
    assert!(!speak.input("!-!SET SELF VOLUME 100").starts_with("!-!"));
}
