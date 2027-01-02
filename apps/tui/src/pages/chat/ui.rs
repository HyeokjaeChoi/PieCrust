//! How the conversation looks.

use std::sync::Arc;

use piecrust_client::attach::{Attachment, Tray};
use piecrust_client::files::{Files, Mark};
use piecrust_client::parts;
use piecrust_client::points::REVIVE;
use piecrust_client::size;
use piecrust_client::slash::Offer;
use piecrust_client::voice::Dictation;
use piecrust_core::find::Words;
use piecrust_core::{Asked, Item, Session, Sourced, Text, ToolState, Turn};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::widgets::{Clear, Widget};

use super::fences;
use super::find::Find;
use super::layout::{Part, Row, is_quoted, means};
use super::model::{Chat, draft_width, goes_on};
use crate::shared::aim;
use crate::shared::keys::Key;
use crate::shared::text::{
    indent, mark, paint, paint_clipped, paint_path, paint_right, paint_rule, paint_wrapped, row,
    width, wrap,
};
use crate::shared::{keys, theme};

/// What the page says where the conversation cannot speak for itself.
pub(crate) struct About<'a> {
    /// In place of a conversation that has not begun.
    pub(crate) title: &'a str,
    pub(crate) below: &'a str,
    /// In the empty input. Without one the state of the work gives it.
    pub(crate) input: Option<&'a str>,
    /// How long the work has gone on, if that is known.
    pub(crate) seconds: Option<u64>,
    /// At the right end of the line over the input.
    pub(crate) status: &'a str,
    /// The agent has proposed to divide the work.
    pub(crate) proposed: bool,
}

impl Chat {
    pub(crate) fn hints(&self, session: &Session) -> Vec<Key> {
        if self.voice.as_ref().is_some_and(Dictation::is_recording) {
            let ends = if self.is_conversing() {
                "보내기"
            } else {
                "받아쓰기 끝내기"
            };
            return vec![keys::ENTER.to(ends), keys::ESCAPE.to("버리기")];
        }
        if self.find.is_some() {
            return vec![
                keys::UP.to("이전"),
                keys::DOWN.to("다음"),
                keys::ESCAPE.to("찾기 닫기"),
            ];
        }
        if let Some(picked) = self.picked {
            let unfolded = self.shelf.is_unfolded(picked);
            return vec![
                keys::ENTER.to("복사"),
                keys::TOGGLE.to(if unfolded { "접기" } else { "펼치기" }),
                keys::UP.to("이전"),
                keys::DOWN.to("다음"),
                keys::FIND,
                keys::ESCAPE.to("입력으로"),
            ];
        }
        if self.open_menu(session).is_some() || self.open_naming().is_some() {
            return vec![
                keys::ENTER.to("고르기"),
                keys::UP.to("위로"),
                keys::DOWN.to("아래로"),
                keys::ESCAPE.to("닫기"),
            ];
        }
        let mut hints = Vec::new();
        if self.can_undo_dictation() {
            hints.push(keys::UNDO_DICTATION);
        }
        if self.vim.as_ref().is_some_and(|vim| !vim.is_normal()) {
            hints.push(keys::ESCAPE.to("일반 모드"));
        } else if session.works() {
            hints.push(keys::ESCAPE);
        }
        if self.has_draft() && goes_on(session) {
            hints.extend([
                keys::ENTER.to("이 작업 뒤에 이어서"),
                keys::STEER,
                keys::NEWLINE,
            ]);
        } else if self.has_draft() {
            hints.extend([keys::ENTER, keys::NEWLINE]);
        } else if self.is_conversing() && session.question().is_none() {
            hints.push(keys::ENTER.to("말하기"));
        }
        hints.extend([keys::DIFF, keys::SESSIONS, keys::PICK, keys::PAGE_UP]);
        if !self.has_draft() {
            hints.extend([keys::SLASH, keys::HELP]);
        }
        hints
    }

