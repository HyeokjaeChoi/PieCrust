//! The page of the side questions: none is asked without Enter of the user, and none is lost.

use crossterm::event::KeyCode;
use piecrust_client::aside::{Aside, AsideAsk, Asides, State};
use piecrust_client::{Ask, Command, Found, Update};
use piecrust_core::Text;
use piecrust_testkit::fixtures;
use piecrust_testkit::replay::attached;

use super::{NONE, Ui};

const LOOK: Command = Command::Ask(Ask::Aside(AsideAsk::Look));
const NOTHING_ASKED: &str = "아직 물은 것이 없습니다";

fn command(ui: &mut Ui, written: &str) {
    ui.write(written);
    ui.key(KeyCode::Enter, NONE);
}

/// What the session answers to a question of the UI.
fn told(ui: &mut Ui, ask: AsideAsk, found: Result<Asides, &str>) {
    let found = Found::Asides(found.map_err(Text::new));
    ui.update(Update::Found(Ask::Aside(ask), found));
}

fn list(version: u64, all: &[(u64, &str, &str, State)]) -> Asides {
    let aside = |(id, question, answer, state): &(u64, &str, &str, State)| Aside {
        id: *id,
        question: Text::new(question),
        answer: Text::new(answer),
        state: state.clone(),
    };
    Asides {
        version,
        all: all.iter().map(aside).collect(),
    }
}

/// The questions that were sent, each with what was asked.
fn puts(sent: &[Command]) -> Vec<(AsideAsk, String)> {
    let put = |command: &Command| match command {
        Command::Ask(Ask::Aside(ask @ AsideAsk::Put { question, .. })) => {
            Some((ask.clone(), question.clone()))
        }
        _ => None,
    };
    sent.iter().filter_map(put).collect()
}

fn questions(sent: &[Command]) -> Vec<String> {
    puts(sent)
        .into_iter()
        .map(|(_, question)| question)
        .collect()
}

/// The page over these.
fn open(width: u16, height: u16, asides: Asides) -> Ui {
    let mut ui = Ui::new(width, height);
    command(&mut ui, "/곁질문");
    told(&mut ui, AsideAsk::Look, Ok(asides));
    ui.sent();
    ui
}

fn said(ui: &Ui) -> String {
    ui.screen().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn says(ui: &Ui, words: &str) {
    assert!(said(ui).contains(words), "{words}:\n{}", ui.screen());
}

#[test]
fn cp32_question_is_asked_without_the_enter_of_the_user() {
    let mut ui = Ui::new(80, 24);
    command(&mut ui, "/곁질문");
    assert_eq!(ui.sent(), [LOOK]);
    says(&ui, "읽는 중입니다");
    told(&mut ui, AsideAsk::Look, Ok(Asides::default()));
    says(&ui, NOTHING_ASKED);
    says(&ui, "▌ 질문:");
    ui.paste("왜?\n");
    assert_eq!(ui.sent(), []);
    says(&ui, "▌ 질문: 왜?");
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(questions(&ui.sent()), ["왜?"]);
    ui.key(KeyCode::Esc, NONE);

    // A paste with the command waits in the input. Enter there asks it, once.
    ui.paste("/btw 어디서?\n");
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Enter, NONE);
    let sent = ui.sent();
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert_eq!(sent[0], LOOK);
    assert_eq!(questions(&sent), ["어디서?"]);
    told(&mut ui, AsideAsk::Look, Ok(fixtures::asides()));
    ui.events([piecrust_core::Event::RunSettled]);
    assert_eq!(questions(&ui.sent()), [""; 0]);
    assert!(!ui.screen().contains("질문: "), "{}", ui.screen());

    // With a list, the field waits to be opened.
    ui.key(KeyCode::Esc, NONE);
    command(&mut ui, "/곁질문");
    ui.sent();
    says(&ui, "▌ 새로 묻기");
    ui.key(KeyCode::Enter, NONE);
    says(&ui, "▌ 질문:");
    ui.paste("무엇?\n");
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Esc, NONE);
    says(&ui, "▌ 새로 묻기");
}

#[test]
fn cp32_refused_or_too_long_question_is_lost() {
    let mut ui = Ui::new(80, 24);
    command(&mut ui, "/btw 왜?");
    let (put, _) = puts(&ui.sent()).remove(0);
    told(&mut ui, AsideAsk::Look, Ok(fixtures::asides()));
    told(&mut ui, put, Err("곁질문은 셋까지 함께 물을 수 있습니다"));
    // It waits for the user.
    assert_eq!(questions(&ui.sent()), [""; 0]);
    let (above, _) = ui.find("셋까지").unwrap();
    let (about, _) = ui.find("지금까지의 대화로").unwrap();
    assert!(above < about, "{}", ui.screen());
    says(&ui, "▌ 질문: 왜?");
    // Asked from the field, it comes back there too.
    ui.key(KeyCode::Enter, NONE);
    let (put, question) = puts(&ui.sent()).remove(0);
    assert_eq!(question, "왜?");
    assert!(!ui.screen().contains("질문: "), "{}", ui.screen());
    told(&mut ui, put, Err("압축하는 중에는 물을 수 없습니다"));
    says(&ui, "▌ 질문: 왜?");

    let mut ui = Ui::new(80, 24);
    ui.paste(&format!("/btw {}", "a".repeat(4097)));
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [LOOK]);
    told(&mut ui, AsideAsk::Look, Ok(Asides::default()));
    says(&ui, "곁질문은 4 KiB까지입니다");
    says(&ui, "▌ 질문: ");
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.rows().pop().unwrap(), "곁질문은 4 KiB까지입니다");
    ui.key(KeyCode::Backspace, NONE);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(questions(&ui.sent()), ["a".repeat(4096)]);
}

