//! Opening a pull request for a pushed branch, and the CI of its commit ([ADR 0023]).
//!
//! The form, then a confirmation with every word as it is sent. The key that sends counts once all
//! of that was on the screen and it has stood there. The CI is read again only while the page is
//! on the screen.
//!
//! [ADR 0023]: https://github.com/HyeokjaeChoi/PieCrust/blob/main/docs/adr/0023-pull-requests.md

use std::ops::Range;
use std::time::{Duration, Instant};

use crossterm::event::KeyEvent;
use piecrust_client::pull::{self, Checks, Mark, Opener, Opening, PullAsk, Trouble, Written};
use piecrust_client::{Ask, Command, Found, Yes};
use piecrust_core::{Session, Source, Sourced, Text};
use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;

use crate::shared::consent::Consent;
use crate::shared::draft::Draft;
use crate::shared::keys::Key;
use crate::shared::menu::{Does, Entry, Overlay};
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, row, wrap};
use crate::shared::{Reply, keys, theme};

/// Not in the menu: the page of branches opens it, for one of its pushes.
pub(crate) const ENTRY: Entry = Entry {
    names: ["PR", "pull-request"],
    key: None,
    about: "pull request와 CI",
    does: Does::Open(|| Box::<Page>::default()),
};

const LEAVES: &str = "쓴 글이 사라집니다. 한 번 더 누르면 닫습니다";
const REPLACES: &str = "쓴 글을 에이전트의 글로 바꿉니다. 한 번 더 누르세요";

pub(crate) fn open(repository: Text, branch: Text) -> Box<dyn Overlay> {
    let mut state = Opener::new(repository, branch);
    let wants = state.opens().into_iter().map(Ask::Pull).collect();
    Box::new(Page {
        state,
        wants,
        ..Page::default()
    })
}

/// What Enter does on a row.
#[derive(Clone, PartialEq, Eq)]
enum Act {
    Base,
    Title,
    Body,
    Draft,
    Fill,
    Review,
    Reload,
    Refresh,
    /// A page of the repository or a constant, which opens without a question.
    Open(String),
    /// An address anywhere, which is shown whole first.
    Ask(String),
    Log(u64),
}

#[derive(Default)]
struct Page {
    state: Opener,
    base: Draft,
    title: Draft,
    body: Draft,
    written: Option<Written>,
    /// The user has typed into the form.
    typed: bool,
    /// What a key that asks twice has said.
    warned: Option<&'static str>,
    /// What can be picked, as last drawn.
    acts: Vec<Act>,
    picked: usize,
    /// The mark has moved, so the next frame goes to it.
    follows: bool,
    /// Columns of a field, as last drawn.
    width: usize,
    scroll: Scroll,
    /// An address that is asked about.
    link: Option<(String, Consent)>,
    wants: Vec<Ask>,
    /// The app has told the time and no card is in the way, so a read may be due.
    seen: bool,
    born: Option<Instant>,
    now: Duration,
    pressed: Duration,
}

struct Line {
    words: String,
    style: Style,
    /// Its words come from the repository or from the user's fields.
    quoted: bool,
    act: Option<Act>,
    /// The column of the cursor of a field.
    cursor: Option<usize>,
}

fn line(words: impl Into<String>, style: Style) -> Line {
    Line {
        words: words.into(),
        style,
        quoted: false,
        act: None,
        cursor: None,
    }
}

fn plain(words: impl Into<String>) -> Line {
    line(words, theme::PLAIN)
}

fn quiet(words: impl Into<String>) -> Line {
    line(words, theme::QUIET)
}

fn quoted(words: impl Into<String>) -> Line {
    Line {
        quoted: true,
        ..plain(words)
    }
}

fn act(words: impl Into<String>, act: Act) -> Line {
    Line {
        act: Some(act),
        ..line(words, theme::ACCENT)
    }
}

fn trouble(lines: &mut Vec<Line>, why: &Trouble) {
    lines.push(quoted(why.why.as_str()));
    links(lines, why);
}

/// What may help against it.
fn links(lines: &mut Vec<Line>, why: &Trouble) {
    if let Some(until) = why.until {
        lines.push(quiet(format!(
            "{}까지 요청을 보내지 않습니다",
            pull::end_of(until)
        )));
    }
    if let Some(page) = &why.token_page {
        lines.push(act("권한이 있는 token 만들기", Act::Open(page.clone())));
    }
    if let Some(page) = &why.pull_page {
        lines.push(act("브라우저에서 PR 열기", Act::Open(page.clone())));
    }
}