    pub(crate) fn draw(&mut self, frame: &mut Frame, area: Rect, session: &Session, about: &About) {
        self.width = area.width.into();
        let shape = self.draft.shape(draft_width(area.width.into()));
        let most = (area.height / theme::INPUT_SHARE).max(1);
        let rows = if self.find.is_some() {
            1
        } else {
            shape.rows.len()
        };
        let input_rows = rows.min(most.into());
        // What waits in the queue stands between the line and the input.
        self.follow_question(session);
        let answers = self.answers(session).is_some();
        let mut waiting = asked(session.question(), answers, self.width);
        waiting.extend(queued(session, most.into()));
        if self.draft.text().starts_with('!') {
            waiting
                .push("샌드박스 안에서 바로 실행 · 계획 중에도 됨 · 결과는 모델도 봄".to_owned());
        }
        let voice = self.voice.as_ref().and_then(|voice| {
            let get = voice.offers_install().then_some(". 받기: /받아쓰기 받기");
            voice.status().map(|line| line + get.unwrap_or_default())
        });
        // The files take what the input leaves, or it would be past the edge.
        let taken = input_rows + 1 + waiting.len() + usize::from(voice.is_some());
        let room = usize::from(area.height).saturating_sub(taken);
        let (lines, drawn) = attached(&self.tray, &self.reading(), [most.into(), room], self.width);
        waiting.extend(lines);
        waiting.extend(voice);
        let under = input_rows + 1 + waiting.len();
        // What comes first is not cut on a narrow screen: why nothing moves, and then fast mode,
        // which costs more.
        let plan = session.aim();
        let parts = about.proposed.then(|| parts::PROPOSED.to_owned());
        let waits = session.waits_for_money();
        let command = if waits {
            "/비용"
        } else if parts.is_some() {
            "/나누기"
        } else if session.goal().is_some() {
            "/목표"
        } else if session.plans() || session.status().todo_line().is_some() {
            "/할 일"
        } else if session.searches().is_some() || session.images().is_some() {
            "/실행 환경"
        } else {
            "/비용"
        };
        let fast = session.is_fast().then(|| "빠른 모드".to_owned());
        let mut words: Vec<String> = fast.into_iter().chain(parts).chain(plan).collect();
        if waits {
            words.rotate_right(1);
        }
        // One that does not fit into the page is not to be seen.
        let all_fit = usize::from(area.height) >= under;
        // Only where it leaves a line of the conversation.
        let aim =
            (!words.is_empty() && usize::from(area.height) > under + 1).then(|| words.join(" · "));
        let above_aim = usize::from(area.height).saturating_sub(under + usize::from(aim.is_some()));
        let above = above_aim + usize::from(aim.is_some());
        let transcript = Rect {
            width: area.width.min(theme::TEXT_WIDTH + theme::INDENT),
            ..area
        };
        self.resize(session, transcript.width.into(), above_aim);

        let buffer = frame.buffer_mut();
        self.draw_transcript(buffer, transcript, session, about);
        if let Some(words) = &aim {
            aim::draw(buffer, row(area, above_aim), words, command);
        }
        self.draw_divider(buffer, row(area, above), session, about);
        let space = Rect {
            height: u16::try_from(above_aim).unwrap_or(area.height),
            ..area
        };
        self.draw_menu(buffer, space, session);
        self.draw_naming(buffer, space);

        for (at, line) in waiting.iter().enumerate() {
            let place = indent(row(area, above + 1 + at), theme::INDENT);
            paint_clipped(buffer, place, line, theme::QUIET);
        }
        self.drawn = if all_fit { drawn } else { Vec::new() };
        let input = |at| row(area, above + 1 + waiting.len() + at);
        if let Some(find) = &self.find {
            draw_find(frame, input(0), find);
            return;
        }
        paint(buffer, input(0), theme::PROMPT, theme::USER);
        let first = (shape.cursor_row + 1).saturating_sub(input_rows);
        for (at, (start, end)) in shape.rows.iter().skip(first).take(input_rows).enumerate() {
            let text = self.draft.text().get(*start..*end).unwrap_or_default();
            paint(buffer, indent(input(at), theme::INDENT), text, theme::PLAIN);
        }
        if !self.has_draft() {
            let hint = about.input.unwrap_or(match session.turn() {
                Turn::Idle if !session.takes_prompts() => "요약이 끝나면 보낼 수 있습니다",
                Turn::Idle => "메시지를 입력하고 Enter로 보내세요",
                _ if answers => "번호나 답을 쓰고 Enter. 0은 넘기기",
                Turn::Waiting | Turn::Running => {
                    "Enter는 이 작업 뒤에 이어서, Tab은 지금 방향 바꾸기"
                }
                Turn::Stopping => "멈추는 중입니다",
                Turn::Ended => "끝난 세션입니다. /세션에서 고르면 이어집니다",
            });
            let place = indent(input(0), theme::INDENT);
            paint_clipped(buffer, place, hint, theme::QUIET);
        }
        let place = indent(input(shape.cursor_row - first), theme::INDENT);
        if self.picked.is_none() && !place.is_empty() {
            let column = u16::try_from(shape.cursor_column).unwrap_or(u16::MAX);
            let last = area.right().saturating_sub(1);
            // The input method draws the syllable that is being composed at the cursor.
            frame.set_cursor_position(Position {
                x: place.x.saturating_add(column).min(last),
                y: place.y,
            });
        }
    }

