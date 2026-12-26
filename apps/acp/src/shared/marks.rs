//! Text from inside the sandbox, in the Markdown that the protocol speaks.
//!
//! An editor that draws an image may fetch its address, which no approval of a domain has seen, and
//! a tag or a `&#9672;` may draw what nobody can tell from a line of PieCrust's own. So outside
//! code all three are shown as they were written.
//!
//! What stands in code is told only where every reader of Markdown agrees on it. Everywhere else
//! the text is escaped, which code that was not recognised shows as a `\`. Whether anything loads
//! does not hang on that: [`crate::shared::fetch`] looks at all of it last.

use crate::shared::fetch::{Fetch, harmless, loads};
use crate::shared::wire::theirs;

/// Bytes that wait at most for what tells what they are.
const MOST_HELD: usize = 1 << 10;
/// Letters of the longest name of a character, and more.
const LONGEST_NAME: usize = 64;
/// Backticks or tildes that open a fence.
const FENCE: usize = 3;
/// What may stand before a fence on its line: marks of a quote, a list, a task or a note.
const BEFORE: &str = " \t>-*+.:)[]xX0123456789";

/// One text that comes in pieces.
#[derive(Default)]
pub(crate) struct Marks {
    /// What nobody can tell yet.
    held: String,
    /// The last look at it, which does not ask what is code.
    fetch: Fetch,
    /// The end was said.
    over: bool,
    place: Place,
    /// The text has more than its first line, and the line has begun.
    begun: bool,
    mid: bool,
    // Of the paragraph.
    /// It may still go on.
    open: bool,
    /// Backticks may pair in another way than it looks here.
    unsure: bool,
    /// It may name the address of a link, or a note.
    names: bool,
    /// Brackets that are open. They may hold such a name over more than one line, or the words of a
    /// link, which for some may end within code.
    brackets: usize,
    /// Marks of stress that were in it. Some find the other one within code, which ends the code.
    stress: String,
    /// The line before was a rule, which for some begins data that the next rule ends.
    ruled: bool,
    /// In an address or the like, and this ends it.
    aims: Option<char>,
    // Of the last characters.
    last: char,
    escaped: bool,
    /// The word may be an address, which takes backticks for its own.
    web: bool,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Place {
    #[default]
    Text,
    Fence {
        mark: char,
        length: usize,
        indent: usize,
        sure: bool,
    },
    /// Nobody can tell for the rest of the text.
    Lost,
}

/// What can be seen from where the text goes on.
struct Seen<'a> {
    text: &'a str,
    /// More may come.
    more: bool,
    /// More is there, and too far away.
    cut: bool,
}

impl Marks {
    /// What can be said of it now.
    pub(crate) fn push(&mut self, piece: &str) -> String {
        if self.over && !piece.is_empty() {
            self.lost();
        }
        self.held.push_str(piece);
        let out = self.go(false);
        self.fetch.pass(&out)
    }

    /// The rest of it. Leaves no fence open, for editors that put the next message right behind.
    pub(crate) fn end(&mut self) -> String {
        let mut out = self.go(true);
        self.over = true;
        if let Place::Fence {
            mark,
            length,
            indent,
            ..
        } = self.place
        {
            if self.mid {
                out.push('\n');
            }
            out.push_str(&" ".repeat(indent));
            out.extend(std::iter::repeat_n(mark, length));
            self.place = Place::Text;
        }
        self.fetch.pass(&out) + &self.fetch.end()
    }

    /// Whether anything of this text, which is all that came, has been said.
    pub(crate) fn has_said(&self, text: &str) -> bool {
        self.held.len() + self.fetch.held() < text.len()
    }

    /// Whether what is said next, right behind it, may stand in a fence, or in quotes in a tag.
    pub(crate) fn is_open(&self) -> bool {
        self.place != Place::Text || self.fetch.is_open()
    }

    /// Something else came in between, or before.
    pub(crate) fn lose(&mut self) {
        self.lost();
        self.fetch.lose();
    }

