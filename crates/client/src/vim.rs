//! The keys of vim for the input of a UI: a normal and an insert mode over a text and a cursor.
//! It only ever changes that text. A UI gives it the keys of its input and nothing else, so no key
//! of an approval or another question comes here. Counts and other registers are not there.

/// Undo steps that are kept.
const KEPT: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VimKey {
    Char(char),
    Esc,
}

/// What a motion moves over.
#[derive(Clone, Copy, PartialEq)]
enum Over {
    /// Up to where it lands.
    Before,
    /// With the character where it lands.
    With,
    Lines,
}

/// Starts in insert mode, as an input does without vim.
#[derive(Debug, Default, Clone)]
pub struct Vim {
    normal: bool,
    /// The keys of a command that is not whole yet: `d`, `g`, `dg`.
    pending: String,
    register: String,
    /// The register has whole lines.
    lines: bool,
    undo: Vec<(String, usize)>,
    /// The text and cursor from before the insert that goes on.
    before: (String, usize),
    /// The column that `j` and `k` keep.
    column: Option<usize>,
}

impl Vim {
    pub fn is_normal(&self) -> bool {
        self.normal
    }

    /// The name of the mode, for the screen.
    pub fn mode(&self) -> &'static str {
        if self.normal {
            "일반 모드"
        } else {
            "입력 모드"
        }
    }

    /// The message is gone, and the next one starts to be written.
    pub fn start_over(&mut self) {
        let register = std::mem::take(&mut self.register);
        *self = Self {
            register,
            lines: self.lines,
            ..Self::default()
        };
    }

    /// Returns whether the key was taken. What is not taken means what it means without vim.
    /// The cursor is a byte position in the text.
    pub fn key(&mut self, key: VimKey, text: &mut String, cursor: &mut usize) -> bool {
        while !text.is_char_boundary((*cursor).min(text.len())) {
            *cursor -= 1;
        }
        *cursor = (*cursor).min(text.len());
        if !self.normal {
            if key != VimKey::Esc {
                return false;
            }
            self.normal = true;
            let (before, at) = std::mem::take(&mut self.before);
            if before != *text {
                self.keep(before, at);
            }
            if *cursor > line_start(text, *cursor) {
                *cursor = left(text, *cursor);
            }
            return true;
        }
        let VimKey::Char(c) = key else {
            // Esc ends a command that is not whole. Without one it is for the UI.
            return !std::mem::take(&mut self.pending).is_empty();
        };
        *cursor = on_character(text, *cursor);
        let mut pending = std::mem::take(&mut self.pending);
        if !matches!(c, 'j' | 'k') {
            self.column = None;
        }
        let operator = pending
            .chars()
            .next()
            .filter(|c| matches!(c, 'd' | 'c' | 'y'));
        if c == 'g' && !pending.ends_with('g') {
            pending.push('g');
            self.pending = pending;
        } else if operator.is_none() && matches!(c, 'd' | 'c' | 'y') && pending.is_empty() {
            self.pending.push(c);
        } else if operator == Some(c) {
            let at = *cursor;
            self.operate(c, text, cursor, at, Over::Lines);
        } else if let Some(motion) = self.motion(c, &pending, operator, text, *cursor) {
            let (target, over) = motion;
            match operator {
                Some(operator) => self.operate(operator, text, cursor, target, over),
                None => *cursor = on_character(text, target),
            }
        } else if pending.is_empty() {
            self.command(c, text, cursor);
        }
        true
    }

    /// Where a motion lands. `None` if the keys are none, or it cannot move.
    fn motion(
        &mut self,
        c: char,
        pending: &str,
        operator: Option<char>,
        text: &str,
        at: usize,
    ) -> Option<(usize, Over)> {
        let (start, end) = (line_start(text, at), line_end(text, at));
        if pending.ends_with('g') {
            return (c == 'g').then(|| (first_word(text, 0), Over::Lines));
        }
        Some(match c {
            'h' => (left(text, at).max(start), Over::Before),
            'l' => (right(text, at).min(end), Over::Before),
            '0' => (start, Over::Before),
            '$' => (left(text, end).max(start), Over::With),
            // `cw` leaves the blank behind the word.
            'w' if operator == Some('c') && class_at(text, at) != 0 => {
                let class = class_at(text, at);
                let mut to = at;
                while class_at(text, right(text, to)) == class && right(text, to) < text.len() {
                    to = right(text, to);
                }
                (to, Over::With)
            }
            'w' => {
                let mut to = word_right(text, at);
                // The last word of a line keeps the line.
                if operator.is_some() && to > end && at < end {
                    to = end;
                }
                (to, Over::Before)
            }
            'b' => (word_left(text, at), Over::Before),
            'e' => (word_end(text, at), Over::With),
            'G' => (first_word(text, line_start(text, text.len())), Over::Lines),
            'j' | 'k' => {
                let column = *self
                    .column
                    .get_or_insert_with(|| count(part(text, start..at)));
                let line = if c == 'j' {
                    (end < text.len()).then(|| end + 1)?
                } else {
                    line_start(text, start.checked_sub(1)?)
                };
                let shown = part(text, line..line_end(text, line));
                let to = places(shown).nth(column);
                (line + to.unwrap_or(shown.len()), Over::Lines)
            }
            _ => return None,
        })
    }

    fn operate(
        &mut self,
        operator: char,
        text: &mut String,
        cursor: &mut usize,
        to: usize,
        over: Over,
    ) {
        let (from, mut to) = ((*cursor).min(to), (*cursor).max(to));
        let lines = over == Over::Lines;
        let (from, to) = if lines {
            (line_start(text, from), line_end(text, to))
        } else {
            if over == Over::With {
                to = right(text, to);
            }
            (from, to)
        };
        if !lines && from == to {
            if operator == 'c' {
                self.insert(text, *cursor);
            }
            return;
        }
        self.register = part(text, from..to).to_owned();
        self.lines = lines;
        match operator {
            'y' => {
                if !lines || line_start(text, *cursor) != from {
                    *cursor = on_character(text, from);
                }
            }
            'c' => {
                self.insert(text, *cursor);
                text.replace_range(from..to, "");
                *cursor = from;
            }
            _ => {
                self.keep(text.clone(), *cursor);
                if !lines {
                    text.replace_range(from..to, "");
                    *cursor = on_character(text, from);
                } else {
                    // The break behind the lines goes with them, or the one before them.
                    if to < text.len() {
                        text.replace_range(from..=to, "");
                    } else {
                        text.replace_range(from.saturating_sub(1)..to, "");
                    }
                    *cursor = first_word(text, line_start(text, from.min(text.len())));
                }
            }
        }
    }

    fn command(&mut self, c: char, text: &mut String, cursor: &mut usize) {
        let at = *cursor;
        let (start, end) = (line_start(text, at), line_end(text, at));
        match c {
            'i' => self.insert(text, at),
            'a' => {
                self.insert(text, at);
                *cursor = right(text, at).min(end);
            }
            'I' => {
                self.insert(text, at);
                *cursor = first_word(text, start);
            }
            'A' => {
                self.insert(text, at);
                *cursor = end;
            }
            'o' | 'O' => {
                self.insert(text, at);
                let place = if c == 'o' { end } else { start };
                text.insert(place, '\n');
                *cursor = place + usize::from(c == 'o');
            }
            'x' if at < end => {
                self.keep(text.clone(), at);
                let to = right(text, at);
                (self.register, self.lines) = (part(text, at..to).to_owned(), false);
                text.replace_range(at..to, "");
                *cursor = on_character(text, at);
            }
            'p' if self.lines => {
                self.keep(text.clone(), at);
                if text.is_empty() {
                    text.clone_from(&self.register);
                    *cursor = first_word(text, 0);
                } else {
                    text.insert_str(end, &format!("\n{}", self.register));
                    *cursor = first_word(text, end + 1);
                }
            }
            'p' if !self.register.is_empty() => {
                self.keep(text.clone(), at);
                let place = right(text, at).min(end);
                text.insert_str(place, &self.register);
                *cursor = left(text, place + self.register.len());
            }
            'u' => {
                if let Some((before, place)) = self.undo.pop() {
                    (*text, *cursor) = (before, place);
                    *cursor = on_character(text, *cursor);
                }
            }
            _ => {}
        }
    }

    fn insert(&mut self, text: &str, at: usize) {
        self.normal = false;
        self.before = (text.to_owned(), at);
    }

    fn keep(&mut self, text: String, at: usize) {
        if self.undo.len() == KEPT {
            self.undo.remove(0);
        }
        self.undo.push((text, at));
    }
}

