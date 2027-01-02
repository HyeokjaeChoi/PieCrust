//! What the session has cost, the limit that the user sets for it, and the choices that cost more.

use piecrust_client::Command;
use piecrust_core::Sourced;
use piecrust_core::cost::{Cost, Group, Switch, amount};
use piecrust_core::status::Order;

use crate::shared::kit::theme::{self, S1, S2, S3, S4};
use crate::shared::kit::{
    El, Kit, LiveRegion, TextEdit, TextInput, Tx, check, col, field, paragraph, primary, row,
    secondary,
};
use crate::shared::panel::{self, Top, about, details, panel};
use crate::shared::{Port, Request};

pub(crate) const NAME: &str = "비용";
const LIMIT: &str = "한도(달러)";
const LIMIT_SECTION: &str = "한도";
const SPENT: &str = "지금까지 쓴 금액의 추정";

#[derive(Default)]
pub(crate) struct Page {
    /// The new limit, as the user writes it.
    field: TextEdit,
    /// What was sent off is no amount.
    wrong: bool,
    /// The explanations are open.
    details: bool,
}

/// To the field of the limit.
pub(crate) fn focus(tx: &mut Tx) {
    panel::focus(Some(LIMIT_SECTION), tx);
    // In a low window it lies below the edge.
    tx.scroll_into_view(LIMIT_SECTION);
}

pub(crate) fn view<S: 'static>(
    page: &Page,
    cost: &Cost,
    k: &Kit,
    port: Port<S, Page>,
    covers: Option<f32>,
) -> El {
    let top = Top {
        name: NAME,
        summary: None,
        source: Some(Cost::SOURCE),
        covers,
    };
    let problem = cost
        .problem()
        .map(|words| paragraph(words, theme::NOTE, k.fg.warning));
    let facts = cost.facts();
    let facts = facts
        .into_iter()
        .map(|(name, value)| panel::amount(name, value, k));
    let so_far = col()
        .key(SPENT)
        .role("group")
        .label(SPENT)
        .w_full()
        .child(about(SPENT, k))
        .child(paragraph(cost.sum(), theme::TITLE, k.fg.neutral))
        .child(col().w_full().pt(S3).gap(S2).children(facts));
    let groups = cost.groups();
    let more = groups.iter().map(|group| {
        col()
            .w_full()
            .child(paragraph(group.title, theme::ABOUT, k.fg.neutral))
            .child(about(group.more, k))
    });
    let more: Vec<_> = more.chain([about(Cost::note(), k)]).collect();
    let groups = groups.map(|part| group(part, k, port.ask));
    let flip = move |state: &mut S| {
        let page = (port.get_mut)(state);
        page.details = !page.details;
    };
    let content = col()
        .px(S4)
        .py(S4)
        .gap(theme::SECTION)
        .children(problem)
        .child(so_far)
        .child(limit(page, cost, k, port))
        .children(groups)
        .child(details(page.details, k, flip, more));
    panel(top, k, port.ask, None).child(panel::body(k, "비용의 내용", content))
}

/// What the button and Enter do with what is written.
fn set<S: 'static>(state: &mut S, port: Port<S, Page>, tx: &mut Tx) {
    let page = (port.get_mut)(state);
    let limit = amount(&page.field.text);
    page.wrong = limit.is_none();
    if limit.is_some() {
        page.field.clear();
        let order = Order::Limit(limit);
        (port.ask)(state, Request::Send(Command::Order(order)), tx);
    }
}

fn limit<S: 'static>(page: &Page, cost: &Cost, k: &Kit, port: Port<S, Page>) -> El {
    let get_mut = port.get_mut;
    let input = TextInput::new(&page.field)
        .label(LIMIT)
        .placeholder("예: 5")
        .on_edit(move |state: &mut S| &mut get_mut(state).field)
        .on_change(move |state: &mut S, _| get_mut(state).wrong = false)
        .on_submit(move |state: &mut S, tx| set(state, port, tx));
    let entry = row()
        .w_full()
        .gap(S2)
        .center_y()
        .child(field(input, k).grow(1.0).min_w(0.0))
        .child(
            primary("정하기", k)
                .on_press(move |state: &mut S, tx: &mut Tx| set(state, port, tx))
                .build(k),
        );
    let wrong = page
        .wrong
        .then(|| paragraph("5나 0.5처럼 달러로 적으세요", theme::ABOUT, k.fg.critical).pt(S1));
    let written = col().w_full().child(entry).child(
        col()
            .role("status")
            .live_region(LiveRegion::Polite)
            .w_full()
            .children(wrong),
    );
    let without = (cost.limit.is_some() || cost.damaged).then(|| {
        let none = secondary("한도 없이 계속하기", k);
        let none = none.on_press(move |state: &mut S, tx: &mut Tx| {
            let order = Order::Limit(None);
            (port.ask)(state, Request::Send(Command::Order(order)), tx);
        });
        row().child(none.build(k))
    });
    panel::section(LIMIT_SECTION, None, k)
        .child(about("이 세션 전체에 쓸 금액을 달러로 적습니다.", k))
        .child(written)
        .children(without)
}

fn group<S: 'static>(part: Group, k: &Kit, ask: fn(&mut S, Request, &mut Tx)) -> El {
    let one = |switch: Switch| {
        let order = switch.order;
        let toggle = move |state: &mut S, tx: &mut Tx| {
            ask(state, Request::Send(Command::Order(order.clone())), tx);
        };
        check(k, &switch.name, &switch.about, switch.on, toggle).key(switch.name)
    };
    panel::section(part.title, None, k)
        .child(about(part.note, k))
        .children(part.switches.into_iter().map(one))
}