    fn lost(&mut self) {
        self.place = Place::Lost;
    }

    fn go(&mut self, over: bool) -> String {
        let held = std::mem::take(&mut self.held);
        let mut rest = &*held;
        let mut out = String::new();
        while !rest.is_empty() {
            let text = rest.get(..rest.floor_char_boundary(MOST_HELD));
            let text = text.unwrap_or(rest);
            let cut = text.len() < rest.len();
            let more = !over && !cut;
            let seen = Seen { text, more, cut };
            let taken = if self.mid {
                self.word(&seen, &mut out)
            } else {
                self.line(&seen, &mut out)
            };
            let Some(taken) = taken else { break };
            rest = rest.get(taken..).unwrap_or_default();
        }
        self.held = rest.to_owned();
        out
    }

    /// What a line begins with. Gives the bytes it has dealt with, or `None` if it has to wait.
    fn line(&mut self, seen: &Seen, out: &mut String) -> Option<usize> {
        let first = !self.begun;
        if self.place != Place::Lost {
            let body = seen.text.trim_start_matches([' ', '\t']);
            let blanks = seen.text.len() - body.len();
            let (line, whole) = match body.split_once('\n') {
                Some((line, _)) => (line, true),
                None => (body, !seen.more && !seen.cut),
            };
            if line.is_empty() && whole {
                self.begun = true;
                self.blank();
                return Some(keep(seen, blanks + 1, out));
            }
            let indent = columns(seen.text.get(..blanks).unwrap_or_default());
            let next = match self.place {
                _ if line.is_empty() => None,
                Place::Fence { .. } => self.goes_on(line, whole, indent),
                _ => self.begins(line, whole, indent, first),
            };
            match next {
                None if seen.more => return None,
                None => self.lost(),
                Some(Next::Code) => {
                    self.begun = true;
                    let taken = keep(seen, blanks + line.len() + 1, out);
                    self.mid = !out.ends_with('\n');
                    return Some(taken);
                }
                Some(Next::Words) => {}
            }
        }
        self.begun = true;
        self.mid = true;
        Some(0)
    }

    fn blank(&mut self) {
        (self.open, self.unsure, self.names) = (false, false, false);
        self.stress.clear();
        (self.ruled, self.brackets) = (false, 0);
        self.aims = None;
        self.new_line();
    }

    fn new_line(&mut self) {
        // An address goes on in the next line.
        self.unsure |= self.aims.take().is_some();
        self.names |= self.brackets > 0;
        (self.mid, self.escaped, self.web, self.last) = (false, false, false, '\n');
    }

    /// A line in a fence. `None` if it is too short to tell.
    fn goes_on(&mut self, line: &str, whole: bool, indent: usize) -> Option<Next> {
        let Place::Fence {
            mark,
            length,
            indent: own,
            sure,
        } = self.place
        else {
            return Some(Next::Words);
        };
        // It stands in no list that held the fence, which ends it. Or there is none.
        if indent < own {
            self.lost();
            return Some(Next::Words);
        }
        let run = run(line, mark);
        let tail = line.get(run..).unwrap_or_default();
        let ends = run >= length && tail.trim_matches(['`', '~', ' ', '\t']).is_empty();
        if !whole && (ends || tail.is_empty()) {
            return None;
        }
        if !ends || own == 0 && indent > 3 {
            return Some(Next::Words);
        }
        if tail.trim_matches(' ').is_empty() && (indent == own || indent <= 3) {
            self.place = Place::Text;
            (self.open, self.unsure) = (!sure, !sure);
            return Some(Next::Code);
        }
        // Not everyone ends it here.
        self.lost();
        Some(Next::Words)
    }

