//! Untrusted text made safe to draw. [`DisplayText`] has no other constructor.
//!
//! Whatever goes in, the text that comes out holds this:
//!
//! - The only control character is `\n`. Others become a visible picture (`␛` for escape), so
//!   an escape sequence is drawn as text and never reaches the terminal. A tab becomes four
//!   spaces. `\r\n`, U+2028 and U+2029 become `\n`.
//! - No bidi control, zero-width space, filler or other invisible character. Each becomes `�`.
//!   Joiners and variation selectors are left out without a trace, because ordinary emoji
//!   carry them. Every other space is an ordinary space.
//! - No line begins with a combining mark, so none lands on what the screen shows beside it.
//!   No character carries more than [`MAX_MARKS`]; further ones are left out.
//! - No line is longer than [`MAX_LINE`] characters, marks not counted. Longer ones are broken.
//! - It is at most four times as long as what went in. A caller that needs a limit sets it.
//! - Converting it again changes nothing, and text that arrives in pieces ends up the same
//!   however it was cut.
//!
//! It does not promise more. Look-alike letters stay. Right-to-left letters stay, and a renderer
//! that applies the bidi algorithm reorders the neutral characters beside them. Characters newer
//! than the tables here stay. A link is still a link: not following it is the UI's part of CP-10.

use std::ops::RangeInclusive;

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::path::IGNORABLE;

/// Combining marks one character may carry. Written languages need three.
pub const MAX_MARKS: usize = 4;
/// Characters in one line.
pub const MAX_LINE: usize = 4096;

const CARRIAGE_RETURN: char = '␍';

/// Text that is safe to draw. The module describes what that means.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DisplayText {
    text: String,
    /// Characters since the last `\n`, marks not counted.
    column: usize,
    /// Marks on the last character.
    marks: usize,
}

impl DisplayText {
    pub fn new(untrusted: &str) -> Self {
        let mut text = Self::default();
        text.push(untrusted);
        text
    }

    /// Adds the next piece of a text that arrives in pieces.
    ///
    /// What is already there stays, with one exception: a `␍` at the end goes when `\n` follows.
    pub fn push(&mut self, untrusted: &str) {
        self.text.reserve(untrusted.len());
        let mut rest = untrusted;
        loop {
            // Nearly all of a text, so it goes as a whole, up to the end of the line.
            let room = MAX_LINE - self.column;
            let plain = rest.chars().take(room).take_while(|c| is_plain(*c));
            let (count, length) = plain.fold((0, 0), |(count, length), c| {
                (count + 1, length + c.len_utf8())
            });
            if let Some((plain, after)) = rest.split_at_checked(length) {
                self.text.push_str(plain);
                self.column += count;
                rest = after;
            }
            if count > 0 {
                self.marks = 0;
            }
            let mut chars = rest.chars();
            let Some(c) = chars.next() else {
                return;
            };
            rest = chars.as_str();
            match c {
                '\n' | '\u{2028}' | '\u{2029}' => self.line_break(),
                '\t' => (0..4).for_each(|_| self.character(' ')),
                _ if is_form_selector(c) => {}
                _ if is_invisible(c) => self.character(char::REPLACEMENT_CHARACTER),
                _ if is_mark(c) => self.mark(c),
                _ => self.character(visible(c)),
            }
        }
    }

