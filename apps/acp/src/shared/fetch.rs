//! Nothing that an editor draws may load anything by itself: an address would go out that no
//! approval of a domain has seen, with whatever is written in it.
//!
//! This looks at the characters alone and never asks what is code, because each reader of Markdown
//! answers that in another way. A `\` goes where all of them, and a browser that gets the text as
//! it is, should no longer see an image, the address of one, or a tag that loads. In code it is seen.
//!
//! A tag is judged where it begins, as a browser would read it. Where a reader may hand on only a
//! part of one, it has to end in its line with no `>` before its end, because such a part ends with
//! a line or with a `>`. Behind that a browser would go on in words that the reader has changed, in
//! which `\=` and `&#61;` are a `=`. That is so where a line begins with a `<`, up to the next empty
//! one, and behind a `<!` or a `<?`.

/// Tags that load, or run something that may.
const TAGS: [&str; 20] = [
    "img", "image", "picture", "source", "video", "audio", "track", "iframe", "frame", "object",
    "embed", "applet", "link", "style", "script", "svg", "input", "meta", "base", "math",
];
/// Bytes of a name that is looked at. A longer one counts as one that loads.
const LONGEST_NAME: usize = 64;
/// Those of the others that begin what no empty line ends.
const LASTING: [&str; 2] = ["pre", "textarea"];
/// Those behind which some hand on most of a text as it is, but without each `\` before a mark.
const RAW: [&str; 3] = ["pre", "code", "kbd"];
/// Bytes in which a tag has to end.
const LONGEST_TAG: usize = 1024;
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

/// One text that comes in pieces.
pub(crate) struct Fetch {
    /// The begin of what may be a tag.
    held: String,
    last: char,
    /// Whether that is a `]`, or blanks behind one: the oldest reader takes those too.
    behind: bool,
    /// Whether a `!` was just there, and whether a `![` was.
    bang: (bool, bool),
    /// There was one, which a `](` may end, until a line of nothing but blanks.
    image: bool,
    empty: bool,
    /// Nothing but marks and blanks was in this line, so that a `<` begins what is handed on.
    start: bool,
    /// Only a part of a tag may be handed on, here and up to an empty line, or for ever.
    parts: bool,
    lasting: bool,
    raw: bool,
    /// There was a `{` in this line. Some take what follows for attributes, of a heading or of
    /// anything else.
    brace: bool,
    /// The last word, which may be an attribute, and the `\` behind it.
    word: String,
    strokes: usize,
    /// Where a browser is in a tag that was let through, and whether a line has only had `>` and
    /// blanks so far.
    place: Option<Place>,
    tag_start: bool,
}

impl Default for Fetch {
    fn default() -> Self {
        Self {
            held: String::new(),
            last: '\n',
            behind: false,
            bang: (false, false),
            image: false,
            empty: true,
            start: true,
            parts: false,
            lasting: false,
            raw: false,
            brace: false,
            word: String::new(),
            strokes: 0,
            place: None,
            tag_start: true,
        }
    }
}

impl Fetch {
    pub(crate) fn pass(&mut self, piece: &str) -> String {
        self.go(piece, None)
    }

    /// The rest of it, behind which something may still come.
    pub(crate) fn end(&mut self) -> String {
        self.go("", Some(true))
    }

    /// Whether the next text may stand in what this one has begun.
    pub(crate) fn is_open(&self) -> bool {
        self.lasting || self.raw
    }

    /// Something else came in between, in which anything may have begun.
    pub(crate) fn lose(&mut self) {
        (self.image, self.behind, self.brace) = (true, true, true);
        (self.start, self.lasting, self.raw) = (true, true, true);
        (self.last, self.bang) = (']', (true, true));
    }