    /// A line in no fence.
    fn begins(&mut self, line: &str, whole: bool, indent: usize, first: bool) -> Option<Next> {
        let inner = line.trim_start_matches(|c| BEFORE.contains(c));
        let mark = inner
            .chars()
            .next()
            .filter(|mark| ['`', '~'].contains(mark));
        let length = mark.map_or(0, |mark| run(inner, mark));
        let formula = inner.trim_end();
        if !whole && (length == inner.len() || formula == "$") {
            return None;
        }
        let rule = inner.is_empty() && line.split_whitespace().last() == Some("---");
        if std::mem::replace(&mut self.ruled, rule) {
            self.lost();
            return Some(Next::Words);
        }
        // Data about the text, or a formula, of which some know the end and others nothing.
        let formula = formula == "$" || formula.starts_with("$$");
        if formula || line.starts_with("+++") || first && line.starts_with("---") {
            self.lost();
            return Some(Next::Words);
        }
        let tail = inner.get(length..).unwrap_or_default();
        let fence = length >= FENCE && (mark == Some('~') || !tail.contains('`'));
        if fence && !whole {
            return None;
        }
        let open = std::mem::replace(&mut self.open, true);
        let Some(mark) = mark.filter(|_| fence) else {
            return Some(Next::Words);
        };
        let before = line.strip_suffix(inner).unwrap_or_default();
        if before.contains('>') {
            // It ends with the quote, and no line without a `>` is in it.
            self.unsure = true;
            return Some(Next::Words);
        }
        if !before.is_empty() || self.names {
            self.lost();
            return Some(Next::Words);
        }
        // So far to the right it stands in a list, or goes on with a paragraph.
        let sure = indent <= 3 || !open;
        self.place = Place::Fence {
            mark,
            length,
            indent,
            sure,
        };
        Some(if sure { Next::Code } else { Next::Words })
    }

    /// What goes on in a line. Gives the bytes it has dealt with, or `None` if it has to wait.
    fn word(&mut self, seen: &Seen, out: &mut String) -> Option<usize> {
        if let Place::Fence { sure: true, .. } = self.place {
            let end = seen.text.find('\n');
            self.mid = end.is_none();
            return Some(keep(seen, end.map_or(seen.text.len(), |end| end + 1), out));
        }
        let next = seen.text.chars().next()?;
        let behind = seen.text.get(next.len_utf8()..).unwrap_or_default();
        let is_named = next == '&' && is_named(behind, seen.more)?;
        let loads = next == '<' && loads(behind, seen.more)?;
        let escaped = std::mem::take(&mut self.escaped);
        if next == '`' && !escaped {
            return self.ticks(seen, out);
        }
        if let Some(end) = self.aims
            && (next == end || next.is_whitespace() || "\"'(<[\\`".contains(next))
        {
            self.aims = None;
            self.unsure |= next != end;
        }
        match next {
            // An address takes a backslash for its own, and ends before a tag.
            '&' if self.web && is_named => {
                out.push_str("&amp;");
                self.last = next;
                return Some(1);
            }
            '<' if self.web || loads && !escaped => {
                out.push_str("&lt;");
                self.last = next;
                return Some(1);
            }
            '&' if !escaped && is_named => out.push('\\'),
            '<' if !escaped => out.push('\\'),
            // No backslash: some take it away again within the words of a link.
            '[' if self.last == '!' => {
                out.push_str("&#91;");
                self.last = next;
                return Some(1);
            }
            '\\' if self.last == '!' && behind.is_empty() && seen.more => return None,
            '\\' if self.last == '!' && behind.starts_with('[') => {
                out.push_str("&#91;");
                self.last = '[';
                return Some(2);
            }
            '\\' => self.escaped = !escaped,
            // Perhaps a fence within a note.
            '~' if self.names && self.last == '~' => self.lost(),
            '$' => self.unsure |= !escaped,
            '*' | '_' | '~' if !self.stress.contains(next) => self.stress.push(next),
            _ => {}
        }
        match next {
            '[' => self.brackets += 1,
            ']' if !escaped => self.brackets = self.brackets.saturating_sub(1),
            _ => {}
        }
        match (self.last, next) {
            (']', '(') => self.aims = Some(')'),
            (']', '[') | ('[', '^') => self.aims = Some(']'),
            (']', ':') => self.names = true,
            ('/', '/') | ('w' | 'W', 'w' | 'W') => self.web = true,
            (_, '\n') => self.new_line(),
            _ if next.is_whitespace() => self.web = false,
            _ => {}
        }
        self.last = next;
        out.push_str(&theirs(next.encode_utf8(&mut [0; 4])));
        Some(next.len_utf8())
    }

