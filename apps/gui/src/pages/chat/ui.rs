use std::rc::Rc;

use piecrust_core::{Item, ItemId, Progress, Text, Tool, ToolState, Turn};

use super::call::about;
use super::model::{Chat, Connection, LONG_PROMPT, Unfolded};
use crate::shared::kit::theme::{self, S1, S2, S3, S4, S5};
use crate::shared::kit::{
    ARROW_DOWN, ARROW_UP, Align, Color, El, GrowthSpec, Icon, Key, KeyEvent, Kit, LiveRegion,
    SHIELD, STOP, ScrollSpec, TextArea, Tx, boxed, button, col, disclosure, el, glyphs, label,
    lines, mark, paragraph, prose, row, swapping, tag, unfolding, waits_for_another,
};
use crate::shared::link::Command;
use crate::shared::{Port, Request};

const TRANSCRIPT: &str = "transcript";
const PROMPT: &str = "prompt";

/// What one row needs from outside of the state.
struct Row<S: 'static> {
    k: Rc<Kit>,
    port: Port<S, Chat>,
}

/// `waited` is whether the start already took longer than anyone overlooks.
pub(crate) fn view<S: 'static>(chat: &Chat, waited: bool, k: &Rc<Kit>, port: Port<S, Chat>) -> El {
    let session = col()
        .key(format!("session {}", chat.attached))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(if chat.items.is_empty() {
            empty(chat, waited, k)
        } else {
            transcript(chat, k, port)
        })
        .children(chat.behind.then(|| to_the_end(k, port)));
    col()
        .key("chat")
        .role("main")
        .label("대화")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(k.c.bg_base)
        .child(waits_for_another(session))
        .child(composer(chat, k, port))
}

/// Focuses the input.
pub(crate) fn focus(tx: &mut Tx) {
    tx.focus_when_shown(PROMPT, false);
}

/// Scrolls the conversation by pages from anywhere on the page.
pub(crate) fn scroll(pages: i32, tx: &mut Tx) {
    tx.scroll_page(TRANSCRIPT, pages);
}

pub(crate) fn scroll_to_end(tx: &mut Tx) {
    tx.scroll_to_bottom_instant(TRANSCRIPT);
}

fn measured(content: El) -> El {
    col()
        .w_full()
        .px(S5)
        .items_center()
        .child(content.w_full().max_w(theme::MEASURE))
}

fn empty(chat: &Chat, waited: bool, k: &Kit) -> El {
    let page = col().w_full().grow(1.0).min_h(0.0).center().gap(S2).px(S5);
    match chat.connection {
        Connection::Starting if !waited => page,
        Connection::Starting => page.child(label(
            "세션에 연결하는 중입니다",
            theme::UI,
            k.c.text_muted,
        )),
        // It is said above the input.
        Connection::Lost => page,
        Connection::Up => page
            .child(
                label("무엇을 만들까요?", theme::TITLE, k.c.text_base)
                    .role("heading")
                    .level(1),
            )
            .child(label(chat.workspace(), theme::CODE, k.c.text_muted))
            .child(
                paragraph(
                    "에이전트는 샌드박스 안에서 돕니다. push, 새 도메인, 호스트 명령은 먼저 묻습니다.",
                    theme::SMALL,
                    k.c.text_muted,
                )
                .align(Align::Center),
            ),
    }
}

/// The way back to the newest text. It lies over the conversation and takes no room of its own.
fn to_the_end<S: 'static>(k: &Kit, port: Port<S, Chat>) -> El {
    let button = button("맨 아래로", k)
        .leading(mark(&ARROW_DOWN, k.c.icon_base))
        .on_press(move |state: &mut S, tx: &mut Tx| {
            (port.get_mut)(state).behind = false;
            scroll_to_end(tx);
            focus(tx);
        });
    col()
        .key("to the end")
        .w_full()
        .h(theme::TOOL_ROW)
        .mt(-(theme::TOOL_ROW + S3))
        .mb(S3)
        .center()
        // Text goes on under it.
        .child(button.build(k).fill(k.c.bg_base))
}

