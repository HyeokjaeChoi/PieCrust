//! The page of a maker's key: the field that it is put into, who gets what is sent with it, and
//! the command for a terminal. **What is in the field goes to the credential store of the system
//! and nowhere else** (ADR 0028): no command, event or file of this window has it.

use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::thread;

use piecrust_client::{KeyStore, State};
use piecrust_core::makers::Maker;
use piecrust_core::{Text, credential, keys};

use super::ui::{close, framed};
use super::{App, Dialog};
use crate::shared::kit::theme::{self, S2, S3, S4};
use crate::shared::kit::{
    Dialog as Card, El, Kit, LiveRegion, TextEdit, TextInput, Tx, coded, col, copyable, disclosure,
    field, label, paragraph, primary, quiet, row, secondary, tag, unfolding,
};
use crate::shared::kit::{WARNING, glyphs, mark};

/// Seconds that a store takes at most which asks the user for nothing.
const ASKS: f64 = 3.0;
const DONE: &str = "done";

/// The dialog, for as long as it is open.
pub(super) struct KeyPage {
    pub(super) maker: &'static Maker,
    /// A secure field: nobody sees, copies or undoes what is in it, and it is overwritten when it
    /// goes. It begins empty, and only the user's own keys and paste fill it.
    typed: TextEdit,
    /// Why the key is not stored.
    said: Option<String>,
    /// What comes next, once it is stored. The field is gone then, and the page is still there:
    /// with the keyboard back in the conversation, a key that is pasted again would stand there.
    stored: Option<String>,
}

impl KeyPage {
    pub(super) fn new(maker: &'static Maker) -> Self {
        Self {
            maker,
            typed: TextEdit::new("").secure(),
            said: None,
            stored: None,
        }
    }
}

/// Where keys go. Without a store the page has no field.
#[derive(Default)]
pub(super) struct Keys {
    store: Option<KeyStore>,
    stores: Option<Stores>,
}

impl Keys {
    pub(super) fn new(store: Option<KeyStore>) -> Self {
        Self {
            store,
            stores: None,
        }
    }
}

/// A key that is on its way into the store, also after its page was closed.
struct Stores {
    maker: &'static Maker,
    told: Receiver<Result<(), String>>,
    due: f64,
    /// The system is most likely asking the user for something.
    slow: bool,
}

impl App {
    /// Whether the user may be typing a key, or pasting it again once it is stored. Nothing that
    /// comes by itself takes the keyboard then, or the key would be written where everybody reads
    /// it.
    pub(super) fn takes_a_key(&self) -> bool {
        self.keys.store.is_some() && matches!(self.dialog, Some(Dialog::Key(_)))
    }

    fn store_key(&mut self, tx: &mut Tx) {
        let Some(Dialog::Key(page)) = &mut self.dialog else {
            return;
        };
        let Some(store) = self.keys.store.clone() else {
            return;
        };
        if self.keys.stores.is_some() || page.stored.is_some() {
            return;
        }
        let maker = page.maker;
        let key = match credential::key(&page.typed.text, maker) {
            Ok(key) => key,
            Err(why) => {
                page.said = Some(why);
                return;
            }
        };
        page.said = None;
        let (tell, told) = sync_channel(1);
        let wake = self.inbox.wakes();
        // The system may ask the user, which takes any time.
        thread::spawn(move || {
            let stored = store(maker, &key);
            drop(key);
            drop(tell.send(stored));
            wake();
        });
        let due = tx.clock() + ASKS;
        self.keys.stores = Some(Stores {
            maker,
            told,
            due,
            slow: false,
        });
        tx.wake_at(due);
    }

