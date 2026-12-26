//! What the session has cost, the limit that the user sets for it, and the choices that cost more.

use piecrust_client::Command;
use piecrust_core::Sourced;
use piecrust_core::cost::{Cost, Group, Switch, amount};
use piecrust_core::status::Order;

use crate::shared::kit::theme::{self, S1, S2, S4, S5};
use crate::shared::kit::{
    El, Kit, LiveRegion, ScrollSpec, TextEdit, TextInput, Tx, button, check, col, field, paragraph,
    row, tag,
};
use crate::shared::panel::{Top, panel};
use crate::shared::{Port, Request};

pub(crate) const NAME: &str = "비용";
const BODY: &str = "cost body";
const LIMIT: &str = "한도(달러)";

#[derive(Default)]
pub(crate) struct Page {
    /// The new limit, as the user writes it.
    field: TextEdit,
    /// What was sent off is no amount.
    wrong: bool,
}

pub(crate) fn focus(tx: &mut Tx) {
    tx.focus(BODY, tx.by_keys());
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
    let mut lines = cost.lines().into_iter();
    // The first line is what was spent.
    let spent = lines.next();
    let so_far = section("지금까지", k)
        .children(spent.map(|line| paragraph(line, theme::DIALOG_TITLE, k.fg.neutral)))
        .children(lines.map(|line| paragraph(line, theme::NOTE, k.fg.muted)));
    let groups = cost.groups().map(|part| group(part, k, port.ask));
    let body = col()
        .key(BODY)
        .role("group")
        .label("비용의 내용")
        .focusable(true)
        .no_focus_ring()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(S4)
        .py(S4)
        .gap(S5)
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(theme::FADE)
        .children(problem)
        .child(so_far)
        .child(limit(page, cost, k, port))
        .children(groups)
        .child(paragraph(Cost::note(), theme::NOTE, k.fg.muted));
    // Around the body itself, its scroll and edge fade would cut the ring.
    let framed = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        // As round as the sheet that clips it.
        .radius(k.radius.lg)
        .focus_ring_for(BODY, theme::RING, -theme::RING, k.fg.accent)
        .child(body);
    panel(top, k, port.ask, None).child(framed)
}

fn section(title: &'static str, k: &Kit) -> El {
    col()
        .key(title)
        .role("group")
        .label(title)
        .w_full()
        .gap(S2)
        .child(
            tag(title, theme::UI_STRONG, k.fg.neutral)
                .role("heading")
                .level(2),
        )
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
            button("정하기", k)
                .on_press(move |state: &mut S, tx: &mut Tx| set(state, port, tx))
                .build(k),
        );
    let wrong = page
        .wrong
        .then(|| paragraph("5나 0.5처럼 달러로 적으세요", theme::NOTE, k.fg.critical).pt(S1));
    let written = col()
        .w_full()
        // The field has it as its name.
        .child(tag(LIMIT, theme::SMALL, k.fg.muted).pb(S1).a11y_hidden())
        .child(entry)
        .child(
            col()
                .role("status")
                .live_region(LiveRegion::Polite)
                .w_full()
                .children(wrong),
        );
    let without = (cost.limit.is_some() || cost.damaged).then(|| {
        let none = button("한도 없이 계속하기", k).on_press(move |state: &mut S, tx: &mut Tx| {
            let order = Order::Limit(None);
            (port.ask)(state, Request::Send(Command::Order(order)), tx);
        });
        row().child(none.build(k))
    });
    section("한도", k).child(written).children(without)
}

fn group<S: 'static>(part: Group, k: &Kit, ask: fn(&mut S, Request, &mut Tx)) -> El {
    let one = |switch: Switch| {
        let order = switch.order;
        let toggle = move |state: &mut S, tx: &mut Tx| {
            ask(state, Request::Send(Command::Order(order.clone())), tx);
        };
        check(k, &switch.name, &switch.about, switch.on, toggle).key(switch.name)
    };
    section(part.title, k)
        .child(paragraph(part.note, theme::NOTE, k.fg.muted))
        .children(part.switches.into_iter().map(one))
}