    /// The slash commands, over the end of the transcript.
    fn draw_menu(&mut self, buffer: &mut Buffer, space: Rect, session: &Session) {
        let Some((offers, picked)) = self.open_menu(session) else {
            return;
        };
        let area = menu_area(buffer, space, offers.len());
        let height = area.height;
        self.menu_scroll
            .fit(offers.len(), usize::from(height).saturating_sub(1));
        self.menu_scroll.show(picked);
        for (at, (index, offer)) in self
            .menu_scroll
            .shown(&offers.iter().enumerate().collect::<Vec<_>>())
        {
            let place = row(area, at + 1);
            if *index == picked {
                paint(buffer, place, theme::PICKED, theme::ACCENT);
            }
            let (name, about) = match offer {
                Offer::Own(entry) => (entry.names[0], entry.about.to_owned()),
                Offer::Prompt(command) => {
                    let about = first_line(command.about.as_str());
                    let from = command.origin.label();
                    (command.name.as_str(), format!("{from}. {about}"))
                }
            };
            let place = indent(place, theme::INDENT);
            // A long name must not hide whose it is.
            let half = Rect {
                width: place.width / 2,
                ..place
            };
            let end = paint_clipped(buffer, half, &format!("/{name}"), theme::PLAIN);
            let about_from = (end.saturating_sub(place.x) + theme::HINT_GAP).max(theme::COMMAND);
            paint_clipped(buffer, indent(place, about_from), &about, theme::QUIET);
        }
    }

    /// The files behind an `@`, over the end of the transcript.
    fn draw_naming(&mut self, buffer: &mut Buffer, space: Rect) {
        if self.open_naming().is_none() {
            return;
        }
        let naming = &self.naming;
        let (found, picked) = (naming.open().unwrap_or_default(), naming.picked());
        let note = naming.note();
        let area = menu_area(buffer, space, found.len() + usize::from(note.is_some()));
        let title = format!(" 파일 · {} ", Files::SOURCE.label());
        paint_clipped(buffer, indent(area, theme::INDENT), &title, theme::QUIET);
        let rows = usize::from(area.height).saturating_sub(1 + usize::from(note.is_some()));
        self.menu_scroll.fit(found.len(), rows);
        self.menu_scroll.show(picked);
        let shown: Vec<_> = found.iter().enumerate().collect();
        for (at, (index, named)) in self.menu_scroll.shown(&shown) {
            let place = row(area, at + 1);
            if *index == picked {
                paint(buffer, place, theme::PICKED, theme::ACCENT);
            }
            let place = indent(place, theme::INDENT);
            let mark = named.mark.map_or("", Mark::words);
            let place = paint_right(buffer, place, mark);
            paint_path(buffer, place, named.path.shown().as_str(), theme::PLAIN);
        }
        if let Some(note) = note {
            let last = indent(row(area, rows + 1), theme::INDENT);
            paint_clipped(buffer, last, note, theme::QUIET);
        }
    }

