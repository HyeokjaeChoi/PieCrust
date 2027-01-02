use std::rc::Rc;

use piecrust_client::attach::{Waiting, listed, written};
use piecrust_client::files::{Files, Mark};
use piecrust_client::points::REVIVE;
use piecrust_client::provider;
use piecrust_client::pull::LOG_UNREAD;
use piecrust_client::slash::Offer;
use piecrust_client::{Command, OPENING, State, VimKey, latin, size, tool_row};
use piecrust_core::makers::Maker;
use piecrust_core::{
    FilePath, Item, ItemId, Progress, Source, Sourced, Text, Tool, ToolState, Turn,
};

use super::aim;
use super::call::{Drawn, about};
use super::find::{self, Part, To, marks};
use super::harness;
use super::model::{Chat, Fold, LONG_PROMPT, Taken, Tone, Unfolded};
use crate::shared::kit::theme::{self, S1, S2, S3, S4, S5};
use crate::shared::kit::{
    ARROW_DOWN, ARROW_UP, Align, AutoComplete, Button, CORNER_DOWN_RIGHT, Color, El,
    FileDialogOptions, FindBar, Icon, Key, KeyEvent, Kit, LiveRegion, MIC, NEW_FROM, PAPERCLIP,
    Picture, Placement, PopupItem, PopupList, RELOAD, SHIELD, STOP, ScrollSpec, TextArea, Tx, UNDO,
    VirtualFill, arrives, boxed, card as kit_card, coded_line, col, commanded, copies_words,
    copy_button, disclosure, dot, el, faint_button, floating, gives, glyphs, icon_button, label,
    lines, live, mark, meanwhile, of_a_key, paragraph, path, popping, pressable, primary, prose,
    quiet, remedy, row, scrolling, secondary, shown_with, step, step_line, stumbled, swapping, tag,
    thumbnail, unfolding, waits_for_another, with_code,
};
use crate::shared::panel::{acts, details, ruled, source_mark};
use crate::shared::sight::pressed_at;
use crate::shared::{Port, Request};

pub(super) const TRANSCRIPT: &str = "transcript";
const PROMPT: &str = "prompt";

/// What one row needs from outside of the state.
struct Row<S: 'static> {
    k: Rc<Kit>,
    port: Port<S, Chat>,
}

/// What the window puts around the conversation.
pub(crate) struct Around<'a> {
    /// The bar above it.
    pub(crate) head: El,
    /// The window has no room for anything beside it.
    pub(crate) narrow: bool,
    /// How wide the row below the input is.
    pub(crate) row: f32,
    /// The bar says where the agent works, so the row below the input does not.
    pub(crate) placed: bool,
    /// The branch of a folder of its own, where the bar does not name it.
    pub(crate) branch: Option<&'a Text>,
    /// The panel of the goal is beside it.
    pub(crate) goal: bool,
}

/// The key of the row of the buttons in the input.
const ACTIONS: &str = "actions";

/// `waited` is whether the start already took longer than anyone overlooks.
pub(crate) fn view<S: 'static>(
    chat: &Chat,
    waited: bool,
    around: Around<'_>,
    k: &Rc<Kit>,
    port: Port<S, Chat>,
    layers: &mut Vec<El>,
) -> El {
    let nothing = chat.items.is_empty();
    // The input and the row below it, which is as wide, have no room for everything then.
    let narrow = around.row < theme::ROOMY;
    let session = col()
        .key(format!("session {}", chat.attached))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        // What a session brings along is there. Only what comes later arrives.
        .child(
            col()
                .key("content")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .mount_whole()
                .child(if nothing {
                    waits_for_another(empty(chat, waited, k)).key("empty")
                } else {
                    transcript(chat, k, port)
                }),
        )
        .children(chat.behind.then(|| to_the_end::<S>(k)));
    let placed = around.placed;
    // One surface from the bar to the row below the input. Around it is the ground of the window,
    // for which a narrow one has no room.
    let margin = if around.narrow { 0.0 } else { S2 };
    let round = if around.narrow { 0.0 } else { k.radius.lg };
    col()
        .key("chat")
        .role("main")
        .label("대화")
        .on_drop_files(move |state: &mut S, paths, tx: &mut Tx| {
            (port.get_mut)(state).attach_paths(paths, pressed_at(tx));
        })
        .w_full()
        .min_h(0.0)
        .my(margin)
        .fill(k.bg.default.rest)
        .radius(round)
        .clip_rounded(round)
        .child(
            col()
                .key(harness::ABOVE)
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(around.head)
                .children(chat.find.as_ref().map(|find| find_bar(find, k, port)))
                .child(waits_for_another(kept(session, 0, port))),
        )
        .child(kept(
            instead(chat, k, port).unwrap_or_else(|| {
                composer(
                    chat,
                    [narrow, around.narrow, around.goal],
                    (placed, around.branch),
                    k,
                    port,
                    layers,
                )
            }),
            1,
            port,
        ))
        // The input is in the middle as long as there is nothing above it.
        .child(
            el().key("below")
                .grow(if nothing { theme::EMPTY_BELOW } else { 0.0 }),
        )
}

/// Keeps where a part lies: the sheet below the page gives way to what the input takes.
fn kept<S: 'static>(part: El, at: usize, port: Port<S, Chat>) -> El {
    part.on_layout_tx(move |state: &mut S, rect, tx| {
        let chat = (port.get_mut)(state);
        let before = (chat.around(), chat.has_room());
        if let Some(kept) = chat.laid.get_mut(at) {
            *kept = rect;
        }
        if (chat.around() - before.0).abs() < 0.5 && chat.has_room() == before.1 {
            tx.live_only();
        } else {
            // Layout runs no turn of the window by itself.
            tx.request_poll();
        }
    })
}

/// Focuses the input.
pub(crate) fn focus(tx: &mut Tx) {
    tx.focus_when_shown(PROMPT, false);
}

/// Focuses the button that stands in the place of the input.
pub(crate) fn focus_on_way(tx: &mut Tx) {
    tx.focus_when_shown(WAY, false);
}

/// Scrolls the conversation by pages from anywhere on the page.
pub(crate) fn scroll(pages: i32, tx: &mut Tx) {
    tx.scroll_page(TRANSCRIPT, pages);
}

pub(crate) fn scroll_to_end(tx: &mut Tx) {
    tx.scroll_to_bottom_instant(TRANSCRIPT);
}

/// The column of the conversation. What is in it has one left edge: a box fills the column and
/// its words are `S4` inside, and the rest starts as far inside.
fn measured(content: El) -> El {
    col()
        .w_full()
        .px(S2)
        .items_center()
        .child(content.w_full().max_w(theme::MEASURE + 2.0 * S4))
}

fn empty(chat: &Chat, waited: bool, k: &Kit) -> El {
    let page = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .justify_end()
        .items_center()
        .gap(S2)
        .px(S5)
        .pb(S5);
    match chat.seat.state {
        _ if chat.seat.opening && !waited => page,
        _ if chat.seat.opening => page
            .child(row().gap(S2).center_y().child(live(k)).child(label(
                "세션을 여는 중입니다",
                theme::UI,
                k.fg.muted,
            )))
            .child(label(OPENING, theme::SMALL, k.fg.muted)),
        // It is said above the input.
        State::Opening | State::Choosing | State::OtherBuild | State::Lost => page,
        State::Attached if !chat.has_room() => page,
        State::Attached => {
            let place = chat.workspace();
            let name = folder(place.rsplit('/').next().unwrap_or_default());
            let asks = match name.is_empty() {
                true => "무엇을 할까요?".to_owned(),
                false => format!("{name}에서 무엇을 할까요?"),
            };
            let asks = paragraph(asks, theme::TITLE, k.fg.neutral);
            page.child(asks.align(Align::Center).role("heading").level(1))
        }
    }
}

/// The way back to the newest text. It lies over the conversation and takes no room of its own.
fn to_the_end<S: 'static>(k: &Kit) -> El {
    let button = icon_button(k, &ARROW_DOWN, "맨 아래로")
        .press_on_return(true)
        // The button goes when the conversation says that it is near its end. A way that the user
        // takes back would otherwise leave no button.
        .on_press(move |_: &mut S, tx: &mut Tx| {
            // From the keyboard it is there at once.
            if tx.focus_visible() {
                scroll_to_end(tx);
            } else {
                tx.scroll_to_bottom(TRANSCRIPT);
            }
            focus(tx);
        });
    let round = theme::BUTTON / 2.0;
    let ground = row()
        .radius(round)
        .fill(k.bg.floating.rest)
        .border(theme::HAIR, k.stroke.weak);
    let way = col()
        .key("to the end")
        .w_full()
        .h(theme::BUTTON)
        .mt(-(theme::BUTTON + S3))
        .mb(S3)
        .center()
        // Text goes on under it.
        .child(floating(k, ground.child(button.build(k).radius(round))));
    popping(way)
}

