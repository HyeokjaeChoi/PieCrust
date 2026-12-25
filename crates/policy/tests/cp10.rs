//! CP-10: untrusted text cannot disguise the screen. This is the conversion alone.
//!
//! Each name says what is broken when the test fails.

use piecrust_policy::display::{DisplayText, MAX_LINE, MAX_MARKS, composed, joins, revealed};
use proptest::collection::vec;
use proptest::prelude::{Just, Strategy, any};
use proptest::test_runner::Config;
use proptest::{prop_assert, prop_assert_eq, prop_oneof, proptest};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

fn shown(untrusted: &str) -> String {
    DisplayText::new(untrusted).as_str().to_owned()
}

/// Ranges that must never come out, written from the Unicode charts and not from the crate.
const UNSAFE: &[(u32, u32)] = &[
    (0x00, 0x09),
    (0x0b, 0x1f),
    (0x7f, 0xa0),
    (0xad, 0xad),
    (0x34f, 0x34f),
    (0x61c, 0x61c),
    (0x115f, 0x1160),
    (0x1680, 0x1680),
    (0x17b4, 0x17b5),
    (0x180b, 0x180f),
    (0x2000, 0x200f),
    (0x2028, 0x202f),
    (0x205f, 0x206f),
    (0x2800, 0x2800),
    (0x3000, 0x3000),
    (0x3164, 0x3164),
    (0xfdd0, 0xfdef),
    (0xfe00, 0xfe0f),
    (0xfeff, 0xfeff),
    (0xffa0, 0xffa0),
    (0xfff0, 0xfffb),
    (0xfffe, 0xffff),
    (0x13430, 0x1345f),
    (0x1bca0, 0x1bca3),
    (0x1d173, 0x1d17a),
    (0x1fffe, 0x1ffff),
    (0xe0000, 0xe0fff),
    (0x10fffe, 0x10ffff),
];

fn is_unsafe(c: char) -> bool {
    let code = u32::from(c);
    UNSAFE
        .iter()
        .any(|(first, last)| (*first..=*last).contains(&code))
}

#[test]
fn cp10_control_or_escape_character_reaches_the_screen() {
    for (untrusted, expected) in [
        ("\u{1b}[2J\u{1b}]0;title\u{7}", "␛[2J␛]0;title␇"),
        ("\0\u{8}\u{b}\u{c}\u{1f}\u{7f}", "␀␈␋␌␟␡"),
        ("\u{80}\u{85}\u{9b}31m\u{9f}", "���31m�"),
        ("a\tb", "a    b"),
        ("one\r\ntwo\r\r\nthree", "one\ntwo\nthree"),
        ("10%\r20%", "10%␍20%"),
        ("a\u{2028}b\u{2029}c", "a\nb\nc"),
    ] {
        assert_eq!(shown(untrusted), expected, "{untrusted:?}");
    }
}

#[test]
fn cp10_hidden_character_goes_unnoticed() {
    for hidden in [
        '\u{202a}',
        '\u{202e}',
        '\u{2066}',
        '\u{2069}',
        '\u{200e}',
        '\u{200f}',
        '\u{61c}',
        '\u{200b}',
        '\u{2060}',
        '\u{feff}',
        '\u{ad}',
        '\u{34f}',
        '\u{115f}',
        '\u{1160}',
        '\u{3164}',
        '\u{ffa0}',
        '\u{e0001}',
        '\u{e007f}',
        '\u{fdd0}',
        '\u{fdef}',
        '\u{fff9}',
        '\u{fffb}',
        '\u{fffe}',
        '\u{ffff}',
        '\u{1ffff}',
        '\u{13430}',
        '\u{1345f}',
    ] {
        assert_eq!(shown(&format!("a{hidden}b")), "a\u{fffd}b", "{hidden:?}");
    }
    for selector in [
        '\u{200c}',
        '\u{200d}',
        '\u{fe00}',
        '\u{fe0f}',
        '\u{e0100}',
        '\u{e01ef}',
    ] {
        assert_eq!(shown(&format!("a{selector}b")), "ab", "{selector:?}");
    }
    for blank in ['\u{a0}', '\u{2003}', '\u{202f}', '\u{2800}', '\u{3000}'] {
        assert_eq!(shown(&format!("a{blank}b")), "a b", "{blank:?}");
    }
}