fn transcript<S: 'static>(chat: &Chat, k: &Rc<Kit>, port: Port<S, Chat>) -> El {
    let of_row = Row { k: k.clone(), port };
    let rows = col()
        .w_full()
        .selection_group(true)
        .caret_browsing(true)
        .role("log")
        .label("대화 기록")
        .growth(GrowthSpec::default())
        .virtual_rows::<S>(
            chat.items.len(),
            theme::MESSAGE_GUESS,
            move |state, at| ((port.get)(state).forgotten + at as u64).to_string().into(),
            move |state, at| {
                let chat = (port.get)(state);
                match chat.item(at) {
                    Some((id, item)) => measured(of_row.item(chat, id, item)),
                    None => el(),
                }
            },
        )
        .virtual_rows_append_only()
        .virtual_rows_version((chat.attached, chat.forgotten));
    let forgotten = (chat.forgotten > 0).then(|| {
        let words = format!("오래된 기록 {}개는 지워졌습니다", chat.forgotten);
        measured(paragraph(words, theme::SMALL, k.c.text_muted))
    });
    col()
        .key(TRANSCRIPT)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pb(S5)
        .scroll(ScrollSpec { stick_bottom: true })
        .scroll_edge_fade(theme::FADE)
        .on_scroll_tail_gap(theme::BEHIND, move |state: &mut S, behind| {
            (port.get_mut)(state).behind = behind;
        })
        .children(forgotten)
        .child(rows)
}