/// Above the conversation, so that it hides none of it.
fn find_bar<S: 'static>(find: &find::Find, k: &Kit, port: Port<S, Chat>) -> El {
    let get_mut = port.get_mut;
    let step = move |state: &mut S, newer: bool, tx: &mut Tx| {
        get_mut(state).look(if newer { To::Newer } else { To::Older }, tx);
    };
    let bar = FindBar::new(&find.field)
        .label("대화에서 찾기")
        .placeholder("대화에서 찾기")
        .input_key(find::FIELD)
        .matches(find.number, find.count)
        .on_edit_opt(move |state: &mut S| {
            let find = get_mut(state).find.as_mut();
            find.map(|find| &mut find.field)
        })
        .on_change(move |state: &mut S, tx| get_mut(state).look(To::Last, tx))
        .on_step(step)
        // It begins at the end, so Enter goes up.
        .on_enter(move |state: &mut S, forward, tx| {
            step(state, !forward, tx);
            true
        })
        .previous_shortcut("enter")
        .next_shortcut("shift+enter")
        .close_shortcut("escape")
        .on_close(move |state: &mut S, tx| {
            get_mut(state).close_find();
            focus(tx);
        });
    // rune writes that nothing was found in the colour of a failure. Words of our own are muted.
    let bar = if find.count == 0 && !find.field.text.is_empty() {
        bar.status_text("없습니다")
    } else {
        bar
    };
    let bar = bar
        .build(k)
        .fill(k.bg.default.rest)
        // The bar is the box of its field, which rune draws without one.
        .border(theme::HAIR, k.stroke.contrast);
    row()
        .key("find")
        .w_full()
        .justify_end()
        .px(S4)
        .pb(S2)
        .child(bar)
}

