//! Makes the diff of [`Changes`] safe to draw, and reads it: the one place that says what each of
//! its lines is. Both UIs go by it for what they draw and for what they ask to throw away, and the
//! session process for whether it may.
//!
//! Code inside has chosen the names and the lines. So whatever is in a line of git, what looks like
//! a line of git is one: the rest of a very long line begins with [`REST`]. And a file is named by
//! [`Changes::paths`], not by what is drawn.

use piecrust_core::{FilePath, Text};

use crate::Changes;
use crate::review::{Discard, Hunk};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The first line about a file.
    File,
    /// The other lines that git writes about it: modes, hashes, names.
    About,
    Hunk,
    Added,
    Removed,
    Same,
}

/// One line of the diff, with where it belongs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub kind: Kind,
    /// It goes on from the line above, and is of the same kind.
    pub continued: bool,
    /// Where its text is in the diff, the sign too, but not [`REST`].
    pub start: usize,
    pub end: usize,
    /// Where it stands before and after the changes. 0 where it does not.
    pub old: u32,
    pub new: u32,
    /// The position in [`read`]'s answer, and in the hunks and the lines there. `None` before the
    /// first of each.
    pub file: Option<usize>,
    pub hunk: Option<usize>,
    pub line: Option<usize>,
}

/// One file of a diff, in the order of the diff.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changed {
    /// To be drawn. No two files of a diff have the same.
    pub name: String,
    path: Option<FilePath>,
    blobs: Option<(String, String)>,
    /// At the commit.
    mode: Option<u32>,
    new_file: bool,
    deleted: bool,
    /// Not all of it is in the diff.
    cut: bool,
    /// It had another name at the commit.
    moved: bool,
    pub hunks: Vec<Part>,
}

/// One hunk with its lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub hunk: Hunk,
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// `+`, `-` or a space.
    pub sign: char,
    pub text: String,
    /// Where it stands before and after the changes. 0 where it does not.
    pub old: u32,
    pub new: u32,
}

/// Begins what goes on from the line above. No line of git does.
pub const REST: char = '…';
/// Characters before a line goes on below. [`Text`] breaks one of more than 4096, marks not
/// counted, and nobody could tell those pieces from lines.
const LINE: usize = 4000;

/// What `git diff` wrote, as [`Changes::diff`] and [`Changes::paths`] hold it.
pub fn shown(raw: &[u8]) -> (Text, Vec<Option<FilePath>>) {
    let (mut diff, mut paths) = (String::with_capacity(raw.len()), Vec::new());
    // Git's own lines about a file, before the first hunk.
    let mut about = false;
    for line in raw.split_inclusive(|byte| *byte == b'\n') {
        let (line, end) = match line.strip_suffix(b"\n") {
            Some(line) => (line, "\n"),
            None => (line, ""),
        };
        let mut line = String::from_utf8_lossy(line);
        // Git does not begin a line of a file like this.
        if let Some(names) = line.strip_prefix("diff --git ") {
            paths.push(same(names).and_then(path));
            about = true;
        } else if line.starts_with("@@ ") {
            about = false;
        } else if let Some(to) = line.strip_prefix("rename to ").filter(|_| about)
            && let Some(last) = paths.last_mut()
        {
            *last = path(to);
        }
        if about {
            // The tab ends a name with spaces.
            line = distinct(line.trim_end_matches('\t')).into();
        }
        let text = Text::new(&line.replace(['\u{2028}', '\u{2029}'], "\u{fffd}"));
        let mut length = 0;
        for letter in text.as_str().chars().filter(|letter| *letter != '\n') {
            // A mark stays with its letter.
            if length >= LINE && shows(letter.encode_utf8(&mut [0; 4])) {
                diff.extend(['\n', REST]);
                length = 0;
            }
            diff.push(letter);
            length += 1;
        }
        diff.push_str(end);
    }
    (Text::new(&diff), paths)
}

/// `None` if git had to quote it, or if it is not UTF-8.
fn path(name: &str) -> Option<FilePath> {
    let readable = !name.starts_with('"') && !name.contains(char::REPLACEMENT_CHARACTER);
    FilePath::new(name).filter(|_| readable)
}

/// Whether it is drawn as it is.
fn shows(text: &str) -> bool {
    Text::new(text).as_str() == text
}