impl<S: 'static> Row<S> {
    fn item(&self, chat: &Chat, id: ItemId, item: &Item) -> El {
        let k = &*self.k;
        match item {
            Item::User(text) => self.prompt(chat, id, text),
            Item::Answer(text, progress) => col()
                .gap(S1)
                .py(S2)
                .role("article")
                .label("답")
                .child(self.prose("answer", text, *progress == Progress::Streaming))
                .children(shortened(k, text))
                .children(cut(k, *progress)),
            Item::Thinking(text, progress) => self.thinking(chat, id, text, *progress),
            Item::Tool(tool) => self.tool(chat, id, tool),
            Item::Dismissed(text) => event(k, None, "답하지 않고 닫은 질문", text),
            Item::Notice(text) => event(k, None, "알림", text),
            Item::HarnessStderr(text) => event(k, None, "샌드박스 안 pi의 오류 출력", text),
            Item::Announcement(text) => announcement(k, text),
            Item::Problem(text) => {
                let sign = (&glyphs::CIRCLE_X, k.c.danger.icon);
                // The next message goes on from here, which is all there is to do about it.
                let last = chat.items.back() == Some(&id);
                let next = (last && chat.session.turn() == Turn::Idle).then(|| {
                    let words = "메시지를 보내면 여기서 이어집니다.";
                    paragraph(words, theme::UI, k.c.text_base)
                });
                event(k, Some(sign), "오류", text).children(next)
            }
        }
    }

    fn prose(&self, key: &str, text: &Text, grows: bool) -> El {
        let ask = self.port.ask;
        prose::<S>(
            &self.k,
            key,
            text.as_str(),
            grows,
            move |state, address, tx| {
                ask(state, Request::OpenLink(address.into()), tx);
            },
        )
    }

    fn toggle(&self, id: ItemId) -> impl Fn(&mut S) + 'static {
        let port = self.port;
        move |state: &mut S| (port.get_mut)(state).toggle(id)
    }

    fn prompt(&self, chat: &Chat, id: ItemId, text: &Text) -> El {
        let k = &*self.k;
        let whole = text.as_str();
        let long = whole.len() > LONG_PROMPT;
        let open = chat.unfolded.contains_key(&id);
        let shown = if long && !open {
            whole
                .get(..whole.floor_char_boundary(LONG_PROMPT))
                .unwrap_or(whole)
        } else {
            whole
        };
        let button = long.then(|| {
            button(if open { "접기" } else { "모두 보기" }, k)
                .on_press(self.toggle(id))
                .build(k)
        });
        // What was asked starts a part of the conversation.
        col().pt(S5).pb(S2).items_end().child(
            col()
                .role("article")
                .label("내 메시지")
                .max_w(theme::PROMPT)
                .items_start()
                .gap(S2)
                .px(S3)
                .py(S2)
                .radius(k.radius.xl)
                .fill(k.c.layer_01)
                .child(paragraph(shown, theme::BODY, k.c.text_base))
                .children(button)
                .children(shortened(k, text)),
        )
    }

    fn thinking(&self, chat: &Chat, id: ItemId, text: &Text, progress: Progress) -> El {
        let k = &*self.k;
        let open = chat.unfolded.contains_key(&id);
        let line = row()
            .gap(S2)
            .center_y()
            .child(tag("생각", theme::UI, k.c.text_muted))
            .children((!open).then(|| label(first_line(text), theme::UI, k.c.text_faint)));
        let words = open.then(|| {
            let words = self.prose("thinking", text, progress == Progress::Streaming);
            inside(col().child(words).children(shortened(k, text)))
        });
        col()
            .items_start()
            .child(disclosure(k, "생각", open, line).on_press(self.toggle(id)))
            .child(unfolding(words))
            .children(cut(k, progress))
    }

    fn tool(&self, chat: &Chat, id: ItemId, tool: &Tool) -> El {
        let k = &*self.k;
        let unfolded = chat.unfolded.get(&id);
        let (state, sign, color) = match tool.state {
            ToolState::Requested => ("준비 중", None, k.c.text_muted),
            ToolState::Running => ("실행 중", None, k.c.info.fg),
            ToolState::Succeeded => ("완료", Some(&glyphs::CHECK), k.c.text_muted),
            ToolState::Failed => ("실패", Some(&glyphs::CIRCLE_X), k.c.danger.fg),
            ToolState::Cut => ("중단됨", None, k.c.warning.fg),
        };
        let name = first_line(&tool.name);
        let about = match (about(&tool.input), tool.state) {
            (Some(about), _) => about,
            // Half of it says little, and it would move with each piece.
            (None, ToolState::Requested) => Text::default(),
            (None, _) => Text::new(first_line(&tool.input)),
        };
        let about = about.as_str();
        let line = row()
            .gap(S2)
            .center_y()
            .child(
                tag(name, theme::UI, k.c.text_muted)
                    .help_when_truncated(name)
                    .truncate()
                    .max_w(theme::TOOL_NAME),
            )
            .children((!about.is_empty()).then(|| label(about, theme::CODE, k.c.text_base)))
            .children(sign.map(|sign| mark(sign, color)))
            // Most of them go well. The sign says so without a word on each line.
            .children(
                (tool.state != ToolState::Succeeded).then(|| tag(state, theme::SMALL, color)),
            );
        let spoken = if about.is_empty() {
            format!("{name}, {state}")
        } else {
            format!("{name} {about}, {state}")
        };
        let head = disclosure(k, spoken, unfolded.is_some(), line).on_press(self.toggle(id));
        let detail = unfolded.map(|unfolded| self.call(id, tool, unfolded));
        col().items_start().child(head).child(unfolding(detail))
    }

    /// Everything that went into a tool and came out of it.
    fn call(&self, id: ItemId, tool: &Tool, unfolded: &Unfolded) -> El {
        let k = &*self.k;
        let get = self.port.get;
        let named = |name: El, content: El| col().w_full().gap(S1).child(name).child(content);
        let title = |words: &str| label(words, theme::SMALL, k.c.text_muted);
        let input = unfolded.parts.iter().enumerate().map(|(nth, part)| {
            let name = part.name.as_str();
            let content = if part.starts.len() > theme::OUTPUT_LINES {
                let key = format!("input {nth}");
                let starts = part.starts.clone();
                lines::<S>(k, key, &format!("입력 {name}"), starts, move |state| {
                    get(state).argument(id, nth)
                })
            } else {
                boxed(k, paragraph(part.text.as_str(), theme::CODE, k.c.text_base))
            };
            let name = match (name.is_empty(), part.known) {
                (true, _) => title("입력"),
                (_, true) => title(name),
                (_, false) => label(name, theme::CODE, k.c.text_muted),
            };
            named(name, content)
        });
        let output = (!tool.output.as_str().is_empty()).then(|| {
            let starts = unfolded.starts.clone();
            let content = lines::<S>(k, "output", "출력", starts, move |state| {
                get(state).output(id)
            });
            named(title("출력"), content)
        });
        inside(
            col()
                .gap(S3)
                .children(input)
                .children(output)
                .children(shortened(k, &tool.output)),
        )
    }
}