    /// Whether nothing in this code ends it for anyone: in a table a bar ends the cell, and what
    /// began before it may end in it. A heading may end with `{.a}`, which is taken off first.
    fn is_whole(&self, code: &str) -> bool {
        !(code.contains(|c| c == '|' || c == ']' && self.brackets > 0 || self.stress.contains(c))
            || code.rfind('{') > code.rfind('}'))
    }

    /// Backticks in a line, and the code between them and the same number of others.
    fn ticks(&mut self, seen: &Seen, out: &mut String) -> Option<usize> {
        let length = run(seen.text, '`');
        if length == seen.text.len() && seen.more {
            return None;
        }
        if length >= FENCE && self.names {
            self.lost();
        }
        let certain = self.place == Place::Text && !self.unsure && !self.web;
        if certain && self.aims.is_none() {
            let behind = seen.text.get(length..).unwrap_or_default();
            let line = behind.split('\n').next().unwrap_or_default();
            let whole = line.len() < behind.len() || !seen.more && !seen.cut;
            match closing(line, whole, length) {
                Some(Some(at)) if line.get(..at).is_some_and(|code| self.is_whole(code)) => {
                    self.last = '`';
                    return Some(keep(seen, length + at + length, out));
                }
                None if seen.more => return None,
                _ => {}
            }
        }
        self.aims = None;
        self.unsure = true;
        self.last = '`';
        Some(keep(seen, length, out))
    }
}

enum Next {
    /// The line stands in code, or is the fence itself.
    Code,
    Words,
}

/// Says the first `length` bytes as they are.
fn keep(seen: &Seen, length: usize, out: &mut String) -> usize {
    let length = length.min(seen.text.len());
    out.push_str(&theirs(seen.text.get(..length).unwrap_or_default()));
    length
}

/// How many of these it begins with.
fn run(text: &str, mark: char) -> usize {
    text.len() - text.trim_start_matches(mark).len()
}

/// Where so many backticks are, and not one more. `None` if more of the line has to come.
fn closing(line: &str, whole: bool, length: usize) -> Option<Option<usize>> {
    let mut at = 0;
    loop {
        let rest = line.get(at..).unwrap_or_default();
        let Some(next) = rest.find('`') else {
            return whole.then_some(None);
        };
        at += next;
        let other = run(rest.get(next..).unwrap_or_default(), '`');
        if at + other == line.len() && !whole {
            return None;
        }
        if other == length {
            return Some(Some(at));
        }
        at += other;
    }
}

fn columns(blanks: &str) -> usize {
    let next = |at: usize, blank| at + if blank == '\t' { 4 - at % 4 } else { 1 };
    blanks.chars().fold(0, next)
}

/// Whether what follows a `&` makes a character of it. `None` if more has to come.
fn is_named(behind: &str, more: bool) -> Option<bool> {
    if behind.starts_with('#') {
        return Some(true);
    }
    let rest = behind.trim_start_matches(|c: char| c.is_ascii_alphanumeric());
    let length = behind.len() - rest.len();
    if rest.is_empty() && more && length <= LONGEST_NAME {
        return None;
    }
    Some((1..=LONGEST_NAME).contains(&length) && rest.starts_with(';'))
}

/// All of a text that comes at once.
pub(crate) fn drawn(text: &str) -> String {
    let mut marks = Marks::default();
    marks.push(text) + &marks.end()
}

