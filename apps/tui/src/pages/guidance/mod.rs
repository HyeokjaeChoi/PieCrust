//! What the model was told beside the conversation: `PieCrust`'s own text and the instruction
//! files.

use crossterm::event::KeyEvent;
use piecrust_client::instructions::{Agent, Change, Instructions, Skill};
use piecrust_client::{Ask, Command, Found, Yes};
use piecrust_core::{Session, Source, Sourced, Text, quoted};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;

use crate::shared::consent::Consent;
use crate::shared::keys::Key;
use crate::shared::menu::{Does, Entry, Overlay};
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, row, wrap};
use crate::shared::{Reply, keys, theme};

pub(crate) const ENTRY: Entry = Entry {
    names: ["지침", "instructions"],
    key: None,
    about: "에이전트가 받은 지침 파일과 PieCrust의 설명",
    does: Does::Open(|| Box::<Page>::default()),
};

/// A line, its style, and the columns by which its first row and the others are set in.
type Line = (String, Style, [u16; 2]);

/// What a skill's folder holds is a stranger's, and none of it may pass for a line of `PieCrust`:
/// all of a file is set in, and so is what goes on of a title with a name from there.
const OURS: [u16; 2] = [0, 0];
const NAMED: [u16; 2] = [0, theme::INDENT];
const THEIRS: [u16; 2] = [theme::INDENT, theme::INDENT];

#[derive(Default)]
struct Page {
    found: Option<Result<Box<Instructions>, Text>>,
    scroll: Scroll,
    /// Which of the skills that the user can turn on or off Tab has taken the user to. None until
    /// Tab, so that nothing is turned on that was not shown.
    picked: Option<usize>,
    /// The next drawing brings the picked one onto the screen.
    jump: bool,
    /// To the picked one.
    consent: Consent,
}

impl Page {
    /// Those that the user can turn on or off.
    fn offered(&self) -> Vec<(&Skill, &'static str, bool)> {
        let shown = self.found.as_ref().and_then(|found| found.as_ref().ok());
        let skills = shown.into_iter().flat_map(|shown| &shown.skills);
        skills
            .filter_map(|skill| {
                let (words, on) = skill.offer()?;
                Some((skill, words, on))
            })
            .collect()
    }

    fn picked(&self) -> Option<(&Skill, &'static str, bool)> {
        self.offered().get(self.picked?).copied()
    }

    /// The lines, and the one of the picked skill.
    fn lines(&self) -> (Vec<Line>, Option<usize>) {
        let line = |words: &str, style| (words.to_owned(), style, OURS);
        let shown = match &self.found {
            None => return (vec![line("지침을 읽는 중입니다", theme::QUIET)], None),
            Some(Err(why)) => return (vec![line(why.as_str(), theme::PLAIN)], None),
            Some(Ok(shown)) => shown,
        };
        let mut at = None;
        let quiet = |words: &str| line(words, theme::QUIET);
        let blank = || line("", theme::PLAIN);
        let set_in = |text: &str, columns| {
            let lines = text.lines();
            let lines = lines.map(|line| (line.to_owned(), theme::PLAIN, columns));
            lines.collect::<Vec<_>>()
        };
        let plain = |text: &str| set_in(text, OURS);
        let mut lines = vec![
            quiet("세션을 시작할 때 읽은 것입니다. 에이전트가 받은 그대로 보입니다."),
            quiet("상위 폴더와 하위 폴더의 지침 파일은 주지 않습니다."),
            blank(),
        ];
        if shown.files.is_empty() && shown.left_out.is_empty() {
            lines.push(line("지침 파일이 없습니다", theme::PLAIN));
            lines.push(blank());
        }
        for file in &shown.files {
            let badge = file.badge().map(|badge| format!(" · {badge}"));
            let title = format!("{}{}", file.title(), badge.unwrap_or_default());
            lines.push((title, theme::STRONG, OURS));
            if let Some(cut) = &file.cut {
                lines.push(quiet(cut.as_str()));
            }
            if let Change::Changed(changed) = &file.change {
                lines.push(quiet("지난 세션과 다른 줄"));
                for line in changed.as_str().lines() {
                    let style = match line.get(..2) {
                        Some("+ ") => theme::ADDED,
                        Some("- ") => theme::REMOVED,
                        _ => theme::QUIET,
                    };
                    lines.push((line.to_owned(), style, OURS));
                }
                lines.push(quiet("지금의 내용"));
            }
            lines.extend(plain(file.text.as_str()));
            lines.push(blank());
        }
        for why in &shown.left_out {
            lines.push(line(why.as_str(), theme::BAD));
        }
        if !shown.left_out.is_empty() {
            lines.push(blank());
        }
        if !shown.agents.is_empty() {
            lines.push(quiet(Agent::ABOUT));
            lines.push(blank());
        }
        for agent in &shown.agents {
            lines.push((quoted(agent.name.as_str()), theme::STRONG, NAMED));
            lines.push((agent.rights(), theme::PLAIN, NAMED));
            // The user may have copied the file from a stranger.
            lines.extend(set_in(agent.about.as_str(), THEIRS));
            lines.push(blank());
        }
        if !shown.skills.is_empty() {
            lines.push(quiet(Skill::ABOUT));
            lines.push(blank());
        }
        let picked = self.picked().map(|(skill, ..)| skill);
        for skill in &shown.skills {
            if picked.is_some_and(|picked| std::ptr::eq(picked, skill)) {
                at = Some(lines.len());
                lines.push((format!("› {}", skill.title()), theme::ACCENT, NAMED));
            } else {
                lines.push((skill.title(), theme::STRONG, NAMED));
            }
            lines.push(quiet(skill.state()));
            // Where Tab takes the user, who may not read on to the file.
            lines.extend(skill.unseen().map(|unseen| (unseen, theme::BAD, NAMED)));
            lines.extend(set_in(skill.text.as_str(), THEIRS));
            for part in &skill.others {
                lines.push((part.title(), theme::QUIET, NAMED));
                let text = part.text.iter();
                lines.extend(text.flat_map(|text| set_in(text.as_str(), THEIRS)));
            }
            lines.push(blank());
        }
        lines.push(line("PieCrust가 덧붙인 설명", theme::STRONG));
        lines.extend(plain(shown.own.as_str()));
        (lines, at)
    }
}

