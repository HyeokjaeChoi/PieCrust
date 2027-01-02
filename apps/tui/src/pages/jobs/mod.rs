//! What the agent left running inside, its explorers and agents, and the host commands that the
//! user approved.
//! What is inside and what is outside stands in sections of its own.
//!
//! What a job inside says of itself is what the code inside chose to say. A job starts one step
//! further in than our titles, its command stays in one row of the list, and what it wrote stands
//! behind a line.

use std::time::{SystemTime, UNIX_EPOCH};

use crossterm::event::KeyEvent;
use piecrust_client::could_not_listen;
use piecrust_client::jobs::{self, Commands, Explorers, Inside, Job};
use piecrust_client::{Ask, Found};
use piecrust_core::{Session, Source, Sourced, Text};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;

use crate::shared::keys::Key;
use crate::shared::menu::{Does, Entry, Overlay};
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, paint_clipped, row, wrap};
use crate::shared::{Reply, keys, theme};

pub(crate) const ENTRY: Entry = Entry {
    names: ["작업", "jobs"],
    key: None,
    about: "안에서 돌린 작업, 탐색자와 에이전트, 호스트 명령",
    does: Does::Open(|| Box::<Page>::default()),
};

/// Lines of output below each job in the list.
const LAST: usize = 2;

/// The host commands as they are drawn. `None` until the first answer.
type Answer<'a> = Option<Result<&'a Commands, &'a Text>>;

/// Which job, so that a list that changed meanwhile does not move the mark to another one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Id {
    Inside(u32),
    Explorer(u32),
    /// Counted from the first that was approved, which later ones do not change.
    Host(usize),
}

#[derive(Default)]
struct Page {
    found: Option<Result<Commands, Text>>,
    /// The jobs as last drawn, and whether each runs.
    drawn: Vec<(Id, bool)>,
    picked: Option<Id>,
    /// One was picked before. If that is gone, no other one is until the user moves the mark: a
    /// key stops it at once.
    began: bool,
    /// All of the picked one, and nothing else.
    open: bool,
    scroll: Scroll,
}

/// What the notes from inside say: the jobs and the explorers.
struct Note<'a>(Result<Inside, &'a str>, Result<Explorers, &'a str>);

struct Line {
    words: String,
    style: Style,
    /// The job that it is a part of.
    of: Option<Id>,
    /// Steps from the left.
    steps: u16,
    /// Behind a line, as what a job wrote.
    quoted: bool,
    /// One row, cut at its end.
    clipped: bool,
}

fn line(words: impl Into<String>, style: Style) -> Line {
    Line {
        words: words.into(),
        style,
        of: None,
        steps: 1,
        quoted: false,
        clipped: false,
    }
}

fn section(lines: &mut Vec<Line>, title: &str, source: Source) {
    lines.push(line(title, theme::STRONG));
    lines.push(line(source.label(), theme::QUIET));
}

/// How it goes, of an explorer after who it is. A failed one says so, and in another colour.
fn standing(id: Id, job: &Job, who: Option<&Text>, now: u64) -> Line {
    let style = if job.failed() {
        theme::BAD
    } else if job.runs() {
        theme::BUSY
    } else {
        theme::QUIET
    };
    let stands = job.standing(now);
    let words = match who {
        Some(who) => format!("{} · {stands}", who.as_str()),
        None => stands,
    };
    Line {
        of: Some(id),
        steps: 3,
        ..line(words, style)
    }
}

fn output(id: Id, words: &str) -> Line {
    Line {
        of: Some(id),
        steps: 3,
        quoted: true,
        ..line(words, theme::QUIET)
    }
}

