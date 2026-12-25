//! What both UIs do with a diff: keep which hunks were seen, and the comments on its lines until
//! they are sent.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use piecrust_protocol::diff::{Changed, Line, Part};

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
    use piecrust_protocol::Changes;
    use piecrust_protocol::diff::read;

    use super::*;

    const DIFF: &str = "diff --git a/a b/한 글.rs b/a b/한 글.rs\n\
        index 1111111..2222222 100755\n\
        --- a/a b/한 글.rs\t\n+++ b/a b/한 글.rs\t\n\
        @@ -1,3 +1,3 @@\n one\n-two\n+TWO\n three\n\
        @@ -10,2 +10,3 @@ fn main()\n ten\n+-- x\n eleven\n\\ No newline at end of file\n";

    fn changes(diff: &str, cut: bool) -> Changes {
        Changes {
            diff: Text::new(diff),
            paths: Vec::new(),
            cut: cut.then(|| Text::new("cut")),
            hidden: Some(0),
        }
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
        assert_eq!(seen.count(&files), (1, 2));
        let other = read(&changes(&DIFF.replace("+TWO", "+Two"), false));
        assert!(!seen.has(&other[0], 0));
    }
}