/// The same where all of it shows. Otherwise with an escape for what does not, so that two names
/// never look like one.
fn distinct(names: &str) -> String {
    if shows(names) {
        return names.to_owned();
    }
    let letters = names.chars().map(|letter| {
        let own = letter.to_string();
        match shows(&own) {
            true => own,
            false => letter.escape_unicode().to_string(),
        }
    });
    letters.collect()
}

fn next(at: Option<usize>) -> Option<usize> {
    Some(at.map_or(0, |at| at + 1))
}

/// Every line of a diff. The counts of each hunk say where it ends, so that a removed line `-- x`
/// is not taken for a file name. No line within a hunk begins like the first one about a file.
pub fn rows(changes: &Changes) -> Vec<Row> {
    let diff = changes.diff.as_str();
    let mut rows: Vec<Row> = Vec::new();
    if diff.is_empty() {
        return rows;
    }
    // Lines of the old and the new file that the current hunk still has, and the next of each.
    let (mut old, mut new) = (0_u32, 0_u32);
    let (mut next_old, mut next_new) = (0_u32, 0_u32);
    let (mut file, mut hunk, mut line) = (None, None, None);
    let mut start = 0;
    for text in diff.strip_suffix('\n').unwrap_or(diff).split('\n') {
        let end = start + text.len();
        if let (Some(before), true) = (rows.last(), text.starts_with(REST)) {
            rows.push(Row {
                continued: true,
                start: start + REST.len_utf8(),
                end,
                old: 0,
                new: 0,
                ..*before
            });
            start = end + 1;
            continue;
        }
        let kind = if text.starts_with("diff --git ") {
            (file, hunk, line) = (next(file), None, None);
            (old, new) = (0, 0);
            Kind::File
        } else if old > 0 || new > 0 {
            match text.chars().next() {
                Some('+') => Kind::Added,
                Some('-') => Kind::Removed,
                Some(' ') => Kind::Same,
                _ => Kind::About,
            }
        } else if let Some(found) = header(text) {
            (hunk, line) = (next(hunk), None);
            (old, new) = (found.old.1, found.new.1);
            (next_old, next_new) = (found.old.0, found.new.0);
            Kind::Hunk
        } else {
            Kind::About
        };
        let in_old = matches!(kind, Kind::Same | Kind::Removed);
        let in_new = matches!(kind, Kind::Same | Kind::Added);
        if in_old || in_new {
            line = next(line);
        }
        rows.push(Row {
            kind,
            continued: false,
            start,
            end,
            old: if in_old { next_old } else { 0 },
            new: if in_new { next_new } else { 0 },
            file,
            hunk,
            line,
        });
        old = old.saturating_sub(in_old.into());
        new = new.saturating_sub(in_new.into());
        next_old = next_old.saturating_add(in_old.into());
        next_new = next_new.saturating_add(in_new.into());
        start = end + 1;
    }
    rows
}

/// The files of a diff.
pub fn read(changes: &Changes) -> Vec<Changed> {
    let mut files: Vec<Changed> = Vec::new();
    for row in rows(changes) {
        let text = changes.diff.as_str().get(row.start..row.end);
        let text = text.unwrap_or_default();
        if row.kind == Kind::File && !row.continued {
            let names = text.strip_prefix("diff --git ").unwrap_or(text);
            files.push(Changed {
                name: same(names).unwrap_or(names).to_owned(),
                path: changes.paths.get(files.len()).cloned().flatten(),
                ..Changed::default()
            });
            continue;
        }
        let Some(file) = files.last_mut() else {
            continue;
        };
        match row.kind {
            Kind::Added | Kind::Removed | Kind::Same => {
                let Some(part) = file.hunks.last_mut() else {
                    continue;
                };
                let mut letters = text.chars();
                match (part.lines.last_mut(), row.continued) {
                    (Some(line), true) => line.text.push_str(text),
                    _ => part.lines.push(Line {
                        sign: letters.next().unwrap_or(' '),
                        text: letters.as_str().to_owned(),
                        old: row.old,
                        new: row.new,
                    }),
                }
            }
            _ if row.continued => {}
            Kind::Hunk => file.hunks.extend(header(text).map(|hunk| Part {
                hunk,
                lines: Vec::new(),
            })),
            Kind::About | Kind::File => file.about(text),
        }
    }
    for file in &mut files {
        file.cut = !file.hunks.iter().all(Part::is_whole);
    }
    if let Some(last) = files.last_mut() {
        last.cut |= changes.cut.is_some();
    }
    files
}