/// What a key of the Korean two-set layout stands for, so that the commands also work with a
/// Korean input source. Other characters stay as they are.
pub fn latin(c: char, shift: bool) -> char {
    let found = "ㅂㅈㄷㄱㅅㅛㅕㅑㅐㅔㅁㄴㅇㄹㅎㅗㅓㅏㅣㅋㅌㅊㅍㅠㅜㅡ"
        .chars()
        .zip("qwertyuiopasdfghjklzxcvbnm".chars())
        .find(|(korean, _)| *korean == c)
        .map(|(_, latin)| latin);
    match (found, c) {
        (Some(latin), _) if shift => latin.to_ascii_uppercase(),
        (Some(latin), _) => latin,
        // Only Shift types these.
        (None, 'ㅒ') => 'O',
        _ => c,
    }
}

/// The places come from walking the text, so each is between two characters.
fn part(text: &str, range: std::ops::Range<usize>) -> &str {
    text.get(range).unwrap_or_default()
}

fn line_start(text: &str, at: usize) -> usize {
    part(text, 0..at).rfind('\n').map_or(0, |end| end + 1)
}

fn line_end(text: &str, at: usize) -> usize {
    part(text, at..text.len())
        .find('\n')
        .map_or(text.len(), |end| at + end)
}

/// Whether a character as the reader sees it begins at `at`. The rules are those for what is
/// written here most: marks, emoji with their parts, flags and Korean in its parts. The client may
/// not depend on a library for this (scripts/arch-check.mjs).
fn begins(text: &str, at: usize) -> bool {
    let earlier = part(text, 0..at);
    let (Some(last), Some(next)) = (
        earlier.chars().next_back(),
        part(text, at..text.len()).chars().next(),
    ) else {
        return true;
    };
    if last == '\n' || next == '\n' {
        return true;
    }
    // The second half of a flag.
    let flag = |c: &char| ('\u{1F1E6}'..='\u{1F1FF}').contains(c);
    if flag(&next) && earlier.chars().rev().take_while(flag).count() % 2 == 1 {
        return false;
    }
    last != '\u{200D}'
        && !matches!(next,
            '\u{300}'..='\u{36F}' | '\u{1160}'..='\u{11FF}' | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}' | '\u{200D}' | '\u{20D0}'..='\u{20FF}'
            | '\u{3099}'..='\u{309A}' | '\u{D7B0}'..='\u{D7FF}' | '\u{FE00}'..='\u{FE0F}'
            | '\u{FE20}'..='\u{FE2F}' | '\u{1F3FB}'..='\u{1F3FF}' | '\u{E0020}'..='\u{E007F}')
}