/// One job or explorer as it stands in the list.
fn brief(lines: &mut Vec<Line>, id: Id, job: &Job, who: Option<&Text>, now: u64) {
    lines.push(Line {
        of: Some(id),
        steps: 2,
        clipped: true,
        ..line(job.command.as_str().replace('\n', " ↵ "), theme::PLAIN)
    });
    lines.push(standing(id, job, who, now));
    let written = job.output.as_str().trim_end();
    let mut last: Vec<&str> = written.lines().rev().take(LAST).collect();
    last.reverse();
    lines.extend(last.into_iter().map(|words| Line {
        clipped: true,
        ..output(id, words)
    }));
}

/// Why the server of a job did not come up, in our words. It is wrapped, never cut.
fn hint(id: Id, job: &Job) -> Option<Line> {
    could_not_listen(job.output.as_str()).map(|words| Line {
        of: Some(id),
        steps: 3,
        ..line(words, theme::QUIET)
    })
}

/// The host commands with what each is picked by.
fn host(commands: &Commands) -> impl Iterator<Item = (Id, &Job)> {
    let all = commands.more + commands.commands.len();
    let each = commands.commands.iter().enumerate();
    each.map(move |(at, job)| (Id::Host(all - 1 - at), job))
}

impl Page {
    /// The picked job, if it runs.
    fn running(&self) -> Option<Id> {
        let is = |(id, runs): &&(Id, bool)| *runs && Some(*id) == self.picked;
        self.drawn.iter().find(is).map(|(id, _)| *id)
    }

    fn list(&self, inside: &Note<'_>, found: Answer<'_>, now: u64) -> Vec<Line> {
        let Note(inside, explorers) = inside;
        let mut lines = Vec::new();
        section(&mut lines, "샌드박스 안의 작업", Inside::SOURCE);
        match inside {
            Err(why) => lines.push(line(*why, theme::PLAIN)),
            Ok(Inside(jobs)) if jobs.is_empty() => {
                lines.push(line("안에서 돌린 작업이 없습니다", theme::PLAIN));
            }
            Ok(Inside(jobs)) => {
                for (id, job) in jobs {
                    brief(&mut lines, Id::Inside(*id), job, None, now);
                    lines.extend(hint(Id::Inside(*id), job));
                }
            }
        }
        lines.push(line(jobs::NOT_ALL, theme::QUIET));
        if cfg!(target_os = "macos") {
            lines.push(line(jobs::ONLY_NODE_SERVERS, theme::QUIET));
        }

        lines.push(line("", theme::PLAIN));
        section(&mut lines, "탐색자와 에이전트", Explorers::SOURCE);
        lines.push(line(jobs::EXPLORERS_ARE, theme::QUIET));
        match explorers {
            Err(why) => lines.push(line(*why, theme::PLAIN)),
            Ok(explorers) => {
                lines.extend(explorers.limited().map(|why| line(why, theme::BUSY)));
                if explorers.each.is_empty() {
                    lines.push(line("띄운 것이 없습니다", theme::PLAIN));
                }
                for (id, one) in &explorers.each {
                    brief(
                        &mut lines,
                        Id::Explorer(*id),
                        &one.job,
                        Some(&one.brief),
                        now,
                    );
                }
            }
        }

        lines.push(line("", theme::PLAIN));
        section(&mut lines, "승인한 호스트 명령", Commands::SOURCE);
        let commands = match found {
            None => {
                lines.push(line("호스트 명령을 읽는 중입니다", theme::QUIET));
                return lines;
            }
            Some(Err(why)) => {
                lines.push(line(why.as_str(), theme::PLAIN));
                return lines;
            }
            Some(Ok(commands)) => commands,
        };
        if commands.commands.is_empty() && commands.more == 0 {
            lines.push(line("승인한 호스트 명령이 없습니다", theme::PLAIN));
        }
        for (id, job) in host(commands) {
            brief(&mut lines, id, job, None, now);
        }
        if commands.more > 0 {
            let more = format!("앞선 {}개는 생략했습니다", commands.more);
            lines.push(line(more, theme::QUIET));
        }
        if commands.running() > 0 {
            lines.push(line(jobs::STOPS_WITH_THE_RUN, theme::QUIET));
        }
        lines
    }