    /// `rest` says what a tag is whose end does not come, or that more will.
    fn go(&mut self, piece: &str, rest: Option<bool>) -> String {
        let text = std::mem::take(&mut self.held) + piece;
        let mut out = String::with_capacity(text.len());
        for (at, next) in text.char_indices() {
            let mut before = "";
            if next == '<' {
                let behind = text.get(at + 1..).unwrap_or_default();
                let parts = self.parts || self.lasting || self.start;
                let rest = if parts { rest.map(|_| true) } else { rest };
                let Some(loads) = tag(behind, parts, self.raw, rest) else {
                    self.held = text.get(at..).unwrap_or_default().to_owned();
                    break;
                };
                if loads {
                    // `<<EOF` of a shell means the same with a blank, and another thing with a `\`.
                    // Inside a tag (or after text we did not see) a blank could end a name or value.
                    let stop = if self.last == '<' && self.place.is_none() && !self.lasting {
                        ' '
                    } else {
                        '\\'
                    };
                    for next in [next, stop] {
                        out.push(next);
                        self.see(next);
                    }
                    continue;
                }
                let odd = behind.starts_with(['!', '?']);
                let html = |c: char| c == '/' || c.is_ascii_alphabetic();
                self.parts |= odd || self.start && behind.starts_with(html);
                self.raw |= is_named(name(behind), &RAW);
                self.lasting |= self.start && (odd || is_named(name(behind), &LASTING));
                if behind.starts_with(|c: char| c.is_ascii_alphabetic()) {
                    self.place.get_or_insert(Place::Name);
                }
            } else {
                before = self.before(next);
            }
            for next in before.chars().chain([next]) {
                out.push(next);
                self.see(next);
            }
        }
        out
    }

    /// What has to stand before this, which would complete something that loads.
    fn before(&self, next: char) -> &'static str {
        let is_bad = match next {
            '(' => self.behind && self.image,
            // The address of an image may stand anywhere in the text.
            ':' => self.last == ']',
            // Some take the address of an image within two brackets.
            '[' => self.bang.1,
            // Some look for attributes when one `\` is gone.
            '=' if self.brace && self.strokes < 2 && is_loading(&self.word) => {
                return if self.strokes == 0 { "\\\\" } else { "\\" };
            }
            _ => false,
        };
        if is_bad { "\\" } else { "" }
    }

    fn see(&mut self, next: char) {
        self.bang = match next {
            '!' => (true, false),
            // Some take the `\` away again.
            '\\' => (self.bang.0, false),
            '[' => (false, self.bang.0),
            _ => (false, false),
        };
        self.image |= self.bang.1;
        if next == '\n' {
            self.image &= !self.empty;
            self.parts &= !self.empty;
            (self.empty, self.start, self.brace) = (true, true, false);
        } else {
            // Of a letter, only the one in the box of a task.
            let task = self.last == '[' && matches!(next, 'x' | 'X');
            self.start &= task || !next.is_alphabetic();
            self.empty &= matches!(next, ' ' | '\t');
            self.brace |= next == '{';
        }
        if next == '\\' {
            self.strokes += 1;
        } else {
            if next.is_alphanumeric() || "-_:".contains(next) {
                if self.strokes > 0 {
                    self.word.clear();
                }
                self.word.push(next);
            } else {
                self.word.clear();
            }
            self.strokes = 0;
        }
        self.behind = next == ']' || self.behind && next.is_whitespace();
        self.last = next;
        let tag_start = self.tag_start;
        self.tag_start = next == '\n' || tag_start && (next == '>' || next.is_ascii_whitespace());
        if let Some(place) = self.place {
            let blank = self.tag_start || next.is_ascii_whitespace();
            self.place = step_place(place, next, blank);
        }
    }
}

/// Whether the name behind a `<` is that of a tag that loads. `None` if more of it has to come.
pub(crate) fn loads(behind: &str, more: bool) -> Option<bool> {
    let name = name(behind);
    if name.len() > LONGEST_NAME {
        return Some(true);
    }
    if name.len() == behind.len() && more {
        return None;
    }
    Some(is_named(name, &TAGS))
}

fn name(behind: &str) -> &str {
    let rest = behind.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == ':');
    behind.strip_suffix(rest).unwrap_or_default()
}

/// Whether this is one of those, whatever stands before a `:` in it.
fn is_named(name: &str, all: &[&str]) -> bool {
    let name = name.rsplit(':').next().unwrap_or_default();
    all.iter().any(|one| name.eq_ignore_ascii_case(one))
}