/// What belongs to the line above it.
fn inside(content: El) -> El {
    content.w_full().pl(S4).pt(S1).pb(S3)
}

fn event(k: &Kit, sign: Option<(&'static Icon, Color)>, name: &'static str, text: &Text) -> El {
    let title = row()
        .gap(S1)
        .center_y()
        .children(sign.map(|(sign, color)| mark(sign, color)))
        .child(tag(name, theme::UI_STRONG, k.c.text_base));
    col()
        .role("note")
        .label(name)
        .items_start()
        .gap(S1)
        .py(S2)
        .child(title)
        .child(paragraph(text.as_str(), theme::UI, k.c.text_muted))
}

/// What PieCrust itself says. Its sign is in the margin, where nothing from the session is drawn.
fn announcement(k: &Kit, text: &Text) -> El {
    row()
        .items_start()
        .ml(-theme::MARGIN_SIGN)
        .gap(S1)
        .child(
            col()
                .h(theme::UI.line_height + 2.0 * S2)
                .justify_center()
                .child(mark(&SHIELD, k.c.text_accent)),
        )
        .child(event(k, None, "PieCrust 알림", text).shrink().min_w(0.0))
}

fn cut(k: &Kit, progress: Progress) -> Option<El> {
    let words = "여기서 끊겼습니다";
    (progress == Progress::Cut).then(|| label(words, theme::SMALL, k.c.warning.fg))
}

fn shortened(k: &Kit, text: &Text) -> Option<El> {
    let words = format!("너무 길어서 뒤의 {}바이트를 버렸습니다", text.dropped());
    (text.dropped() > 0).then(|| label(words, theme::SMALL, k.c.warning.fg))
}

fn first_line(text: &Text) -> &str {
    let mut lines = text.as_str().lines();
    lines.find(|line| !line.trim().is_empty()).unwrap_or("")
}

fn composer<S: 'static>(chat: &Chat, k: &Kit, port: Port<S, Chat>) -> El {
    let submit = move |state: &mut S, tx: &mut Tx| {
        if let Some(command) = (port.get_mut)(state).submit() {
            (port.ask)(state, Request::Send(command), tx);
        }
    };
    let get_mut = port.get_mut;
    let nothing = chat.draft.text.trim().is_empty();
    let button = if chat.is_busy() && nothing {
        swapping(&STOP, "작업 중단", false, k).on_press(move |state: &mut S, tx: &mut Tx| {
            (port.ask)(state, Request::Send(Command::Abort), tx);
        })
    } else {
        swapping(&ARROW_UP, "보내기", nothing, k).on_press(submit)
    };
    let input = TextArea::new(&chat.draft)
        .label("메시지")
        .placeholder(match chat.session.turn() {
            Turn::Waiting | Turn::Running => "지금 보내면 이 작업이 끝난 뒤에 이어집니다",
            Turn::Stopping => "멈추는 중입니다",
            Turn::Ended => "끝난 세션입니다. 다른 세션을 고르세요",
            Turn::Idle => "메시지를 입력하고 Enter로 보내세요",
        })
        .width(None)
        .auto_grow(theme::INPUT_ROWS.0, theme::INPUT_ROWS.1)
        .on_edit(move |state: &mut S| &mut get_mut(state).draft)
        .on_submit(submit)
        // The input would only give up the keyboard.
        .on_key_preview(move |state: &mut S, key: &KeyEvent, tx: &mut Tx| {
            let chat = (port.get)(state);
            let stops = key.key == Key::Escape && chat.is_busy();
            // While the input method composes, Esc is for it.
            if stops && !chat.draft.is_composing() {
                (port.ask)(state, Request::Send(Command::Abort), tx);
            }
            stops
        })
        .trailing(button.build(k).my(-theme::BUTTON_REACH))
        .build(k)
        // The edge that rune gives it can hardly be seen.
        .border(1.0, k.c.border_strong)
        .radius(k.radius.xl)
        .key(PROMPT);
    measured(
        col()
            .children(above(chat, k))
            .child(input)
            .child(status(chat, k)),
    )
}