    /// All of the picked job.
    fn whole(&self, inside: &Note<'_>, found: Answer<'_>, now: u64) -> Vec<Line> {
        let Note(inside, explorers) = inside;
        let commands = found.and_then(Result::ok);
        let found = match self.picked {
            Some(id @ Id::Inside(number)) => inside.as_ref().ok().and_then(|Inside(jobs)| {
                let job = jobs.iter().find(|(other, _)| *other == number);
                job.map(|(_, job)| (id, job, None, Inside::SOURCE))
            }),
            Some(id @ Id::Explorer(number)) => explorers.as_ref().ok().and_then(|explorers| {
                let one = explorers.each.iter().find(|(other, _)| *other == number);
                one.map(|(_, one)| (id, &one.job, Some(&one.who), Explorers::SOURCE))
            }),
            Some(picked) => commands.and_then(|commands| {
                let job = host(commands).find(|(id, _)| *id == picked);
                job.map(|(id, job)| (id, job, None, Commands::SOURCE))
            }),
            None => None,
        };
        let Some((id, job, who, source)) = found else {
            return Vec::new();
        };
        let mut lines = vec![line(source.label(), theme::QUIET)];
        // A command of many lines cannot look like lines of ours behind the line.
        lines.push(Line {
            style: theme::PLAIN,
            steps: 2,
            ..output(id, job.command.as_str())
        });
        lines.push(standing(id, job, who, now));
        let written = job.output.as_str().trim_end();
        lines.extend((!written.is_empty()).then(|| output(id, written)));
        if let Id::Inside(_) = id {
            lines.extend(hint(id, job));
        }
        lines
    }

    /// Has the picked job on the screen, and what is above the first and below the last one.
    fn follow(&mut self, rows: &[(&Line, &str)]) {
        let is = |(line, _): &(&Line, &str)| line.of.is_some() && line.of == self.picked;
        let (Some(head), Some(tail)) = (rows.iter().position(is), rows.iter().rposition(is)) else {
            return;
        };
        let first = self.drawn.first().map(|(id, _)| *id) == self.picked;
        let last = self.drawn.last().map(|(id, _)| *id) == self.picked;
        self.scroll.show(if last { rows.len() - 1 } else { tail });
        self.scroll.show(if first { 0 } else { head });
        // On a low screen the command comes before what is around it.
        self.scroll.show(head);
    }
}