fn transcript<S: 'static>(chat: &Chat, k: &Rc<Kit>, port: Port<S, Chat>) -> El {
    let of_row = Row { k: k.clone(), port };
    let rows = copies_words(col())
        .w_full()
        .selection_group(true)
        // With the keyboard the words can be selected and copied. The caret is the focus that
        // shows: no ring around all of it.
        .caret_browsing(true)
        .no_focus_ring()
        // All of the conversation would be brought into view from its top. Scrolling by nothing
        // says that the place stays.
        .on_focus_change(|_: &mut S, focused, tx| {
            if focused {
                tx.scroll_by_f64(TRANSCRIPT, None, Some(0.0));
            }
        })
        .role("log")
        .label("대화 기록")
        .growth(theme::CONVERSATION)
        .virtual_rows::<S>(
            chat.items.len(),
            theme::MESSAGE_GUESS,
            move |state, at| ((port.get)(state).forgotten + at as u64).to_string().into(),
            move |state, at| {
                let chat = (port.get)(state);
                match chat.item(at) {
                    Some((id, item)) => {
                        let content = of_row.item(chat, id, item);
                        let content = match chat.folds(id) {
                            Some(fold) => of_row.folded(chat, at, &fold, content),
                            None => content,
                        };
                        // A message of the user is a box, with its own room inside.
                        let (content, from) = match item {
                            Item::User(_) => (content, theme::SENT_FROM),
                            _ => (content.px(S4), theme::ARRIVE_FROM),
                        };
                        measured(arrives(content, from))
                    }
                    None => el(),
                }
            },
        )
        .virtual_rows_append_only()
        .virtual_rows_version((chat.attached, chat.forgotten))
        // All rows around what is in view in one frame. Rows that the toolkit measures later
        // push what is read by what their guess was wrong, with the next Tab.
        .virtual_fill(VirtualFill::Eager)
        // Or, with a panel beside it, the rows keep their old heights for a while and cut what
        // has wrapped anew.
        .hold_landing_width();
    let forgotten = (chat.forgotten > 0).then(|| {
        let words = format!("오래된 기록 {}개는 지워졌습니다", chat.forgotten);
        measured(paragraph(words, theme::NOTE, k.fg.muted).px(S4))
    });
    col()
        .key(TRANSCRIPT)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pb(S5)
        .scroll(ScrollSpec { stick_bottom: true })
        // Scrolled up, what is read stays where it is when a new width wraps the rows above.
        .scroll_anchor()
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
                .pt(S2)
                .role("article")
                .label("답")
                .child(self.prose(chat, id, "answer", text, *progress == Progress::Streaming))
                .children(shortened(k, text))
                .children(cut(k, *progress))
                .children(chat.ends(id).map(|last| self.after(chat, id, text, last)))
                .hover_group(),
            Item::Thinking(text, progress) => self.thinking(chat, id, text, *progress),
            Item::Tool(tool) => self.tool(chat, id, tool),
            Item::Dismissed(text) => self.event(chat, id, None, "답하지 않고 닫은 질문", text),
            Item::Notice(text) => self.event(chat, id, None, "알림", text),
            Item::HarnessStderr(text) => {
                self.event(chat, id, None, "샌드박스 안 pi의 오류 출력", text)
            }
            Item::Announcement(text) => {
                let ask = self.port.ask;
                let undo = chat.undoes(id).then(|| {
                    let undo = secondary(REVIVE, k)
                        .on_press(move |state: &mut S, tx: &mut Tx| ask(state, Request::Undo, tx));
                    row().pt(S1).child(undo.build(k))
                });
                // The missing key of another maker is said here. Words that are looked for are
                // marked in the whole text.
                let port = self.port;
                let looked_for = !chat.found(id, Part::Text, 0, text.as_str()).is_empty();
                let command = of_missing(chat, text.as_str(), k, port, |maker| {
                    puts_key(secondary(PUT, k), maker, k, port)
                });
                let words = command.filter(|_| !looked_for);
                let words = words.unwrap_or_else(|| self.words(chat, id, text));
                announcement(k, words, undo)
            }
            Item::Problem(text) => {
                let sign = (&glyphs::CIRCLE_X, k.fg.critical);
                // The next message goes on from here, which is all there is to do about it.
                let last = chat.items.back() == Some(&id);
                let next = (last && chat.session.turn() == Turn::Idle).then(|| {
                    let words = "메시지를 보내면 여기서 이어집니다.";
                    paragraph(words, theme::NOTE, k.fg.neutral)
                });
                let again = chat.to_retry(id).map(|_| {
                    let again = secondary("다시 시도", k).on_press(self.again(id));
                    row().pt(S1).child(again.build(k))
                });
                let event = match provider::refused(text.as_str()) {
                    // What it means in our words, and below it what came.
                    Some(ours) => {
                        let open = chat.unfolded.contains_key(&id);
                        let came = open.then(|| {
                            let came = paragraph(text.as_str(), theme::SMALL, k.fg.muted);
                            self.marked(chat, id, Part::Text, came)
                        });
                        // Headed by what failed, and then what to do.
                        let (what, next) = ours.split_once(". ").unwrap_or((ours, ""));
                        let next = (!next.is_empty()).then(|| {
                            let next = paragraph(next, theme::NOTE, k.fg.muted);
                            self.marked(chat, id, Part::Text, next)
                        });
                        event(
                            k,
                            Some(sign),
                            what.trim_end_matches('.'),
                            col().children(next),
                        )
                        .child(details(open, k, self.toggle(id), came))
                    }
                    None => self.event(chat, id, Some(sign), "오류", text),
                };
                event.children(next).children(again)
            }
        }
    }

    /// What can be done with an answer, in a line that is as high without it: nothing moves when a
    /// run is over, nor when the pointer comes to an earlier answer.
    fn after(&self, chat: &Chat, id: ItemId, text: &Text, last: bool) -> El {
        let k = &*self.k;
        let line = row().h(theme::BUTTON).ml(-S2).gap(S1);
        if last && chat.goes_on() {
            return line;
        }
        let port = self.port;
        let copied = chat.copied.what() == Some(text.as_str());
        let copy = copy_button(k, "답 복사", copied)
            .press_on_return(true)
            .on_press(move |state: &mut S, tx: &mut Tx| {
                let chat = (port.get_mut)(state);
                if let Some(Item::Answer(text, _)) = chat.session.transcript().get(id) {
                    chat.copied.copy(text.as_str().to_owned(), tx);
                }
            });
        let again = chat.to_retry(id).map(|_| {
            icon_button(k, &RELOAD, "같은 메시지로 다시 답 받기")
                .press_on_return(true)
                .on_press(self.again(id))
                .build(k)
        });
        let line = line.child(copy.build(k)).children(again);
        if last { line } else { acts(line) }
    }

    /// Sends the message again that led to the problem or the answer.
    fn again(&self, id: ItemId) -> impl Fn(&mut S, &mut Tx) + 'static {
        let port = self.port;
        move |state: &mut S, tx: &mut Tx| {
            if let Some(request) = (port.get_mut)(state).retry(id) {
                (port.ask)(state, request, tx);
            }
            focus(tx);
        }
    }

    /// A step of work that is over. The first one brings the line that stands for all of them.
    fn folded(&self, chat: &Chat, at: usize, fold: &Fold, step: El) -> El {
        let k = &*self.k;
        let step = unfolding(fold.open.then(|| step.pl(S4)));
        if !fold.starts {
            return step;
        }
        let (mut steps, mut broken, mut cut) = (0, 0, 0);
        for step in chat.steps(at) {
            steps += 1;
            if let Item::Tool(tool) = step {
                broken += usize::from(tool.state == ToolState::Failed);
                cut += usize::from(tool.state == ToolState::Cut);
            }
        }
        let name = format!("작업 {steps}단계");
        let mut spoken = name.clone();
        let mut line = row()
            .gap(S2)
            .center_y()
            .child(tag(name, theme::UI, k.fg.muted));
        if broken > 0 {
            spoken = format!("{spoken}, 실패 {broken}");
            // The work went on after it. What ended the work is said below, in red.
            let count = tag(broken.to_string(), theme::SMALL, k.fg.subtle);
            line = line.child(row().gap(S1).center_y().child(stumbled(k)).child(count));
        }
        if cut > 0 {
            let words = format!("중단 {cut}");
            spoken = format!("{spoken}, {words}");
            line = line.child(tag(words, theme::SMALL, k.fg.warning));
        }
        let (port, work) = (self.port, fold.work);
        let head = disclosure(k, spoken, fold.open, line)
            .on_press(move |state: &mut S| (port.get_mut)(state).toggle_work(work));
        col().items_start().child(head).child(step)
    }

    /// With the words marked that the user looks for.
    fn marked(&self, chat: &Chat, id: ItemId, part: Part, text: El) -> El {
        text.highlight_texts(|text| marks(&self.k, chat.found(id, part, 0, text)))
    }

    fn prose(&self, chat: &Chat, id: ItemId, key: &str, text: &Text, grows: bool) -> El {
        let ask = self.port.ask;
        prose::<S>(
            &self.k,
            key,
            text.as_str(),
            grows,
            chat.found(id, Part::Text, 0, text.as_str()),
            find::HERE,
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
        // The files that came with it are shown by their names, after what was written.
        let pictures = chat.pictures_of(text.as_str());
        let files = listed(text.as_str()).enumerate().map(|(at, path)| {
            let picture = pictures.get(at).and_then(Option::as_ref);
            let name = path.rsplit('/').next().unwrap_or(path);
            row()
                .gap(S2)
                .center_y()
                .max_w_full()
                .child(sign(k, picture))
                .child(label(name, theme::SMALL, k.fg.muted))
        });
        let files: Vec<El> = files.collect();
        let whole = written(text.as_str());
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
            quiet(if open { "접기" } else { "모두 보기" }, k)
                .flush()
                .on_press(self.toggle(id))
                .build(k)
        });
        let ask = self.port.ask;
        let branch = icon_button(k, &NEW_FROM, "여기서 새 세션")
            .press_on_return(true)
            .on_press(move |state: &mut S, tx: &mut Tx| ask(state, Request::Branch(id), tx))
            .build(k)
            // On the middle of the last line. It is read after the message that it is about.
            .pin(Some(0.0), None, None, Some(S1));
        let branch = shown_with(branch);
        // What was asked starts a part of the conversation. It is as wide as its words and lies at
        // the right, where the input ends, so that who said what is seen without reading.
        let band = col()
            .items_start()
            .gap(S2)
            .px(S4)
            .py(S3)
            .fill(k.bg.neutral_weak.rest)
            .max_w(theme::PROMPT)
            .shrink()
            .radius(k.radius.lg)
            .children((!shown.is_empty()).then(|| {
                let words = paragraph(shown, theme::BODY, k.fg.neutral);
                self.marked(chat, id, Part::Text, words)
            }))
            .children(files)
            .children(button)
            .children(shortened(k, text));
        // The button shows while the pointer is on the message or the keyboard is in it. Its room
        // is there all the time, so that nothing moves when it shows.
        let said = row()
            .role("article")
            .label("내 메시지")
            .hover_group()
            .max_w_full()
            .pl(theme::BUTTON + S2)
            .child(band.min_w(0.0))
            .child(branch);
        // A turn is its message and then the work, which stands nearer to what comes of it.
        col().w_full().items_end().pt(S2).pb(S5).child(said)
    }

    fn thinking(&self, chat: &Chat, id: ItemId, text: &Text, progress: Progress) -> El {
        let k = &*self.k;
        let open = chat.unfolded.contains_key(&id);
        let line = row()
            .gap(S2)
            .center_y()
            .child(tag("생각", theme::UI, k.fg.muted).min_w(theme::TOOL_NAME.0))
            .children((!open).then(|| label(first_line(text), theme::UI, k.fg.subtle)));
        let words = open.then(|| {
            let words = self.prose(chat, id, "thinking", text, progress == Progress::Streaming);
            inside(col().child(words).children(shortened(k, text)))
        });
        col()
            .items_start()
            .child(step(k, "생각", open, line).on_press(self.toggle(id)))
            .child(unfolding(words))
            .children(cut(k, progress))
    }

    fn tool(&self, chat: &Chat, id: ItemId, tool: &Tool) -> El {
        let k = &*self.k;
        let unfolded = chat.unfolded.get(&id);
        let state = match tool.state {
            ToolState::Requested => "준비 중",
            ToolState::Running => "실행 중",
            ToolState::Succeeded => "완료",
            ToolState::Failed => "실패",
            ToolState::Cut => "중단됨",
        };
        // Told by its form. Most of them go well, and one that is only prepared is not at work
        // yet: neither needs a sign.
        let sign = match tool.state {
            ToolState::Requested | ToolState::Succeeded => None,
            ToolState::Running => Some(live(k).help(state)),
            ToolState::Failed => Some(stumbled(k).help(state)),
            ToolState::Cut => Some(tag(state, theme::SMALL, k.fg.warning)),
        };
        let name = first_line(&tool.name);
        let half = tool.state == ToolState::Requested;
        let ours = tool_row(tool.name.as_str(), &tool.input, half);
        // Our word for one of our tools, in the font of the app. Any other keeps the name that it
        // came with, as code.
        let (called, about, font, then) = match &ours {
            Some(row) => {
                let called = tag(row.verb, theme::UI, k.fg.muted).help(name);
                let font = if row.code { theme::CODE } else { theme::UI };
                (called, row.about.clone(), font, row.then.as_str())
            }
            None => {
                let called = tag(name, theme::CODE, k.fg.muted).help_when_truncated(name);
                let about = match (about(&tool.input), tool.state) {
                    (Some(about), _) => about,
                    // Half of it says little, and it would move with each piece.
                    (None, ToolState::Requested) => Text::default(),
                    (None, _) => Text::new(first_line(&tool.input)),
                };
                (called, about, theme::CODE, "")
            }
        };
        // Its line says what came of it, once it did.
        let made = made_image(tool);
        let about = match made {
            Some(_) => "",
            None => about.as_str(),
        };
        let called = called
            .truncate()
            // What it works on is cut, not its name.
            .shrink_by(0.0)
            .min_w(theme::TOOL_NAME.0)
            .max_w(theme::TOOL_NAME.1);
        let line = row()
            .gap(S2)
            .center_y()
            .child(self.marked(chat, id, Part::Text, called))
            .children((!about.is_empty()).then(|| match font == theme::UI {
                true => coded_line(about, font, k.fg.subtle),
                false => label(about, font, k.fg.subtle),
            }))
            .children((!then.is_empty()).then(|| tag(then, theme::UI, k.fg.subtle)))
            // Another state is another element, which fades in.
            .children(sign.map(|sign| waits_for_another(sign).key(state)));
        let spoken = match &ours {
            Some(row) => {
                let said = [row.verb, about, then].into_iter();
                let said: Vec<_> = said.filter(|words| !words.is_empty()).collect();
                format!("{}, {name}, {state}", said.join(" "))
            }
            None if about.is_empty() => format!("{name}, {state}"),
            None => format!("{name} {about}, {state}"),
        };
        let head = step(k, spoken, unfolded.is_some(), line).on_press(self.toggle(id));
        let head = match made {
            Some((written, facts)) => self.made(head, written, facts),
            None => head,
        };
        let detail = unfolded.map(|unfolded| self.call(chat, id, tool, unfolded));
        col().items_start().child(head).child(unfolding(detail))
    }

    /// The line of an image that was made: its file, which opens in the panel of the files if it
    /// is in the workspace, its size and what it cost.
    fn made(&self, head: El, written: &str, facts: String) -> El {
        let k = &*self.k;
        let file = match FilePath::new(written) {
            Some(file) => {
                let ask = self.port.ask;
                let link = row()
                    .role("link")
                    .label(format!("{written} 파일 열기"))
                    .focusable(true)
                    .press_on_return()
                    .h(theme::TOOL_ROW)
                    .min_w(0.0)
                    .px(S1)
                    .center_y()
                    .radius(k.radius.md)
                    .child(path(written, theme::CODE, k.fg.accent));
                pressable(k, k.bg.default, link).on_press(move |state: &mut S, tx: &mut Tx| {
                    ask(state, Request::Show(file.clone()), tx);
                })
            }
            // Outside the workspace: the panel has no such file.
            None => row()
                .min_w(0.0)
                .px(S1)
                .child(path(written, theme::CODE, k.fg.subtle)),
        };
        row()
            .w_full()
            .gap(S1)
            .center_y()
            .child(head.shrink_by(0.0))
            .child(file)
            .child(tag(facts, theme::SMALL, k.fg.subtle))
    }

    fn event(
        &self,
        chat: &Chat,
        id: ItemId,
        sign: Option<(&'static Icon, Color)>,
        name: &'static str,
        text: &Text,
    ) -> El {
        event(&self.k, sign, name, self.words(chat, id, text))
    }

    fn words(&self, chat: &Chat, id: ItemId, text: &Text) -> El {
        let text = paragraph(text.as_str(), theme::NOTE, self.k.fg.muted);
        self.marked(chat, id, Part::Text, text)
    }

    /// Everything that went into a tool and came out of it.
    fn call(&self, chat: &Chat, id: ItemId, tool: &Tool, unfolded: &Unfolded) -> El {
        let k = &*self.k;
        let get = self.port.get;
        // A long text, with the words marked in the lines that are in sight.
        let long = |name: &str, part: Part, starts, whole: Whole<S>| {
            let key = chat.box_key(id, part).unwrap_or_default();
            let of_line = self.k.clone();
            lines::<S>(k, key, name, starts, whole, move |state, from, line| {
                marks(&of_line, get(state).found(id, part, from, line))
            })
        };
        let named = |name: El, content: El| col().w_full().gap(S1).child(name).child(content);
        let title = |words: &str| label(words, theme::SMALL, k.fg.muted);
        let input = unfolded.parts.iter().enumerate().map(|(nth, part)| {
            match part.drawn {
                Drawn::Code => {}
                Drawn::Words => {
                    let text = part.text.as_str().to_owned();
                    let text = with_code(text, part.code.clone(), theme::NOTE, k.fg.neutral);
                    return self.marked(chat, id, Part::Input(nth), text);
                }
                Drawn::Step(step) => {
                    let line = step_line(k, step, part.text.as_str(), part.code.clone());
                    return self.marked(chat, id, Part::Input(nth), line);
                }
            }
            let name = part.name.as_str();
            let content = if part.starts.len() > theme::OUTPUT_LINES {
                long(
                    &format!("입력 {name}"),
                    Part::Input(nth),
                    part.starts.clone(),
                    Box::new(move |state| get(state).argument(id, nth)),
                )
            } else {
                let text = paragraph(part.text.as_str(), theme::CODE, k.fg.neutral);
                boxed(k, self.marked(chat, id, Part::Input(nth), text))
            };
            let name = match (name.is_empty(), part.known) {
                (true, _) => title("입력"),
                (_, true) => title(name),
                (_, false) => label(name, theme::CODE, k.fg.muted),
            };
            named(name, content)
        });
        let output = (!tool.output.as_str().is_empty()).then(|| {
            let content = long(
                "출력",
                Part::Output,
                unfolded.starts.clone(),
                Box::new(move |state| get(state).output(id)),
            );
            named(title("출력"), content)
        });
        // Which tool it was, where the row says our word for it.
        let real = tool_row(tool.name.as_str(), &tool.input, false).map(|_| {
            let real = label(first_line(&tool.name), theme::CODE, k.fg.muted);
            self.marked(chat, id, Part::Text, real)
        });
        inside(
            col()
                .gap(S3)
                .children(real)
                .children(input)
                .children(output)
                .children(shortened(k, &tool.output)),
        )
    }
}

