//! Where the repository is, and what became of the commits and pushes of the session.
//!
//! What a commit says of itself stands behind a line, as output does: whoever made it chose the
//! words, and they may read like ours.

use std::time::{SystemTime, UNIX_EPOCH};

use crossterm::event::KeyEvent;
use piecrust_client::git::{self, Git, Place, Wrote};
use piecrust_client::{Ask, Found};
use piecrust_core::{Session, Source, Sourced, Text};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;

use crate::shared::keys::Key;
use crate::shared::menu::{Does, Entry, Overlay};
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, row, wrap};
use crate::shared::{Reply, keys, theme};

pub(crate) const ENTRY: Entry = Entry {
    names: ["브랜치", "git"],
    key: Some(keys::GIT),
    about: "branch와 이 세션의 commit, push",
    does: Does::Open(|| Box::<Page>::default()),
};

#[derive(Default)]
struct Page {
    found: Option<Result<Box<Git>, Text>>,
    /// Seconds since 1970 when that came.
    now: u64,
    scroll: Scroll,
}

struct Line {
    words: String,
    style: Style,
    /// Its words come from inside.
    quoted: bool,
}

fn line(words: impl Into<String>, style: Style) -> Line {
    Line {
        words: words.into(),
        style,
        quoted: false,
    }
}

fn plain(words: impl Into<String>) -> Line {
    line(words, theme::PLAIN)
}

fn quoted(words: impl Into<String>) -> Line {
    Line {
        quoted: true,
        ..line(words, theme::QUIET)
    }
}

impl Page {
    /// Without a repository there is nothing to ask for.
    fn works(&self) -> bool {
        matches!(self.found, Some(Ok(_)))
    }

    fn lines(&self) -> Vec<Line> {
        let git = match &self.found {
            None => return vec![line("저장소를 읽는 중입니다", theme::QUIET)],
            Some(Err(why)) => return vec![plain(why.as_str())],
            Some(Ok(git)) => git,
        };
        let mut lines: Vec<Line> = git.standing().into_iter().map(plain).collect();
        // What the line before some of them means, too.
        lines.push(line(Git::SOURCE.label(), theme::QUIET));
        lines.push(quoted(Wrote::SOURCE.label()));
        if let Some(why) = &git.stuck {
            let words = format!(
                "새 commit을 아직 저장소로 옮기지 못했습니다: {}",
                why.as_str()
            );
            lines.push(line(words, theme::BAD));
        }

        let title = |lines: &mut Vec<Line>, words: &str, none: Option<&str>| {
            lines.push(plain(""));
            lines.push(line(words, theme::STRONG));
            lines.extend(none.map(|none| line(none, theme::QUIET)));
        };
        let none = git.commits.is_empty();
        let none = none.then_some("이 세션이 만든 commit이 없습니다");
        title(&mut lines, "이 세션의 commit", none);
        for (at, commit) in git.commits.iter().enumerate() {
            self.wrote(at, &commit.wrote, &mut lines);
            lines.push(line(commit.to_string(), theme::QUIET));
            if let Place::Kept(Some(because)) = &commit.place {
                let because = format!("보관한 까닭: {}", because.as_str());
                lines.push(line(because, theme::QUIET));
            }
        }
        if let Some(cut) = &git.cut {
            lines.push(line(cut.as_str(), theme::QUIET));
        }

        let none = git.pushes.is_empty().then_some("승인한 push가 없습니다");
        title(&mut lines, "이 세션의 push", none);
        let pushes = git.pushes.iter();
        lines.extend(pushes.map(|push| plain(push.to_string())));

        if git.kept.is_empty() {
            return lines;
        }
        title(&mut lines, "따로 보관한 commit", Some(git::KEPT));
        for (at, kept) in git.kept.iter().enumerate() {
            self.wrote(at, &kept.wrote, &mut lines);
            lines.push(line(kept.to_string(), theme::QUIET));
            let warning = kept.warning.as_ref();
            lines.extend(warning.map(|warning| line(warning.as_str(), theme::BAD)));
            // A command by itself in its row, so that the terminal copies nothing else.
            lines.extend([kept.look(), kept.take()].map(plain));
        }
        lines.extend(git.rest().map(|rest| line(rest, theme::QUIET)));
        lines
    }

    /// The commit at this place of a list, as far as it speaks for itself.
    fn wrote(&self, at: usize, wrote: &Wrote, lines: &mut Vec<Line>) {
        lines.extend((at > 0).then(|| plain("")));
        lines.push(Line {
            quoted: true,
            ..plain(wrote.subject.as_str())
        });
        lines.push(quoted(format!(
            "{} · {}",
            wrote.age(self.now),
            wrote.changed()
        )));
    }
}

impl Overlay for Page {
    fn title(&self) -> &'static str {
        "브랜치"
    }

    fn ask(&self) -> Option<Ask> {
        Some(Ask::Git)
    }

    fn arrived(&mut self, found: Found) {
        if let Found::Git(found) = found {
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            self.now = now.map_or(0, |now| now.as_secs());
            self.found = Some(found);
        }
    }

    /// Its first rows say it.
    fn source(&self) -> Option<Source> {
        None
    }

    fn hints(&self) -> Vec<Key> {
        let mut hints: Vec<Key> = self.scroll.hint().into_iter().collect();
        if self.works() {
            hints.push(keys::ENTER.to("커밋 요청"));
            hints.push(keys::OLDER.to("PR에 쓸 글 요청"));
        }
        hints
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        if keys::ENTER.is(key) && self.works() {
            Reply::Write(git::ASK_FOR_A_COMMIT)
        } else if keys::OLDER.is(key) && self.works() {
            Reply::Write(git::ASK_FOR_A_PR)
        } else {
            self.scroll.key(key)
        }
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, _session: &Session) {
        let area = indent(area, theme::INDENT);
        let lines = self.lines();
        let mut rows = Vec::new();
        for line in &lines {
            let before = if line.quoted { theme::INDENT } else { 0 };
            let width = area.width.saturating_sub(before);
            wrap(&line.words, 0, width.into(), |start, end| {
                rows.push((line, line.words.get(start..end).unwrap_or_default()));
            });
        }
        // The first row stays empty, as in the other lists.
        self.scroll
            .fit(rows.len(), usize::from(area.height).saturating_sub(1));
        for (at, (line, words)) in self.scroll.shown(&rows) {
            let mut place = row(area, at + 1);
            if line.quoted {
                paint(frame.buffer_mut(), place, theme::QUOTE, theme::QUIET);
                place = indent(place, theme::INDENT);
            }
            paint(frame.buffer_mut(), place, words, line.style);
        }
    }
}