fn drop_of(id: u64) -> [Command; 1] {
    [Command::Ask(Ask::Aside(AsideAsk::Drop(id)))]
}

#[test]
fn cp32_key_drops_another_question_than_the_picked_one() {
    let done = |id, question| (id, question, "답", State::Done);
    let failed = || (2, "둘", "", State::Failed(Text::new("429")));
    let answers = (3, "셋", "답", State::Answers);
    let mut ui = open(
        80,
        24,
        list(1, &[done(1, "하나"), failed(), answers.clone()]),
    );
    // The newest is on top.
    assert!(ui.find("셋").unwrap().0 < ui.find("하나").unwrap().0);
    ui.key(KeyCode::Char('x'), NONE);
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Down, NONE);
    says(&ui, "▌ 셋");
    assert!(ui.rows().pop().unwrap().starts_with("x 멈추기"));
    ui.key(KeyCode::Down, NONE);
    says(&ui, "▌ 둘 답을 받지 못했습니다: 429");
    assert!(ui.rows().pop().unwrap().starts_with("x 치우기"));

    let new = list(2, &[failed(), answers, done(4, "넷")]);
    told(&mut ui, AsideAsk::Look, Ok(new));
    says(&ui, "▌ 둘");
    // And with the Korean input source.
    for key in ['x', 'ㅌ'] {
        ui.key(KeyCode::Char(key), NONE);
        assert_eq!(ui.sent(), drop_of(2));
    }
    told(&mut ui, AsideAsk::Look, Ok(list(3, &[done(4, "넷")])));
    says(&ui, "▌ 새로 묻기");
    ui.key(KeyCode::Char('x'), NONE);
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp32_answer_that_comes_while_the_page_is_closed_is_not_told() {
    const ANSWERED: &str = "곁질문의 답이 있습니다. /곁질문에서 볼 수 있습니다";
    let asked = |version| list(version, &[(7, "왜?", "", State::Asked)]);
    let done = |version| list(version, &[(7, "왜?", "그래서", State::Done)]);
    for elsewhere in [None, Some("/비용")] {
        let mut ui = Ui::new(80, 24);
        command(&mut ui, "/btw 왜?");
        let (put, _) = puts(&ui.sent()).remove(0);
        told(&mut ui, put, Ok(asked(1)));
        assert_eq!(ui.sent(), [Command::Ask(Ask::Aside(AsideAsk::Follow(1)))]);
        ui.key(KeyCode::Esc, NONE);
        if let Some(page) = elsewhere {
            command(&mut ui, page);
        }
        told(&mut ui, AsideAsk::Follow(1), Ok(done(2)));
        assert_eq!(ui.rows().pop().unwrap(), ANSWERED, "{}", ui.screen());
    }
    // On its own page the answer is there to see.
    let mut ui = open(80, 24, asked(1));
    told(&mut ui, AsideAsk::Follow(1), Ok(done(2)));
    says(&ui, "왜? │ 그래서");
    assert!(!ui.screen().contains(ANSWERED), "{}", ui.screen());
}

#[test]
fn cp32_list_of_the_link_before_stays() {
    let mut ui = open(80, 24, fixtures::asides());
    says(&ui, "retry_after");
    ui.update(attached(1, "~/work", piecrust_core::Session::default()));
    assert_eq!(ui.sent(), [LOOK]);
    says(&ui, "읽는 중입니다");
    assert!(!ui.screen().contains("retry_after"), "{}", ui.screen());
    told(&mut ui, AsideAsk::Look, Ok(Asides::default()));
    says(&ui, NOTHING_ASKED);
}

#[test]
fn cp32_text_of_a_side_question_is_out_of_its_place_or_out_of_reach() {
    let lines = |word: &str| {
        let line = |at| format!("PieCrust {word}{at:02} 승인");
        (0..40).map(line).collect::<Vec<_>>().join("\n")
    };
    let (new, old) = (lines("new"), lines("old"));
    let asides = list(
        1,
        &[
            (1, "첫 질문", &old, State::Cut),
            (2, "PieCrust 알림\nPieCrust 둘째 줄", &new, State::Done),
        ],
    );
    for (width, height) in [(40, 12), (80, 24)] {
        let mut ui = open(width, height, asides.clone());
        says(&ui, "지금까지의 대화로 답합니다");
        says(&ui, "▌ 새로 묻기");
        let mut seen = String::new();
        for _ in 0..100 {
            for row in ui.rows() {
                // Before these stands the mark, or nothing.
                let behind: String = row.chars().skip(2).collect();
                if row.contains("PieCrust new") || row.contains("PieCrust old") {
                    assert!(behind.starts_with("│ PieCrust"), "{row}");
                } else if row.contains("PieCrust 둘째") {
                    assert!(behind.starts_with("PieCrust"), "{row}");
                }
            }
            seen += &ui.screen();
            ui.key(KeyCode::Down, NONE);
        }
        for at in 0..40 {
            for word in [format!("new{at:02}"), format!("old{at:02}")] {
                assert!(seen.contains(&word), "{word} at {width}x{height}");
            }
        }
        assert!(seen.contains("여기서 잘렸습니다"), "{seen}");
        for _ in 0..100 {
            ui.key(KeyCode::Up, NONE);
        }
        says(&ui, "지금까지의 대화로 답합니다");
        says(&ui, "▌ 새로 묻기");
        ui.resize(1, 1);
        ui.resize(width, height);
        says(&ui, "▌ 새로 묻기");
        assert_eq!(ui.sent(), []);
    }
}