/// `a/x b/x` holds the path twice, also one with spaces. `None` for two names, or quoted ones.
fn same(both: &str) -> Option<&str> {
    let length = both.len().saturating_sub(5) / 2;
    let path = both.get(2..2 + length);
    path.filter(|path| both == format!("a/{path} b/{path}"))
}

/// `@@ -3,7 +4,9 @@ fn main()`: seven old lines from line 3 on, nine new ones from line 4 on. A
/// missing count means one.
fn header(line: &str) -> Option<Hunk> {
    let mut ranges = line.strip_prefix("@@ -")?.splitn(3, ' ');
    let range = |range: &str| -> Option<(u32, u32)> {
        let (start, count) = range.split_once(',').unwrap_or((range, "1"));
        Some((start.parse().ok()?, count.parse().ok()?))
    };
    let old = range(ranges.next()?)?;
    let new = range(ranges.next()?.strip_prefix('+')?)?;
    ranges.next()?.starts_with("@@").then_some(())?;
    Some(Hunk { old, new })
}

impl Part {
    fn is_whole(&self) -> bool {
        let count = |other: char| self.lines.iter().filter(|line| line.sign != other).count();
        let is = |count: usize, lines: u32| u32::try_from(count) == Ok(lines);
        is(count('+'), self.hunk.old.1) && is(count('-'), self.hunk.new.1)
    }
}

impl Changed {
    fn about(&mut self, text: &str) {
        let mode = |word: &str| u32::from_str_radix(word, 8).ok();
        if let Some(to) = text.strip_prefix("rename to ") {
            (self.name, self.moved) = (to.to_owned(), true);
        } else if let Some(was) = text.strip_prefix("old mode ") {
            self.mode = mode(was);
        } else if let Some(was) = text.strip_prefix("deleted file mode ") {
            (self.mode, self.deleted) = (mode(was), true);
        } else if text.starts_with("new file mode ") {
            self.new_file = true;
        } else if let Some(index) = text.strip_prefix("index ") {
            let mut words = index.split(' ');
            let blobs = words.next().and_then(|both| both.split_once(".."));
            self.blobs = blobs.map(|(old, new)| (old.to_owned(), new.to_owned()));
            // It stands here only if it is the same on both sides.
            self.mode = words.next().and_then(mode).or(self.mode);
        }
    }

    /// What throws away this file, or one of its hunks, as it is shown. `None` if it cannot be
    /// done from here.
    pub fn discard(&self, hunk: Option<usize>) -> Option<Discard> {
        if self.cut {
            return None;
        }
        // A new and a deleted file are one hunk, and it is all of the file.
        let whole = self.new_file || self.deleted;
        let hunk = match hunk {
            Some(at) if !whole => Some(self.hunks.get(at)?.hunk),
            _ => None,
        };
        // All of a moved file would need both names.
        if self.moved && hunk.is_none() {
            return None;
        }
        Some(Discard {
            path: self.path.clone()?,
            blobs: self.blobs.clone(),
            mode: self.mode.filter(|_| !self.new_file),
            hunk,
        })
    }

    /// Whether [`discard`](Self::discard) of this file, or of one of its hunks, is exactly this.
    pub fn offers(&self, what: &Discard) -> bool {
        let hunks = (0..self.hunks.len()).map(Some);
        self.path.as_ref() == Some(&what.path)
            && hunks
                .chain([None])
                .any(|hunk| self.discard(hunk).as_ref() == Some(what))
    }

    /// The hunk and its line with that number, before the change or after it.
    pub fn find(&self, before: bool, number: u32) -> Option<(usize, usize)> {
        let mut parts = self.hunks.iter().enumerate();
        parts.find_map(|(at, part)| {
            let mut lines = part.lines.iter();
            let line = lines.position(|line| {
                let own = if before { line.old } else { line.new };
                number > 0 && own == number
            })?;
            Some((at, line))
        })
    }
}

#[cfg(test)]
#[expect(clippy::indexing_slicing, reason = "a test may panic")]
mod tests {
    use super::*;