    /// The line between the transcript and the input says what is going on.
    fn draw_divider(&self, buffer: &mut Buffer, area: Rect, session: &Session, about: &About) {
        let seconds = about.seconds;
        paint_rule(buffer, area);
        let work = session.status().work();
        let (state, style) = match session.turn() {
            Turn::Idle | Turn::Running if let Some(work) = &work => (work.as_str(), theme::BUSY),
            Turn::Idle => ("", theme::PLAIN),
            Turn::Waiting => ("시작하는 중", theme::BUSY),
            Turn::Running => ("작업 중", theme::BUSY),
            Turn::Stopping => ("멈추는 중", theme::BUSY),
            Turn::Ended => ("끝난 세션", theme::BAD),
        };
        let mut x = area.x;
        // The mode of vim stands first, and is there in both.
        if let Some(vim) = &self.vim {
            let style = if vim.is_normal() {
                theme::STRONG
            } else {
                theme::QUIET
            };
            let mode = format!(" {} ", vim.mode());
            x = paint(buffer, indent(area, theme::INDENT), &mode, style);
        }
        if !state.is_empty() {
            let state = match seconds {
                Some(seconds @ 1..60) => format!(" {state} {seconds}초 "),
                Some(seconds @ 60..) => {
                    format!(" {state} {}분 {}초 ", seconds / 60, seconds % 60)
                }
                Some(0) | None => format!(" {state} "),
            };
            let from = (x - area.x).max(theme::INDENT);
            x = paint(buffer, indent(area, from), &state, style);
        }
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
        // Only where it leaves the rest alone.
        if !about.status.is_empty() {
            let words = format!(" {} ", about.status);
            if width(&words) < usize::from(area.right().saturating_sub(x)) {
                let end = Rect {
                    width: area.width - 1,
                    ..area
                };
                paint_right(buffer, end, &words);
            }
        }
    }

    fn draw_transcript(
        &mut self,
        buffer: &mut Buffer,
        area: Rect,
        session: &Session,
        about: &About,
    ) {
        // While there is room, the first item keeps away from the header.
        let rows: usize = self.shown.iter().map(|shown| shown.to - shown.from).sum();
        let mut y = usize::from(rows < self.height);
        for shown in &self.shown {
            let Some(item) = session.transcript().get(shown.item) else {
                continue;
            };
            let find = self.find.as_ref();
            let picked = self.picked.or(find.and_then(Find::item)) == Some(shown.item);
            let words = find.and_then(|find| find.words.as_ref());
            let code = match item {
                Item::Answer(text, _) => fences::find(text.as_str()),
                _ => Vec::new(),
            };
            for at in shown.from..shown.to {
                let Some(line) = self.shelf.rows(shown.item, item).get(at).copied() else {
                    break;
                };
                let place = row(area, y);
                draw_row(buffer, place, item, &line, self.shelf.about(shown.item));
                if line.part == Part::Body {
                    let inner = indent(place, theme::INDENT);
                    let text = part_text(item, line.part);
                    fences::colour(buffer, inner, text, line.start..line.end, &code);
                }
                if let Some(words) = words {
                    mark_words(buffer, place, item, &line, words);
                }
                if picked && line.part != Part::Gap {
                    paint(buffer, place, theme::PICKED, theme::ACCENT);
                }
                y += 1;
            }
        }
        if session.transcript().iter().next().is_none() {
            let inner = indent(area, theme::INDENT);
            paint_clipped(buffer, row(inner, 1), about.title, theme::STRONG);
            paint_wrapped(buffer, inner, 2, about.below, theme::QUIET);
        }
    }
}

/// A line for each message that waits, of at most `most`, and how to take them back.
fn queued(session: &Session, most: usize) -> Vec<String> {
    let waiting: Vec<_> = session.queue().waiting().collect();
    if waiting.is_empty() {
        return Vec::new();
    }
    let shown = most.min(3);
    let mut lines: Vec<String> = waiting
        .iter()
        .take(shown)
        .map(|message| {
            let how = if message.steers {
                "방향 바꾸기"
            } else {
                "이어서"
            };
            let words = Text::new(&message.text);
            let first = words.as_str().lines().next().unwrap_or_default();
            format!("대기 · {how}  {first}")
        })
        .collect();
    let more = waiting.len().saturating_sub(shown);
    let more = (more > 0).then(|| format!("외 {more}개 · "));
    lines.push(format!(
        "{}/되돌리기: 대기 중인 글을 입력란으로",
        more.unwrap_or_default()
    ));
    lines
}

/// The question of the model. Its first line says where it comes from, and no key that answers an
/// approval does anything to it.
fn asked(question: Option<&Asked>, answers: bool, width: usize) -> Vec<String> {
    /// Rows of the question itself.
    const MOST: usize = 4;
    let Some(asked) = question else {
        return Vec::new();
    };
    let mut lines = vec!["에이전트의 질문 · 샌드박스 안의 내용".to_owned()];
    let text = asked.text.as_str();
    let mut rows = 0;
    wrap(text, 0, width.saturating_sub(8).max(8), |start, end| {
        let row = text.get(start..end).unwrap_or_default();
        match rows {
            0..MOST => lines.push(format!("  {row}")),
            MOST => lines.push("  …".to_owned()),
            _ => {}
        }
        rows += 1;
    });
    let numbered = asked.choices.iter().enumerate();
    lines.extend(numbered.map(|(at, choice)| format!("  {}. {}", at + 1, choice.as_str())));
    if !answers {
        lines.push("  쓰던 글을 보내거나 지우면 답할 수 있습니다".to_owned());
    }
    lines
}

