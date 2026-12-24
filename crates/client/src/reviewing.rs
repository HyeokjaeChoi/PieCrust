//! What both UIs do with a diff: find its files and hunks, say what a discard of one takes, keep
//! which hunks were seen, and keep the comments on its lines until they are sent.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use piecrust_core::FilePath;
use piecrust_protocol::Changes;
use piecrust_protocol::review::{Discard, Hunk};

/// Longer lines arrive broken into pieces of this many characters. Only the first piece has the
/// sign. (`MAX_LINE` of `piecrust_policy::display`.)
const PIECE: usize = 4096;

/// One file of a diff, in the order of the diff.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changed {
    /// As the diff writes it.
    pub name: String,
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

/// The files of a diff as git writes it.
pub fn read(changes: &Changes) -> Vec<Changed> {
    let mut files: Vec<Changed> = Vec::new();
    // Lines of the old and the new file that the current hunk still has, and the next of each.
    let (mut old, mut new) = (0_u32, 0_u32);
    let (mut next_old, mut next_new) = (0_u32, 0_u32);
    let mut full = false;
    for text in changes.diff.as_str().split('\n') {
        let continued = full;
        full = text.len() >= PIECE && text.chars().count() >= PIECE;
        let file = files.last_mut();
        if continued {
            let part = file.and_then(|file| file.hunks.last_mut());
            if let Some(line) = part.and_then(|part| part.lines.last_mut()) {
                line.text.push_str(text);
            }
            continue;
        }
        if old > 0 || new > 0 {
            let Some(part) = file.and_then(|file| file.hunks.last_mut()) else {
                continue;
            };
            let mut letters = text.chars();
            // Also the empty rest after the last line end.
            let Some(sign @ (' ' | '+' | '-')) = letters.next() else {
                continue;
            };
            let (in_old, in_new) = (sign != '+', sign != '-');
            part.lines.push(Line {
                sign,
                text: letters.as_str().to_owned(),
                old: if in_old { next_old } else { 0 },
                new: if in_new { next_new } else { 0 },
            });
            old = old.saturating_sub(in_old.into());
            new = new.saturating_sub(in_new.into());
            next_old = next_old.saturating_add(in_old.into());
            next_new = next_new.saturating_add(in_new.into());
            continue;
        }
        if let Some(names) = text.strip_prefix("diff --git ") {
            files.push(Changed {
                name: named(names).to_owned(),
                ..Changed::default()
            });
            continue;
        }
        let Some(file) = file else { continue };
        let mode = |word: &str| u32::from_str_radix(word, 8).ok();
        if let Some(to) = text.strip_prefix("rename to ") {
            (file.name, file.moved) = (to.to_owned(), true);
        } else if let Some(was) = text.strip_prefix("old mode ") {
            file.mode = mode(was);
        } else if let Some(was) = text.strip_prefix("deleted file mode ") {
            (file.mode, file.deleted) = (mode(was), true);
        } else if text.starts_with("new file mode ") {
            file.new_file = true;
        } else if let Some(index) = text.strip_prefix("index ") {
            let mut words = index.split(' ');
            let blobs = words.next().and_then(|both| both.split_once(".."));
            file.blobs = blobs.map(|(old, new)| (old.to_owned(), new.to_owned()));
            // It stands here only if it is the same on both sides.
            file.mode = words.next().and_then(mode).or(file.mode);
        } else if let Some((hunk, first)) = header(text) {
            (old, new) = (hunk.old.1, hunk.new.1);
            (next_old, next_new) = first;
            file.hunks.push(Part {
                hunk,
                lines: Vec::new(),
            });
        }
    }
    if let Some(last) = files.last_mut() {
        last.cut = changes.cut.is_some() || old > 0 || new > 0;
    }
    files
}

/// `a/x b/x` holds the path twice, also one with spaces. git quotes a path that no line holds.
fn named(both: &str) -> &str {
    let length = both.len().saturating_sub(5) / 2;
    let path = both.get(2..2 + length);
    let same = path.filter(|path| both == format!("a/{path} b/{path}"));
    same.unwrap_or(both)
}

/// `@@ -3,7 +4,9 @@ fn main()`: seven old lines from line 3 on, nine new ones from line 4 on. A
/// missing count means one. With it, the numbers of the first line of each side.
fn header(line: &str) -> Option<(Hunk, (u32, u32))> {
    let mut ranges = line.strip_prefix("@@ -")?.splitn(3, ' ');
    let range = |range: &str| -> Option<(u32, u32)> {
        let (start, count) = range.split_once(',').unwrap_or((range, "1"));
        Some((start.parse().ok()?, count.parse().ok()?))
    };
    let old = range(ranges.next()?)?;
    let new = range(ranges.next()?.strip_prefix('+')?)?;
    ranges.next()?.starts_with("@@").then_some(())?;
    Some((Hunk { old, new }, (old.0, new.0)))
}

