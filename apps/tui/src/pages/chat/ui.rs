//! How the conversation looks.

use piecrust_core::{Item, Session, ToolState, Turn};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;

use super::layout::{Part, Row};
use super::model::{Chat, draft_width};
use crate::shared::keys::Key;
use crate::shared::text::{indent, paint, paint_clipped, row};
use crate::shared::{keys, theme};

impl Chat {
    pub(crate) fn hints(&self, session: &Session) -> Vec<Key> {
        if let Some(picked) = self.picked {
            let unfolded = self.shelf.is_unfolded(picked);
            return vec![
                keys::ENTER.to("복사"),
                keys::TOGGLE.to(if unfolded { "접기" } else { "펼치기" }),
                keys::UP.to("이전"),
                keys::DOWN.to("다음"),
                keys::ESCAPE.to("입력으로"),
            ];
        }
        let mut hints = Vec::new();
        if matches!(session.turn(), Turn::Waiting | Turn::Running) {
            hints.push(keys::ESCAPE);
        }
        if self.has_draft() {
            hints.extend([keys::ENTER, keys::NEWLINE]);
        }
        hints.extend([
            keys::PICK,
            keys::DIFF,
            keys::SESSIONS,
            keys::PAGE_UP,
            keys::LEAVE,
        ]);
        hints
    }

    pub(crate) fn draw(&mut self, frame: &mut Frame, area: Rect, session: &Session) {
        let shape = self.draft.shape(draft_width(area.width.into()));
        let most = (area.height / theme::INPUT_SHARE).max(1);
        let input_rows = shape.rows.len().min(most.into());
        let above = usize::from(area.height).saturating_sub(input_rows + 1);
        self.resize(session, area.width.into(), above);

        let buffer = frame.buffer_mut();
        self.draw_transcript(buffer, area, session);
        self.draw_divider(buffer, row(area, above), session);

        let input = |at| row(area, above + 1 + at);
        paint(buffer, input(0), theme::PROMPT, theme::USER);
        let first = (shape.cursor_row + 1).saturating_sub(input_rows);
        for (at, (start, end)) in shape.rows.iter().skip(first).take(input_rows).enumerate() {
            let text = self.draft.text().get(*start..*end).unwrap_or_default();
            paint(buffer, indent(input(at), theme::INDENT), text, theme::PLAIN);
        }
        if !self.has_draft() {
            let hint = match session.turn() {
                Turn::Idle => "메시지를 입력하고 Enter로 보내세요",
                Turn::Waiting | Turn::Running => "지금 보내면 이 작업이 끝난 뒤에 이어집니다",
                Turn::Stopping => "멈추는 중입니다",
                Turn::Ended => "끝난 세션입니다. Ctrl+R로 다른 세션을 고르세요",
            };
            let place = indent(input(0), theme::INDENT);
            paint_clipped(buffer, place, hint, theme::QUIET);
        }
        if self.picked.is_none() && area.height > 1 {
            let place = indent(input(shape.cursor_row - first), theme::INDENT);
            let column = u16::try_from(shape.cursor_column).unwrap_or(u16::MAX);
            let last = area.right().saturating_sub(1);
            // The input method draws the syllable that is being composed at the cursor.
            frame.set_cursor_position(Position {
                x: place.x.saturating_add(column).min(last),
                y: place.y,
            });
        }
    }

    /// The line between the transcript and the input says what is going on.
    fn draw_divider(&self, buffer: &mut Buffer, area: Rect, session: &Session) {
        for x in area.left()..area.right() {
            let cell = Rect {
                x,
                width: 1,
                ..area
            };
            paint(buffer, cell, theme::RULE, theme::QUIET);
        }
        let (state, style) = match session.turn() {
            Turn::Idle => ("", theme::PLAIN),
            Turn::Waiting => (" 시작하는 중 ", theme::BUSY),
            Turn::Running => (" 작업 중 ", theme::BUSY),
            Turn::Stopping => (" 멈추는 중 ", theme::BUSY),
            Turn::Ended => (" 끝난 세션 ", theme::BAD),
        };
        let mut x = paint(buffer, indent(area, theme::INDENT), state, style);
        let forgotten = session.transcript().forgotten();
        let note = if !self.follows_end() {
            format!(
                " 아래에 더 있음 · {} {} ",
                keys::BOTTOM.label,
                keys::BOTTOM.meaning
            )
        } else {
            String::new()
        };
        for note in [
            note,
            if forgotten > 0 && self.shows_start(session) {
                format!(" 오래된 기록 {forgotten}개는 지워졌습니다 ")
            } else {
                String::new()
            },
        ] {
            if !note.is_empty() {
                x = paint(buffer, indent(area, x + 2 - area.x), &note, theme::ACCENT);
            }
        }
    }