impl Overlay for Page {
    fn title(&self) -> &'static str {
        "작업"
    }

    fn ask(&self) -> Option<Ask> {
        Some(Ask::Commands)
    }

    fn arrived(&mut self, found: Found) {
        if let Found::Commands(found) = found {
            self.found = Some(found);
        }
    }

    /// Each section says it.
    fn source(&self) -> Option<Source> {
        None
    }

    fn moves(&self) -> bool {
        self.drawn.iter().any(|(_, runs)| *runs)
    }

    fn hints(&self) -> Vec<Key> {
        let mut hints = Vec::new();
        match self.running() {
            Some(Id::Inside(_) | Id::Explorer(_)) => hints.push(keys::STOP_JOB),
            // It ends the run, as Esc in the chat does.
            Some(Id::Host(_)) => hints.push(keys::STOP_JOB.to("중단")),
            None => {}
        }
        if self.open {
            hints.push(keys::ENTER.to("목록"));
            hints.extend(self.scroll.hint());
        } else if self.drawn.is_empty() {
            hints.extend(self.scroll.hint());
        } else {
            hints.extend(self.picked.map(|_| keys::ENTER.to("전체")));
            hints.push(keys::UP.to("위"));
            hints.push(keys::DOWN.to("아래"));
        }
        hints
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        let closes = self.open && keys::ESCAPE.is(key);
        if closes || keys::ENTER.is(key) && self.picked.is_some() {
            self.open = !self.open;
            self.scroll = Scroll::default();
            return Reply::Redraw;
        }
        if keys::STOP_JOB.is(key) {
            return match self.running() {
                Some(Id::Inside(number)) => Reply::StopJob(number),
                Some(Id::Explorer(number)) => Reply::StopExplorer(number),
                Some(Id::Host(_)) => Reply::Stop,
                None => Reply::Nothing,
            };
        }
        let up = keys::UP.is(key);
        if self.open || self.drawn.is_empty() || !up && !keys::DOWN.is(key) {
            return self.scroll.key(key);
        }
        let at = self
            .drawn
            .iter()
            .position(|(id, _)| Some(*id) == self.picked);
        let next = match at {
            None => 0,
            Some(at) if up => at.saturating_sub(1),
            Some(at) => at + 1,
        };
        let next = self.drawn.get(next).map(|(id, _)| *id);
        let moved = next.is_some() && next != self.picked;
        self.picked = next.or(self.picked);
        Reply::redraw_if(moved)
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, session: &Session) {
        // Read anew each time, so that it is never older than the session.
        let inside = Note(Inside::read(session), Explorers::read(session));
        let found = self.found.as_ref();
        let found = found.map(|found| found.as_ref().map(|commands| commands.now(session)));
        let found = found
            .as_ref()
            .map(|found| found.as_deref().map_err(|why| *why));
        let commands = found.and_then(Result::ok);
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_or(0, |now| now.as_secs());

        let jobs = inside.0.iter().flat_map(|Inside(jobs)| jobs);
        let jobs = jobs.map(|(number, job)| (Id::Inside(*number), job));
        let explorers = inside.1.iter().flat_map(|explorers| &explorers.each);
        let explorers = explorers.map(|(number, one)| (Id::Explorer(*number), &one.job));
        let all = jobs
            .chain(explorers)
            .chain(commands.into_iter().flat_map(host));
        self.drawn = all.map(|(id, job)| (id, job.runs())).collect();
        if !self.began {
            self.picked = self.drawn.first().map(|(id, _)| *id);
            self.began = self.picked.is_some();
        } else if !self.drawn.iter().any(|(id, _)| Some(*id) == self.picked) {
            (self.picked, self.open) = (None, false);
        }

        let lines = if self.open {
            self.whole(&inside, found, now)
        } else {
            self.list(&inside, found, now)
        };
        let mut rows = Vec::new();
        for line in &lines {
            if line.clipped {
                rows.push((line, line.words.as_str()));
                continue;
            }
            let before = (line.steps + u16::from(line.quoted)) * theme::INDENT;
            let width = area.width.saturating_sub(before);
            wrap(&line.words, 0, width.into(), |start, end| {
                rows.push((line, line.words.get(start..end).unwrap_or_default()));
            });
        }
        // The first row stays empty, as in the other lists.
        self.scroll
            .fit(rows.len(), usize::from(area.height).saturating_sub(1));
        if !self.open {
            self.follow(&rows);
        }
        let buffer = frame.buffer_mut();
        let mut above = None;
        for (at, (line, words)) in self.scroll.shown(&rows) {
            let mut place = row(area, at + 1);
            let picked = line.of.is_some() && line.of == self.picked;
            // The mark stands before the first row of the picked job.
            if picked && !self.open && line.of != above {
                let mark = indent(place, theme::INDENT);
                paint(buffer, mark, theme::PICKED, theme::ACCENT);
            }
            above = line.of;
            place = indent(place, line.steps * theme::INDENT);
            if line.quoted {
                paint(buffer, place, theme::QUOTE, theme::QUIET);
                place = indent(place, theme::INDENT);
            }
            let style = if picked && line.steps == 2 && !line.quoted {
                theme::STRONG
            } else {
                line.style
            };
            paint_clipped(buffer, place, words, style);
        }
    }
}
