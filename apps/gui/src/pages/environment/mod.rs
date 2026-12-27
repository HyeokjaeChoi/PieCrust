//! What the sandbox of the session opens.

use std::time::{SystemTime, UNIX_EPOCH};

use piecrust_client::{Environment, Section};
use piecrust_core::{Sourced, Text};

use crate::shared::Port;
use crate::shared::kit::theme::{self, S2, S4};
use crate::shared::kit::{El, Kit, Tx, col, meanwhile, paragraph, tag};
use crate::shared::panel::{self, Top, details, panel};

pub(crate) const NAME: &str = "실행 환경";

#[derive(Default)]
pub(crate) struct Page {
    /// `None` until the first answer.
    pub(crate) found: Option<Result<Box<Environment>, Text>>,
    /// The notes of the sections are open.
    details: bool,
}

/// The sections whose lines are paths, hosts and repositories.
const CODE: [&str; 6] = [
    "쓸 수 있는 곳",
    "읽기만 하는 곳",
    "허용한 도메인",
    "이 세션에서 승인한 도메인",
    "GitHub 저장소",
    "이 컴퓨터의 포트",
];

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
    let known = matches!(page.found, Some(Ok(_)));
    let top = Top {
        name: NAME,
        summary: None,
        source: known.then_some(Environment::SOURCE),
        covers,
    };
    let note = |words: &str| paragraph(words, theme::NOTE, k.fg.muted);
    let content = match &page.found {
        None => vec![meanwhile(note("실행 환경을 읽는 중입니다"))],
        Some(Err(why)) => vec![note(why.as_str())],
        Some(Ok(environment)) => {
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            let sections = environment.sections(chosen, now.map_or(0, |now| now.as_secs()));
            let notes = sections.iter().filter(|part| !part.stays).map(|part| {
                let name = paragraph(part.title, theme::SMALL_STRONG, k.fg.muted);
                col().w_full().child(name).child(note(part.note))
            });
            let flip = move |state: &mut S| {
                let page = (port.get_mut)(state);
                page.details = !page.details;
            };
            let more = details(page.details, k, flip, notes);
            let sections = sections.iter().map(|part| section(part, k));
            sections.chain([more]).collect()
        }
    };
    let content = col().px(S4).py(S4).gap(theme::SECTION).children(content);
    panel(top, k, port.ask, None).child(panel::body(k, "실행 환경의 내용", content))
}

fn section(part: &Section, k: &Kit) -> El {
    let font = match CODE.contains(&part.title) {
        true => theme::CODE,
        false => theme::NOTE,
    };
    let line = |line: &String| paragraph(line, font, k.fg.neutral);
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
        .children(
            part.stays
                .then(|| paragraph(part.note, theme::NOTE, k.fg.muted)),
        )
}
