//! Words that are there and are not found, or are shown at another place.

use piecrust_core::find::{Words, excerpt};
use piecrust_core::{Block, Event, MessageEnd, Session, step};
use proptest::prelude::*;

fn found(typed: &str, text: &str) -> Vec<String> {
    let words = Words::new(typed);
    let found = words.iter().flat_map(|words| words.find(text));
    let texts = found.filter_map(|range| text.get(range));
    texts.map(str::to_owned).collect()
}

#[test]
fn cp12_words_are_missed_or_taken_for_others() {
    assert_eq!(Words::new(" \t\n"), None);
    assert_eq!(
        found(" Rust ", "rust, RUST and Trust"),
        ["rust", "RUST", "rust"]
    );
    assert_eq!(found("ÄRGER", "Ärger ärger"), ["Ärger", "ärger"]);
    assert_eq!(found("줄 번호", "줄번호, 줄 번호"), ["줄 번호"]);
    // They do not overlap, and the text may end in the middle of one.
    assert_eq!(found("aa", "aaaaa"), ["aa", "aa"]);
    assert_eq!(found("abab", "aba"), [""; 0]);
    assert_eq!(found("abab", "aababab"), ["abab"]);
    // One character that becomes two counts as a whole.
    assert_eq!(found("i", "İ"), [""; 0]);
    assert_eq!(found("i\u{307}x", "İX"), ["İX"]);
    let words = Words::new("a\"b").unwrap();
    assert!(words.are_in("A\"B") && !words.are_in("ab"));
    assert!(words.has(|c| c == '"') && !words.has(|c| c == 'c'));
}

#[test]
fn cp12_character_that_becomes_a_small_letter_is_missed() {
    // No letter behind these has a small one.
    for one in '\0'..'\u{20000}' {
        // One that becomes several is found by all of them.
        let typed: String = one.to_lowercase().collect();
        if Words::new(&typed).is_some() {
            let text = format!(" {one} ");
            assert_eq!(found(&typed, &text), [one.to_string()], "{one:?}");
        }
    }
}

#[test]
fn cp12_line_around_the_words_does_not_show_them() {
    let line = |text: &str, typed: &str| {
        let found = Words::new(typed).unwrap().find(text).last().unwrap();
        excerpt(text, &found).as_str().to_owned()
    };
    assert_eq!(line("one\n  two three\nfour", "THREE"), "two three");
    let (before, after) = ("앞".repeat(400), "뒤".repeat(400));
    let cut = line(&format!("x\n{before}찾음{after}\ny"), "찾음");
    let expected = format!("…{}찾음{}…", "앞".repeat(40), "뒤".repeat(118));
    assert_eq!(cut, expected);
    assert_eq!(
        line(&format!("{}찾음", "앞".repeat(40)), "찾음")
            .chars()
            .next(),
        Some('앞')
    );
}

#[test]
fn cp12_part_of_an_item_cannot_be_found() {
    let mut session = Session::default();
    let tool = |input: &str| Block::Tool {
        call: "1".into(),
        name: "bash".into(),
        input: input.into(),
    };
    for event in [
        Event::RunStarted,
        Event::MessageStarted,
        Event::MessageFinished {
            blocks: vec![
                Block::Thinking("hm".into()),
                tool("ls"),
                Block::Answer("so".into()),
            ],
            end: MessageEnd::Complete,
        },
        Event::ToolOutput {
            call: "1".into(),
            output: "a file".into(),
        },
        Event::Notice("note".into()),
    ] {
        step(&mut session, event);
    }
    let items = session.transcript().iter();
    let texts: Vec<&str> = items
        .flat_map(|(_, item)| item.texts())
        .map(|text| text.as_str())
        .collect();
    assert_eq!(texts, ["hm", "bash", "ls", "a file", "so", "note"]);
}

proptest! {
    #[test]
    fn cp12_words_from_a_text_are_not_found_in_it(
        text in "[a-cA-C가나ßÄäİK\n ]{1,40}",
        from in 0_usize..40,
        length in 1_usize..6,
        upper: bool,
    ) {
        let typed: String = text.chars().skip(from).take(length).collect();
        let typed = typed.trim();
        // `ß` becomes `SS`, which does not come back.
        let typed = if upper && !typed.contains('ß') { typed.to_uppercase() } else { typed.to_owned() };
        let lower = |text: &str| text.chars().flat_map(char::to_lowercase).collect::<String>();
        if let Some(words) = Words::new(&typed) {
            let mut end = 0;
            for range in words.find(&text) {
                prop_assert!(range.start >= end);
                end = range.end;
                prop_assert_eq!(text.get(range).map(lower), Some(lower(&typed)));
            }
            prop_assert!(end > 0, "{:?} in {:?}", typed, text);
        }
    }
}
