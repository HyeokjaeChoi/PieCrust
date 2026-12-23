use std::rc::Rc;

use piecrust_core::{Item, ItemId, Progress, Text, Tool, ToolState, Turn};

use super::model::{Chat, Connection, LONG_PROMPT};
use crate::shared::kit::theme::{self, S1, S2, S3, S4, S5};
use crate::shared::kit::{
    ARROW_UP, Button, ButtonVariant, Color, El, GrowthSpec, Icon, IconButtonVariant, Key, KeyEvent,
    Kit, LiveRegion, STOP, ScrollSpec, TextArea, Tx, col, disclosure, el, glyphs, icon_button,
    label, lines, mark, paragraph, prose, row, tag,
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

pub(crate) fn view<S: 'static>(chat: &Chat, k: &Rc<Kit>, port: Port<S, Chat>) -> El {
    col()
        .key("chat")
        .role("main")
        .label("대화")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(k.c.bg_base)
        .child(if chat.items.is_empty() {
            empty(chat, k)
        } else {
            transcript(chat, k, port)
        })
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

fn empty(chat: &Chat, k: &Kit) -> El {
    let (title, below) = match chat.connection {
        Connection::Starting => ("연결하는 중", ""),
        Connection::Lost => ("세션 프로세스와 연결이 끊겼습니다", chat.workspace()),
        Connection::Up => ("새 대화입니다", chat.workspace()),
    };
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .center()
        .gap(S1)
        .px(S5)
        .child(
            label(title, theme::TITLE, k.c.text_base)
                .role("heading")
                .level(1),
        )
        .child(label(below, theme::UI, k.c.text_muted))
}

fn transcript<S: 'static>(chat: &Chat, k: &Rc<Kit>, port: Port<S, Chat>) -> El {
    let of_row = Row { k: k.clone(), port };
    let rows = col()
        .w_full()
        .gap(S2)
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
        .py(S5)
        .gap(S4)
        .scroll(ScrollSpec { stick_bottom: true })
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
                .py(S1)
                .role("article")
                .label("답")
                .child(self.prose("answer", text, *progress == Progress::Streaming))
                .children(shortened(k, text))
                .children(cut(k, *progress)),
            Item::Thinking(text, progress) => self.thinking(chat, id, text, *progress),
            Item::Tool(tool) => self.tool(chat, id, tool),
            Item::Dismissed(text) => event(k, None, "답하지 않고 닫은 질문", text),
            Item::Notice(text) => event(k, None, "알림", text),
            Item::Problem(text) => {
                let sign = (&glyphs::CIRCLE_X, k.c.danger.icon);
                event(k, Some(sign), "오류", text)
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
            Button::new(if open { "접기" } else { "모두 보기" })
                .variant(ButtonVariant::Ghost)
                .press_on_return(true)
                .on_press(self.toggle(id))
                .build(k)
        });
        // What was asked starts a part of the conversation.
        col().pt(S4).items_end().child(
            col()
                .role("article")
                .label("내 메시지")
                .gap(S1)
                .px(S3)
                .py(S2)
                .radius(k.radius.lg)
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
            .children((!open).then(|| label(first_line(text), theme::SMALL, k.c.text_faint)));
        col()
            .gap(S1)
            .child(disclosure(k, "생각", open, line).on_press(self.toggle(id)))
            .children(open.then(|| {
                let words = self.prose("thinking", text, progress == Progress::Streaming);
                inside(col().child(words).children(shortened(k, text)))
            }))
            .children(cut(k, progress))
    }

    fn tool(&self, chat: &Chat, id: ItemId, tool: &Tool) -> El {
        let k = &*self.k;
        let unfolded = chat.unfolded.get(&id);
        let (state, sign, color) = match tool.state {
            ToolState::Requested => ("준비 중", None, k.c.text_muted),
            ToolState::Running => ("실행 중", None, k.c.info.fg),
            ToolState::Succeeded => ("완료", Some(&glyphs::CIRCLE_CHECK), k.c.success.fg),
            ToolState::Failed => ("실패", Some(&glyphs::CIRCLE_X), k.c.danger.fg),
            ToolState::Cut => ("중단됨", None, k.c.warning.fg),
        };
        let name = first_line(&tool.name);
        let input = first_line(&tool.input);
        let line = row()
            .gap(S2)
            .center_y()
            .child(label(name, theme::UI_STRONG, k.c.text_muted))
            .child(if unfolded.is_some() {
                el().grow(1.0)
            } else {
                label(input, theme::CODE, k.c.text_muted).grow(1.0)
            })
            .children(sign.map(|sign| mark(sign, color)))
            .child(tag(state, theme::SMALL, color));
        let head = disclosure(
            k,
            format!("{name} {input}, {state}"),
            unfolded.is_some(),
            line,
        );
        let detail = unfolded.map(|unfolded| {
            let get = self.port.get;
            let output = (!tool.output.as_str().is_empty()).then(|| {
                let starts = unfolded.starts.clone();
                lines::<S>(k, "output", "출력", starts, move |state| {
                    get(state).output(id)
                })
            });
            inside(
                col()
                    .gap(S2)
                    .child(paragraph(tool.input.as_str(), theme::CODE, k.c.text_base))
                    .children(output)
                    .children(shortened(k, &tool.output)),
            )
        });
        col().child(head.on_press(self.toggle(id))).children(detail)
    }
}

/// What belongs to the line above it.
fn inside(content: El) -> El {
    content.w_full().pl(S5).pt(S1).pb(S2)
}

fn event(k: &Kit, sign: Option<(&'static Icon, Color)>, name: &'static str, text: &Text) -> El {
    row()
        .role("note")
        .label(name)
        .gap(S2)
        .children(sign.map(|(sign, color)| mark(sign, color)))
        .child(tag(name, theme::UI_STRONG, k.c.text_base))
        .child(paragraph(text.as_str(), theme::UI, k.c.text_muted).grow(1.0))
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
        .build(k)
        // The edge that rune gives it can hardly be seen.
        .border(1.0, k.c.border_strong)
        .key(PROMPT);
    let button = if chat.is_busy() && chat.draft.text.trim().is_empty() {
        icon_button(&STOP, "작업 중단").on_press(move |state: &mut S, tx: &mut Tx| {
            (port.ask)(state, Request::Send(Command::Abort), tx);
        })
    } else {
        icon_button(&ARROW_UP, "보내기").on_press(submit)
    };
    let button = button
        .variant(IconButtonVariant::Contrast)
        .press_on_return(true);
    measured(
        col()
            .child(
                row()
                    .gap(S2)
                    .items_end()
                    .child(col().grow(1.0).min_w(0.0).child(input))
                    .child(button.build(k)),
            )
            .child(status(chat, k)),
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
