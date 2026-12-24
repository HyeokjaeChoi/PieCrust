//! What the model was told beside the conversation: `PieCrust`'s own text and the instruction
//! files.

use crossterm::event::KeyEvent;
use piecrust_client::instructions::{Change, Instructions, Skill};
use piecrust_client::{Ask, Command, Found};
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
    names: ["지침", "instructions"],
    key: None,
    about: "에이전트가 받은 지침 파일과 PieCrust의 설명",
    does: Does::Open(|| Box::<Page>::default()),
};

#[derive(Default)]
struct Page {
    found: Option<Result<Box<Instructions>, Text>>,
    scroll: Scroll,
    /// Which of the skills that the user can turn on or off is picked.
    picked: usize,
    /// Tab has been pressed: the next press goes to the next one.
    moved: bool,
    /// The next drawing brings the picked one onto the screen.
    jump: bool,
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

    /// The lines, and the one of the picked skill.
    fn lines(&self) -> (Vec<(String, Style)>, Option<usize>) {
        let shown = match &self.found {
            None => return (vec![("지침을 읽는 중입니다".into(), theme::QUIET)], None),
            Some(Err(why)) => return (vec![(why.as_str().into(), theme::PLAIN)], None),
            Some(Ok(shown)) => shown,
        };
        let mut at = None;
        let quiet = |words: &str| (words.to_owned(), theme::QUIET);
        let blank = || (String::new(), theme::PLAIN);
        let plain = |text: &str| {
            let lines = text.lines().map(|line| (line.to_owned(), theme::PLAIN));
            lines.collect::<Vec<_>>()
        };
        let mut lines = vec![
            quiet("세션을 시작할 때 읽은 것입니다. 에이전트가 받은 그대로 보입니다."),
            quiet("상위 폴더와 하위 폴더의 지침 파일은 주지 않습니다."),
            blank(),
        ];
        if shown.files.is_empty() && shown.left_out.is_empty() {
            lines.push(("지침 파일이 없습니다".into(), theme::PLAIN));
            lines.push(blank());
        }
        for file in &shown.files {
            let badge = file.badge().map(|badge| format!(" · {badge}"));
            let title = format!("{}{}", file.title(), badge.unwrap_or_default());
            lines.push((title, theme::STRONG));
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
                    lines.push((line.to_owned(), style));
                }
                lines.push(quiet("지금의 내용"));
            }
            lines.extend(plain(file.text.as_str()));
            lines.push(blank());
        }
        for why in &shown.left_out {
            lines.push((why.as_str().to_owned(), theme::BAD));
        }
        if !shown.left_out.is_empty() {
            lines.push(blank());
        }
        if !shown.skills.is_empty() {
            lines.push(quiet(
                "스킬. 이 폴더의 것은 내용을 읽고 켜야 에이전트에게 갑니다.",
            ));
            lines.push(quiet("켜고 끈 것은 다음 세션부터 따릅니다."));
            lines.push(blank());
        }
        let picked = self.offered().get(self.picked).map(|(skill, ..)| *skill);
        for skill in &shown.skills {
            if picked.is_some_and(|picked| std::ptr::eq(picked, skill)) {
                at = Some(lines.len());
                lines.push((format!("› {}", skill.title()), theme::ACCENT));
            } else {
                lines.push((skill.title(), theme::STRONG));
            }
            lines.push(quiet(skill.state()));
            lines.extend(plain(skill.text.as_str()));
            if !skill.others.is_empty() {
                let others: Vec<&str> = skill.others.iter().map(Text::as_str).collect();
                lines.push(quiet(&format!("함께 든 파일: {}", others.join(", "))));
            }
            lines.push(blank());
        }
        lines.push(("PieCrust가 덧붙인 설명".into(), theme::STRONG));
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
        }
    }

    fn source(&self) -> Option<Source> {
        matches!(self.found, Some(Ok(_))).then_some(Instructions::SOURCE)
    }

    fn hints(&self) -> Vec<Key> {
        let mut hints = Vec::new();
        let offered = self.offered();
        if let Some((_, words, _)) = offered.get(self.picked) {
            hints.push(keys::TOGGLE.to(words));
        }
        if !offered.is_empty() {
            hints.push(keys::MENTION.to("다음 스킬"));
        }
        hints.extend(self.scroll.hint());
        hints
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        let offered = self.offered();
        if let Some((skill, _, on)) = offered.get(self.picked) {
            if keys::TOGGLE.is(key) {
                let asked = Ask::Skill(skill.name.clone(), *on);
                return Reply::Send(Command::Ask(asked));
            }
            if keys::MENTION.is(key) {
                // The first press shows the one that is picked, the next ones go on.
                let next = (self.picked + usize::from(self.moved)) % offered.len();
                (self.picked, self.moved, self.jump) = (next, true, true);
                return Reply::Redraw;
            }
        }
        self.scroll.key(key)
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, _session: &Session) {
        let area = indent(area, theme::INDENT);
        let (lines, picked) = self.lines();
        let mut rows = Vec::new();
        let mut picked_row = None;
        for (at, (line, style)) in lines.iter().enumerate() {
            if picked == Some(at) {
                picked_row = Some(rows.len());
            }
            wrap(line, 0, area.width.into(), |start, end| {
                rows.push((line.get(start..end).unwrap_or_default(), *style));
            });
        }
        // The first row stays empty, as in the other lists.
        self.scroll
            .fit(rows.len(), usize::from(area.height).saturating_sub(1));
        if let Some(row) = picked_row.filter(|_| std::mem::take(&mut self.jump)) {
            self.scroll.show_from(row);
        }
        for (at, (line, style)) in self.scroll.shown(&rows) {
            paint(frame.buffer_mut(), row(area, at + 1), line, *style);
        }
    }
}