/// The file and the facts of an image that was made, from what the tool `make_image` gave back:
/// `art/fox.png · 1024 × 1024 px · about $0.040`. Code inside wrote it, so only numbers pass for
/// facts. `None` for anything else.
fn made_image(tool: &Tool) -> Option<(&str, String)> {
    if tool.name.as_str() != "make_image" || tool.state != ToolState::Succeeded {
        return None;
    }
    let (rest, price) = tool.output.as_str().trim_end().rsplit_once(" · ")?;
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let price = match price.strip_prefix("about $") {
        Some(dollars) => {
            let (whole, cents) = dollars.split_once('.')?;
            (digits(whole) && digits(cents)).then(|| format!("약 ${dollars}"))?
        }
        None => (price == "cost unknown").then(|| "비용 모름".to_owned())?,
    };
    let sized = rest.rsplit_once(" · ").filter(|(_, size)| {
        let sides = size.strip_suffix(" px");
        let sides = sides.and_then(|sides| sides.split_once(" × "));
        sides.is_some_and(|(wide, high)| digits(wide) && digits(high))
    });
    let (path, facts) = match sized {
        Some((path, size)) => (path, format!("{size} · {price}")),
        None => (rest, price),
    };
    let bare = !path.is_empty() && !path.contains('\n') && !path.contains(" · ");
    bare.then_some((path, facts))
}

type Whole<S> = Box<dyn Fn(&S) -> &str>;

/// What belongs to the line above it.
fn inside(content: El) -> El {
    content.w_full().pt(S1).pb(S3)
}

/// What is neither of the user nor of the model, under the name of what it is.
fn event(k: &Kit, sign: Option<(&'static Icon, Color)>, name: &'static str, words: El) -> El {
    let title = row()
        .gap(S1)
        .center_y()
        .children(sign.map(|(sign, color)| mark(sign, color)))
        .child(tag(name, theme::UI_STRONG, k.fg.neutral));
    col()
        .role("note")
        .label(name)
        .items_start()
        .gap(S1)
        .py(S2)
        .child(title)
        .child(words)
}

/// What PieCrust itself says, in one quiet line. Its sign is in the margin, where nothing from the
/// session is drawn: that tells it from the words of the agent, so the line needs no title.
fn announcement(k: &Kit, words: El, below: Option<El>) -> El {
    const NAME: &str = "PieCrust 알림";
    let sign = row()
        .h(theme::NOTE.line_height)
        .center_y()
        .child(mark(&SHIELD, k.fg.muted))
        .help(NAME);
    let words = col()
        .shrink()
        .min_w(0.0)
        .gap(S1)
        .items_start()
        .child(words)
        .children(below);
    let line = row()
        .role("note")
        .label(NAME)
        .items_start()
        .ml(-theme::MARGIN_SIGN)
        .py(S4)
        .gap(S1)
        .child(sign)
        .child(words);
    // The column of the conversation is centered, which would move the words by half the sign.
    col().child(line)
}

fn cut(k: &Kit, progress: Progress) -> Option<El> {
    let words = "여기서 끊겼습니다";
    (progress == Progress::Cut).then(|| label(words, theme::SMALL, k.fg.warning))
}

fn shortened(k: &Kit, text: &Text) -> Option<El> {
    let dropped = size(text.dropped() as u64);
    let words = format!("너무 길어서 뒤의 {dropped}를 버렸습니다");
    (text.dropped() > 0).then(|| label(words, theme::SMALL, k.fg.warning))
}

fn first_line(text: &Text) -> &str {
    let mut lines = text.as_str().lines();
    lines.find(|line| !line.trim().is_empty()).unwrap_or("")
}

/// What Enter does while a run goes on.
const WHILE_IT_WORKS: &str = "Enter는 이 작업 뒤에 이어서, ⌘Enter는 지금 방향 바꾸기";

fn composer<S: 'static>(
    chat: &Chat,
    // The second is for the window, which no panel changes. The last is whether the goal is beside
    // it.
    [narrow, bare, goal]: [bool; 3],
    // The bar says where the agent works.
    placed: (bool, Option<&Text>),
    k: &Kit,
    port: Port<S, Chat>,
    layers: &mut Vec<El>,
) -> El {
    let submit = move |state: &mut S, tx: &mut Tx| send(state, port, false, tx);
    let active = commands(chat, k, port, layers).or_else(|| files(chat, k, port, layers));
    let get_mut = port.get_mut;
    let nothing = chat.draft.text.trim().is_empty();
    let goes_on = matches!(chat.session.turn(), Turn::Waiting | Turn::Running);
    let button = if chat.is_busy() && nothing {
        swapping(&STOP, "작업 중단", false, k).on_press(move |state: &mut S, tx: &mut Tx| {
            (port.ask)(state, Request::Stop, tx);
        })
    } else {
        let name = if chat.answers().is_some() {
            "답 보내기"
        } else if goes_on {
            "이 작업 뒤에 이어서 보내기"
        } else {
            "보내기"
        };
        let send = swapping(&ARROW_UP, name, nothing, k).on_press(submit);
        // Its tooltip has the keys that the field may have no room for.
        match chat.answers() {
            None if goes_on => send.help(WHILE_IT_WORKS),
            None if narrow => send.help("Enter로 보내기"),
            _ => send,
        }
    };
    // Beside it while a run goes on: what is written can also reach the agent now.
    let steer = (goes_on && !nothing).then(|| {
        icon_button(k, &CORNER_DOWN_RIGHT, "지금 방향 바꾸기")
            .on_press(move |state: &mut S, tx: &mut Tx| send(state, port, true, tx))
            .build(k)
    });
    // Without the dark outline, unless the system asks for more contrast.
    let edge = if !k.is_increased_contrast() {
        k.stroke.weak
    } else {
        k.stroke.contrast
    };
    let harness::Buttons {
        model,
        effort,
        usage,
        cost,
    } = if is_inside(chat) {
        harness::buttons(chat, narrow, k, port, layers)
    } else {
        harness::Buttons::default()
    };
    let attach = icon_button(k, &PAPERCLIP, "파일 첨부")
        .on_press(move |_: &mut S, tx: &mut Tx| choose(port, tx))
        .build(k);
    let empty = match (chat.seat.state, chat.session.turn()) {
        (State::Attached, _) if chat.is_commanding() => "i를 누르면 입력합니다",
        _ if chat.seat.opening => "세션이 열리면 보낼 수 있습니다",
        (State::Lost, _) => "Enter를 누르면 다시 연결합니다",
        (State::OtherBuild, _) => "Enter를 누르면 다시 시작할지 묻습니다",
        (State::Opening | State::Choosing, _) => "세션을 연 뒤에 보낼 수 있습니다",
        _ if chat.answers().is_some() => "직접 답하기",
        // With less room than the longer words need, the button to send has them.
        (_, Turn::Waiting | Turn::Running) if narrow => "메시지를 입력하세요",
        (_, Turn::Waiting | Turn::Running) => WHILE_IT_WORKS,
        (_, Turn::Stopping) => "멈추는 중입니다",
        (_, Turn::Ended) => "이어서 하면 보낼 수 있습니다",
        (_, Turn::Idle) if !chat.session.takes_prompts() => "요약이 끝나면 보낼 수 있습니다",
        (_, Turn::Idle) if narrow => "메시지를 입력하세요",
        (_, Turn::Idle) => "메시지를 입력하고 Enter로 보내세요",
    };
    let input = TextArea::new(&chat.draft)
        .label("메시지")
        // Also keeps the input method out: a command of vim is one key.
        .read_only(chat.is_commanding())
        // The caret of an empty input stands where the first letter begins. The toolkit has no
        // room for these words alone, so a thin space is part of them.
        .placeholder(format!("\u{2009}{empty}"))
        .width(None)
        .auto_grow(theme::INPUT_ROWS.0, theme::INPUT_ROWS.1)
        .on_edit(move |state: &mut S| &mut get_mut(state).draft)
        .on_submit(submit)
        .auto_complete(AutoComplete::List)
        .active_descendant(active)
        // The input would only give up the keyboard.
        .on_key_preview(move |state: &mut S, key: &KeyEvent, tx: &mut Tx| {
            // Words that have just come have not been read: no Enter sends them or takes a
            // command from them. Shift+Enter breaks the line; with ⌘ it sends.
            let breaks = key.mods.shift && !key.mods.cmd;
            if key.key == Key::Enter && !breaks && (port.get)(state).holds_enter() {
                return true;
            }
            // The rest is for the field, and its buttons hear the key only after this.
            if tx.focus_within(ACTIONS) {
                return false;
            }
            let plain = !key.mods.cmd && !key.mods.ctrl && !key.mods.alt && !key.mods.shift;
            if plain
                && matches!(key.key, Key::Up | Key::Down)
                && (port.get_mut)(state).recall_key(key.key == Key::Up)
            {
                return true;
            }
            if menu_key(state, port, key, tx) {
                return true;
            }
            // The field would paste the words only, and an image or a file not at all.
            if key.edit_command() == Some('v') {
                let named = pressed_at(tx);
                tx.read_clipboard(move |state: &mut S, content, _| {
                    (port.get_mut)(state).pasted(content, named);
                });
                return true;
            }
            // Without a run it sends, as Enter does.
            if key.key == Key::Enter && key.mods.cmd && !(port.get)(state).draft.is_composing() {
                send(state, port, true, tx);
                return true;
            }
            if (port.get)(state).is_commanding() && command_key(state, port, key, tx) {
                return true;
            }
            let chat = (port.get)(state);
            if key.key != Key::Escape {
                return false;
            }
            // While the input method composes, Esc is for it.
            if chat.draft.is_composing() {
                return chat.is_busy();
            }
            // A recording goes first, and the run goes on. Then vim leaves insert mode, and only
            // from normal mode Esc stops the run.
            if (port.get_mut)(state).drop_dictation() || (port.get_mut)(state).vim_key(VimKey::Esc)
            {
                return true;
            }
            (port.ask)(state, Request::Stop, tx);
            true
        })
        // It has the keyboard most of the time, so the caret alone says so. Whatever else has the
        // keyboard shows a ring.
        .plain()
        .build(k)
        .child(
            // By name, so that one that goes is not taken for the one beside it and left past the
            // edge of the input.
            row()
                .key(ACTIONS)
                .w_full()
                .mt(S2)
                .mb(-S2)
                .gap(S1)
                .center_y()
                .child(attach.key("attach").ml(-S2))
                // A panel or a turn changes them in one step, as in the row below the input.
                .child(
                    row()
                        .key("harness")
                        .shrink()
                        .min_w(0.0)
                        .gap(S1)
                        .instant_changes()
                        .children(model)
                        .children(effort),
                )
                .child(el().key("between").grow(1.0))
                .children(microphone(chat, k, port).map(|microphone| microphone.key("microphone")))
                .children(steer.map(|steer| steer.key("steer")))
                .child(button.build(k).key("send").mr(-S2)),
        )
        .border(theme::HAIR, edge)
        .fill(k.bg.floating.rest)
        .radius(k.radius.xl)
        .key(PROMPT)
        // Where the keyboard came to the field, the dark edge says so, over the weak one. A
        // button in it has its own ring. (A ring for the key "input" would also light up for
        // every other field: the last part of the path of each is "input".)
        .focus_visible_within_ring(theme::HAIR, -theme::HAIR, k.stroke.contrast)
        .focus_within_ring_except(ACTIONS)
        .on_layout(move |state: &mut S, rect: [f32; 4]| {
            (port.get_mut)(state).menus.input = rect[3];
        });
    // What comes above the input opens, so that the conversation does not jump. What a session
    // brings along is there: its place is new with it.
    let opens = |name: &str, content: Option<El>| {
        unfolding(content.map(waits_for_another))
            .key(format!("{name} {}", chat.attached))
            .mount_whole()
    };
    let parts = [
        ("above", above(chat, k, port)),
        ("proposed", aim::proposed(&chat.session, k, port)),
        ("aim", aim::line(&chat.session, goal, k, port)),
        ("asked", asked(chat, k, port)),
        ("files", attached(chat, k, port)),
        // The nearest to the input is what the next Enter does.
        ("shell", chat.writes_shell().then(|| shell_note(k))),
        ("dictation", dictation(chat, k, port)),
    ];
    measured(
        col()
            // Or the first of these would begin right at the edge of the conversation.
            .pt(if bare && parts.iter().all(|(_, part)| part.is_none()) {
                0.0
            } else {
                S2
            })
            .children(parts.map(|(name, part)| opens(name, part)))
            .child(floating(k, input))
            .child(status(chat, narrow, placed, [usage, cost], k)),
    )
}