impl Changed {
    /// What throws away this file, or one of its hunks, as it is shown. `None` if it cannot be
    /// done from here.
    pub fn discard(&self, hunk: Option<usize>) -> Option<Discard> {
        // git quotes the name, or it is not all on the screen.
        if self.name.starts_with("diff --git ") || self.name.starts_with('"') || self.cut {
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
            path: FilePath::new(&self.name)?,
            blobs: self.blobs.clone(),
            mode: self.mode.filter(|_| !self.new_file),
            hunk,
        })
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

/// The hunks that the user has looked through. A hunk that changes is not seen any more.
#[derive(Debug, Default)]
pub struct Seen(BTreeSet<(String, Vec<(char, String)>)>);

fn key(file: &Changed, part: &Part) -> (String, Vec<(char, String)>) {
    (file.name.clone(), quoted(&part.lines))
}

fn quoted(lines: &[Line]) -> Vec<(char, String)> {
    let each = |line: &Line| (line.sign, line.text.clone());
    lines.iter().map(each).collect()
}

impl Seen {
    pub fn has(&self, file: &Changed, hunk: usize) -> bool {
        let part = file.hunks.get(hunk);
        part.is_some_and(|part| self.0.contains(&key(file, part)))
    }

    /// Marks it, or takes the mark away.
    pub fn toggle(&mut self, file: &Changed, hunk: usize) {
        let Some(part) = file.hunks.get(hunk) else {
            return;
        };
        let key = key(file, part);
        if !self.0.remove(&key) {
            self.0.insert(key);
        }
    }

    /// How many of the hunks of these files are seen, and how many there are.
    pub fn count(&self, files: &[Changed]) -> (usize, usize) {
        let each = files.iter().flat_map(|file| {
            let parts = file.hunks.iter();
            parts.map(move |part| self.0.contains(&key(file, part)))
        });
        each.fold((0, 0), |(seen, all), is| (seen + usize::from(is), all + 1))
    }
}

/// A comment on one line or some lines of one hunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    pub path: String,
    /// The lines that it is about, with their signs.
    pub quote: Vec<(char, String)>,
    /// The numbers of the first and the last of them, after the changes. Before them, if all of
    /// the lines are taken out.
    pub lines: (u32, u32),
    pub removed: bool,
    pub note: String,
    /// The diff does not have these lines any more.
    pub gone: bool,
}

impl Comment {
    /// `src/a.rs:3-5`
    pub fn place(&self) -> String {
        let (first, last) = self.lines;
        let lines = match first == last {
            true => first.to_string(),
            false => format!("{first}-{last}"),
        };
        format!("{}:{lines}", self.path)
    }
}

/// The numbers of the first and the last line that has one on this side.
fn numbers(lines: &[Line], side: impl Fn(&Line) -> u32) -> Option<(u32, u32)> {
    let mut numbers = lines.iter().map(side).filter(|number| *number > 0);
    let first = numbers.next()?;
    Some((first, numbers.next_back().unwrap_or(first)))
}

fn placed(lines: &[Line]) -> ((u32, u32), bool) {
    match numbers(lines, |line| line.new) {
        Some(new) => (new, false),
        None => (numbers(lines, |line| line.old).unwrap_or_default(), true),
    }
}

/// The comments that wait to be sent, in the order in which they were written.
#[derive(Debug, Default)]
pub struct Comments(pub Vec<Comment>);

impl Comments {
    /// Writes one on the lines between `from` and `to` of one hunk, in either order.
    pub fn add(&mut self, file: &Changed, hunk: usize, from: usize, to: usize, note: &str) {
        let (from, to) = (from.min(to), from.max(to));
        let lines = file.hunks.get(hunk);
        let lines = lines.and_then(|part| {
            part.lines
                .get(from..=to.min(part.lines.len().checked_sub(1)?))
        });
        let (Some(lines), note) = (lines, note.trim()) else {
            return;
        };
        if note.is_empty() {
            return;
        }
        let (numbers, removed) = placed(lines);
        self.0.push(Comment {
            path: file.name.clone(),
            quote: quoted(lines),
            lines: numbers,
            removed,
            note: note.to_owned(),
            gone: false,
        });
    }

