//! What the sandbox of the session opens.

use piecrust_client::{Environment, Section};
use piecrust_core::{Sourced, Text};

use crate::shared::Port;
use crate::shared::kit::theme::{self, S2, S4};
use crate::shared::kit::{El, Kit, Tx, col, meanwhile, paragraph, tag};
use crate::shared::panel::{self, Top, panel};

pub(crate) const NAME: &str = "실행 환경";

/// `None` until the first answer.
#[derive(Default)]
pub(crate) struct Page(pub(crate) Option<Result<Box<Environment>, Text>>);

pub(crate) fn focus(tx: &mut Tx) {
    panel::focus(None, tx);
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
        summary: None,
        source: known.then_some(Environment::SOURCE),
        covers,
    };
    let note = |words: &str| paragraph(words, theme::NOTE, k.fg.muted);
    let content = match &page.0 {
        None => vec![meanwhile(note("실행 환경을 읽는 중입니다"))],
        Some(Err(why)) => vec![note(why.as_str())],
        Some(Ok(environment)) => {
            let sections = environment.sections(chosen);
            sections.iter().map(|part| section(part, k)).collect()
        }
    };
    let content = col().px(S4).py(S4).gap(theme::SECTION).children(content);
    panel(top, k, port.ask, None).child(panel::body(k, "실행 환경의 내용", content))
}

fn section(part: &Section, k: &Kit) -> El {
    let line = |line: &String| paragraph(line, theme::NOTE, k.fg.neutral);
    let none = part.lines.is_empty();
    let none = none.then(|| paragraph("없음", theme::NOTE, k.fg.muted));
    col()
        .key(part.title)
        .role("group")
        .label(part.title)
        .w_full()
        .gap(S2)
        .child(
            tag(part.title, theme::UI_STRONG, k.fg.neutral)
                .role("heading")
                .level(2),
        )
        .children(part.lines.iter().map(line))
        .children(none)
        .child(paragraph(part.note, theme::NOTE, k.fg.muted))
}