fn microphone<S: 'static>(chat: &Chat, k: &Kit, port: Port<S, Chat>) -> Option<El> {
    // Where there is no voice input, nothing offers it.
    let voice = chat.voice.as_ref().filter(|voice| !voice.is_absent())?;
    let name = match (voice.is_recording(), voice.is_conversing()) {
        (false, false) => "받아쓰기",
        (true, false) => "받아쓰기 끝내기",
        (false, true) => "말하기",
        (true, true) => "말 끝내고 보내기",
    };
    let button = icon_button(k, &MIC, name).on_press(move |state: &mut S, tx: &mut Tx| {
        (port.get_mut)(state).dictate();
        focus(tx);
    });
    // The chosen ground while it records.
    let button = if voice.is_recording() {
        let (ground, ink) = (k.bg.neutral_weak.rest, k.fg.muted);
        button.skin_with(move |skin| skin.fill(ground).icon(ink))
    } else {
        button
    };
    Some(button.build(k))
}

/// What voice input is doing, or why it could not.
fn dictation<S: 'static>(chat: &Chat, k: &Kit, port: Port<S, Chat>) -> Option<El> {
    let voice = chat.voice.as_ref()?;
    let status = voice.status()?;
    // The dot of the recording is drawn, in its colour.
    let heard = status.strip_prefix("● ");
    let act = |button: Button, does: fn(&mut Chat)| {
        let press = move |state: &mut S, tx: &mut Tx| {
            does((port.get_mut)(state));
            focus(tx);
        };
        button.on_press(press).build(k)
    };
    let get = voice
        .offers_install()
        .then(|| act(secondary("받기", k), Chat::get_voice_model));
    let close = (!voice.is_live()).then(|| act(quiet("닫기", k), Chat::close_voice_note));
    // The seconds of a recording are not read out one by one.
    let said = if voice.is_live() {
        LiveRegion::Off
    } else {
        LiveRegion::Polite
    };
    let words = col()
        .role("status")
        .live_region(said)
        .grow(1.0)
        .min_w(0.0)
        .child(paragraph(heard.unwrap_or(&status), theme::NOTE, k.fg.muted));
    let row = row()
        .key("dictation")
        .w_full()
        .gap(S2)
        .px(S4)
        .pb(S2)
        .center_y()
        .children(heard.map(|_| dot(k.fg.critical)))
        .child(words)
        .children(get)
        .children(close);
    Some(row)
}

/// Said while a command is written, because it does not go to the model first.
fn shell_note(k: &Kit) -> El {
    let words = "샌드박스 안에서 바로 실행합니다. 계획만 하는 중에도 됩니다. \
        결과는 다음 메시지와 함께 모델이 봅니다";
    paragraph(words, theme::NOTE, k.fg.muted)
        .key("shell note")
        .px(S4)
        .pb(S2)
}

/// The dialog of the system for files.
fn choose<S: 'static>(port: Port<S, Chat>, tx: &mut Tx) {
    tx.open_files(
        FileDialogOptions::default(),
        move |state: &mut S, chosen, tx| {
            let chat = (port.get_mut)(state);
            match chosen {
                Ok(Some(paths)) => chat.attach_paths(&paths, pressed_at(tx)),
                Ok(None) => {}
                Err(_) => chat.say("파일 선택 창을 열 수 없습니다. 파일을 끌어다 놓으세요"),
            }
            focus(tx);
        },
    );
}

/// The question of the model. It is nothing like an approval: no colour of one, no sheet over the
/// window, and its first words say where it comes from.
fn asked<S: 'static>(chat: &Chat, k: &Kit, port: Port<S, Chat>) -> Option<El> {
    let asked = chat.session.question()?;
    let reply = |answer: Option<String>| {
        let id = asked.id.clone();
        move |state: &mut S, tx: &mut Tx| {
            let (id, answer) = (id.clone(), answer.clone());
            (port.ask)(state, Request::Send(Command::Reply { id, answer }), tx);
            focus(tx);
        }
    };
    let pass = icon_button(k, &glyphs::CLOSE, "질문 넘기기").on_press(reply(None));
    let head = row()
        .w_full()
        .gap(S2)
        .center_y()
        .pl(S2)
        .child(tag("에이전트의 질문", theme::SMALL, k.fg.subtle))
        .child(el().grow(1.0))
        .child(source_mark(Source::Inside, k))
        .child(pass.build(k));
    let choices = asked.choices.iter().enumerate().map(|(at, choice)| {
        let number = format!("{}", at + 1);
        // Not a line of the side column: a long choice wraps, so that all of it is read.
        let line = row()
            .role("button")
            .label(format!("답 {number}: {}", choice.as_str()))
            .focusable(true)
            .press_on_return()
            .w_full()
            .px(S2)
            .py(S2)
            .gap(S3)
            .radius(k.radius.md)
            .press_group();
        let words = row()
            .w_full()
            .gap(S3)
            .child(tag(number, theme::UI, k.fg.subtle))
            .child(paragraph(choice.as_str(), theme::UI, k.fg.neutral).grow(1.0));
        let line = line.child(gives(words, theme::MEASURE, theme::SIDE_ROW));
        let line = pressable(k, k.bg.default, line);
        line.on_press(reply(Some(choice.as_str().to_owned())))
    });
    let card = col()
        .role("group")
        .label("에이전트의 질문")
        .w_full()
        .mb(S2)
        .px(S2)
        .pt(S1)
        .pb(S2)
        .radius(k.radius.xl)
        .child(head)
        .child(
            col()
                // Another question starts at its top.
                .key(format!("asked {}", asked.id))
                .w_full()
                .max_h(theme::ASKED)
                .scroll(ScrollSpec::default())
                .gap(S2)
                .child(paragraph(asked.text.as_str(), theme::BODY_STRONG, k.fg.neutral).px(S2))
                .child(ruled(choices.map(|choice| col().w_full().child(choice)), k)),
        );
    Some(beside_input(k, card))
}