    /// Looks for the lines of each in a new diff: the same lines of the same file, the nearest to
    /// where they were.
    pub fn follow(&mut self, files: &[Changed]) {
        for comment in &mut self.0 {
            let file = files.iter().find(|file| file.name == comment.path);
            let parts = file.into_iter().flat_map(|file| &file.hunks);
            let found = parts
                .flat_map(|part| part.lines.windows(comment.quote.len().max(1)))
                .filter(|lines| quoted(lines) == comment.quote)
                .map(placed)
                .min_by_key(|((first, _), _)| first.abs_diff(comment.lines.0));
            comment.gone = found.is_none();
            if let Some((lines, removed)) = found {
                (comment.lines, comment.removed) = (lines, removed);
            }
        }
    }

    /// All of them as one message.
    pub fn message(&self) -> String {
        let count = self.0.len();
        let mut message = format!("바뀐 내용을 보고 남기는 의견 {count}개입니다.\n");
        for (at, comment) in self.0.iter().enumerate() {
            let mut about = String::new();
            if comment.removed {
                about.push_str(" (지운 줄, 번호는 바꾸기 전)");
            }
            if comment.gone {
                about.push_str(" (지금 diff에는 없는 줄)");
            }
            let code: String = comment
                .quote
                .iter()
                .map(|(sign, text)| format!("{sign}{text}\n"))
                .collect();
            // Longer than any run in the code.
            let mut fence = "```".to_owned();
            while code.contains(&fence) {
                fence.push('`');
            }
            let at = at + 1;
            let place = comment.place();
            let note = &comment.note;
            let _in_memory = write!(
                message,
                "\n{at}. {place}{about}\n{fence}diff\n{code}{fence}\n{note}\n"
            );
        }
        message
    }
}

#[cfg(test)]
#[expect(clippy::indexing_slicing, reason = "a test may panic")]
mod tests {
    use piecrust_core::Text;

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

    fn changes(diff: &str, cut: bool) -> Changes {
        Changes {
            diff: Text::new(diff),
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

    #[test]
    fn cp12_comment_is_sent_for_other_lines() {
        let files = read(&changes(DIFF, false));
        let file = &files[0];
        assert_eq!(file.find(true, 2), Some((0, 1)));
        assert_eq!(file.find(false, 11), Some((1, 1)));
        assert_eq!(file.find(false, 0), None);
        let mut comments = Comments::default();
        comments.add(file, 0, 2, 1, " 왜 바꿨나요? ");
        comments.add(file, 0, 1, 1, "지운 줄");
        comments.add(file, 1, 1, 9, "```\n");
        comments.add(file, 1, 1, 1, "  ");
        comments.add(file, 7, 0, 0, "x");
        let places: Vec<String> = comments.0.iter().map(Comment::place).collect();
        assert_eq!(
            places,
            ["a b/한 글.rs:2", "a b/한 글.rs:2", "a b/한 글.rs:11-12"]
        );
        assert_eq!(
            comments.0[0].quote,
            [('-', "two".into()), ('+', "TWO".into())]
        );
        assert!(comments.0[1].removed && !comments.0[0].removed);
        // Five lines came in above, and the second hunk is gone.
        let moved = DIFF
            .replace("@@ -1,3 +1,3 @@", "@@ -1,3 +6,3 @@")
            .replace("+-- x", "+-- y");
        comments.follow(&read(&changes(&moved, false)));
        assert_eq!(comments.0[0].place(), "a b/한 글.rs:7");
        assert_eq!((comments.0[0].gone, comments.0[2].gone), (false, true));
        assert_eq!(comments.0[2].place(), "a b/한 글.rs:11-12");
        let message = comments.message();
        assert!(message.contains("의견 3개"));
        assert!(message.contains("1. a b/한 글.rs:7\n```diff\n-two\n+TWO\n```\n왜 바꿨나요?\n"));
        assert!(message.contains("2. a b/한 글.rs:2 (지운 줄, 번호는 바꾸기 전)\n"));
        assert!(message.contains(
            "3. a b/한 글.rs:11-12 (지금 diff에는 없는 줄)\n```diff\n+-- x\n eleven\n```\n```\n"
        ));
        comments.0.truncate(1);
        comments.0[0].quote = vec![('+', "```".into())];
        assert!(comments.message().contains("````diff\n+```\n````\n"));
    }

    #[test]
    fn cp12_changed_hunk_stays_seen() {
        let files = read(&changes(DIFF, false));
        let mut seen = Seen::default();
        seen.toggle(&files[0], 0);
        seen.toggle(&files[0], 1);
        seen.toggle(&files[0], 1);
        assert!(seen.has(&files[0], 0) && !seen.has(&files[0], 1));
        assert_eq!(seen.count(&files), (1, 4));
        let other = read(&changes(&DIFF.replace("+TWO", "+Two"), false));
        assert!(!seen.has(&other[0], 0));
    }
}