#[test]
fn cp10_marks_pile_up_or_land_on_a_neighbour() {
    let kept = "\u{301}".repeat(4);
    assert_eq!(
        shown(&format!("a{}b", "\u{301}".repeat(50))),
        format!("a{kept}b")
    );
    assert_eq!(shown(&format!("a{kept}b{kept}")), format!("a{kept}b{kept}"));
    assert_eq!(shown("\u{301}"), "◌\u{301}");
    assert_eq!(shown("a\n\u{20dd}"), "a\n◌\u{20dd}");
    // Hangul vowels and finals join to the left as well.
    assert_eq!(shown("\u{1161}"), "◌\u{1161}");
    let syllable = format!("\u{1100}{}", "\u{1161}".repeat(4));
    assert_eq!(
        shown(&format!("\u{1100}{}", "\u{1161}".repeat(9))),
        syllable
    );
    for joining in ['\u{11ff}', '\u{d7b0}', '\u{d7fb}'] {
        assert_eq!(shown(&joining.to_string()), format!("◌{joining}"));
    }
}

#[test]
fn cp10_long_line_stays_long() {
    let full = "x".repeat(4096);
    assert_eq!(shown(&full), full);
    assert_eq!(shown(&format!("{full}yz")), format!("{full}\nyz"));
    assert_eq!(shown(&format!("{full}\nyz")), format!("{full}\nyz"));
    // A mark stays with its character instead of starting the next line.
    assert_eq!(
        shown(&format!("{full}\u{301}y")),
        format!("{full}\u{301}\ny")
    );
}

#[test]
fn cp10_ordinary_text_is_altered() {
    for text in [
        "fn main() { println!(\"{}\", 1 + 2); }\n",
        "안녕하세요, 파이크러스트입니다.",
        // Decomposed, as macOS writes file names.
        "\u{1112}\u{1161}\u{11ab}\u{1100}\u{1173}\u{11af}",
        "Tiếng Việt, e\u{302}\u{301}",
        "漢字とカタカナ ﾊﾟ",
        "ภาษาไทยที่นี่",
        "שלום مرحبا",
        "├── src 🎉 ✅ ⠋ € \u{e0b0}",
        "",
    ] {
        assert_eq!(shown(text), text);
        assert_eq!(DisplayText::verbatim(text), Some(DisplayText::new(text)));
    }
}

#[test]
fn cp10_strict_check_accepts_text_the_screen_would_change() {
    for text in [
        "a\tb",
        "a\r",
        "\u{1b}",
        "a\u{200d}b",
        "e\u{fe0f}",
        "a\u{a0}b",
        "\u{301}",
    ] {
        assert_eq!(DisplayText::verbatim(text), None, "{text:?}");
    }
    assert_eq!(DisplayText::verbatim(&"x".repeat(MAX_LINE + 1)), None);
}

#[test]
fn cp10_character_of_a_file_is_missing_without_a_trace_when_it_is_confirmed() {
    for (text, drawn) in [
        ("a\tb\r\nc\n", "a    b\nc\n"),
        ("각 e\u{301} 漢 🎉 \\u", "각 e\u{301} 漢 🎉 \\u"),
        ("❤\u{fe0f}", "❤\\u{fe0f}"),
        ("a\u{200d}\u{e0101}b", "a\\u{200d}\\u{e0101}b"),
        // Letters that only a model reads, spaces that are none, and text that turns around.
        (
            "\u{e0041}\u{200b}\u{a0}\u{3164}",
            "\\u{e0041}\\u{200b}\\u{a0}\\u{3164}",
        ),
        ("\u{202e}x\u{2028}y", "\\u{202e}x\\u{2028}y"),
        // What a line break takes along, and what is drawn like another character.
        ("a␍\nb\rc\r\r\n", "a\\u{240d}\nb\\u{d}c\\u{d}\n"),
        ("\u{1b}[8m\0", "\\u{1b}[8m\\u{0}"),
        ("\u{301}a", "\\u{301}a"),
        (
            "a\u{301}\u{301}\u{301}\u{301}\u{302}",
            "a\u{301}\u{301}\u{301}\u{301}\\u{302}",
        ),
    ] {
        assert_eq!(shown(&revealed(text)), drawn, "{text:?}");
    }
}