/// The small picture of a file, or its icon in the same room.
fn sign(k: &Kit, picture: Option<&Picture>) -> El {
    picture.and_then(thumbnail).unwrap_or_else(|| {
        let icon = mark(&glyphs::FILE, k.fg.subtle);
        el().size(theme::THUMBNAIL, theme::THUMBNAIL)
            .center()
            .child(icon)
    })
}

/// The files that go with the next message, above the input.
fn attached<S: 'static>(chat: &Chat, k: &Kit, port: Port<S, Chat>) -> Option<El> {
    let files = chat.tray.files();
    let chips = files.iter().enumerate().map(|(at, file)| {
        let name = Text::new(&file.name);
        let picture = chat.pictures.get(at).and_then(Option::as_ref);
        let remove = faint_button(k, &glyphs::CLOSE, &format!("첨부 빼기: {}", name.as_str()))
            .on_press(move |state: &mut S, tx: &mut Tx| {
                (port.get_mut)(state).detach(at);
                focus(tx);
            });
        // A secret goes only after one more yes.
        let allow = file.secret.then(|| {
            let allow = format!("비밀로 보이지만 보내기: {}", name.as_str());
            icon_button(k, &glyphs::CHECK, &allow)
                .on_press(move |state: &mut S, tx: &mut Tx| {
                    (port.get_mut)(state).allow(at, pressed_at(tx));
                    focus(tx);
                })
                .build(k)
        });
        let warning = file
            .secret
            .then(|| tag("비밀로 보입니다", theme::SMALL, k.fg.warning));
        let label = Text::new(&file.label());
        let chip = row()
            .key(format!("attached {at} {}", name.as_str()))
            .role("group")
            .label(label.as_str().to_owned())
            .max_w_full()
            .h(theme::BUTTON)
            .gap(S2)
            .center_y()
            .pl(S1)
            .radius(k.radius.md)
            .child(sign(k, picture))
            .child(tag(label.as_str(), theme::SMALL, k.fg.neutral))
            .children(warning)
            .children(allow)
            .child(remove.build(k));
        let chip = kit_card(k, chip);
        if file.secret {
            chip.fill(k.bg.warning_weak)
        } else {
            chip
        }
    });
    let mut chips: Vec<El> = chips.collect();
    chips.extend(
        chat.reading()
            .into_iter()
            .map(|waiting| reading(k, port, waiting)),
    );
    (!chips.is_empty()).then(|| row().w_full().flex_wrap().gap(S2).pb(S2).children(chips))
}

/// A file that is still being read, behind those that are there.
fn reading<S: 'static>(k: &Kit, port: Port<S, Chat>, waiting: Waiting) -> El {
    let name = Text::new(&waiting.name);
    let words = format!("{} · 읽는 중", name.as_str());
    let stop = format!("첨부 그만두기: {}", name.as_str());
    let stop =
        faint_button(k, &glyphs::CLOSE, &stop).on_press(move |state: &mut S, tx: &mut Tx| {
            (port.get_mut)(state).stop_reading(waiting.id);
            focus(tx);
        });
    let sign = el().size(theme::THUMBNAIL, theme::THUMBNAIL).center();
    let chip = row()
        .key(format!("reading {}", waiting.id))
        .role("group")
        .label(words.clone())
        .max_w_full()
        .h(theme::BUTTON)
        .gap(S2)
        .center_y()
        .pl(S1)
        .radius(k.radius.md)
        .child(sign.child(dot(k.fg.accent)))
        .child(tag(words, theme::SMALL, k.fg.muted))
        .child(stop.build(k));
    meanwhile(kit_card(k, chip))
}

fn send<S>(state: &mut S, port: Port<S, Chat>, steers: bool, tx: &mut Tx) {
    // Enter ends a recording. What was said is read before it is sent.
    if (port.get_mut)(state).stop_dictating() {
        return;
    }
    let pressed = pressed_at(tx);
    let chat = (port.get_mut)(state);
    if chat.holds_log(pressed) {
        return chat.say(LOG_UNREAD);
    }
    let seat = chat.seat;
    let instead = match seat.state {
        _ if seat.opening => None,
        State::Lost => Some(Request::Again),
        State::OtherBuild => Some(Request::Restart),
        _ => None,
    };
    // What was typed stays until there is a session to read it.
    if let Some(request) = instead {
        (port.ask)(state, request, tx);
    } else if let Some(request) = (port.get_mut)(state).submit(steers) {
        (port.ask)(state, request, tx);
    }
}

/// The menu of the commands above the input, which keeps the keyboard. Returns the key of the row
/// that Enter takes.
fn commands<S: 'static>(
    chat: &Chat,
    k: &Kit,
    port: Port<S, Chat>,
    layers: &mut Vec<El>,
) -> Option<String> {
    const COMMANDS: &str = "commands";
    /// Where the prompts of the harness stand.
    const PROMPTS: &str = "명령과 스킬";
    let (offers, picked) = chat.open_menu()?;
    let item = |(at, offer): (usize, &Offer<'_, '_, crate::shared::Own>)| match offer {
        Offer::Own(own) => {
            let item = PopupItem::new(at.to_string(), own.names[0]);
            match &own.key {
                Some(key) => item.trailing(tag(key.as_str(), theme::SMALL, k.fg.muted)),
                None => item,
            }
        }
        Offer::Prompt(command) => {
            PopupItem::new(at.to_string(), format!("/{}", command.name.as_str())).description(
                format!("{}. {}", command.origin.label(), first_line(&command.about)),
            )
        }
    };
    // All of them stand in groups. What fits some letters is short, and the best comes first.
    let all = chat.draft.text == "/";
    let mut group = None;
    // Each row with its number among the offers, if it is one.
    let mut rows = Vec::new();
    for (at, offer) in offers.iter().enumerate() {
        let of = match offer {
            Offer::Own(own) => own.group,
            Offer::Prompt(_) => PROMPTS,
        };
        if all && group.replace(of) != Some(of) {
            rows.push((None, PopupItem::section_header(of, of)));
        }
        rows.push((Some(at), item((at, offer))));
    }
    let (numbers, items): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
    let active = numbers.iter().position(|number| *number == Some(picked));
    let get_mut = port.get_mut;
    PopupList::new(COMMANDS, PROMPT)
        .placement(Placement::TopStart)
        .width(theme::COMMANDS.0)
        .max_height(theme::COMMANDS.1)
        .label("명령")
        .items(items)
        .active(active)
        .on_active(move |state: &mut S, at| {
            if let Some(at) = numbers.get(at).copied().flatten() {
                get_mut(state).pick(at);
            }
        })
        .on_choose(move |state: &mut S, at, tx| {
            if let Ok(at) = at.parse() {
                take(state, port, at, tx);
            }
        })
        .non_blocking_dismiss(true)
        .exclude_anchor_press(true)
        .on_close(move |state: &mut S| get_mut(state).close_menu())
        .build(k, layers);
    active.map(|active| format!("{COMMANDS}-option-{active}"))
}

/// The files behind an `@`, in the same place as the commands.
fn files<S: 'static>(
    chat: &Chat,
    k: &Kit,
    port: Port<S, Chat>,
    layers: &mut Vec<El>,
) -> Option<String> {
    const NAMES: &str = "names";
    let found = chat.naming.open()?;
    let items = found.iter().enumerate().map(|(at, named)| {
        let mark = named.mark.map(Mark::words);
        let shown = named.path.shown();
        // What is read aloud is the whole of it, and what is seen its end.
        PopupItem::new(at.to_string(), shown.as_str())
            .label_with(path(shown.as_str(), theme::UI, k.fg.neutral))
            .trailing(tag(mark.unwrap_or(""), theme::SMALL, k.fg.muted))
    });
    let note = chat.naming.note().map(str::to_owned);
    let (empty, note) = if found.is_empty() {
        (note, None)
    } else {
        (None, note)
    };
    let words = [note.as_deref(), Some(Files::SOURCE.label())];
    let foot = words.into_iter().flatten().map(|words| {
        let words = paragraph(words, theme::SMALL, k.fg.muted);
        words.selectable(false)
    });
    let get_mut = port.get_mut;
    PopupList::new(NAMES, PROMPT)
        .placement(Placement::TopStart)
        .width(theme::COMMANDS.0)
        .max_height(theme::COMMANDS.1)
        .label("파일")
        .items(items)
        .empty_message(empty.unwrap_or_default())
        .footer(col().w_full().px(S3).py(S2).children(foot))
        .active((!found.is_empty()).then(|| chat.naming.picked()))
        .on_active(move |state: &mut S, at| get_mut(state).naming.pick(at))
        .on_choose(move |state: &mut S, at, _: &mut Tx| {
            if let Ok(at) = at.parse() {
                get_mut(state).name(at);
            }
        })
        .non_blocking_dismiss(true)
        .exclude_anchor_press(true)
        .on_close(move |state: &mut S| get_mut(state).naming.close())
        .build(k, layers);
    (!found.is_empty()).then(|| format!("{NAMES}-option-{}", chat.naming.picked()))
}

