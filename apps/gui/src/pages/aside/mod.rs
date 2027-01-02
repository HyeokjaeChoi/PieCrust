//! Side questions: the model reads the conversation and answers beside it. Only a press of the
//! user asks one, and what they were asked is in no conversation.

use piecrust_client::Ask;
use piecrust_client::Found;
use piecrust_client::aside::{Aside, AsideAsk, Asides, MAX_QUESTION, State};
use piecrust_client::beside::{ABOUT, Beside, NONE, state};
use piecrust_core::Sourced;

use crate::shared::kit::theme::{self, S1, S2, S4, S5};
use crate::shared::kit::{
    El, Kit, LiveRegion, STOP, TextArea, TextEdit, Tx, col, copies_words, faint_button, glyphs,
    lines_field, meanwhile, paragraph, primary, prose, row, tag,
};
use crate::shared::panel::{self, Top, panel, quoted};
use crate::shared::{Port, Request};

pub(crate) const NAME: &str = "곁질문";
/// The name of the field, and its key.
const QUESTION: &str = "질문";

#[derive(Default)]
pub(crate) struct Page {
    field: TextEdit,
    /// What is written is too long to be asked.
    long: bool,
    beside: Beside,
}

impl Page {
    /// Asks, or keeps the words in the field. **Only a press of the user may lead here.**
    pub(crate) fn put(&mut self, question: &str) -> Option<Request> {
        let ask = Beside::put(question);
        self.long = ask.is_none() && !question.trim().is_empty();
        if ask.is_none() {
            self.back(question);
        }
        ask.map(Request::Look)
    }

    /// Words that were not asked, behind what is written by now.
    fn back(&mut self, question: &str) {
        if question.trim().is_empty() {
            return;
        }
        let written = match self.field.text.as_str() {
            "" => question.to_owned(),
            written => format!("{written}\n{question}"),
        };
        self.field = TextEdit::new(written);
    }

    /// Returns what to ask next, and whether one is over now that was open before.
    pub(crate) fn arrived(&mut self, ask: &Ask, found: &Found) -> (Option<Ask>, bool) {
        if let (Ask::Aside(AsideAsk::Put { question, .. }), Found::Asides(Err(_))) = (ask, found) {
            self.back(question);
        }
        self.beside.arrived(ask, found)
    }
}

/// To the field of the question.
pub(crate) fn focus(tx: &mut Tx) {
    panel::focus(Some(QUESTION), tx);
}

/// The same when its command was written, however it was taken.
pub(crate) fn write(tx: &mut Tx) {
    tx.focus(QUESTION, tx.by_keys());
}

pub(crate) fn view<S: 'static>(
    page: &Page,
    k: &Kit,
    port: Port<S, Page>,
    covers: Option<f32>,
) -> El {
    let top = Top {
        name: NAME,
        summary: None,
        source: Some(Asides::SOURCE),
        covers,
    };
    let note = |words: &str| paragraph(words, theme::NOTE, k.fg.muted);
    let list = match page.beside.all() {
        // Why they are not there is said at the field.
        None if page.beside.problem().is_some() => None,
        None => Some(meanwhile(note("곁질문을 읽는 중입니다"))),
        Some([]) => Some(note(NONE)),
        Some(all) => {
            let each = all.iter().rev().map(|aside| entry(aside, k, port.ask));
            Some(col().w_full().gap(S5).children(each))
        }
    };
    let content = col()
        .px(S4)
        .py(S4)
        .gap(theme::SECTION)
        .child(form(page, k, port))
        .children(list);
    panel(top, k, port.ask, None).child(panel::body(k, "곁질문의 내용", content))
}

/// What the button and Enter do.
fn press<S: 'static>(state: &mut S, port: Port<S, Page>, tx: &mut Tx) {
    let page = (port.get_mut)(state);
    let question = page.field.text.clone();
    page.field.clear();
    if let Some(request) = page.put(&question) {
        (port.ask)(state, request, tx);
    }
}