    /// The text itself, or nothing if drawing it safely would change it in any way.
    ///
    /// For what a person approves: there, seeing something else than what happens is worse than
    /// refusing. `\n` counts as unchanged; a field that must be one line has to refuse it as well.
    pub fn verbatim(untrusted: &str) -> Option<Self> {
        Some(Self::new(untrusted)).filter(|shown| shown.text == untrusted)
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    fn line_break(&mut self) {
        let end = self.text.trim_end_matches(CARRIAGE_RETURN).len();
        self.text.truncate(end);
        self.text.push('\n');
        self.column = 0;
        self.marks = 0;
    }

    fn character(&mut self, c: char) {
        if self.column == MAX_LINE {
            self.line_break();
        }
        self.text.push(c);
        self.column += 1;
        self.marks = 0;
    }

    fn mark(&mut self, c: char) {
        if self.column == 0 {
            self.character('◌');
        }
        if self.marks < MAX_MARKS {
            self.text.push(c);
            self.marks += 1;
        }
    }
}

/// A name that hostile code has chosen, or what another program said about it, for a sentence of
/// PieCrust's own: in quotes, on one line, and with an escape in the place of every character that
/// does not show or shows as a space. Otherwise a name can go on as if PieCrust was speaking.
pub fn quoted(untrusted: &str) -> String {
    let mut quoted = String::with_capacity(untrusted.len() + 2);
    for c in format!("{untrusted:?}").chars() {
        // `Debug` leaves these: the blank Braille cell and the Hangul fillers are no spaces to it.
        if is_invisible(c) || visible(c) != c {
            quoted.extend(c.escape_unicode());
        } else {
            quoted.push(c);
        }
    }
    quoted
}

/// A string of JSON that is drawn exactly as it is written: whatever [`DisplayText`] would change
/// in it is an escape, which means the same to whoever reads the JSON.
///
/// A combining mark is written as itself only behind a character that is, so the text can be broken
/// into lines behind any escape.
pub(crate) fn quote_visibly(untrusted: &str, out: &mut String) {
    out.push('"');
    // At the start of a string and behind an escape there is nothing for a mark to stand on.
    let mut marks = MAX_MARKS;
    for c in untrusted.chars() {
        let changes = is_form_selector(c) || is_invisible(c) || visible(c) != c;
        let escape = match c {
            '"' => "\\\"",
            '\\' => "\\\\",
            '\n' => "\\n",
            '\t' => "\\t",
            _ if changes || (is_mark(c) && marks == MAX_MARKS) => "\\u",
            _ => {
                out.push(c);
                marks = if is_mark(c) { marks + 1 } else { 0 };
                continue;
            }
        };
        marks = MAX_MARKS;
        if escape == "\\u" {
            for unit in c.encode_utf16(&mut [0; 2]) {
                out.push_str(&format!("{escape}{unit:04x}"));
            }
        } else {
            out.push_str(escape);
        }
    }
    out.push('"');
}

/// A file that a person reads before saying yes to it, for [`DisplayText`]: with an escape in the
/// place of every character that drawing would leave out or turn into another. Only a tab is still
/// drawn as four spaces, the end of a line in Windows as any other, and a very long line on several.
pub fn revealed(untrusted: &str) -> String {
    let mut revealed = String::with_capacity(untrusted.len());
    let mut marks = MAX_MARKS;
    let mut rest = untrusted.chars().peekable();
    while let Some(c) = rest.next() {
        let mark = is_mark(c);
        let stays = match c {
            '\n' | '\t' => true,
            '\r' => rest.peek() == Some(&'\n'),
            // At the end of a line it would go with the line break.
            CARRIAGE_RETURN => false,
            _ => !is_invisible(c) && visible(c) == c && !(mark && marks == MAX_MARKS),
        };
        if stays {
            revealed.push(c);
        } else {
            revealed.extend(c.escape_unicode());
        }
        marks = match c {
            '\n' => MAX_MARKS,
            _ if mark && stays => marks + 1,
            _ => 0,
        };
    }
    revealed
}

/// The same letters, each as one character where there is one. macOS hands out many names of files
/// in parts, and git and people write them whole.
pub fn composed(name: &str) -> String {
    name.nfc().collect()
}

/// Whether it is drawn as it is, and begins anew what marks may follow: printable ASCII, a syllable
/// of Hangul or a Chinese character. Others may be as well, and are asked about one by one.
fn is_plain(c: char) -> bool {
    matches!(c, ' '..='~' | '가'..='힣' | '一'..='鿿')
}

/// Joiners and variation selectors only choose the form of their neighbours.
fn is_form_selector(c: char) -> bool {
    matches!(c, '\u{200c}' | '\u{200d}' | '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}')
}

fn is_invisible(c: char) -> bool {
    #[cfg(test)]
    tests::ASKED.set(tests::ASKED.get() + 1);
    /// C1 controls, noncharacters, and format characters that Unicode does not call ignorable.
    const OTHERS: [RangeInclusive<char>; 4] = [
        '\u{80}'..='\u{9f}',
        '\u{fdd0}'..='\u{fdef}',
        '\u{fff9}'..='\u{fffb}',
        '\u{13430}'..='\u{1345f}',
    ];
    IGNORABLE
        .iter()
        .chain(&OTHERS)
        .any(|range| range.contains(&c))
        || u32::from(c) & 0xfffe == 0xfffe
}

/// Whether it is drawn as a part of the character before it, and not as one of its own.
pub fn joins(c: char) -> bool {
    // The Thai and Lao AM have a ring that sits on the letter, and Unicode calls them letters.
    is_mark(c) || is_form_selector(c) || matches!(c, '\u{e33}' | '\u{eb3}')
}

/// Also the vowels and finals of decomposed Hangul, which join the letter before them.
fn is_mark(c: char) -> bool {
    is_combining_mark(c) || matches!(c, '\u{1161}'..='\u{11ff}' | '\u{d7b0}'..='\u{d7ff}')
}

fn visible(c: char) -> char {
    match c {
        '\0'..='\u{1f}' => char::from_u32(0x2400 + u32::from(c)).unwrap_or(' '),
        '\u{7f}' => '␡',
        // The blank Braille cell is as empty as a space.
        '\u{2800}' => ' ',
        _ if c.is_whitespace() => ' ',
        _ => c,
    }
}

#[cfg(test)]
mod tests {
    use proptest::collection::vec;
    use proptest::prelude::{Strategy, any};
    use proptest::sample::select;
    use proptest::test_runner::Config;
    use proptest::{prop_assert_eq, prop_oneof, proptest};

