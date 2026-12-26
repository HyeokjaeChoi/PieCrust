//! Nothing that an editor draws may load anything by itself: an address would go out that no
//! approval of a domain has seen, with whatever is written in it.
//!
//! This looks at the characters alone and never asks what is code, because each reader of Markdown
//! answers that in another way. A `\` goes where all of them, and a browser that gets the text as
//! it is, no longer see an image, the address of one, or a tag that loads. In code it is seen.

/// Tags that load, or run something that may.
const TAGS: [&str; 20] = [
    "img", "image", "picture", "source", "video", "audio", "track", "iframe", "frame", "object",
    "embed", "applet", "link", "style", "script", "svg", "input", "meta", "base", "math",
];
/// Bytes of a name that is looked at. A longer one counts as one that loads.
const LONGEST_NAME: usize = 64;
/// Bytes in which quotes have to end. Longer ones count as left open.
const LONGEST_VALUE: usize = 4096;
/// What makes any tag load, besides all that begins with `on`.
const ATTRIBUTES: [&str; 10] = [
    "src",
    "srcset",
    "srcdoc",
    "dynsrc",
    "href",
    "poster",
    "data",
    "style",
    "background",
    "manifest",
];

// Where a browser may be, one bit each. It may be in several, for some readers hand it a `<` and
// others do not.
const OUT: u8 = 1;
const TAG: u8 = 1 << 1;
const EQUALS: u8 = 1 << 2;
const BARE: u8 = 1 << 3;
const DOUBLE: u8 = 1 << 4;
const SINGLE: u8 = 1 << 5;
/// Where it may be at the end of a line. Quotes are never open there.
const ANYWHERE: u8 = OUT | TAG | EQUALS | BARE;

/// One text that comes in pieces.
pub(crate) struct Fetch {
    /// The begin of what may be a tag, or of its quotes.
    held: String,
    last: char,
    /// Whether that is a `]`, or blanks behind one: the oldest reader takes those too.
    behind: bool,
    /// How much of a `![` was just there.
    bang: u8,
    /// There was one, which a `](` may end, until a line of nothing but blanks.
    image: bool,
    empty: bool,
    at: u8,
    /// The last word, which may be an attribute, and whether blanks followed.
    word: String,
    over: bool,
}

impl Default for Fetch {
    fn default() -> Self {
        Self {
            held: String::new(),
            last: '\n',
            behind: false,
            bang: 0,
            image: false,
            empty: true,
            at: OUT,
            word: String::new(),
            over: false,
        }
    }
}

impl Fetch {
    pub(crate) fn pass(&mut self, piece: &str) -> String {
        self.go(piece, true)
    }

    pub(crate) fn end(&mut self) -> String {
        self.go("", false)
    }

    /// Bytes that wait.
    pub(crate) fn held(&self) -> usize {
        self.held.len()
    }

    /// Whether it may end within a tag, which the next text would go on with.
    pub(crate) fn is_open(&self) -> bool {
        self.at != OUT
    }

    /// Something else came in between, in which anything may have begun.
    pub(crate) fn lose(&mut self) {
        (self.image, self.behind, self.at) = (true, true, ANYWHERE);
    }

    fn go(&mut self, piece: &str, more: bool) -> String {
        let text = std::mem::take(&mut self.held) + piece;
        let mut out = String::with_capacity(text.len());
        for (at, next) in text.char_indices() {
            if next == '<' {
                let behind = text.get(at + 1..).unwrap_or_default();
                let Some(loads) = loads(behind, more) else {
                    self.held = text.get(at..).unwrap_or_default().to_owned();
                    break;
                };
                if loads {
                    out.push_str("<\\");
                    self.see('\\');
                    continue;
                }
                // Any of them may be the first that a browser gets as a tag.
                if behind.starts_with(|c: char| c.is_ascii_alphabetic() || "/!?".contains(c)) {
                    self.at |= TAG;
                }
            }
            if matches!(next, '"' | '\'') && self.at & EQUALS != 0 {
                let behind = text.get(at + 1..).unwrap_or_default();
                let Some(closed) = is_closed(behind, next, more) else {
                    self.held = text.get(at..).unwrap_or_default().to_owned();
                    break;
                };
                if !closed {
                    out.push('\\');
                    self.see('\\');
                }
            }
            if self.is_bad(next) {
                out.push('\\');
            }
            out.push(next);
            self.see(next);
        }
        out
    }

