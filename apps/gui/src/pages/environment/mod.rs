//! What the sandbox of the session opens.

use piecrust_client::{Environment, Section};
use piecrust_core::{Sourced, Text};

use crate::shared::Port;
use crate::shared::kit::theme::{self, S2, S4};
use crate::shared::kit::{El, Kit, ScrollSpec, Tx, col, meanwhile, paragraph, tag};
use crate::shared::panel::{Top, panel};

pub(crate) const NAME: &str = "실행 환경";
const BODY: &str = "environment";

/// `None` until the first answer.
#[derive(Default)]
pub(crate) struct Page(pub(crate) Option<Result<Box<Environment>, Text>>);

pub(crate) fn focus(tx: &mut Tx) {
    tx.focus(BODY, tx.focus_visible());
}

pub(crate) fn view<S: 'static>(
    page: &Page,
    chosen: Option<&Text>,
    k: &Kit,
    port: Port<S, Page>,
    covers: Option<f32>,
) -> El {
    let known = matches!(page.0, Some(Ok(_)));
    let top = Top {
        name: NAME,
        summary: String::new(),
        source: known.then_some(Environment::SOURCE),
        covers,
    };
    let note = |words: &str| paragraph(words, theme::NOTE, k.c.text_muted);
    let content = match &page.0 {
        None => vec![meanwhile(note("실행 환경을 읽는 중입니다"))],
        Some(Err(why)) => vec![note(why.as_str())],
        Some(Ok(environment)) => {
            let sections = environment.sections(chosen);
            sections.iter().map(|part| section(part, k)).collect()
        }
    };
    let body = col()
        .key(BODY)
        .role("group")
        .label("실행 환경의 내용")
        .focusable(true)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(S4)
        .py(S4)
        .gap(theme::SECTION)
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(theme::FADE)
        .children(content);
    panel(top, k, port.ask, None).child(body)
}

fn section(part: &Section, k: &Kit) -> El {
    let line = |line: &String| paragraph(line, theme::NOTE, k.c.text_base);
    let none = part.lines.is_empty();
    let none = none.then(|| paragraph("없음", theme::NOTE, k.c.text_muted));
    col()
        .key(part.title)
        .role("group")
        .label(part.title)
        .w_full()
        .gap(S2)
        .child(
            tag(part.title, theme::UI_STRONG, k.c.text_base)
                .role("heading")
                .level(2),
        )
        .children(part.lines.iter().map(line))
        .children(none)
        .child(paragraph(part.note, theme::SMALL_NOTE, k.c.text_muted))
}