    const DIFF: &str = "diff --git a/a b/한 글.rs b/a b/한 글.rs\n\
        index 1111111..2222222 100755\n\
        --- a/a b/한 글.rs\t\n+++ b/a b/한 글.rs\t\n\
        @@ -1,3 +1,3 @@\n one\n-two\n+TWO\n three\n\
        @@ -10,2 +10,3 @@ fn main()\n ten\n+-- x\n eleven\n\\ No newline at end of file\n\
        diff --git a/new b/new\nnew file mode 100644\nindex 0000000..3333333\n\
        --- /dev/null\n+++ b/new\n@@ -0,0 +1 @@\n+n\n\
        diff --git a/gone b/gone\ndeleted file mode 100644\nindex 4444444..0000000\n\
        --- a/gone\n+++ /dev/null\n@@ -1 +0,0 @@\n-g\n\
        diff --git a/run b/run\nold mode 100644\nnew mode 100755\n\
        diff --git \"a/q\\\"\" \"b/q\\\"\"\nindex 1111111..2222222 100644\n";

    fn changes(raw: &str, cut: bool) -> Changes {
        let (diff, paths) = shown(raw.as_bytes());
        Changes {
            diff,
            paths,
            cut: cut.then(|| Text::new("cut")),
            hidden: Some(0),
        }
    }

    #[test]
    fn cp12_discard_names_something_else_than_what_is_shown() {
        let moved = "diff --git a/old b/new\nsimilarity index 90%\nrename from old\nrename to new\n\
            index 1111111..2222222 100644\n--- a/old\n+++ b/new\n@@ -1 +1 @@\n-a\n+b\n";
        let moved = read(&changes(moved, false));
        assert_eq!(moved[0].discard(None), None);
        let hunk = moved[0].discard(Some(0)).unwrap();
        assert_eq!(hunk.path, FilePath::new("new").unwrap());

        let files = read(&changes(DIFF, false));
        let names: Vec<&str> = files.iter().map(|file| &*file.name).collect();
        assert_eq!(names[..4], ["a b/한 글.rs", "new", "gone", "run"]);
        let discard = |at: usize, hunk| files[at].discard(hunk).unwrap();
        let blobs = |old: &str, new: &str| Some((old.to_owned(), new.to_owned()));
        let second = discard(0, Some(1));
        assert_eq!(second.path.as_str(), "a b/한 글.rs");
        assert_eq!(second.blobs, blobs("1111111", "2222222"));
        assert_eq!(second.mode, Some(0o100_755));
        let hunk = Hunk {
            old: (10, 2),
            new: (10, 3),
        };
        assert_eq!(second.hunk, Some(hunk));
        assert_eq!(discard(0, None).hunk, None);
        // A new or a deleted file is discarded as a whole.
        let new = discard(1, Some(0));
        assert_eq!(
            (new.hunk, new.mode, new.blobs),
            (None, None, blobs("0000000", "3333333"))
        );
        let gone = discard(2, Some(0));
        assert_eq!(
            (gone.hunk, gone.mode, gone.blobs),
            (None, Some(0o100_644), blobs("4444444", "0000000"))
        );
        let run = discard(3, None);
        assert_eq!((run.blobs, run.mode), (None, Some(0o100_644)));
        assert_eq!(files[4].discard(None), None);
        assert_eq!(files[0].discard(Some(2)), None);
        // Of a diff that is cut, the last file is not all there.
        let files = read(&changes(DIFF, true));
        assert!(files[0].discard(None).is_some() && files[4].discard(None).is_none());
        let ends = DIFF.find(" eleven").unwrap();
        assert_eq!(
            read(&changes(DIFF.get(..ends).unwrap(), false))[0].discard(None),
            None
        );
    }

    /// A changed file with this line in it, and another one after it.
    fn with(name: &str, line: &str) -> String {
        format!(
            "diff --git a/{name} b/{name}\nindex 1111111..2222222 100644\n--- a/{name}\n+++ b/{name}\n\
             @@ -1,2 +1,2 @@\n {line}\n-old\n+new\n\
             diff --git a/next b/next\nindex 3333333..4444444 100644\n--- a/next\n+++ b/next\n\
             @@ -1 +1 @@\n-n\n+m\n"
        )
    }

    fn paths(files: &[Changed]) -> Vec<Option<&str>> {
        let paths = files.iter().map(|file| file.path.as_ref());
        paths.map(|path| path.map(FilePath::as_str)).collect()
    }