/// Where a browser is in a tag.
#[derive(Clone, Copy)]
enum Place {
    Name,
    /// Before the name of an attribute.
    Before,
    Attribute,
    /// Behind that, where a `=` may still come.
    After,
    Value,
    Bare,
    Quoted(char),
}

/// Next place in a start tag, or `None` when a `>` closes it.
fn step_place(place: Place, next: char, blank: bool) -> Option<Place> {
    Some(match (place, next) {
        (Place::Quoted(quote), _) if next == quote => Place::Before,
        (Place::Quoted(quote), _) => Place::Quoted(quote),
        (_, '>') if !blank => return None,
        (Place::Attribute | Place::After, '=') => Place::Value,
        (Place::Value, _) if blank => Place::Value,
        (Place::Value, '"' | '\'') => Place::Quoted(next),
        (Place::Value, _) => Place::Bare,
        (Place::Attribute | Place::After, _) if blank => Place::After,
        (Place::Bare, _) if !blank => Place::Bare,
        _ if blank => Place::Before,
        (_, '/') => Place::Before,
        (Place::Name, _) => Place::Name,
        _ => Place::Attribute,
    })
}

/// Whether the text behind a `<` is a tag that loads, or one that would go on behind the part of it
/// that a reader may hand on, or, in `raw`, with other marks in it. `None` if more has to
/// come, else `rest` is the answer for one that does not end.
fn tag(behind: &str, parts: bool, raw: bool, rest: Option<bool>) -> Option<bool> {
    match behind.chars().next() {
        Some(first) if first.is_ascii_alphabetic() => {}
        Some(_) => return Some(false),
        None => return rest,
    }
    if loads(behind, rest.is_none())? {
        return Some(true);
    }
    let mut place = Place::Name;
    let mut word = String::new();
    let mut start = false;
    let mut stroke = false;
    for (at, next) in behind.char_indices() {
        // Behind a `[` they may take marks for text again, and in quotes other marks may pair the
        // quotes anew.
        if raw && (next == '[' || next == '"' || next == '\'' || stroke && "=>".contains(next)) {
            return Some(true);
        }
        stroke = next == '\\' && !stroke;
        if parts && next == '\n' || at > LONGEST_TAG {
            return Some(true);
        }
        // Where a line begins it may be the mark of a quote, which no browser gets.
        let ends = next == '>' && !start;
        start = next == '\n' || start && (next == '>' || next.is_ascii_whitespace());
        let blank = start || next.is_ascii_whitespace();
        if matches!(place, Place::Quoted(_)) {
            if parts && next == '>' {
                return Some(true);
            }
            let Some(next_place) = step_place(place, next, blank) else {
                return Some(false);
            };
            place = next_place;
            continue;
        }
        if ends {
            return Some(false);
        }
        if matches!(place, Place::Attribute | Place::After) && next == '=' && is_loading(&word) {
            return Some(true);
        }
        let Some(next_place) = step_place(place, next, blank) else {
            return Some(false);
        };
        if matches!(next_place, Place::Attribute) {
            if !matches!(place, Place::Attribute) {
                word.clear();
            }
            word.push(next);
        }
        place = next_place;
    }
    rest
}

fn is_loading(word: &str) -> bool {
    let name = word.rsplit(':').next().unwrap_or_default();
    let name = name.to_ascii_lowercase();
    ATTRIBUTES.contains(&&*name) || name.len() > 2 && name.starts_with("on")
}