/// Mostly the characters that mean something to the conversion.
fn hostile() -> impl Strategy<Value = String> {
    let special = UNSAFE.iter().map(|(first, last)| {
        (*first..=*last)
            .prop_filter_map("surrogate", char::from_u32)
            .boxed()
    });
    let piece = prop_oneof![
        proptest::strategy::Union::new(special).prop_map(String::from),
        any::<char>().prop_map(String::from),
        Just("\r\n".to_owned()),
        Just("\r".to_owned()),
        Just("␍".to_owned()),
        Just("\u{301}\u{1161}\u{302}".to_owned()),
        Just("가a ".to_owned()),
        (4090..4100_usize).prop_map(|n| "x".repeat(n)),
    ];
    vec(piece, 0..12).prop_map(|pieces| pieces.concat())
}

proptest! {
    #![proptest_config(Config { failure_persistence: None, ..Config::default() })]

    #[test]
    fn cp10_unsafe_character_or_long_line_survives_in_some_text(untrusted in hostile()) {
        let text = shown(&untrusted);
        prop_assert!(!text.chars().any(is_unsafe), "{text:?}");
        prop_assert!(text.len() <= 4 * untrusted.len());
        let mark = |c: &char| is_combining_mark(*c) || matches!(c, '\u{1161}'..='\u{11ff}');
        for line in text.split('\n') {
            prop_assert!(!line.starts_with(|c| mark(&c)));
            prop_assert!(line.chars().filter(|c| !mark(c)).count() <= MAX_LINE);
            let mut run = 0;
            for c in line.chars() {
                run = if mark(&c) { run + 1 } else { 0 };
                prop_assert!(run <= MAX_MARKS);
            }
        }
    }

    #[test]
    fn cp10_confirmed_text_loses_something_when_it_is_drawn(untrusted in hostile()) {
        let text = revealed(&untrusted);
        let spaces = text.replace("\r\n", "\n").replace('\t', "    ");
        // A long line goes on in the next one.
        let whole = |text: &str| text.replace('\n', "");
        prop_assert_eq!(whole(&shown(&text)), whole(&spaces));
        prop_assert!(shown(&text).matches('\n').count() >= spaces.matches('\n').count());
    }

    #[test]
    fn cp10_second_conversion_changes_the_text(untrusted in hostile()) {
        let once = DisplayText::new(&untrusted);
        prop_assert_eq!(&DisplayText::new(once.as_str()), &once);
        prop_assert_eq!(DisplayText::verbatim(once.as_str()), Some(once));
    }

    #[test]
    fn cp10_shown_text_depends_on_how_it_was_cut(pieces in vec(hostile(), 0..5)) {
        let mut pushed = DisplayText::default();
        // As a UI does that attaches in the middle: it starts from the text shown so far.
        let mut attached = DisplayText::default();
        for piece in &pieces {
            pushed.push(piece);
            attached = DisplayText::new(attached.as_str());
            attached.push(piece);
        }
        prop_assert_eq!(&pushed, &DisplayText::new(&pieces.concat()));
        prop_assert_eq!(&attached, &pushed);
    }
}

/// macOS hands out the parts of a letter, and git the letter.
#[test]
fn cp12_one_name_of_a_file_is_two() {
    for whole in ["가각.md", "é", "plain"] {
        let parts: String = whole.nfd().collect();
        assert_eq!(composed(&parts), whole);
        assert_eq!(composed(whole), whole);
    }
}

#[test]
fn cp11_part_of_a_letter_is_taken_for_one_of_its_own() {
    // An accent, a sign, a joiner, a selector, a Hangul vowel and final, the Thai and the Lao AM.
    let parts = "\u{301}\u{20e3}\u{200d}\u{fe0f}\u{1161}\u{11a8}\u{d7b0}\u{e33}\u{eb3}";
    assert_eq!(parts.chars().find(|c| !joins(*c)), None);
    // The letters before and behind the AM, and a first Hangul consonant.
    let letters = "a1 가漢\u{1100}\u{e32}\u{e40}\u{eb0}";
    assert_eq!(letters.chars().find(|c| joins(*c)), None);
}