    /// Call it with every turn of the window. Returns whether it changed.
    pub(super) fn follow_store(&mut self, now: f64, tx: &mut Tx) -> bool {
        let Some(stores) = &mut self.keys.stores else {
            return false;
        };
        let maker = stores.maker;
        let stored = match stores.told.try_recv() {
            Ok(stored) => stored,
            Err(TryRecvError::Empty) => {
                if now < stores.due {
                    tx.wake_at(stores.due);
                    return false;
                }
                return !std::mem::replace(&mut stores.slow, true);
            }
            Err(TryRecvError::Disconnected) => Err("저장하지 못했습니다.".to_owned()),
        };
        self.keys.stores = None;
        let page = match &mut self.dialog {
            Some(Dialog::Key(page)) if page.maker == maker => Some(page),
            _ => None,
        };
        match (stored, page) {
            // What was typed stays, for another try.
            (Err(why), Some(page)) => page.said = Some(why),
            (Err(why), None) => {
                let said = format!("{}의 key를 저장하지 못했습니다. {why}", maker.name);
                self.chat.tell(Text::new(&said));
            }
            (Ok(()), page) => {
                let open = page.is_some();
                if let Some(page) = page {
                    page.typed = TextEdit::new("").secure();
                }
                let begins = self.begins();
                let next = match begins {
                    true => "세션을 시작합니다.",
                    false => "이 세션을 끝내고 다시 열거나 새 세션을 시작하면 씁니다.",
                };
                match &mut self.dialog {
                    Some(Dialog::Key(page)) if open => {
                        page.stored = Some(format!("key를 저장했습니다. {next}"));
                        tx.focus_when_shown(DONE, false);
                    }
                    _ if begins => {}
                    _ => {
                        let said = format!("{}의 key를 저장했습니다. {next}", maker.name);
                        self.chat.tell(Text::new(&said));
                    }
                }
            }
        }
        true
    }

    /// A session without a key has not started, and now it does. One that runs has read its keys
    /// and told the harness which makers there are. Returns whether it begins.
    fn begins(&mut self) -> bool {
        let waits =
            self.desk.state() == State::Lost && self.desk.id().is_none() && !self.desk.is_opening();
        if waits {
            let sent = self.desk.open_again();
            self.sent(sent);
            self.follow_desk();
        }
        waits
    }
}

/// First what there is to do, then who gets what is sent with the key.
pub(super) fn key_page(app: &App, page: &KeyPage, k: &Kit, layers: &mut Vec<El>) {
    let maker = page.maker;
    let mut parts = keys::page(maker);
    let put = parts.pop();
    let fact = |(title, words): (&str, String)| {
        let title = row()
            .w(theme::TERM)
            // Level with the first line of the words.
            .h(theme::BODY.line_height)
            .center_y()
            .child(tag(title, theme::SMALL, k.fg.muted));
        row()
            .w_full()
            .gap(S3)
            .items_start()
            .child(title)
            .child(paragraph(words, theme::BODY, k.fg.neutral).grow(1.0))
    };
    let facts = col().w_full().gap(S2).children(parts.into_iter().map(fact));
    let terminal = put.map(|(_, words)| terminal(app, maker, &words, k));
    let card = Card::new("key", format!("{}의 API key", maker.name))
        .width(theme::DIALOG)
        .close_button(false)
        .on_close_tx(close);
    let content = col().w_full().gap(S4);
    // Alone it is a button with an edge, and beside the solid one it is the quiet one.
    let alone = page.stored.is_some() || app.keys.store.is_none();
    let role = if alone { secondary } else { quiet };
    let done = role("닫기", k).on_press(close).build(k).key(DONE);
    if let Some(next) = &page.stored {
        let next = paragraph(next.as_str(), theme::BODY, k.fg.neutral);
        let content = content.child(says(app, next, k));
        framed(card, k, content, vec![done], layers);
        return;
    }
    if app.keys.store.is_none() {
        let title = tag("API key 넣기", theme::UI_STRONG, k.fg.neutral);
        let put = col()
            .w_full()
            .gap(S2)
            .child(title.role("heading").level(2))
            .children(terminal);
        let content = content.child(facts).child(put);
        framed(card, k, content, vec![done.autofocus()], layers);
        return;
    }
    let steps = &app.choices.steps;
    let name = "터미널에서 넣기";
    let line = label(name, theme::NOTE, k.fg.muted);
    let head = disclosure(k, name, steps.open, line)
        .on_press(|app: &mut App| app.choices.steps.open ^= true);
    let second = col()
        .w_full()
        .items_start()
        .child(head)
        .child(unfolding(terminal.filter(|_| steps.open)));
    let content = content
        .child(entry(app, page, k))
        .child(facts)
        .child(second);
    let save = primary("저장", k).on_press(App::store_key).build(k);
    framed(card, k, content, vec![done, save], layers);
}

