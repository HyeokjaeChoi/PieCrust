//! What the sandbox of the session opens.

use std::time::{SystemTime, UNIX_EPOCH};

use piecrust_client::{Environment, Section};
use piecrust_core::cost::Switch;
use piecrust_core::{Session, Sourced, Text, search};

use crate::shared::kit::theme::{self, S2, S4};
use crate::shared::kit::{El, Kit, Tx, col, label, meanwhile, paragraph, switch_row, tag};
use crate::shared::panel::{self, Top, details, panel};
use crate::shared::{Port, Request};

pub(crate) const NAME: &str = "실행 환경";
/// The section with the switch of the web search, as its title is.
const SEARCH: &str = "웹 검색";
/// The key of that switch.
pub(crate) const SWITCH: &str = "search switch";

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

/// The switch of the web search, if the session takes its order.
pub(crate) fn switch(session: &Session) -> Option<Switch> {
    search::switch(session).filter(|switch| session.takes(&switch.order))
}

pub(crate) fn view<S: 'static>(
    page: &Page,
    session: &Session,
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
    // First, and there before the rest: turning it off is always possible.
    let searches = |part| searching(session, part, k, port);
    let content = match &page.found {
        None => vec![searches(None), meanwhile(note("실행 환경을 읽는 중입니다"))],
        Some(Err(why)) => vec![searches(None), note(why.as_str())],
        Some(Ok(environment)) => {
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            let chosen = session.status().model.as_ref().map(|model| &model.id);
            let sections = environment.sections(chosen, now.map_or(0, |now| now.as_secs()));
            let search = searches(sections.iter().find(|part| part.title == SEARCH));
            let notes = sections.iter().filter(|part| !part.stays).map(|part| {
                let name = paragraph(part.title, theme::SMALL_STRONG, k.fg.muted);
                col().w_full().child(name).child(note(part.note))
            });
            let flip = move |state: &mut S| {
                let page = (port.get_mut)(state);
                page.details = !page.details;
            };
            let more = details(page.details, k, flip, notes);
            let rest = sections.iter().filter(|part| part.title != SEARCH);
            let rest = rest.map(|part| section(part, k));
            [search].into_iter().chain(rest).chain([more]).collect()
        }
    };
    let content = col().px(S4).py(S4).gap(theme::SECTION).children(content);
    panel(top, k, port.ask, None).child(panel::body(k, "실행 환경의 내용", content))
}

fn section(part: &Section, k: &Kit) -> El {
    group(part.title)
        .child(title(part.title, k))
        .children(body(part, "없음", k))
}

fn group(name: &'static str) -> El {
    col().key(name).role("group").label(name).w_full().gap(S2)
}

fn title(words: &str, k: &Kit) -> El {
    tag(words, theme::UI_STRONG, k.fg.neutral)
        .role("heading")
        .level(2)
}

/// The lines of a section, or `empty` when it has none, and its note if it stays.
fn body(part: &Section, empty: &'static str, k: &Kit) -> impl Iterator<Item = El> {
    let font = match CODE.contains(&part.title) {
        true => theme::CODE,
        false => theme::NOTE,
    };
    let line = move |line: &String| paragraph(line, font, k.fg.neutral);
    let none = part.lines.is_empty();
    let none = none.then(|| paragraph(empty, theme::NOTE, k.fg.muted));
    let note = part
        .stays
        .then(|| paragraph(part.note, theme::NOTE, k.fg.muted));
    part.lines.iter().map(line).chain(none).chain(note)
}

/// The switch of the web search, what it says, and what was searched once that is known.
fn searching<S: 'static>(
    session: &Session,
    part: Option<&Section>,
    k: &Kit,
    port: Port<S, Page>,
) -> El {
    let asked = switch(session);
    // The row of the switch is higher than its words, which is room enough under them.
    let room = if asked.is_some() { 0.0 } else { S2 };
    let head = match asked {
        Some(asked) => {
            let name = label(SEARCH, theme::UI_STRONG, k.fg.neutral)
                .role("heading")
                .level(2);
            let (on, words) = (asked.on, asked.name.clone());
            switch_row(k, on, SWITCH, &words, name, move |state: &mut S, tx| {
                (port.ask)(state, Request::Search(Box::new(asked.clone())), tx);
            })
        }
        None => title(SEARCH, k),
    };
    let state = match session.searches() {
        Some(by) if session.search_waits() => {
            format!("켜는 중 · {}의 API key를 읽고 있습니다", by.as_str())
        }
        Some(by) => format!("켜져 있습니다 · {}", by.as_str()),
        // Why there is no switch says more than that it is off.
        None => search::missing(session).unwrap_or_else(|| "꺼져 있습니다".to_owned()),
    };
    // The state belongs to the switch, so it is closer to it than what was searched, and quieter.
    let switched =
        col()
            .w_full()
            .gap(room)
            .child(head)
            .child(paragraph(state, theme::NOTE, k.fg.muted));
    let searched = part.into_iter();
    group(SEARCH)
        .child(switched)
        .children(searched.flat_map(|part| body(part, "나간 검색어 없음", k)))
}