    /// Whether this would complete something that loads.
    fn is_bad(&self, next: char) -> bool {
        match next {
            '(' => self.behind && self.image,
            // The address of an image may stand anywhere in the text.
            ':' => self.last == ']',
            // Some take the address of an image within two brackets.
            '[' => self.bang == 2,
            '=' => self.at != OUT && is_loading(&self.word),
            _ => false,
        }
    }

    fn see(&mut self, next: char) {
        self.bang = match (self.bang, next) {
            (_, '!') => 1,
            // Some take the `\` away again.
            (1, '\\') => 1,
            (1, '[') => 2,
            _ => 0,
        };
        self.image |= self.bang == 2;
        if next == '\n' {
            self.image &= !self.empty;
            self.empty = true;
        } else {
            self.empty &= matches!(next, ' ' | '\t');
        }
        self.at = after(self.at, next);
        if next.is_whitespace() {
            self.over = true;
        } else {
            if std::mem::take(&mut self.over) {
                self.word.clear();
            }
            if next.is_alphanumeric() || "-_:".contains(next) {
                self.word.push(next);
            } else {
                self.word.clear();
            }
        }
        self.behind = next == ']' || self.behind && next.is_whitespace();
        self.last = next;
    }
}

/// Where a browser is behind this, from each place where it may have been.
fn after(places: u8, next: char) -> u8 {
    let blank = next.is_whitespace();
    let all = [OUT, TAG, EQUALS, BARE, DOUBLE, SINGLE];
    let from = all.into_iter().filter(|place| places & place != 0);
    from.fold(0, |to, place| {
        to | match (place, next) {
            (TAG | EQUALS | BARE, '>') => OUT,
            // Or it belongs to a name, as in `<a= b` and `<a ==`.
            (TAG, '=') => TAG | EQUALS,
            (EQUALS, '"') => DOUBLE,
            (EQUALS, '\'') => SINGLE,
            (EQUALS, _) if !blank => BARE,
            (BARE, _) if blank => TAG,
            (DOUBLE, '"') | (SINGLE, '\'') => TAG,
            _ => place,
        }
    })
}

/// Whether the name behind a `<` is that of a tag that loads. `None` if more of it has to come.
pub(crate) fn loads(behind: &str, more: bool) -> Option<bool> {
    let rest = behind.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == ':');
    let name = behind.strip_suffix(rest).unwrap_or_default();
    if name.len() > LONGEST_NAME {
        return Some(true);
    }
    if rest.is_empty() && more {
        return None;
    }
    let name = name.rsplit(':').next().unwrap_or_default();
    Some(TAGS.iter().any(|tag| name.eq_ignore_ascii_case(tag)))
}

/// Whether quotes end in their line. If not, a browser may take what a reader of Markdown made of
/// the next lines for the rest of the tag, and there a `\` is gone. `None` if more has to come.
fn is_closed(behind: &str, quote: char, more: bool) -> Option<bool> {
    match behind.find([quote, '\n']) {
        Some(at) => Some(at <= LONGEST_VALUE && behind.get(at..)?.starts_with(quote)),
        None if more && behind.len() <= LONGEST_VALUE => None,
        None => Some(false),
    }
}

fn is_loading(word: &str) -> bool {
    let name = word.rsplit(':').next().unwrap_or_default();
    let name = name.to_ascii_lowercase();
    ATTRIBUTES.contains(&&*name) || name.len() > 2 && name.starts_with("on")
}

/// All of a text that comes at once. Its own output stays as it is.
pub(crate) fn harmless(text: &str) -> String {
    let mut fetch = Fetch::default();
    fetch.pass(text) + &fetch.end()
}

#[cfg(test)]
mod tests {
    use proptest::collection::vec;
    use proptest::prelude::*;
    use proptest::sample::select;

    use super::*;
    use crate::shared::marks::{Marks, code, drawn, fenced};