/// Where the characters of a text begin.
fn places(text: &str) -> impl Iterator<Item = usize> {
    let places = text.char_indices().map(|(at, _)| at);
    places.filter(|at| begins(text, *at))
}

fn left(text: &str, at: usize) -> usize {
    let mut to = at;
    for c in part(text, 0..at).chars().rev() {
        to -= c.len_utf8();
        if begins(text, to) {
            break;
        }
    }
    to
}

fn right(text: &str, at: usize) -> usize {
    let mut to = at;
    for c in part(text, at..text.len()).chars() {
        to += c.len_utf8();
        if begins(text, to) {
            break;
        }
    }
    to
}

/// In normal mode the cursor is on a character, unless its line is empty.
fn on_character(text: &str, at: usize) -> usize {
    let at = at.min(text.len());
    if at == line_end(text, at) && at > line_start(text, at) {
        left(text, at)
    } else {
        at
    }
}

/// The first character of the line at `start` that is not blank.
fn first_word(text: &str, start: usize) -> usize {
    let line = part(text, start..line_end(text, start));
    start + line.len() - line.trim_start().len()
}

fn count(text: &str) -> usize {
    places(text).count()
}

/// Blank, letters and digits, or other signs. A word is a run of one of the last two.
fn class_at(text: &str, at: usize) -> u8 {
    match part(text, at..text.len()).chars().next() {
        Some(c) if c.is_whitespace() => 0,
        Some(c) if c.is_alphanumeric() || c == '_' => 1,
        Some(_) => 2,
        None => 0,
    }
}