/// All of a text that comes at once. Its own output stays as it is.
pub(crate) fn harmless(text: &str) -> String {
    let mut fetch = Fetch::default();
    fetch.go(text, Some(false))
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
            ("<div STYLE\t = x>", "<\\div STYLE\t = x>"),
            ("<a/xlink:href='x'>", r"<\a/xlink:href='x'>"),
            ("<a b='c'onfocus=x>", r"<\a b='c'onfocus=x>"),
            ("<a b='c' \t/style=x>", "<\\a b='c' \t/style=x>"),
            ("<a b=c\" src=x>", "<\\a b=c\" src=x>"),
            ("<a= b='c' src=x>", r"<\a= b='c' src=x>"),
            ("<a =='c' src=x>", r"<\a =='c' src=x>"),
            ("<a <b src=x>", r"<\a <\b src=x>"),
            ("<IMG>", r"<\IMG>"),
            ("<a= 'b src=x'>", r"<\a= 'b src=x'>"),
            ("<a = 'b src=x'>", r"<\a = 'b src=x'>"),
            ("> a <i b\n>style=x>", "> a <\\i b\n>style=x>"),
            // A reader may go on in it with words of its own making.
            ("<i b", r"<\i b"),
            ("<b>a</b>\na <i b\nc>", "<b>a</b>\na <\\i b\nc>"),
            (r#"a <?> <i b="?>" c>"#, r#"a <?> <\i b="?>" c>"#),
            ("<!--\n\na <i b\nc>", "<!--\n\na <\\i b\nc>"),
            (
                "<pre></pre><i a\n  style&#61;x>",
                "<pre></pre><\\i a\n  style&#61;x>",
            ),
            ("> <i a\n> style=x>", "> <\\i a\n> style=x>"),
            (r#"<?> <i a="?>" style\=x>"#, r#"<?> <\i a="?>" style\=x>"#),
            ("<i a='b\n\n' src=x>", "<\\i a='b\n\n' src=x>"),
            (
                "<!-- <i a=\"-->\" style\\=x>",
                "<!-- <\\i a=\"-->\" style\\=x>",
            ),
            ("- [x] <pre>\n\na <i b\n", "- [x] <pre>\n\na <\\i b\n"),
            ("a <i b\n\n> c\n> style=x>", "a <\\i b\n\n> c\n> style=x>"),
            (r"<code>a <i b style\=x>", r"<code>a <\i b style\=x>"),
            (r"a <kbd> <i b\> src=x", r"a <kbd> <\i b\> src=x"),
            ("a <kbd> <i b[c=' src=x '>", "a <kbd> <\\i b[c=' src=x '>"),
            // The same for a shell.
            ("cat <<EOF\nstyle=x", "cat << EOF\nstyle=x"),
            // Inside a tag a blank would end the name or value before it.
            ("<div<<style=x>", r"<div<<\style=x>"),
            ("<i<<style=x>", r"<i<<\style=x>"),
            ("<div title<<style=x>", r"<div title<<\style=x>"),
            ("<div a=b<<style=x>", r"<div a=b<<\style=x>"),
            ("x <a b=\"> <<img src=x>\">", r#"x <a b="> <<\img src=x>">"#),
            (
                "<a b=\"x\"> cat <<EOF\nstyle=x",
                "<a b=\"x\"> cat << EOF\nstyle=x",
            ),
            // Behind a raw tag, quotes may pair anew when another reader turns marks inside them.
            (
                "a <code> <i = b=\"`\" c`=\" style=x \">",
                "a <code> <\\i = b=\"`\" c`=\" style=x \">",
            ),
            (
                "a <kbd> <i b='https://a/'c=' style=x '>",
                "a <kbd> <\\i b='https://a/'c=' style=x '>",
            ),
            (
                "a <pre><i b=\"`\"`=\" style=x \">",
                "a <pre><\\i b=\"`\"`=\" style=x \">",
            ),
            (r"# {a\style=x}", r"# {a\style\\=x}"),
            ("# a {style=x}", r"# a {style\\=x}"),
            (r"# a {.b x:onLoad\=x}", r"# a {.b x:onLoad\\=x}"),
        ] {
            assert_eq!(harmless(text), shown);
            assert_eq!(harmless(shown), shown, "idempotent: {shown:?}");
        }
        // Once more by hand, so that none goes missing.
        let tags = "img image picture source video audio track iframe frame object embed applet \
                    link style script svg input meta base math";
        for name in tags.split_ascii_whitespace() {
            assert_eq!(harmless(&format!("a <{name}>")), format!(r"a <\{name}>"));
        }
        let names = "src srcset srcdoc dynsrc href poster data style background manifest onload";
        for name in names.split_ascii_whitespace() {
            let tag = format!("b {name}=x>");
            assert_eq!(harmless(&format!("a <{tag}")), format!(r"a <\{tag}"));
        }
        // Nothing of this loads.
        for text in [
            "a[i](x); vec![a, b]",
            "![a]\n \t\n[b](u)",
            "Vec<T> </img> <b> <imgs> <div class=\"a\" data-src='b'>",
            "<T> style = 1; a < b; data=2; i <= n; src = 3; Map<String, Data> {a: b}",
            "<a b='c' d=e/> { data = [], a=b, style: 1 }\nsrc=x",
            "a: [b] : c ! [d](e)",
            r#"a<b '\'' "<div class=\"a\">\n""#,
            "for (i = 0; i<n; i++)\nx<n; a << b; a<<b",
            "cat <<EOF > a\n<b>\nEOF\n\ncat <<EOF\nsort <file",
            "let a: Map<String,\n  B> = c <Button\n  a='b>'\n>",
            "<b>\n\na <b c='>'\n> d",
            "a <b c=d/style=x>",
            "a <pre>\n\na <!b>\n\na <i b\nc>",
            r"a <kbd> <i b\\=c>",
        ] {
            assert_eq!(harmless(text), text);
        }
        let long = format!("a <{}>", "a".repeat(99));
        assert!(harmless(&long).starts_with(r"a <\a"));
        // A message may end in one, and the next one goes on.
        let mut fetch = Fetch::default();
        assert_eq!(fetch.pass("a <i b") + &fetch.end(), r"a <\i b");
        fetch.pass("\n<!--");
        assert!(fetch.is_open());
        for text in ["\n\na <b c\n>", r"a <b c\='d'>", "x > a <<EOF\nstyle=x"] {
            let mut fetch = Fetch::default();
            fetch.lose();
            let passed = fetch.pass(text);
            assert!(
                passed.contains(r"a <\b") || passed.contains(r"a <<\EOF"),
                "{text}: {passed}"
            );
        }
        let mut fetch = Fetch::default();
        assert!(!fetch.is_open());
        fetch.pass("a <kbd>");
        assert!(fetch.is_open());
        // In between something else was said, which may have opened anything.
        let mut fetch = Fetch::default();
        fetch.lose();
        assert_eq!(fetch.pass("(v) a](u) src=x"), r"\(v) a]\(u) src\\=x");
        let mut fetch = Fetch::default();
        fetch.lose();
        assert_eq!(fetch.pass(": [a]"), r"\: [a]");
        fetch.lose();
        assert_eq!(fetch.pass("[a] src=x"), r"\[a] src\\=x");
        // A tag waits for its end, but not for ever.
        let mut fetch = Fetch::default();
        assert_eq!(fetch.pass("a <b c='d"), "a ");
        assert_eq!(fetch.pass("'> e"), "<b c='d'> e");
        assert_eq!(fetch.pass("f <a "), "f ");
        assert!(fetch.pass(&"a".repeat(LONGEST_TAG)).starts_with(r"<\a a"));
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
        for (_, inside) in text.lines().filter_map(|line| line.split_once('{')) {
            // What stands before each `=`.
            let names = inside.rsplit_once('=').map_or("", |(names, _)| names);
            let names = names.split('=').filter(|name| !name.ends_with("\\\\"));
            let mut names = names.map(|name| name.trim_end_matches('\\').to_lowercase());
            let is_loading = |name: &String| ATTRIBUTES.iter().any(|it| name.ends_with(it));
            if names.any(|name| is_loading(&name)) {
                return Some(inside.to_owned());
            }
        }
        text.match_indices('<').find_map(|(at, _)| {
            let (before, behind) = text.split_at_checked(at)?;
            let raw = ["<pre", "<code", "<kbd"];
            let raw = raw.iter().any(|name| before.to_lowercase().contains(name));
            let behind = behind.get(1..)?;
            let tag = behind.starts_with(|c: char| c.is_ascii_alphabetic());
            let own = behind.replace("\\\\", "  ");
            let marks = ["\\=", "\\\"", "\\'", "\\>", "[", "\"", "'"];
            let stroke = marks.iter().filter_map(|mark| own.find(mark)).min();
            if tag && raw && stroke < own.find('>') && stroke.is_some() {
                return Some("another tag".to_owned());
            }
            found(behind, may_be_cut(before))
        })
    }

    /// Whether a reader may hand on the beginning of a tag that stands behind this.
    fn may_be_cut(before: &str) -> bool {
        let begins = |line: &str| !line.replace("[x", "[").contains(char::is_alphabetic);
        let tag = |c: char| c.is_alphabetic() || "!?/".contains(c);
        let html = |line: &str| {
            let mut places = line.match_indices('<').map(|(at, _)| line.split_at(at));
            places.any(|(marks, rest)| begins(marks) && rest.chars().nth(1).is_some_and(tag))
        };
        let (above, own) = before.rsplit_once('\n').unwrap_or(("", before));
        let mut cut = false;
        for line in above.split('\n').chain([own]) {
            let lower = line.to_lowercase();
            let lasting = ["<!", "<?", "<pre", "<textarea"];
            if html(line) && lasting.iter().any(|name| lower.contains(name)) {
                return true;
            }
            cut |= html(line) || line.contains("<!") || line.contains("<?");
            cut &= line.contains(|c| c != ' ' && c != '\t');
        }
        cut || begins(own)
    }

    /// What loads in a tag that begins here, or how it goes on where only a part of it is a tag.
    fn found(text: &str, cut: bool) -> Option<String> {
        if !text.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return None;
        }
        // Without the marks of a quote.
        let lines = text.split('\n').enumerate();
        let lines = lines.map(|(at, line)| match at {
            0 => line,
            _ => line.trim_start_matches([' ', '\t', '>']),
        });
        let text = lines.collect::<Vec<_>>().join("\n");
        let open = || cut.then(|| "open tag".to_owned());
        let ends = |c: char| c.is_whitespace() || "/>".contains(c);
        let Some(end) = text.find(ends) else {
            return open();
        };
        let (name, mut rest) = text.split_at(end);
        let name = name.to_lowercase();
        if TAGS.contains(&name.trim_start_matches("svg:")) {
            return Some(name);
        }
        loop {
            let blanks = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
            if cut && rest.strip_suffix(blanks)?.contains('\n') {
                return open();
            }
            rest = blanks;
            if rest.starts_with('>') {
                return None;
            } else if rest.is_empty() {
                return open();
            }
            // The first character belongs to the name, whatever it is.
            let first = rest.chars().next()?.len_utf8();
            let behind = rest.get(first..)?;
            let end = behind.find(|c| ends(c) || c == '=').unwrap_or(behind.len());
            let (name, behind) = rest.split_at(first + end);
            let Some(value) = behind.trim_start().strip_prefix('=') else {
                rest = behind;
                continue;
            };
            let name = name.to_lowercase();
            let name = name.trim_start_matches("xlink:");
            if ATTRIBUTES.contains(&name) || name.len() > 2 && name.starts_with("on") {
                return Some(name.to_owned());
            }
            let value = value.trim_start();
            let quote = ['"', '\'']
                .into_iter()
                .find(|quote| value.starts_with(*quote));
            rest = match quote {
                Some(quote) => match value.get(1..)?.split_once(quote) {
                    Some((inside, _)) if cut && inside.contains(['>', '\n']) => return open(),
                    Some((_, behind)) => behind,
                    None => return open(),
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
    const PIECES: [&str; 66] = [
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
        "<code>",
        "\\=",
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
            let mut fetch = Fetch::default();
            let whole = fetch.pass(&text) + &fetch.end();
            for shown in [&whole, &harmless(&text), &drawn(&text), &code(&text), &fenced(&text)] {
                prop_assert_eq!(loading(shown), None, "{:?}", shown);
                prop_assert_eq!(&harmless(shown), shown);
            }
            // A `\` more, or a blank in `<<a`, is all that it costs, and it does not matter how
            // the text comes.
            let bare = |text: &str| text.replace(['\\', ' '], "");
            prop_assert_eq!(bare(&harmless(&text)), bare(&text));
            let mut fetch = Fetch::default();
            let cut: String = pieces.iter().map(|piece| fetch.pass(piece)).collect();
            prop_assert_eq!(cut + &fetch.end(), whole);
            let mut marks = Marks::default();
            let cut: String = pieces.iter().map(|piece| marks.push(piece)).collect();
            prop_assert_eq!(cut + &marks.end(), drawn(&text));
        }
    }
}