/// What is read aloud when it changes, and that an approval waits behind the page.
fn says(app: &App, said: El, k: &Kit) -> El {
    let waits = app.approval.until().map(|until| {
        let words = format!("승인 요청이 기다립니다. 이 창을 닫으면 보입니다. {until}.");
        signed(mark(&WARNING, k.fg.warning), &words, k).key("approval waits")
    });
    col()
        .key("said")
        .w_full()
        .gap(S2)
        .role("status")
        .live_region(LiveRegion::Polite)
        .child(said)
        .children(waits)
}

fn signed(sign: El, words: &str, k: &Kit) -> El {
    row()
        .w_full()
        .gap(S2)
        .items_start()
        .child(sign)
        .child(paragraph(words, theme::NOTE, k.fg.neutral).grow(1.0))
}

/// The field, and what there is to say of it.
fn entry(app: &App, page: &KeyPage, k: &Kit) -> El {
    let stores = app.keys.stores.as_ref();
    let input = TextInput::new(&page.typed)
        .secure()
        .label("API key")
        .placeholder("API key를 붙여 넣으세요")
        // One more than a key may have, so that a longer one is refused and not cut.
        .max_len(credential::MAX_KEY + 1)
        .on_edit_opt(|app: &mut App| match &mut app.dialog {
            Some(Dialog::Key(page)) => Some(&mut page.typed),
            _ => None,
        })
        .on_submit(App::store_key)
        .read_only(stores.is_some())
        .invalid(page.said.is_some())
        .autofocus();
    let store = match cfg!(target_os = "macos") {
        true => {
            "이 Mac의 Keychain에만 저장합니다. 세션이 key를 읽을 때 macOS가 허용할지 먼저 묻습니다."
        }
        false => "이 시스템의 Secret Service에만 저장합니다.",
    };
    let said = match (stores, &page.said) {
        (Some(Stores { slow: true, .. }), _) => paragraph(
            "저장하는 중입니다. 시스템이 암호를 묻는 창을 띄웠으면 거기에 답하세요.",
            theme::NOTE,
            k.fg.neutral,
        ),
        (Some(_), _) => paragraph("저장하는 중입니다.", theme::NOTE, k.fg.neutral),
        (None, Some(why)) => signed(mark(&glyphs::CIRCLE_X, k.fg.critical), why, k),
        (None, None) => paragraph(store, theme::NOTE, k.fg.muted),
    };
    col()
        .w_full()
        .gap(S2)
        .child(field(input, k))
        .child(says(app, said, k))
}

/// The command in a box of its own, with all that is said around it in its order.
fn terminal(app: &App, maker: &Maker, words: &str, k: &Kit) -> El {
    let command = keys::command(maker);
    let (before, after) = words.split_once(&command).unwrap_or((words, ""));
    let lines = |text: &str| {
        let lines = text.split('\n').filter(|line| !line.is_empty());
        let lines = lines.map(|line| coded(line, theme::BODY, k.fg.neutral));
        lines.collect::<Vec<El>>()
    };
    col()
        .w_full()
        .gap(S2)
        .children(lines(before))
        .child(copyable(
            k,
            &command,
            &app.choices.steps,
            |app: &mut App| &mut app.choices.steps,
        ))
        .children(lines(after))
}