/// The same keys for the files as for the commands.
fn naming_key(chat: &mut Chat, key: &KeyEvent) -> bool {
    // This may come before the frame that would follow what was typed.
    chat.follow_naming();
    if chat.naming.open().is_none() {
        return false;
    }
    let picked = chat.naming.picked();
    match key.key {
        Key::Up => chat.naming.pick(picked.saturating_sub(1)),
        Key::Down => chat.naming.pick(picked + 1),
        _ if chat.draft.is_composing() => return false,
        Key::Escape => chat.naming.close(),
        // Whoever is faster than the list does not mean to send half of a name.
        Key::Enter if !key.mods.shift => return chat.name(picked) || chat.naming.waits(),
        _ => return false,
    }
    true
}

/// Returns whether there was something to take.
fn take<S: 'static>(state: &mut S, port: Port<S, Chat>, at: usize, tx: &mut Tx) -> bool {
    match (port.get_mut)(state).take(at) {
        Some(Taken::Own(name)) => (port.ask)(state, Request::Run(name), tx),
        Some(Taken::Written) => {}
        None => return false,
    }
    true
}

/// The keys of the input in the normal mode of vim, where the field itself takes none of them.
fn command_key<S>(state: &mut S, port: Port<S, Chat>, key: &KeyEvent, tx: &mut Tx) -> bool {
    if key.mods.cmd || key.mods.ctrl || key.mods.alt {
        return false;
    }
    let chat = (port.get_mut)(state);
    match &key.key {
        Key::Text(typed) => {
            for c in typed.chars() {
                // What vim does not take is the number of a choice.
                if !chat.vim_key(VimKey::Char(latin(c, key.mods.shift))) {
                    chat.draft.insert(c.encode_utf8(&mut [0; 4]));
                }
            }
        }
        // There Backspace only moves, and Delete cuts as `x` does.
        Key::Backspace => {
            chat.vim_key(VimKey::Char('h'));
        }
        Key::Delete => {
            chat.vim_key(VimKey::Char('x'));
        }
        // A field that is read does not submit by itself.
        Key::Enter if !key.mods.shift => send(state, port, false, tx),
        Key::Enter => {}
        _ => return false,
    }
    true
}

/// While a menu above the input is open, some keys of the input are for it.
fn menu_key<S>(state: &mut S, port: Port<S, Chat>, key: &KeyEvent, tx: &mut Tx) -> bool {
    let chat = (port.get_mut)(state);
    let Some((offers, picked)) = chat.open_menu() else {
        return naming_key(chat, key);
    };
    let last = offers.len() - 1;
    match key.key {
        Key::Up => chat.pick(picked.saturating_sub(1)),
        Key::Down => chat.pick((picked + 1).min(last)),
        // The input method needs them first.
        _ if chat.draft.is_composing() => return false,
        Key::Escape => chat.close_menu(),
        Key::Enter if !key.mods.shift => return take(state, port, picked, tx),
        _ => return false,
    }
    true
}

const PUT: &str = "API key 넣기";
/// The key of the button that stands in the place of the input.
const WAY: &str = "way on";
const REFUSED: &str = "세션을 열지 못했습니다";
const ANOTHER: &str = "다시 시도하거나 목록에서 다른 세션을 고르세요.";

/// The button that leads to the field for the key of this maker.
fn puts_key<S: 'static>(button: Button, maker: &'static Maker, k: &Kit, port: Port<S, Chat>) -> El {
    button
        .on_press(move |state: &mut S, tx: &mut Tx| (port.ask)(state, Request::Key(maker), tx))
        .build(k)
}

/// [`commanded`], with what is open in this conversation.
fn of_missing<S: 'static>(
    chat: &Chat,
    words: &str,
    k: &Kit,
    port: Port<S, Chat>,
    put: impl FnOnce(&'static Maker) -> El,
) -> Option<El> {
    commanded(
        k,
        words,
        &chat.steps,
        move |state: &mut S| &mut (port.get_mut)(state).steps,
        put,
    )
}

/// Why no session has started, if all that is missing is a key. Nothing can be sent then, so this
/// stands in the place of the input, unless something is written there.
fn without_a_key(chat: &Chat) -> Option<&str> {
    let told = chat.told.as_ref().map(Text::as_str)?;
    let missing = chat.seat.state == State::Lost && !chat.seat.opening && !chat.seat.known;
    (missing && !chat.has_draft() && of_a_key(told).is_some()).then_some(told)
}

/// Why the session did not open. What is written or attached keeps the input, and the words stand
/// over it.
fn refused(chat: &Chat) -> Option<&str> {
    let told = chat.told.as_ref().map(Text::as_str);
    let keeps = chat.has_draft() || !chat.tray.files().is_empty() || chat.reader.is_reading();
    if chat.seat.opening || keeps {
        return None;
    }
    let refused = chat.seat.state == State::Lost && !chat.seat.known;
    refused.then(|| told.unwrap_or(ANOTHER))
}

/// Whether a button stands in the place of the input, for [`focus_on_way`].
pub(crate) fn has_no_input(chat: &Chat) -> bool {
    without_a_key(chat).is_some() || refused(chat).is_some()
}

/// What stands in the place of the input while nothing can be sent.
fn instead<S: 'static>(chat: &Chat, k: &Kit, port: Port<S, Chat>) -> Option<El> {
    let again = move |state: &mut S, tx: &mut Tx| (port.ask)(state, Request::Again, tx);
    if let Some(why) = without_a_key(chat) {
        let steps = of_missing(chat, why, k, port, |maker| {
            row()
                .gap(S2)
                .flex_wrap()
                .child(puts_key(primary(PUT, k), maker, k, port).key(WAY))
                .child(secondary("다시 시도", k).on_press(again).build(k))
        })?;
        return Some(block(k, "시작하려면 API key가 필요합니다", steps));
    }
    let why = refused(chat)?;
    // Only what tells the user to run something ends with a command, and an error does not.
    let said = match why.contains("하세요: ") {
        true => remedy(k, why, &chat.steps, move |state: &mut S| {
            &mut (port.get_mut)(state).steps
        }),
        false => paragraph(why, theme::NOTE, k.fg.neutral),
    };
    let content = col()
        .w_full()
        .gap(S3)
        .items_start()
        .child(said)
        .child(primary("다시 시도", k).on_press(again).build(k).key(WAY));
    Some(block(k, REFUSED, content))
}

/// One block on the left edge of the conversation, headed by what is the matter.
fn block(k: &Kit, title: &'static str, content: El) -> El {
    let words = col()
        .key("reason")
        .w_full()
        .shrink()
        .min_h(0.0)
        .px(S4)
        .gap(S3)
        .child(
            paragraph(title, theme::TITLE, k.fg.neutral)
                .role("heading")
                .level(1),
        )
        .child(content);
    let block = col()
        .key("notice")
        .role("note")
        .label(title)
        .w_full()
        .shrink()
        .min_h(0.0)
        .child(scrolling(k, words));
    measured(block).shrink().min_h(0.0)
}

/// What the user has to know before the next message.
fn above<S: 'static>(chat: &Chat, k: &Kit, port: Port<S, Chat>) -> Option<El> {
    let told = chat.told.as_ref().map(Text::as_str);
    // The key that is missing comes first, and a notice has one solid button.
    let role = match told.and_then(of_a_key) {
        Some(_) => secondary,
        None => primary,
    };
    let ask = |words: &str, request: fn() -> Request| {
        role(words, k)
            .on_press(move |state: &mut S, tx: &mut Tx| (port.ask)(state, request(), tx))
            .build(k)
    };
    let again = |words| Some(ask(words, || Request::Again));
    let notice = |k: &Kit, title, words: &str, button| {
        // The missing key brings the way to its field.
        let command = of_missing(chat, words, k, port, |maker| {
            puts_key(primary(PUT, k), maker, k, port)
        });
        // That button and the line that opens the command are in sight without scrolling for
        // them, in the narrowest window too.
        let most = if chat.steps.open || command.is_some() {
            theme::NOTICE_OPENED
        } else {
            theme::NOTICE
        };
        let said = command.unwrap_or_else(|| paragraph(words, theme::NOTE, k.fg.muted));
        notice(k, title, said, most, button)
    };
    match (chat.seat.state, chat.session.turn()) {
        _ if chat.seat.opening => {}
        (State::Lost, _) if chat.seat.known => {
            let next =
                told.unwrap_or("대화와 쓰던 글은 그대로 있습니다. 다시 연결하면 이어집니다.");
            let title = "세션 프로세스와 연결이 끊겼습니다";
            return Some(notice(k, title, next, again("다시 연결")));
        }
        (State::Lost, _) => {
            let next = told.unwrap_or(ANOTHER);
            return Some(notice(k, REFUSED, next, again("다시 시도")));
        }
        (State::OtherBuild, _) => {
            let next = "다시 시작해야 이 창에 보입니다. 그러면 실행 중인 작업이 끝납니다.";
            let title = "다른 빌드의 PieCrust가 이 세션을 돌리고 있습니다";
            let button = ask("다시 시작…", || Request::Restart);
            return Some(notice(k, title, told.unwrap_or(next), Some(button)));
        }
        (State::Choosing, _) => {
            let next = told.unwrap_or(
                "목록에서 세션을 고르거나, 새 세션을 시작하면서 작업할 폴더를 고르세요.",
            );
            let button = ask("새 세션 시작", || Request::New);
            return Some(notice(k, "열린 세션이 없습니다", next, Some(button)));
        }
        (State::Opening | State::Attached, _) => {}
    }
    if let Some(told) = told {
        let button =
            icon_button(k, &glyphs::CLOSE, "닫기").on_press(move |state: &mut S, tx: &mut Tx| {
                (port.get_mut)(state).told = None;
                focus(tx);
            });
        return Some(notice(
            k,
            "PieCrust가 알립니다",
            told,
            Some(button.build(k)),
        ));
    }
    if chat.session.turn() == Turn::Ended {
        let next = "이어서 하면 에이전트가 이 대화에서 다시 시작합니다.";
        return Some(notice(k, "끝난 세션입니다", next, again("이어서 하기")));
    }
    queued(chat, k, port)
}