fn form<S: 'static>(page: &Page, k: &Kit, port: Port<S, Page>) -> El {
    let get_mut = port.get_mut;
    let input = TextArea::new(&page.field)
        .label(QUESTION)
        .auto_grow(theme::INPUT_ROWS.0, theme::INPUT_ROWS.1)
        .on_edit(move |state: &mut S| &mut get_mut(state).field)
        .on_change(move |state: &mut S, _| get_mut(state).long = false)
        .on_submit(move |state: &mut S, tx| press(state, port, tx));
    let ask = primary("묻기", k).on_press(move |state: &mut S, tx: &mut Tx| press(state, port, tx));
    let long = page
        .long
        .then(|| format!("질문은 {}KB까지 쓸 수 있습니다", MAX_QUESTION >> 10));
    let long = long.map(|words| paragraph(words, theme::NOTE, k.fg.critical));
    let problem = page.beside.problem();
    let problem = problem.map(|why| paragraph(why.as_str(), theme::NOTE, k.fg.critical));
    col()
        .w_full()
        .child(tag(QUESTION, theme::SMALL, k.fg.muted).pb(S1).a11y_hidden())
        .child(lines_field(input, k).key(QUESTION))
        .child(
            col()
                .role("status")
                .live_region(LiveRegion::Polite)
                .w_full()
                .children(long.map(|words| words.pt(S1)))
                .children(problem.map(|words| words.pt(S1))),
        )
        .child(row().pt(S2).child(ask.build(k)))
        .child(paragraph(ABOUT, theme::NOTE, k.fg.muted).pt(S2))
}

fn entry<S: 'static>(aside: &Aside, k: &Kit, ask: fn(&mut S, Request, &mut Tx)) -> El {
    let id = aside.id;
    let question = aside.question.as_str();
    let first = question.lines().next().unwrap_or_default();
    let answer = aside.answer.as_str();
    let answer = (!answer.is_empty()).then(|| {
        let link = move |state: &mut S, address: &str, tx: &mut Tx| {
            ask(state, Request::OpenLink(address.into()), tx);
        };
        let grows = aside.state == State::Answers;
        let words = prose::<S>(k, "answer", answer, grows, Vec::new(), "", link);
        copies_words(col())
            .w_full()
            .selection_group(true)
            .child(words)
    });
    let (words, came) = state(&aside.state);
    let came = came.map(|came| {
        col()
            .w_full()
            .gap(S1)
            .child(tag("받은 답", theme::SMALL, k.fg.muted))
            .child(quoted(k, paragraph(came, theme::NOTE, k.fg.neutral)))
    });
    let color = match aside.state {
        State::Failed(_) => k.fg.critical,
        _ => k.fg.muted,
    };
    let words = (!words.is_empty()).then(|| paragraph(words, theme::NOTE, color));
    let (sign, does) = if aside.state.is_open() {
        (&STOP, "멈추기")
    } else {
        (&glyphs::CLOSE, "치우기")
    };
    let press = move |state: &mut S, tx: &mut Tx| {
        ask(state, Request::Look(Ask::Aside(AsideAsk::Drop(id))), tx);
    };
    let does = faint_button(k, sign, &format!("{does}: {first}"))
        .help(does)
        .press_on_return(true)
        .on_press(press)
        .build(k);
    // The button stands at the first line of a long question.
    let head = row()
        .w_full()
        .gap(S2)
        .items_start()
        .child(
            paragraph(question, theme::UI_STRONG, k.fg.neutral)
                .grow(1.0)
                .min_w(0.0)
                .py((theme::BUTTON - theme::UI_STRONG.line_height) / 2.0),
        )
        .child(does);
    col()
        .key(format!("aside {id}"))
        .role("article")
        .label(format!("곁질문: {first}"))
        .w_full()
        .gap(S1)
        .child(head)
        .children(answer)
        .children(words)
        .children(came)
}
