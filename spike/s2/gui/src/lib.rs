//! S2 spike: a window with rune's `Markdown`, `virtual_rows` and `TextArea`.

use std::sync::{Arc, OnceLock, mpsc};

use rune::{App, AppSpec, Cx, El, GrowthSpec, ScrollSpec, TextEdit, Tx, Waker, col, row, text};
use rune_kit::{Button, Kit, Markdown, MissingImage, TextArea};

pub struct State {
    pub messages: Vec<String>,
    pub draft: TextEdit,
    /// A clicked link that waits for the user's confirmation.
    pub pending_link: Option<String>,
    inbox: mpsc::Receiver<String>,
    waker: Arc<OnceLock<Waker>>,
    kit: Kit,
}

/// The producer half of the UI's inbox. Send from any thread.
#[derive(Clone)]
pub struct Outbox {
    tx: mpsc::Sender<String>,
    waker: Arc<OnceLock<Waker>>,
}

impl Outbox {
    pub fn send(&self, markdown: String) {
        // Queue first, then wake: the frame the wake causes must find the message.
        if self.tx.send(markdown).is_ok()
            && let Some(wake) = self.waker.get()
        {
            wake();
        }
    }
}

pub fn app(messages: Vec<String>) -> (Outbox, App<State>) {
    let (tx, inbox) = mpsc::channel();
    let waker = Arc::new(OnceLock::new());
    let outbox = Outbox {
        tx,
        waker: waker.clone(),
    };
    let state = State {
        messages,
        draft: TextEdit::default(),
        pending_link: None,
        inbox,
        waker,
        kit: Kit::neutral(true),
    };
    let spec = AppSpec {
        setup: Some(|s: &mut State, waker| {
            let _ = s.waker.set(waker);
        }),
        poll: Some(poll),
        ..AppSpec::without_init("PieCrust S2", (720.0, 560.0), view)
    };
    (outbox, spec.with_state(state))
}

/// Runs at the start of every frame. True only if the screen changed.
fn poll(s: &mut State, now: f64, _: &mut Tx) -> bool {
    let before = s.messages.len();
    s.messages.extend(s.inbox.try_iter());
    let changed = s.messages.len() != before;
    if changed {
        eprintln!("poll: new messages at {now:.2}s");
    }
    changed
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let k = &s.kit;
    let rows = col()
        .key("rows")
        .w_full()
        .gap(12.0)
        .growth(GrowthSpec::default())
        .virtual_rows(
            s.messages.len(),
            80.0,
            |_: &State, i| i.to_string().into(),
            |s: &State, i| {
                // No `.images(..)` resolver: nothing is ever loaded for `![alt](url)`.
                // With `on_link`, a click only calls us; rune opens nothing by itself.
                Markdown::new(s.messages[i].as_str())
                    .missing_image(MissingImage::AltText)
                    .on_link(|s: &mut State, url| s.pending_link = Some(url.to_owned()))
                    .build(&s.kit)
            },
        )
        .virtual_rows_append_only();

    let confirm = s.pending_link.as_ref().map(|url| {
        row()
            .key("confirm")
            .gap(8.0)
            .child(text(url.clone()).key("confirm-url").color(k.c.text_base))
            .child(
                Button::new("Open")
                    .build(k)
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        if let Some(url) = s.pending_link.take()
                            && let Err(error) = tx.open_url(&url)
                        {
                            eprintln!("refused to open: {error}");
                        }
                    }),
            )
            .child(
                Button::new("Cancel")
                    .build(k)
                    .on_press(|s: &mut State| s.pending_link = None),
            )
    });

    col()
        .key("root")
        .w_full()
        .h_full()
        .fill(k.c.bg_deep)
        .px(16.0)
        // macOS draws the traffic lights over the content; stay below them.
        .pt(if cx.titlebar_inset() > 0.0 {
            36.0
        } else {
            16.0
        })
        .pb(16.0)
        .gap(12.0)
        .child(
            col()
                .key("transcript")
                .w_full()
                .grow(1.0)
                .scroll(ScrollSpec { stick_bottom: true })
                .child(rows),
        )
        .children(confirm)
        .child(
            TextArea::new(&s.draft)
                .label("Prompt")
                .placeholder("메시지를 입력하세요")
                .width(None)
                .auto_grow(1, 6)
                .on_edit(|s: &mut State| &mut s.draft)
                .on_submit(|s: &mut State, _: &mut Tx| {
                    let prompt = s.draft.text.trim().to_owned();
                    if !prompt.is_empty() {
                        s.messages.push(prompt);
                        s.draft = TextEdit::default();
                    }
                })
                .build(k),
        )
}