/// The messages that wait in the queue of the harness, and the way to take them back.
fn queued<S: 'static>(chat: &Chat, k: &Kit, port: Port<S, Chat>) -> Option<El> {
    /// Named one by one. The rest are counted.
    const SHOWN: usize = 3;
    let waiting: Vec<_> = chat.session.queue().waiting().collect();
    let more = waiting.len().saturating_sub(SHOWN);
    let title = (!waiting.is_empty()).then(|| format!("대기 중 {}개", waiting.len()))?;
    let back = icon_button(k, &UNDO, "대기 중인 메시지를 입력란으로 되돌리기").on_press(
        move |state: &mut S, tx: &mut Tx| {
            (port.ask)(state, Request::Send(Command::Unqueue), tx);
            focus(tx);
        },
    );
    let head = row()
        .w_full()
        .gap(S2)
        .center_y()
        .child(tag(title, theme::SMALL, k.fg.muted))
        .child(el().grow(1.0))
        .child(back.build(k));
    let rows = waiting.iter().take(SHOWN).map(|message| {
        let how = if message.steers {
            "방향 바꾸기"
        } else {
            "이어서"
        };
        let words = Text::new(&message.text);
        row()
            .w_full()
            .gap(S2)
            .center_y()
            .child(tag(how, theme::SMALL, k.fg.muted))
            .child(label(first_line(&words), theme::SMALL, k.fg.muted))
    });
    let more = (more > 0).then(|| tag(format!("외 {more}개"), theme::SMALL, k.fg.muted));
    let list = col()
        .key("queue")
        .role("note")
        .label("대기 중")
        .w_full()
        .px(S4)
        .pb(S2)
        .child(head)
        .children(rows)
        .children(more);
    Some(list)
}

/// Stands over the input on the same page. Only the input is an object there, or the eye would see
/// two of them. With increased contrast it has an edge, for which there is room all the time.
fn beside_input(k: &Kit, content: El) -> El {
    let edge = match k.is_increased_contrast() {
        true => k.stroke.contrast,
        false => Color::TRANSPARENT,
    };
    content.border(theme::HAIR, edge)
}

/// Said by PieCrust, and what to do about it.
fn notice(k: &Kit, title: &'static str, said: El, most: f32, button: Option<El>) -> El {
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(S1)
        .child(tag(title, theme::UI_STRONG, k.fg.neutral))
        .child(
            // A reason can be long. The ground of a line that opens reaches out on both sides of
            // the words, and what scrolls would cut it.
            scrolling(
                k,
                col().key("reason").mx(-S2).px(S2).max_h(most).child(said),
            ),
        );
    let notice = row()
        .key("notice")
        .role("note")
        .label(title)
        .w_full()
        .gap(S3)
        .pl(S4)
        .pr(S3)
        .py(S3)
        .mb(S2)
        .radius(k.radius.xl)
        .items_start()
        .child(words)
        .children(button);
    beside_input(k, notice)
}

/// Whether there is an agent in the sandbox.
fn is_inside(chat: &Chat) -> bool {
    chat.seat.state == State::Attached && chat.session.turn() != Turn::Ended
}

/// What is going on, always at the same place, and what the session has used, as `counts`.
fn status(
    chat: &Chat,
    narrow: bool,
    (placed, on): (bool, Option<&Text>),
    counts: [Option<El>; 2],
    k: &Kit,
) -> El {
    let with_time = |words: &str| match chat.seconds {
        0 => words.to_owned(),
        seconds @ 1..60 => format!("{words} {seconds}초"),
        seconds => format!("{words} {}분 {}초", seconds / 60, seconds % 60),
    };
    let turn = match (chat.seat.state, chat.session.turn()) {
        // An empty page says it itself.
        _ if chat.seat.opening && chat.items.is_empty() => String::new(),
        _ if chat.seat.opening => "세션을 여는 중".into(),
        (State::Lost, _) if chat.seat.known => "연결 끊김".into(),
        (State::Lost, _) => "연결 안 됨".into(),
        (State::OtherBuild, _) => "다른 빌드의 세션".into(),
        (State::Opening | State::Choosing, _) => String::new(),
        (_, Turn::Idle | Turn::Running) if let Some(work) = chat.session.status().work() => {
            with_time(&work)
        }
        (_, Turn::Idle) => String::new(),
        (_, Turn::Waiting) => "시작하는 중".into(),
        (_, Turn::Running) => with_time("작업 중"),
        (_, Turn::Stopping) => "멈추는 중".into(),
        (_, Turn::Ended) => "끝난 세션".into(),
    };
    let attached = chat.seat.state == State::Attached;
    let inside = is_inside(chat);
    let (words, color): (String, _) = match chat.note {
        Some((note, Tone::Problem)) => (note.into(), k.fg.warning),
        Some((note, Tone::News)) => (note.into(), k.fg.subtle),
        None if chat.seat.state == State::Lost => (turn, k.fg.critical),
        None if chat.goes_on() => (turn, k.fg.accent),
        None => (turn, k.fg.subtle),
    };
    // Where the agent works, while there is nothing else to say. It stays there without words, as
    // what leaves would fade out below the state. A bar that names it leaves nothing to say here.
    let shown = words.is_empty() && attached && !placed;
    let place = place(chat, shown, narrow, k)
        .gap(S2)
        .children(on.filter(|_| shown).map(|name| branch(name, k)));
    row()
        .w_full()
        .h(theme::STATUS_ROW)
        .px(S4)
        .center_y()
        // A panel or a turn changes it in one step: nothing in it fades or glides.
        .instant_changes()
        // The mode of vim stands first, in both modes.
        .children(chat.vim.as_ref().map(|vim| {
            let color = if vim.is_normal() {
                k.fg.accent
            } else {
                k.fg.muted
            };
            row()
                .role("status")
                .live_region(LiveRegion::Polite)
                .child(tag(vim.mode(), theme::SMALL_STRONG, color).pr(S3))
        }))
        .child(
            row()
                .role("status")
                .live_region(LiveRegion::Polite)
                .shrink()
                .min_w(0.0)
                .child(label(words, theme::SMALL, color)),
        )
        // It has only what the others leave: the path goes first, then the name of the folder.
        .child(place.w(0.0).grow(1.0))
        // Before the first message there is nothing to count.
        .children(
            counts
                .into_iter()
                .flatten()
                .filter(|_| chat.note.is_none() && !chat.is_fresh()),
        )
        // As far from the button before it as the buttons are from each other.
        .children(inside.then(|| {
            tag("샌드박스 안", theme::SMALL, k.fg.muted)
                .help("에이전트의 명령은 샌드박스 안에서 돌고, 정책이 허용한 곳만 쓰고 접속합니다.")
                .pl(S2)
        }))
}

/// The folder of the session, or its room without words unless `shown`.
fn place(chat: &Chat, shown: bool, narrow: bool, k: &Kit) -> El {
    let place = if shown { chat.workspace() } else { "" };
    // The name of the folder stays when the rest of the path has no room.
    let cut = place.rfind('/').map_or(0, |at| at + 1);
    let (parent, name) = place.split_at_checked(cut).unwrap_or(("", place));
    let parent = if narrow { "" } else { parent };
    let whole = row()
        .shrink()
        .min_w(0.0)
        .child(path(parent, theme::SMALL, k.fg.subtle).shrink_by(theme::FIRST))
        .child(label(folder(name), theme::SMALL, k.fg.subtle));
    row().child(whole)
}

/// The branch of a folder of its own, as the bar shows it after that folder. Longer names are
/// shortened like folder names so they cannot push the rest of the bar out.
pub(crate) fn branch(name: &Text, k: &Kit) -> El {
    tag(folder(name.as_str()), theme::SMALL, k.fg.subtle)
}

/// What the bar says about where the agent works. `None` while neither that nor a conversation is
/// known.
pub(crate) fn headed(chat: &Chat, narrow: bool, k: &Kit) -> Option<El> {
    let shown = chat.seat.state == State::Attached;
    (shown || !chat.items.is_empty()).then(|| place(chat, shown, narrow, k))
}

/// A folder whose name would push everything else out of the row is shortened.
fn folder(name: &str) -> String {
    match name.char_indices().nth(theme::FOLDER) {
        Some((at, _)) => format!("{}…", name.get(..at).unwrap_or_default()),
        None => name.to_owned(),
    }
}