/// What the user has to know before the next message.
fn above(chat: &Chat, k: &Kit) -> Option<El> {
    if chat.connection == Connection::Lost {
        let mut next = "PieCrust를 다시 열고 세션 목록에서 이 대화를 고르면 이어집니다.".to_owned();
        if !chat.draft.text.trim().is_empty() {
            next += " 쓰던 글은 복사해 두세요.";
        }
        let sign = (&glyphs::CIRCLE_X, k.c.danger.icon);
        let text = Text::new(&next);
        return Some(event(
            k,
            Some(sign),
            "세션 프로세스와 연결이 끊겼습니다",
            &text,
        ));
    }
    let mut waiting = chat.waiting();
    let next = first_line(waiting.next()?).to_owned();
    let more = match waiting.count() {
        0 => String::new(),
        more => format!("외 {more}개"),
    };
    Some(
        row()
            .key("next")
            .role("note")
            .label("다음 차례")
            .w_full()
            .gap(S2)
            .px(S3)
            .pb(S1)
            .center_y()
            .child(tag("다음 차례", theme::SMALL, k.c.text_muted))
            .child(label(next, theme::SMALL, k.c.text_base))
            .child(tag(more, theme::SMALL, k.c.text_muted)),
    )
}

/// What is going on, always at the same place.
fn status(chat: &Chat, k: &Kit) -> El {
    let turn = match (chat.connection, chat.session.turn()) {
        (Connection::Lost, _) => "연결 끊김".into(),
        (Connection::Starting, _) => "연결하는 중".into(),
        (_, Turn::Idle) => String::new(),
        (_, Turn::Waiting) => "시작하는 중".into(),
        (_, Turn::Running) if chat.seconds == 0 => "작업 중".into(),
        (_, Turn::Running) if chat.seconds < 60 => format!("작업 중 {}초", chat.seconds),
        (_, Turn::Running) => {
            let (minutes, seconds) = (chat.seconds / 60, chat.seconds % 60);
            format!("작업 중 {minutes}분 {seconds}초")
        }
        (_, Turn::Stopping) => "멈추는 중".into(),
        (_, Turn::Ended) => "끝난 세션".into(),
    };
    let busy = !matches!(chat.session.turn(), Turn::Idle | Turn::Ended);
    let (words, color) = match chat.note {
        Some(note) => (note.into(), k.c.warning.fg),
        None if chat.connection == Connection::Lost => (turn, k.c.danger.fg),
        None if busy => (turn, k.c.info.fg),
        None => (turn, k.c.text_muted),
    };
    row()
        .role("status")
        .live_region(LiveRegion::Polite)
        .w_full()
        .h(theme::STATUS_ROW)
        .center_y()
        .child(label(words, theme::SMALL, color))
}