fn checks(lines: &mut Vec<Line>, checks: &Checks) {
    lines.push(quiet(Checks::SOURCE.label()));
    lines.push(plain(format!("커밋 {}", checks.commit.as_str())));
    lines.extend(checks.other_commit().map(|words| line(words, theme::BUSY)));
    lines.push(quiet(format!("읽은 시각 {}", pull::moment(checks.at))));
    if let Some(until) = checks.paused {
        let words = format!(
            "GitHub가 쉬라고 해서 {}까지 읽지 않습니다",
            pull::end_of(until)
        );
        lines.push(line(words, theme::BUSY));
    }
    match &checks.open {
        Ok(Some(open)) => {
            let words = format!("열린 PR #{} 보기", open.number);
            lines.push(act(words, Act::Open(open.page.clone())));
        }
        Ok(None) => {}
        Err(why) => trouble(lines, why),
    }
    let style = |mark| match mark {
        Mark::Good => theme::GOOD,
        Mark::Bad => theme::BAD,
        Mark::Other => theme::PLAIN,
    };
    // The word says it, and the colour only with it.
    let standing = |name: &Text, standing: &Text, mark| Line {
        quoted: true,
        ..line(
            format!("{} · {}", standing.as_str(), name.as_str()),
            style(mark),
        )
    };
    match &checks.actions {
        Err(why) => trouble(lines, why),
        Ok(actions) => {
            lines.push(plain(actions.line.as_str()));
            for run in &actions.runs {
                let mut run_line = standing(&run.name, &run.standing, run.mark);
                run_line.act = Some(Act::Open(run.page.clone()));
                lines.push(run_line);
                match &run.failed {
                    Err(why) => trouble(lines, why),
                    Ok(jobs) => {
                        for job in jobs {
                            let step = job
                                .step
                                .as_ref()
                                .map(|step| format!(" · {}", step.as_str()));
                            let words =
                                format!("실패 · {}{}", job.name.as_str(), step.unwrap_or_default());
                            let mut job_line = quoted(words);
                            job_line.act = Some(Act::Open(job.page.clone()));
                            lines.push(job_line);
                            if job.step.is_some() {
                                lines.push(act(pull::GIVE, Act::Log(job.id)));
                            }
                        }
                    }
                }
            }
            lines.extend(actions.left_out.as_ref().map(|words| quiet(words.as_str())));
        }
    }
    match &checks.statuses {
        Err(why) => trouble(lines, why),
        Ok(statuses) => {
            lines.push(plain(statuses.line.as_str()));
            for status in &statuses.all {
                lines.push(standing(&status.name, &status.standing, status.mark));
                if !status.about.as_str().is_empty() {
                    lines.push(quoted(status.about.as_str()));
                }
                if let Some(link) = &status.link {
                    lines.push(act("주소 보기", Act::Ask(link.clone())));
                }
            }
        }
    }
}

impl Page {
    fn since_born(&mut self, at: Instant) -> Duration {
        at.saturating_duration_since(*self.born.get_or_insert(at))
    }

    fn field(&self, act: &Act) -> Option<&Draft> {
        match act {
            Act::Base => Some(&self.base),
            Act::Title => Some(&self.title),
            Act::Body => Some(&self.body),
            _ => None,
        }
    }

    fn field_mut(&mut self, act: &Act) -> Option<&mut Draft> {
        match act {
            Act::Base => Some(&mut self.base),
            Act::Title => Some(&mut self.title),
            Act::Body => Some(&mut self.body),
            _ => None,
        }
    }

    fn edited(&mut self) {
        (self.typed, self.follows, self.state.problem) = (true, true, None);
    }

    /// The rows of a field with its name above it.
    fn input(&self, lines: &mut Vec<Line>, name: &str, of: Act) {
        lines.push(quiet(name));
        let Some(draft) = self.field(&of) else {
            return;
        };
        let shape = draft.shape(self.width.max(1));
        for (at, (start, end)) in shape.rows.iter().enumerate() {
            let mut line = quoted(draft.text().get(*start..*end).unwrap_or_default());
            line.act = Some(of.clone());
            line.cursor = (at == shape.cursor_row).then_some(shape.cursor_column);
            lines.push(line);
        }
    }