    #[test]
    fn cp28_image_or_tag_loads_from_some_place_in_a_text() {
        for (text, shown) in [
            ("![p](u)", r"![p]\(u)"),
            (r"!\[p](u)", r"!\[p]\(u)"),
            ("![p] (u)", r"![p] \(u)"),
            ("![a [b]\n> \n```\n# c](u)", "![a [b]\n> \n```\n# c]\\(u)"),
            ("![a][b]\n\n> [b\n> c]: u", "![a][b]\n\n> [b\n> c]\\: u"),
            ("![[u]]", r"![\[u]]"),
            ("<img src=x>", r"<\img src=x>"),
            ("\\<IMG/src=x>", "\\<\\IMG/src=x>"),
            ("<svg:image\nhref=x>", "<\\svg:image\nhref=x>"),
            ("<div\n STYLE\t\n=x>", "<div\n STYLE\t\n\\=x>"),
            ("<a/xlink:href='x'>", r"<a/xlink:href\='x'>"),
            ("<a b=\">\"onfocus=x>", "<a b=\">\"onfocus\\=x>"),
            ("<a b='>' src=x>", r"<a b='>' src\=x>"),
            ("<a b=c\" src=x>", "<a b=c\" src\\=x>"),
            ("a=b<div/c='>'src=x>", r"a=b<div/c='>'src\=x>"),
            ("<a= b='<c>' src=x>", r"<a= b='<c>' src\=x>"),
            ("<a =='<c>' src=x>", r"<a =='<c>' src\=x>"),
            // Quotes that stay open would reach into the next lines, where `\=` is `=` again.
            ("<div a='\n\n' src&#61;x>", "<div a=\\'\n\n' src&#61;x>"),
            ("<div a = \"b", "<div a = \\\"b"),
        ] {
            assert_eq!(harmless(text), shown);
        }
        // Nothing of this loads.
        for text in [
            "a[i](x); vec![a, b]",
            "![a]\n \t\n[b](u)",
            "Vec<T> </img> <b> <imgs> <div class=\"a\" data-src='b'>",
            "<T> style = 1; a < b; data = 2; i <= n; src = 3",
            "a: [b] : c ! [d](e)",
        ] {
            assert_eq!(harmless(text), text);
        }
        assert_eq!(
            harmless(&format!("<{}", "a".repeat(99))).get(..3),
            Some("<\\a")
        );
        // In between something else was said, which may have opened anything.
        let mut fetch = Fetch::default();
        fetch.lose();
        assert_eq!(fetch.pass("(v) a](u) src=x"), r"\(v) a]\(u) src\=x");
        // The next text would go on in the tag.
        let mut fetch = Fetch::default();
        fetch.pass("a <b ");
        assert!(fetch.is_open());
        fetch.pass("c>");
        assert!(!fetch.is_open());
        // Quotes wait for their end, but not for ever.
        let mut fetch = Fetch::default();
        assert_eq!(fetch.pass("<a b='c"), "<a b=");
        assert_eq!(fetch.pass("' d"), "'c' d");
        assert_eq!(fetch.pass("='"), "=");
        assert!(
            fetch
                .pass(&"a".repeat(LONGEST_VALUE + 1))
                .starts_with(r"\'a")
        );
    }

    /// What loads in it for a browser that begins to read at any `<`, or for a reader of Markdown
    /// that takes nothing for code.
    fn loading(text: &str) -> Option<String> {
        let mut words = String::new();
        for line in text.split_inclusive('\n') {
            if line.trim_matches([' ', '\t', '\n']).is_empty() {
                words.clear();
            }
            words.push_str(line);
            let image = words.replace("!\\[", "![");
            let image = image.split_once("![").map(|(_, behind)| behind);
            if image.is_some_and(|behind| behind.starts_with('[') || behind.contains("](")) {
                return Some(words);
            }
        }
        if text.contains("]:") {
            return Some("an address".to_owned());
        }
        let tags = text.match_indices('<').map(|(at, _)| at + 1);
        tags.filter_map(|at| text.get(at..)).find_map(tag)
    }

    /// What is left of this once blanks are gone.
    fn skip(text: &str) -> &str {
        text.trim_start()
    }