    use super::*;

    thread_local! {
        /// How many characters were looked up one by one.
        pub(super) static ASKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    #[test]
    fn cp10_plain_character_is_one_that_the_screen_must_not_show_as_it_is() {
        for c in ('\0'..=char::MAX).filter(|c| is_plain(*c)) {
            assert!(
                !is_form_selector(c) && !is_invisible(c) && !is_mark(c),
                "{c:?}"
            );
            assert_eq!(visible(c), c);
        }
    }

    /// Each took a walk through all ranges and two lookups in tables, and a UI that attaches to a
    /// long session, or a flood of output, has millions of them.
    #[test]
    fn budget_plain_text_is_looked_up_character_by_character() {
        ASKED.set(0);
        let line = "그대로 보이는 글 and plain text, 漢字 { let x = 1; }\n".repeat(1000);
        assert_eq!(DisplayText::new(&line).as_str(), line);
        assert_eq!(ASKED.get(), 0);
    }

    /// As [`DisplayText::push`] was before it took plain text as a whole.
    fn one_by_one(untrusted: &str) -> DisplayText {
        let mut shown = DisplayText::default();
        for c in untrusted.chars() {
            match c {
                '\n' | '\u{2028}' | '\u{2029}' => shown.line_break(),
                '\t' => (0..4).for_each(|_| shown.character(' ')),
                _ if is_form_selector(c) => {}
                _ if is_invisible(c) => shown.character(char::REPLACEMENT_CHARACTER),
                _ if is_mark(c) => shown.mark(c),
                _ => shown.character(visible(c)),
            }
        }
        shown
    }

    /// Plain text up to the end of a line and beyond, with everything between that means something.
    fn hostile() -> impl Strategy<Value = String> {
        let characters = "\r\n\t\u{1b}␍\u{202e}\u{2066}\u{200b}\u{200d}\u{fe0f}\u{feff}\u{2028}\u{2029}\u{301}\
                          \u{1161}\u{11a8}\u{3164}\u{ad}\u{a0}\u{3000}\u{7f}\u{85}~ 가힣一\u{9fff}\u{a000}é🙂\u{e0041}";
        let piece = prop_oneof![
            4 => select(characters.chars().collect::<Vec<_>>()).prop_map(String::from),
            1 => any::<char>().prop_map(String::from),
            1 => "[ -~]{0,8}",
            1 => (MAX_LINE - 3..MAX_LINE + 3).prop_map(|count| "가".repeat(count)),
            1 => (MAX_LINE - 3..MAX_LINE + 3).prop_map(|count| "x".repeat(count)),
        ];
        vec(piece, 0..16).prop_map(|pieces| pieces.concat())
    }

    proptest! {
        #![proptest_config(Config { failure_persistence: None, cases: 2000, ..Config::default() })]

        #[test]
        fn cp10_plain_text_taken_as_a_whole_hides_what_one_by_one_shows(
            pieces in vec(hostile(), 0..4),
        ) {
            let mut shown = DisplayText::default();
            pieces.iter().for_each(|piece| shown.push(piece));
            prop_assert_eq!(shown, one_by_one(&pieces.concat()));
        }
    }
}