    fn form(&self, lines: &mut Vec<Line>) {
        let form = match &self.state.form {
            None => return lines.push(quiet("GitHub에 물어보는 중입니다")),
            Some(Err(why)) => {
                trouble(lines, why);
                return lines.push(act("다시 읽기", Act::Reload));
            }
            Some(Ok(form)) => form,
        };
        lines.push(plain(format!("커밋 {}", form.commit.as_str())));
        lines.extend(form.other_commit().map(|words| line(words, theme::BUSY)));
        if let Some(outcome) = &self.state.outcome {
            lines.push(line(outcome.words(), theme::STRONG));
            match outcome {
                Opening::NotSent(why) | Opening::Refused(why) => links(lines, why),
                Opening::Opened { pull, .. } => {
                    let words = format!("PR #{} 보기", pull.number);
                    return lines.push(act(words, Act::Open(pull.page.clone())));
                }
                Opening::Unknown { page } => {
                    let page = page.clone().map(Act::Open);
                    lines.extend(page.map(|page| act("저장소의 PR 보기", page)));
                }
                Opening::Changed(_) => {}
            }
        }
        if let Some(open) = &form.open {
            let draft = if open.draft { " · 초안" } else { "" };
            let words = format!(
                "열린 PR #{} · {} ← {}{draft}",
                open.number,
                open.base.as_str(),
                form.branch.as_str()
            );
            lines.push(plain(words));
            lines.push(quoted(open.title.as_str()));
            return lines.push(act("열린 PR 보기", Act::Open(open.page.clone())));
        }
        if self.state.sending {
            return lines.push(line("보내는 중입니다", theme::BUSY));
        }
        if self.state.writable().is_none() {
            return lines.push(act("양식 다시 열기", Act::Reload));
        }
        self.input(lines, "base", Act::Base);
        self.input(lines, "제목", Act::Title);
        self.input(lines, "본문", Act::Body);
        let mark = if self.state.draft { "x" } else { " " };
        lines.push(act(format!("[{mark}] 초안으로 열기"), Act::Draft));
        if self.written.is_some() {
            lines.push(quiet(pull::WRITTEN));
            lines.push(act(pull::FILL, Act::Fill));
        }
        lines.push(act(pull::REVIEW, Act::Review));
    }

    fn lines(&self) -> Vec<Line> {
        let mut lines = vec![
            plain(format!("저장소 {}", self.state.repository.as_str())),
            plain(format!("브랜치 {}", self.state.branch.as_str())),
        ];
        self.form(&mut lines);
        lines.push(plain(""));
        lines.push(line("CI", theme::STRONG));
        lines.push(act("CI 새로 읽기", Act::Refresh));
        lines.extend(
            self.state
                .no_log
                .as_ref()
                .map(|why| line(why.why.as_str(), theme::BAD)),
        );
        match &self.state.checks {
            None => lines.push(quiet("CI를 읽는 중입니다")),
            Some(Err(why)) => trouble(&mut lines, why),
            Some(Ok(found)) => checks(&mut lines, found),
        }
        lines
    }

    /// The confirmation, with every word as it is sent.
    fn confirmation(&self) -> Vec<Line> {
        let Some(confirm) = &self.state.confirm else {
            return Vec::new();
        };
        let wanted = confirm.wanted();
        let mut lines: Vec<Line> = confirm.head().iter().map(plain).collect();
        lines.push(plain(""));
        lines.push(quiet("제목"));
        lines.push(quoted(wanted.title.as_str()));
        lines.push(plain(""));
        lines.push(quiet("본문"));
        if wanted.body.is_empty() {
            lines.push(quiet("본문이 비어 있습니다"));
        } else {
            lines.extend(wanted.body.split('\n').map(quoted));
        }
        lines.push(plain(""));
        lines.extend(
            confirm
                .notices()
                .iter()
                .map(|words| line(words, theme::BUSY)),
        );
        lines
    }