    fn draw_transcript(&mut self, buffer: &mut Buffer, area: Rect, session: &Session) {
        let mut y = 0;
        for shown in &self.shown {
            let Some(item) = session.transcript().get(shown.item) else {
                continue;
            };
            let picked = self.picked == Some(shown.item);
            let rows = self.shelf.rows(shown.item, item);
            for at in shown.from..shown.to {
                let Some(line) = rows.get(at) else { break };
                let place = row(area, y);
                draw_row(buffer, place, item, line);
                if picked && line.part != Part::Gap {
                    paint(buffer, place, theme::PICKED, theme::ACCENT);
                }
                y += 1;
            }
        }
        if session.transcript().iter().next().is_none() {
            let place = indent(row(area, 1), theme::INDENT);
            paint_clipped(buffer, place, "새 대화입니다", theme::QUIET);
        }
    }
}

fn draw_row(buffer: &mut Buffer, area: Rect, item: &Item, line: &Row) {
    let inner = indent(area, theme::INDENT);
    let quote = |buffer: &mut Buffer, text, style| {
        paint(buffer, inner, theme::QUOTE, theme::QUIET);
        paint_clipped(buffer, indent(area, theme::QUOTE_INDENT), text, style);
    };
    let quoted = matches!(item, Item::Thinking(..) | Item::Tool(_));
    match line.part {
        Part::Label => draw_label(buffer, inner, item),
        Part::Body | Part::Input | Part::Output => {
            let text = part_text(item, line.part).get(line.start..line.end);
            let text = text.unwrap_or_default();
            if quoted {
                quote(buffer, text, theme::QUIET);
                return;
            }
            let style = if matches!(item, Item::User(_)) {
                if line.start == 0 {
                    paint(buffer, area, theme::PROMPT, theme::USER);
                }
                theme::USER
            } else {
                theme::PLAIN
            };
            paint(buffer, inner, text, style);
        }
        Part::Folded => quote(buffer, "앞부분은 접혀 있습니다", theme::QUIET),
        Part::Cut => {
            paint_clipped(buffer, inner, "여기서 끊겼습니다", theme::BUSY);
        }
        Part::Dropped => {
            let note = format!("너무 길어서 뒤의 {}바이트를 버렸습니다", line.end);
            paint_clipped(buffer, inner, &note, theme::BUSY);
        }
        Part::Gap => {}
    }
}

fn part_text(item: &Item, part: Part) -> &str {
    match item {
        Item::User(text)
        | Item::Answer(text, _)
        | Item::Thinking(text, _)
        | Item::Dismissed(text)
        | Item::Notice(text)
        | Item::Problem(text) => text.as_str(),
        Item::Tool(tool) if part == Part::Input => tool.input.as_str(),
        Item::Tool(tool) => tool.output.as_str(),
    }
}

fn draw_label(buffer: &mut Buffer, area: Rect, item: &Item) {
    let (label, style): (&str, Style) = match item {
        Item::User(_) | Item::Answer(..) => return,
        Item::Thinking(..) => ("생각", theme::QUIET),
        Item::Dismissed(_) => ("답하지 않고 닫은 질문", theme::BUSY),
        Item::Notice(_) => ("알림", theme::STRONG),
        Item::Problem(_) => ("오류", theme::BAD),
        Item::Tool(tool) => {
            let (state, style) = match tool.state {
                ToolState::Requested => ("준비 중", theme::BUSY),
                ToolState::Running => ("실행 중", theme::BUSY),
                ToolState::Succeeded => ("완료", theme::GOOD),
                ToolState::Failed => ("실패", theme::BAD),
                ToolState::Cut => ("중단됨", theme::BUSY),
            };
            let after = |x: u16| indent(area, x + 1 - area.x);
            // The name comes from the sandbox too, so it must not push the state off the row.
            let name = Rect {
                width: area.width / 2,
                ..area
            };
            let x = paint_clipped(buffer, name, first_line(tool.name.as_str()), theme::STRONG);
            let x = paint(buffer, after(x), state, style);
            paint_clipped(
                buffer,
                after(x),
                first_line(tool.input.as_str()),
                theme::QUIET,
            );
            return;
        }
    };
    paint(buffer, area, label, style);
}

fn first_line(text: &str) -> &str {
    text.split('\n').next().unwrap_or_default()
}