    const FORGED: &str = "x\u{2028}-old\u{2029}+new\u{2028}diff --git a/victim b/victim\u{2028}\
        new file mode 100644\u{2028}index 0000000..5555555\u{2028}@@ -0,0 +1 @@\u{2028}+v";

    #[test]
    fn cp12_line_of_a_file_is_read_as_the_diff_of_another() {
        let parts = "\u{1112}\u{1161}\u{11ab}".repeat(1400);
        let long = |letters: usize| "x".repeat(letters);
        let piece = "diff --git a/victim b/victim";
        let lines = [
            FORGED.to_owned(),
            long(4094),
            long(4095),
            long(4096),
            format!("{}{piece}", long(3999)),
            format!("{}{piece}{}", long(4095), long(9000)),
            parts,
            format!("…{FORGED}\r"),
            String::new(),
        ];
        for line in lines {
            let files = read(&changes(&with("a", &line), false));
            assert_eq!(paths(&files), [Some("a"), Some("next")], "{line:.50}");
            let [part] = &files[0].hunks[..] else {
                panic!("{line:.50}: {:?}", files[0].hunks)
            };
            let signs: String = part.lines.iter().map(|line| line.sign).collect();
            assert_eq!(signs, " -+", "{line:.50}");
            // All of it is there, and as one line.
            let whole = line
                .replace(['\u{2028}', '\u{2029}'], "\u{fffd}")
                .replace('\r', "");
            assert_eq!(part.lines[0].text, whole, "{line:.50}");
            assert!(files[0].discard(Some(0)).is_some());
            let hunk = files[1].discard(Some(0)).unwrap();
            assert_eq!(
                (hunk.path.as_str(), hunk.hunk.unwrap().new),
                ("next", (1, 1))
            );
        }
    }

    #[test]
    fn cp12_two_names_in_a_diff_look_like_one() {
        let names = [
            "a b",
            "a\u{a0}b",
            "a\u{200d} b",
            "a\u{2028}b",
            "a\u{3000}b",
            "a\u{200b}b",
        ];
        let mut shown = std::collections::BTreeSet::new();
        for name in names {
            let files = read(&changes(&with(name, "x"), false));
            assert_eq!(paths(&files), [Some(name), Some("next")]);
            assert!(Text::new(&files[0].name).as_str() == files[0].name);
            assert!(shown.insert(files[0].name.clone()), "{name:?}");
        }
        // A name cannot begin the diff of another file either.
        let name = "n\u{2028}diff --git a/v b/v";
        let files = read(&changes(&with(name, "x"), false));
        assert_eq!(paths(&files), [Some(name), Some("next")]);
        // One that git had to quote has no path, and what cannot be named cannot be discarded.
        let quoted = "diff --git \"a/q\\\"\" \"b/q\\\"\"\nold mode 100644\nnew mode 100755\n";
        let files = read(&changes(quoted, false));
        assert_eq!((paths(&files), files[0].discard(None)), (vec![None], None));
        let raw = b"diff --git a/\xff b/\xff\nold mode 100644\nnew mode 100755\n";
        assert_eq!(super::shown(raw).1, [None]);
    }

    /// The session process takes only what a diff shows.
    #[test]
    fn cp04_discard_that_no_diff_shows_is_offered() {
        let files = read(&changes(DIFF, false));
        let offered = |what: &Discard| files.iter().any(|file| file.offers(what));
        let real = files[0].discard(Some(1)).unwrap();
        assert!(offered(&real) && offered(&files[0].discard(None).unwrap()));
        assert!(offered(&files[3].discard(None).unwrap()));
        let blobs = |old: &str, new: &str| Some((old.to_owned(), new.to_owned()));
        let other = |change: fn(&mut Discard)| {
            let mut other = real.clone();
            change(&mut other);
            other
        };
        let mut wrong = vec![
            other(|what| what.path = FilePath::new("new").unwrap()),
            other(|what| {
                what.hunk = Some(Hunk {
                    old: (10, 3),
                    new: (10, 3),
                })
            }),
            other(|what| what.mode = Some(0o100_644)),
            other(|what| what.mode = None),
            // Without it nobody compares the content.
            other(|what| what.blobs = None),
        ];
        for blobs in [blobs("1111", "2222222"), blobs("4444444", "2222222")] {
            wrong.push(Discard {
                blobs,
                ..real.clone()
            });
        }
        for what in wrong {
            assert!(!offered(&what), "{what:?}");
        }
    }
}