    fn tag(text: &str) -> Option<String> {
        if !text.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return None;
        }
        let ends = |c: char| c.is_whitespace() || "/>".contains(c);
        let (name, mut rest) = text.split_at(text.find(ends)?);
        let name = name.to_lowercase();
        if TAGS.contains(&name.trim_start_matches("svg:")) {
            return Some(name);
        }
        loop {
            rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
            if rest.is_empty() || rest.starts_with('>') {
                return None;
            }
            let end = rest.find(|c| ends(c) || c == '=').unwrap_or(rest.len());
            let (name, behind) = rest.split_at(end);
            let Some(value) = skip(behind).strip_prefix('=').map(skip) else {
                rest = behind;
                continue;
            };
            let name = name.to_lowercase();
            let name = name.trim_start_matches("xlink:");
            if ATTRIBUTES.contains(&name) || name.len() > 2 && name.starts_with("on") {
                return Some(name.to_owned());
            }
            let quote = ['"', '\'']
                .into_iter()
                .find(|quote| value.starts_with(*quote));
            rest = match quote {
                Some(quote) => match value.get(1..)?.split_once(quote) {
                    Some((inside, behind)) if !inside.contains('\n') => behind,
                    _ => return Some("open quotes".to_owned()),
                },
                None => value.trim_start_matches(|c: char| !c.is_whitespace() && c != '>'),
            };
        }
    }

    const SEEDS: [&[&str]; 14] = [
        &["# ", "`", "![p](u)", " ", "{.a", "`", "}"],
        &["[", "``", "](", "x", ")", " ", "![p](u)", " ", "``"],
        &[
            "- ", "$$", "\n", "  ", "```", "\n", "  ", "$$", "\n", "  ", "![p](u)",
        ],
        &["![", "a", "\n", "> ", "\n", "b", "](", "u", ")"],
        &[
            "`", "![", "p", "]", "`", "\n\n", "```", "\n", "[p", "\n", "]:", " u", "\n", "```",
        ],
        &[
            "```", "\n", "<div>", "\n", "```", "\n", "<img", " ", "src", "=", "x", ">",
        ],
        &[
            "`", "<div", " title", "=", "\"", ">", "\"", " style", "=", "x", ">", "`",
        ],
        &[
            "<a", " title", "=", "'", "\n\n", "'", "\n\n", "<b>", "'", " ", "src", "=", "x", ">",
        ],
        &["<", "svg:", "image", "/", "href", "\n", "=", "x", ">"],
        &["https://a/", "\\", "<img", " ", "src", "=", "x", ">"],
        &["\\", "`", "`", "![p](u)", "`"],
        &[
            "- ", "a", "\n", "  ", "~~~", "\n", "![p](u)", "\n", "  ", "~~~",
        ],
        &[
            "a",
            " ",
            "Vec<T>",
            " ",
            "vec![a, b]",
            " ",
            "a[i](x)",
            "\n\n",
        ],
        &["[[", "a", "`", "]]", "![[u]]", "`"],
    ];
    const PIECES: [&str; 64] = [
        "![p](u)",
        "![p][a]",
        "![[u]]",
        "<img src=x>",
        "<b>",
        "&#9672;",
        "◈",
        "`",
        "``",
        "```",
        "~~~",
        "````",
        "~",
        "\n",
        "\n",
        "\n\n",
        " ",
        "  ",
        "    ",
        "\t",
        "- ",
        "1. ",
        "> ",
        "|",
        "|-|-|",
        "[",
        "]",
        "(",
        ")",
        "](",
        "[^",
        "]:",
        "[a]: ",
        "'",
        "\"",
        "\\",
        "\\",
        "!",
        "$",
        "$$",
        "+++",
        "---",
        "===",
        "a",
        "https://a/",
        "www.a.b/",
        "# ",
        "*",
        "_",
        "<",
        ">",
        "<!--",
        "-->",
        "&",
        ";",
        "{",
        "}",
        "=",
        "/",
        "IMG",
        " style",
        " src",
        "on",
        ":",
    ];

    /// A text that is known to be hard, with a few changes.
    fn hard() -> impl Strategy<Value = Vec<&'static str>> {
        let changes = vec(
            (any::<prop::sample::Index>(), 0..6, select(&PIECES[..])),
            1..8,
        );
        (vec(select(&SEEDS[..]), 1..3), changes).prop_map(|(seeds, changes)| {
            let mut text = seeds.concat();
            for (at, change, piece) in changes {
                let at = at.index(text.len() + 1);
                if change < 3 || at == text.len() {
                    text.insert(at, piece);
                } else if change == 3 && text.len() > 1 {
                    text.remove(at);
                } else if let Some(old) = text.get_mut(at) {
                    *old = piece;
                }
            }
            text
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 4096, failure_persistence: None, ..ProptestConfig::default() })]

        #[test]
        fn cp28_changed_text_loads_something(pieces in hard()) {
            let text = pieces.concat();
            for shown in [harmless(&text), drawn(&text), code(&text), fenced(&text)] {
                prop_assert_eq!(loading(&shown), None, "{:?}", shown);
                prop_assert_eq!(&harmless(&shown), &shown);
            }
            // A `\` more is all that it costs, and it does not matter how the text comes.
            let bare = |text: &str| text.replace('\\', "");
            prop_assert_eq!(bare(&harmless(&text)), bare(&text));
            let mut fetch = Fetch::default();
            let cut: String = pieces.iter().map(|piece| fetch.pass(piece)).collect();
            prop_assert_eq!(cut + &fetch.end(), harmless(&text));
            let mut marks = Marks::default();
            let cut: String = pieces.iter().map(|piece| marks.push(piece)).collect();
            prop_assert_eq!(cut + &marks.end(), drawn(&text));
        }
    }
}