fn word_right(text: &str, mut at: usize) -> usize {
    let class = class_at(text, at);
    while class != 0 && at < text.len() && class_at(text, at) == class {
        at = right(text, at);
    }
    while at < text.len() && class_at(text, at) == 0 {
        at = right(text, at);
    }
    at
}

fn word_left(text: &str, mut at: usize) -> usize {
    while at > 0 && class_at(text, left(text, at)) == 0 {
        at = left(text, at);
    }
    if at > 0 {
        let class = class_at(text, left(text, at));
        while at > 0 && class_at(text, left(text, at)) == class {
            at = left(text, at);
        }
    }
    at
}

fn word_end(text: &str, at: usize) -> usize {
    let mut at = right(text, at);
    while at < text.len() && class_at(text, at) == 0 {
        at = right(text, at);
    }
    let class = class_at(text, at);
    while right(text, at) < text.len() && class_at(text, right(text, at)) == class {
        at = right(text, at);
    }
    at.min(left(text, text.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text with `|` before the cursor, after these keys in normal mode. `^` is Esc.
    fn after(written: &str, keys: &str) -> String {
        let mut cursor = written.find('|').unwrap();
        let mut text = written.replace('|', "");
        let mut vim = Vim {
            normal: true,
            ..Vim::default()
        };
        for c in keys.chars() {
            let key = if c == '^' {
                VimKey::Esc
            } else {
                VimKey::Char(c)
            };
            if !vim.key(key, &mut text, &mut cursor) && c != '^' {
                text.insert(cursor, c);
                cursor += c.len_utf8();
            }
        }
        text.insert(cursor, '|');
        text
    }

    #[test]
    fn cp12_key_of_normal_mode_moves_or_cuts_the_wrong_text() {
        for (written, keys, expected) in [
            // Motions.
            ("ab|c", "h", "a|bc"),
            // What the reader sees as one character.
            ("|👩‍👩‍👧x", "l", "👩‍👩‍👧|x"),
            ("👍🏽|x", "h", "|👍🏽x"),
            ("|🇰🇷🇯🇵", "x", "|🇯🇵"),
            ("e\u{301}x\n|ab", "k", "|e\u{301}x\nab"),
            ("ᄒ\u{1161}\u{11ab}|글", "h", "|ᄒ\u{1161}\u{11ab}글"),
            ("|abc", "h", "|abc"),
            ("a|bc\nd", "lll", "ab|c\nd"),
            ("|foo.bar baz", "w", "foo|.bar baz"),
            ("foo.|bar baz", "w", "foo.bar |baz"),
            ("foo.bar |baz", "b", "foo.|bar baz"),
            ("|foo bar", "e", "fo|o bar"),
            ("fo|o bar", "e", "foo ba|r"),
            ("  a|b\ncd", "0", "|  ab\ncd"),
            ("|abc\nd", "$", "ab|c\nd"),
            ("ab|c\nd\nefg", "j", "abc\n|d\nefg"),
            ("ab|c\nd\nefg", "jj", "abc\nd\nef|g"),
            ("abc\nd\nef|g", "kk", "ab|c\nd\nefg"),
            ("a\n b\nc|d", "gg", "|a\n b\ncd"),
            ("|a\nb\n  cd", "G", "a\nb\n  |cd"),
            ("|한글 낱말", "w", "한글 |낱말"),
            ("한글 낱|말", "h", "한글 |낱말"),
            // Insert.
            ("a|b", "iX^", "a|Xb"),
            ("a|b", "aX^", "ab|X"),
            ("  a|b", "IX^", "  |Xab"),
            ("|ab", "AX^", "ab|X"),
            ("a|b\ncd", "oX^", "ab\n|X\ncd"),
            ("ab\nc|d", "OX^", "ab\n|X\ncd"),
            // Cut and put.
            ("a|bc", "x", "a|c"),
            ("ab|c", "x", "a|b"),
            ("|foo bar", "dw", "|bar"),
            ("foo |bar\nbaz", "dw", "foo| \nbaz"),
            ("|foo bar", "de", "| bar"),
            ("foo ba|r", "db", "foo |r"),
            ("fo|o bar", "d0", "|o bar"),
            ("fo|o bar\nx", "d$", "f|o\nx"),
            ("a|bc", "dh", "|bc"),
            ("a|bc", "dl", "a|c"),
            ("a\nb|c\nd", "dd", "a\n|d"),
            ("a\nb\nc|d", "dd", "a\n|b"),
            ("a|b", "dd", "|"),
            ("a\nb|c\nd", "dj", "|a"),
            ("a\nb|c\nd", "dk", "|d"),
            ("a\nb|c\nd", "dgg", "|d"),
            ("a\nb|c\nd", "dG", "|a"),
            ("a|b", "dj", "a|b"),
            ("|foo bar", "cwX^", "|X bar"),
            ("fo|o bar", "cwX^", "fo|X bar"),
            ("a\nb|c\nd", "ccX^", "a\n|X\nd"),
            ("|foo bar", "yw$p", "foo barfoo| "),
            ("a|b\ncd", "yyp", "ab\n|ab\ncd"),
            ("a|b\ncd", "ddp", "cd\n|ab"),
            ("|ab", "xp", "b|a"),
            // Undo, one step for a whole insert.
            ("|abc", "dwu", "|abc"),
            ("a|bc", "iXY^u", "a|bc"),
            ("|abc def", "cwX^u", "|abc def"),
            ("|abc", "xxuu", "|abc"),
            // What is no command changes nothing.
            ("a|bc", "zqZ1", "a|bc"),
            ("a|bc", "d^x", "a|c"),
            ("a|bc", "dzx", "a|c"),
        ] {
            assert_eq!(after(written, keys), expected, "{written:?} {keys:?}");
        }
    }

    #[test]
    fn cp12_escape_is_taken_from_the_ui_in_normal_mode() {
        let (mut vim, mut text, mut cursor) = (Vim::default(), String::new(), 0);
        // Insert mode leaves a letter to the input, and Esc leaves the mode.
        assert!(!vim.key(VimKey::Char('d'), &mut text, &mut cursor));
        assert!(vim.key(VimKey::Esc, &mut text, &mut cursor));
        assert!(vim.is_normal());
        // Then it is the UI's: it stops the run.
        assert!(!vim.key(VimKey::Esc, &mut text, &mut cursor));
        assert!(vim.key(VimKey::Char('d'), &mut text, &mut cursor));
        assert!(vim.key(VimKey::Esc, &mut text, &mut cursor));
        vim.start_over();
        assert!(!vim.is_normal());
    }

    #[test]
    fn cp12_command_is_lost_with_a_korean_input_source() {
        assert_eq!(
            "ㅗㅓㅏㅣ"
                .chars()
                .map(|c| latin(c, false))
                .collect::<String>(),
            "hjkl"
        );
        assert_eq!(
            (
                latin('ㅎ', true),
                latin('ㅒ', true),
                latin('한', false),
                latin('x', false)
            ),
            ('G', 'O', '한', 'x')
        );
    }
}