/// The files that go with the next message, above the input, and those among them that a line
/// says something of. At `most` so many files, in so many rows.
fn attached(
    tray: &Tray,
    reading: &[String],
    [most, room]: [usize; 2],
    columns: usize,
) -> (Vec<String>, Vec<Arc<[u8]>>) {
    const SECRET: &str = "비밀로 보입니다. 보내려면 같은 /첨부를 한 번 더";
    let files = tray.files();
    if files.is_empty() && reading.is_empty() || room == 0 {
        return Default::default();
    }
    let shown = most.min(4);
    let line = |file: &Attachment| {
        let kind = if file.is_image() { "그림" } else { "첨부" };
        let label = Text::new(&file.label());
        let mut lines = vec![format!("{kind} · {}", label.as_str())];
        let beside = format!("{}  {SECRET}", lines[0]);
        let columns = columns.saturating_sub(theme::INDENT.into());
        if file.secret && width(&beside) <= columns {
            lines = vec![beside];
        } else if file.secret {
            // The way on is never cut, however long the name is.
            wrap(SECRET, 0, columns.saturating_sub(2), |start, end| {
                let words = SECRET.get(start..end).unwrap_or_default();
                lines.push(format!("  {words}"));
            });
        }
        // Where there is no room for that, what to do stands before the name, which may be cut.
        let short = format!("비밀 · 한 번 더 /첨부 · {}", label.as_str());
        let short = if file.secret { short } else { lines[0].clone() };
        (lines, short, Some(Arc::clone(&file.bytes)))
    };
    let read = |name: &String| {
        let line = format!("읽는 중 · {}", Text::new(name).as_str());
        (vec![line.clone()], line, None)
    };
    // One that waits for a yes comes first. In a very low terminal there may be no row for it: then
    // it is not drawn, and only what was drawn can be confirmed.
    let secrets = files.iter().filter(|file| file.secret);
    let others = files.iter().filter(|file| !file.secret);
    let lines = secrets.map(line).chain(reading.iter().map(read));
    let (mut shown_lines, mut drawn, mut more) = (Vec::new(), Vec::new(), 0);
    for (at, (lines, short, file)) in lines.chain(others.map(line)).enumerate() {
        // The last row says how many more there are. The first file is there in any case.
        let left = room.saturating_sub(1).max(1) - shown_lines.len();
        if at >= shown || left == 0 {
            more += 1;
            continue;
        }
        match lines.len() <= left {
            true => shown_lines.extend(lines),
            false => shown_lines.push(short),
        }
        drawn.extend(file);
    }
    if shown_lines.len() < room {
        let more = (more > 0).then(|| format!("외 {more}개 · "));
        shown_lines.push(format!("{}/첨부 -: 첨부 빼기", more.unwrap_or_default()));
    }
    (shown_lines, drawn)
}

/// Room for a list of so many rows below a line, at the end of `space`.
fn menu_area(buffer: &mut Buffer, space: Rect, rows: usize) -> Rect {
    let rows = u16::try_from(rows.min(theme::COMMANDS) + 1).unwrap_or(u16::MAX);
    let height = rows.min(space.height);
    let area = Rect {
        y: space.bottom() - height,
        height,
        ..space
    };
    Clear.render(area, buffer);
    paint_rule(buffer, row(area, 0));
    area
}