    fn press(&mut self, act: &Act) -> Reply {
        let warned = std::mem::take(&mut self.warned);
        match act {
            Act::Draft => {
                self.state.draft = !self.state.draft;
                self.edited();
                Reply::Redraw
            }
            Act::Fill => {
                let Some(written) = self.written.clone() else {
                    return Reply::Nothing;
                };
                if warned != Some(REPLACES)
                    && !(self.title.text().is_empty() && self.body.text().is_empty())
                {
                    self.warned = Some(REPLACES);
                    return Reply::Say(REPLACES);
                }
                self.title.replace(written.title.as_str());
                self.body.replace(written.body.as_str());
                self.edited();
                Reply::Redraw
            }
            Act::Review => {
                let (base, title, body) = (self.base.text(), self.title.text(), self.body.text());
                self.state.review(base, title, body);
                // Whatever was picked, the confirmation is read from its start.
                self.scroll = Scroll::default();
                Reply::Redraw
            }
            Act::Reload => send(self.state.reload()),
            Act::Refresh => self.state.refresh().map_or(Reply::Nothing, send),
            Act::Log(job) => send(self.state.log(*job)),
            Act::Open(page) => Reply::Open(page.clone()),
            Act::Ask(address) => {
                self.link = Some((address.clone(), Consent::default()));
                Reply::Redraw
            }
            Act::Base | Act::Title => self.step(false),
            Act::Body => {
                self.body.insert("\n");
                self.edited();
                Reply::Redraw
            }
        }
    }

    fn step(&mut self, up: bool) -> Reply {
        let next = if up {
            self.picked.saturating_sub(1)
        } else {
            (self.picked + 1).min(self.acts.len().saturating_sub(1))
        };
        let moved = next != self.picked;
        (self.picked, self.follows) = (next, true);
        Reply::redraw_if(moved)
    }

    fn asked_link(&mut self, key: &KeyEvent) -> Reply {
        let Some((address, consent)) = &self.link else {
            return Reply::Nothing;
        };
        if keys::ESCAPE.is(key) {
            self.link = None;
            return Reply::Redraw;
        }
        match consent.given() {
            Yes::Counts if keys::YES.is(key) => {
                let address = address.clone();
                self.link = None;
                Reply::Open(address)
            }
            Yes::Unread if keys::YES.is(key) => Reply::Say("창을 키워야 열립니다"),
            _ => Reply::Nothing,
        }
    }

    fn draw_link(&mut self, frame: &mut Frame, area: Rect) {
        let Some((address, consent)) = &mut self.link else {
            return;
        };
        let mut rows = vec![("이 주소를 열까요?", theme::STRONG)];
        wrap(address, 0, area.width.into(), |start, end| {
            rows.push((address.get(start..end).unwrap_or_default(), theme::PLAIN));
        });
        for (at, (words, style)) in rows.iter().enumerate() {
            paint(frame.buffer_mut(), row(area, at + 1), words, *style);
        }
        consent.drawn(rows.len() < usize::from(area.height));
    }
}

fn send(ask: PullAsk) -> Reply {
    Reply::Send(Command::Ask(Ask::Pull(ask)))
}