impl Overlay for Page {
    fn title(&self) -> &'static str {
        "지침과 기억"
    }

    fn ask(&self) -> Option<Ask> {
        Some(Ask::Instructions)
    }

    fn arrived(&mut self, found: Found) {
        if let Found::Instructions(found) = found {
            self.found = Some(found);
            // Another one may be in the place of the picked one, or in its file.
            self.consent.gone();
        }
    }

    fn consent(&mut self) -> Option<&mut Consent> {
        Some(&mut self.consent)
    }

    fn source(&self) -> Option<Source> {
        matches!(self.found, Some(Ok(_))).then_some(Instructions::SOURCE)
    }

    fn hints(&self) -> Vec<Key> {
        let mut hints = Vec::new();
        if let Some((_, words, on)) = self.picked() {
            hints.push(keys::TOGGLE.to(words).once(!on || self.consent.counts()));
            hints.push(keys::MENTION.to("다음 스킬"));
        } else if !self.offered().is_empty() {
            hints.push(keys::MENTION.to("스킬 고르기"));
        }
        hints.extend(self.scroll.hint());
        hints
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        if let Some((skill, _, on)) = self.picked()
            && keys::TOGGLE.is(key)
        {
            if on && self.consent.given() != Yes::Counts {
                return Reply::Nothing;
            }
            let asked = Ask::Skill(skill.name.clone(), on);
            return Reply::Send(Command::Ask(asked));
        }
        let offered = self.offered().len();
        if offered > 0 && keys::MENTION.is(key) {
            self.picked = Some(self.picked.map_or(0, |at| (at + 1) % offered));
            self.jump = true;
            self.consent.gone();
            return Reply::Redraw;
        }
        self.scroll.key(key)
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, _session: &Session) {
        let area = indent(area, theme::INDENT);
        self.consent.drawn(true);
        let (lines, picked) = self.lines();
        let mut rows = Vec::new();
        let mut picked_row = None;
        for (at, (line, style, [first, rest])) in lines.iter().enumerate() {
            if picked == Some(at) {
                picked_row = Some(rows.len());
            }
            let width = area.width.saturating_sub(*rest);
            wrap(line, 0, width.into(), |start, end| {
                let columns = if start == 0 { *first } else { *rest };
                rows.push((line.get(start..end).unwrap_or_default(), *style, columns));
            });
        }
        // The first row stays empty, as in the other lists.
        self.scroll
            .fit(rows.len(), usize::from(area.height).saturating_sub(1));
        if let Some(row) = picked_row.filter(|_| std::mem::take(&mut self.jump)) {
            self.scroll.show_from(row);
        }
        for (at, (line, style, columns)) in self.scroll.shown(&rows) {
            let place = indent(row(area, at + 1), *columns);
            paint(frame.buffer_mut(), place, line, *style);
        }
    }
}