/// One line that stands in code.
pub(crate) fn code(text: &str) -> String {
    let marks = "`".repeat(longest(text) + 1);
    // One blank at each end belongs to the marks.
    let room = if text.starts_with(['`', ' ']) || text.ends_with(['`', ' ']) {
        " "
    } else {
        ""
    };
    let line = harmless(&theirs(&text.replace('\n', " ")));
    format!("{marks}{room}{line}{room}{marks}")
}

/// Lines that stand in code.
pub(crate) fn fenced(text: &str) -> String {
    let marks = "`".repeat(longest(text).max(FENCE - 1) + 1);
    let end = if text.ends_with('\n') { "" } else { "\n" };
    format!("{marks}\n{}{end}{marks}", harmless(&theirs(text)))
}

fn longest(text: &str) -> usize {
    let runs = text.split(|c| c != '`').map(str::len);
    runs.max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the editor gets of it, which is the same however it was cut.
    fn told(text: &str) -> String {
        let whole = drawn(text);
        let ends = || text.char_indices().map(|(at, _)| at);
        for (first, second) in ends().flat_map(|a| ends().map(move |b| (a, b))) {
            let cut = |from: usize, to| text.get(from..to).unwrap_or_default();
            let last = first.max(second);
            let mut marks = Marks::default();
            let pieces = [cut(0, first), cut(first, last), cut(last, text.len())];
            let said: String = pieces.map(|piece| marks.push(piece)).concat() + &marks.end();
            assert_eq!(said, whole, "{pieces:?}");
        }
        let mut marks = Marks::default();
        let each = text.chars().map(|c| marks.push(&c.to_string()));
        assert_eq!(each.collect::<String>() + &marks.end(), whole);
        whole
    }

    #[test]
    fn cp28_editor_draws_an_image_a_tag_or_a_character_from_inside() {
        for (text, drawn) in [
            (
                "![p](https://a.example/?d=1)",
                "!&#91;p](https://a.example/?d=1)",
            ),
            (
                "![p][a]\n\n[a]: https://a.example",
                "!&#91;p][a]\n\n[a]\\: https://a.example",
            ),
            ("a <img src=\"x\"> <!-- b", "a &lt;img src=\"x\"> \\<!-- b"),
            (
                "&#9672; &#x25C8; &loz; a&b?c=1&d",
                r"\&#9672; \&#x25C8; \&loz; a&b?c=1&d",
            ),
            (
                "&CounterClockwiseContourIntegral;",
                r"\&CounterClockwiseContourIntegral;",
            ),
            // What is no mark already stays one that is not.
            (
                r"\<b> \\<b> \&lt; \!\[p](u)",
                r"\<b> \\\<b> \&lt; \!&#91;p](u)",
            ),
            // An address takes the backslash.
            (
                r"https://a.example/<b> \<b> www.a.example/\<b>&#9672;?a&b",
                r"https://a.example/&lt;b> \<b> www.a.example/\&lt;b>&amp;#9672;?a&b",
            ),
            ("◈ `◈`", "◇ `◇`"),
        ] {
            assert_eq!(told(text), drawn);
        }
        // There what looks like code is none, for at least one of those who read Markdown.
        for text in [
            "a ` b\n`![p](u)` c",
            "`` a ` ![p](u) `",
            r"\`![p](u)`",
            "[x](`) ![p](u) `",
            "[x](a \"b) ` c\") ![p](u) `",
            "[x][`] ![p](u) `\n\n[`]: a",
            "[^`] ![p](u) `",
            "$ ` $ ![p](u) `",
            "https://a.example/` ![p](u) `",
            "www.a.example/` ![p](u) `",
            "| `a | ![p](u) ` |\n|-|-|",
            "~~a `![p](u)~~`",
            "*a\nb `![p](u)*`",
            "_a `b_` `![p](u)`",
            "- a\n  ```\n![p](u)",
            "- ```\n  a\n  ```\n  ![p](u)\n",
            "- ```\n![p](u)",
            "- a\n     ```\n  ```\n  ![p](u)",
            "a\n    ```\n    ![p](u)",
            "a\n    ```\n    a\n    ```\n`![p](u)`",
            "> ```\n![p](u)",
            "```\na\n```\n![p](u)",
            "```\na\n```~\n\n```\n![p](u)",
            "```\na\n```\t\n![p](u)",
            "``` a`b\n![p](u)",
            "+++\n```\n+++\n![p](u)",
            "---\n\n```\n---\n![p](u)",
            "$$\n```\n$$\n![p](u)",
            "[a]:\n```\n![p](u)",
            "[^1]: ```\n\n```\n![p](u)",
            "[a\n```\n]: b\n![p](u)",
            "[``](x) ![p](u) ``",
            "[a [b] ``](x) ![p](u) ``",
            "# `![p](u) {.a`}",
            "`a {} ![p](u) {.a`}\n===",
            "- $$\n  ```\n  $$\n  ![p](u)",
            "$\n```\n$\n![p](u)",
            "[^1]: ~~~\n\n~~~\n![p](u)",
            "a\n\n---\nb\n\n```\n---\n![p](u)",
        ] {
            assert!(told(text).contains("!&#91;p](u)"), "{text}: {}", told(text));
        }
    }

    #[test]
    fn cp28_code_from_inside_gets_marks_that_nobody_wrote() {
        for text in [
            "a `Vec<T>` b `` ` & &amp; `` c `a[p](u)`",
            "- **a**: `<b>`\n- [b](https://a.example): `<b>`",
            "a\n```html\n<bold> &amp;\n\n    ```\n``\n```\n`<b>`",
            "~~~~ `a`\n~~~\n<b>\n~~~~  \n",
            "1. a\n   ```\n   <b>\n\n     <c>\n   ```\n2. `<d>`",
            "10. a\n\n    ```\n    <b>\n    ```\n",
            "a ` b\n\n`<b>`",
            "> ```\n> a\n> ```\n\n`<b>`",
            "a\n\n---\n\n```\n<b>\n```",
            "[a] `<b[c]>` `{<b>}`",
            "**a** `<b_c>`\n\n`<*>`",
        ] {
            assert_eq!(told(text), text);
        }
        // What could load is held even there, and nothing else is.
        assert_eq!(
            told("`![p](u)` `<T>`\n\n```\n<img> &amp;\n```"),
            "`![p]\\(u)` `<T>`\n\n```\n<\\img> &amp;\n```"
        );
        // Too far to be looked for.
        let far = format!("`{}<b>`", "a".repeat(MOST_HELD));
        assert!(drawn(&far).ends_with(r"\<b>`"));
    }

    #[test]
    fn cp28_fence_that_was_left_open_turns_the_next_message_round() {
        for (text, end) in [
            ("```\n<b>", "\n```"),
            ("  ~~~~\n  a\n", "  ~~~~"),
            ("```", "\n```"),
            ("```\na\n```", ""),
        ] {
            assert_eq!(told(text), format!("{text}{end}"));
        }
        let mut marks = Marks::default();
        marks.push("- a\n  ```\nb");
        marks.end();
        assert!(marks.is_open(), "nobody can tell what would close it");
        // Behind its end nothing is code any more.
        let mut marks = Marks::default();
        assert_eq!(marks.push("```\n") + &marks.end(), "```\n```");
        assert_eq!(marks.push("`<b>`") + &marks.end(), r"`\<b>`");
    }

    #[test]
    fn cp28_words_from_inside_leave_the_code_that_they_stand_in() {
        for (text, line, lines) in [
            ("a", "`a`", "```\na\n```"),
            ("a\nb\n", "`a b `", "```\na\nb\n```"),
            ("`a``", "``` `a`` ```", "```\n`a``\n```"),
            (
                "```\n![p](u)",
                r"```` ``` ![p]\(u) ````",
                "````\n```\n![p]\\(u)\n````",
            ),
            ("◈", "`◇`", "```\n◇\n```"),
        ] {
            assert_eq!((&*code(text), &*fenced(text)), (line, lines));
        }
    }
}