impl Overlay for Page {
    fn title(&self) -> &'static str {
        "PR"
    }

    fn wants(&mut self) -> Vec<Ask> {
        let mut wants = std::mem::take(&mut self.wants);
        if std::mem::take(&mut self.seen) {
            wants.extend(self.state.poll(self.now).map(Ask::Pull));
        }
        wants
    }

    fn answered(&mut self, ask: &Ask, found: Found) -> bool {
        let (Ask::Pull(ask), Found::Pull(found)) = (ask, found) else {
            return false;
        };
        self.state.answered(ask, found, self.now);
        if self.base.text().is_empty()
            && let Some(form) = self.state.writable()
        {
            self.base.replace(form.base.as_str());
        }
        true
    }

    fn anew(&mut self) {
        self.state.lost();
        if self.state.form.is_none() {
            let reload = self.state.reload();
            self.wants.push(Ask::Pull(reload));
        }
    }

    fn paste(&mut self, pasted: &str) -> Reply {
        if self.state.confirm.is_some() || self.link.is_some() {
            return Reply::Nothing;
        }
        let Some(act) = self.acts.get(self.picked).cloned() else {
            return Reply::Nothing;
        };
        let lines = act == Act::Body;
        let Some(draft) = self.field_mut(&act) else {
            return Reply::Nothing;
        };
        if lines {
            draft.insert(pasted);
        } else {
            draft.insert_line(pasted);
        }
        self.edited();
        Reply::Redraw
    }

    fn tick(&mut self, now: Instant) -> bool {
        let opens = |page: &Self| {
            let confirm = page.state.confirm.as_ref();
            confirm.is_some_and(|confirm| confirm.counts(page.now) == Yes::Counts)
        };
        let before = opens(self);
        self.now = self.since_born(now);
        self.seen = true;
        let now = self.now;
        let stood = self
            .state
            .confirm
            .as_mut()
            .is_some_and(|confirm| confirm.stood_still(now));
        stood || opens(self) != before || self.state.looks_at().is_some_and(|at| now >= at)
    }

    fn opens_at(&self) -> Option<Instant> {
        let confirm = self.state.confirm.as_ref();
        let held = confirm.and_then(|confirm| confirm.opens_at().filter(|at| *at > self.now));
        let next = held.into_iter().chain(self.state.looks_at()).min()?;
        Some(self.born? + next)
    }

    fn written(&mut self) -> bool {
        let now = self.now;
        let confirm = self.state.confirm.as_mut();
        confirm.is_some_and(|confirm| confirm.on_screen(now))
    }

    fn pressed(&mut self, at: Instant) {
        self.pressed = self.since_born(at);
    }

    fn covered(&mut self) {
        self.seen = false;
        if let Some(confirm) = &mut self.state.confirm {
            confirm.away();
        }
    }

    fn consent(&mut self) -> Option<&mut Consent> {
        self.link.as_mut().map(|(_, consent)| consent)
    }

    /// Each part says it.
    fn source(&self) -> Option<Source> {
        None
    }

    fn hints(&self) -> Vec<Key> {
        if let Some((_, consent)) = &self.link {
            return vec![keys::YES.once(consent.counts()), keys::ESCAPE.to("취소")];
        }
        let mut hints = Vec::new();
        if let Some(confirm) = &self.state.confirm {
            let counts = confirm.counts(self.now) == Yes::Counts;
            hints.push(keys::YES.to(pull::OPEN).once(counts));
            hints.push(keys::ESCAPE.to("고치기"));
        } else {
            hints.push(keys::UP.to("위"));
            hints.push(keys::DOWN.to("아래"));
            hints.push(keys::ENTER.to("선택"));
            hints.push(keys::ESCAPE.to("닫기"));
        }
        hints.extend(self.scroll.hint().map(|_| keys::PAGE_DOWN));
        hints
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        if self.link.is_some() {
            return self.asked_link(key);
        }
        if self.state.confirm.is_some() {
            if keys::ESCAPE.is(key) {
                self.state.confirm = None;
                return Reply::Redraw;
            }
            if keys::YES.is(key) {
                return match self.state.send(self.pressed) {
                    (_, Some(ask)) => {
                        // The words are on their way, and nothing of them is lost by leaving.
                        self.typed = false;
                        send(ask)
                    }
                    (Yes::Unread, None) => Reply::Say(pull::UNREAD),
                    _ => Reply::Nothing,
                };
            }
            return self.scroll.key(key);
        }
        if keys::ESCAPE.is(key) {
            if self.typed && self.warned != Some(LEAVES) {
                self.warned = Some(LEAVES);
                return Reply::Say(LEAVES);
            }
            return Reply::Nothing;
        }
        let act = self.acts.get(self.picked).cloned();
        if keys::ENTER.is(key) {
            return act.map_or(Reply::Nothing, |act| self.press(&act));
        }
        if keys::UP.is(key) || keys::DOWN.is(key) {
            let up = keys::UP.is(key);
            let width = self.width.max(1);
            if act == Some(Act::Body) && self.body.move_row(up, width) {
                self.follows = true;
                return Reply::Redraw;
            }
            return self.step(up);
        }
        if act == Some(Act::Draft) && keys::TOGGLE.is(key) {
            return self.press(&Act::Draft);
        }
        let body = act == Some(Act::Body);
        if let Some(act) = act
            && let Some(draft) = self.field_mut(&act)
        {
            let before = draft.text().len();
            let used = if body {
                draft.key(key)
            } else {
                draft.line_key(key)
            };
            if used {
                if draft.text().len() != before {
                    self.edited();
                }
                self.follows = true;
                return Reply::Redraw;
            }
        }
        self.scroll.key(key)
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, session: &Session) {
        self.written = pull::written(session);
        let area = indent(area, theme::INDENT);
        if self.link.is_some() {
            if let Some(confirm) = &mut self.state.confirm {
                confirm.away();
            }
            return self.draw_link(frame, area);
        }
        self.width = usize::from(area.width.saturating_sub(theme::INDENT + 1)).max(1);
        let confirming = self.state.confirm.is_some();
        let lines = if confirming {
            self.confirmation()
        } else {
            self.lines()
        };
        // The row above the list stays, so that nothing below it moves when it changes.
        let status = match &self.state.confirm {
            Some(confirm) if !confirm.read() => Some((pull::UNREAD, theme::BUSY)),
            Some(_) => None,
            None => self.state.problem.map(|why| (why, theme::BAD)),
        };
        if let Some((words, style)) = status {
            paint(frame.buffer_mut(), row(area, 0), words, style);
        }

        let mut acts: Vec<Act> = Vec::new();
        // Each row with the place in `acts` of what Enter does on it.
        let mut rows: Vec<(&Line, &str, Option<usize>)> = Vec::new();
        for line in &lines {
            if let Some(act) = &line.act
                && acts.last() != Some(act)
            {
                acts.push(act.clone());
            }
            let of = line.act.as_ref().map(|_| acts.len().saturating_sub(1));
            // The rows of a field are broken already.
            if line
                .act
                .as_ref()
                .is_some_and(|act| self.field(act).is_some())
            {
                rows.push((line, &line.words, of));
                continue;
            }
            // As they are painted below: behind the mark of what is picked, and the quote.
            let before = 1 + if line.quoted { theme::INDENT } else { 0 };
            let width = area.width.saturating_sub(before);
            wrap(&line.words, 0, width.into(), |start, end| {
                rows.push((line, line.words.get(start..end).unwrap_or_default(), of));
            });
        }
        if !confirming {
            // What arrives above it does not move a mark that the user has moved.
            let marked = self.acts.get(self.picked);
            if self.picked > 0 && acts.get(self.picked) != marked {
                let at = acts.iter().position(|act| Some(act) == marked);
                self.picked = at.unwrap_or(self.picked);
            }
            self.picked = self.picked.min(acts.len().saturating_sub(1));
            self.acts = acts;
        }
        let picked = (!confirming).then_some(self.picked);

        let height = usize::from(area.height).saturating_sub(1);
        self.scroll.fit(rows.len(), height);
        if std::mem::take(&mut self.follows) && picked.is_some() {
            let is = |(_, _, of): &(&Line, &str, Option<usize>)| *of == picked;
            let cursor = rows
                .iter()
                .position(|row| is(row) && row.0.cursor.is_some());
            if let Some(at) = cursor.or_else(|| rows.iter().position(is)) {
                self.scroll.show(at);
            }
        }
        let mut shown: Option<Range<usize>> = None;
        let indexed: Vec<_> = rows.iter().enumerate().collect();
        let mut marked = false;
        for (at, (index, (line, words, of))) in self.scroll.shown(&indexed) {
            let start = shown.as_ref().map_or(*index, |part| part.start);
            shown = Some(start..*index + 1);
            let mut place = row(area, at + 1);
            let picked = of.is_some() && *of == picked;
            if picked && !marked {
                paint(frame.buffer_mut(), place, theme::PICKED, theme::ACCENT);
                marked = true;
            }
            place = indent(place, 1);
            if line.quoted {
                paint(frame.buffer_mut(), place, theme::QUOTE, theme::QUIET);
                place = indent(place, theme::INDENT);
            }
            paint(frame.buffer_mut(), place, words, line.style);
            if let Some(column) = line.cursor
                && picked
            {
                let column = u16::try_from(column).unwrap_or(u16::MAX);
                frame.set_cursor_position(Position {
                    x: place
                        .x
                        .saturating_add(column)
                        .min(place.right().saturating_sub(1)),
                    y: place.y,
                });
            }
        }
        if let Some(confirm) = &mut self.state.confirm {
            confirm.look();
            // A letter may need two columns behind the quote.
            if let Some(part) = shown.filter(|_| area.width >= theme::INDENT + 3) {
                // Twice, so that `Steady` takes no row of difference for rounding.
                let layout = [rows.len() * 2, usize::from(area.width) * 2];
                confirm.seen(part.start * 2..part.end * 2, layout);
            }
        }
    }
}