fn draw_row(buffer: &mut Buffer, area: Rect, item: &Item, line: &Row, about: (Option<&str>, &str)) {
    let inner = indent(area, theme::INDENT);
    let quote = |buffer: &mut Buffer, text, style| {
        paint(buffer, inner, theme::QUOTE, theme::QUIET);
        paint_clipped(buffer, indent(area, theme::QUOTE_INDENT), text, style);
    };
    let quoted = is_quoted(item);
    if matches!(item, Item::Announcement(_)) && line.part != Part::Gap {
        // The words of PieCrust. Nothing from the session gets into these columns.
        paint(buffer, area, theme::OURS_BESIDE, theme::OURS);
        if line.part == Part::Label {
            paint(buffer, area, theme::OURS_LABEL, theme::OURS);
        }
    }
    match line.part {
        Part::Label => draw_label(buffer, inner, item, line.end, about),
        Part::Means => {
            let words = means(item).and_then(|means| means.get(line.start..line.end));
            paint(buffer, inner, words.unwrap_or_default(), theme::PLAIN);
        }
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
        Part::Folded => {
            let note = format!("앞의 {}줄은 접혀 있습니다", line.end);
            quote(buffer, &note, theme::QUIET);
        }
        Part::Cut => {
            paint_clipped(buffer, inner, "여기서 끊겼습니다", theme::BUSY);
        }
        Part::Dropped => {
            let dropped = size(line.end as u64);
            let note = format!("너무 길어서 뒤의 {dropped}를 버렸습니다");
            paint_clipped(buffer, inner, &note, theme::BUSY);
        }
        Part::WayBack => {
            paint_clipped(buffer, inner, &format!("{REVIVE}: /fork"), theme::QUIET);
        }
        Part::Gap => {}
    }
}

/// `/ words           17개 중 3번째`
fn draw_find(frame: &mut Frame, area: Rect, find: &Find) {
    paint(frame.buffer_mut(), area, keys::FIND.label, theme::USER);
    let place = indent(area, theme::INDENT);
    let field = paint_right(frame.buffer_mut(), place, &find.position());
    find.field.draw_line(frame, field, "이 대화에서 찾을 말");
}

fn mark_words(buffer: &mut Buffer, area: Rect, item: &Item, line: &Row, words: &Words) {
    let (left, text) = match line.part {
        Part::Body | Part::Input | Part::Output => (
            if is_quoted(item) {
                theme::QUOTE_INDENT
            } else {
                theme::INDENT
            },
            part_text(item, line.part),
        ),
        _ => return,
    };
    mark(
        buffer,
        indent(area, left),
        text,
        line.start..line.end,
        words,
    );
}

fn part_text(item: &Item, part: Part) -> &str {
    match item {
        Item::User(text)
        | Item::Answer(text, _)
        | Item::Thinking(text, _)
        | Item::Dismissed(text)
        | Item::Notice(text)
        | Item::HarnessStderr(text)
        | Item::Announcement(text)
        | Item::Problem(text) => text.as_str(),
        Item::Tool(tool) if part == Part::Input => tool.input.as_str(),
        Item::Tool(tool) => tool.output.as_str(),
    }
}

fn draw_label(
    buffer: &mut Buffer,
    area: Rect,
    item: &Item,
    folded: usize,
    (verb, about): (Option<&str>, &str),
) {
    let (label, style): (&str, Style) = match item {
        // `draw_row` marks it from the first column on.
        Item::User(_) | Item::Answer(..) | Item::Announcement(_) => return,
        Item::Thinking(..) => {
            let mut label = "생각".to_owned();
            if folded > 0 {
                label += &format!("  접힘 {folded}줄");
            }
            paint_clipped(buffer, area, &label, theme::QUIET);
            return;
        }
        Item::Dismissed(_) => ("답하지 않고 닫은 질문", theme::BUSY),
        Item::Notice(_) => ("알림", theme::STRONG),
        Item::HarnessStderr(_) => ("샌드박스 안 pi의 오류 출력", theme::STRONG),
        Item::Problem(_) => ("오류", theme::BAD),
        Item::Tool(tool) => {
            let (state, style) = match tool.state {
                ToolState::Requested => ("준비 중", theme::BUSY),
                ToolState::Running => ("실행 중", theme::BUSY),
                ToolState::Succeeded => ("완료", theme::GOOD),
                ToolState::Failed => ("실패", theme::BAD),
                ToolState::Cut => ("중단됨", theme::BUSY),
            };
            // The name comes from the sandbox too, so it must not push the state off the row.
            let name = Rect {
                width: area.width / 2,
                ..area
            };
            let x = paint_clipped(
                buffer,
                name,
                verb.unwrap_or_else(|| first_line(tool.name.as_str())),
                theme::STRONG,
            );
            let x = paint(buffer, indent(area, x + 1 - area.x), state, style);
            let place = indent(area, x + theme::INDENT - area.x);
            paint_clipped(buffer, place, about, theme::PLAIN);
            return;
        }
    };
    paint(buffer, area, label, style);
}

fn first_line(text: &str) -> &str {
    text.split('\n').next().unwrap_or_default()
}
