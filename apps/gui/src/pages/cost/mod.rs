//! What the session has cost, the limit that the user sets for it, and the choices that cost more.

use piecrust_client::Command;
use piecrust_core::Sourced;
use piecrust_core::cost::{Cost, Group, Switch, amount, dollars};
use piecrust_core::status::Order;

use crate::shared::kit::theme::{self, S1, S2, S4};
use crate::shared::kit::{
    El, Kit, LiveRegion, TextEdit, TextInput, Tx, WARNING, check_row, col, field, paragraph,
    primary, progress, quiet, row, tag,
};
use crate::shared::panel::{self, Top, about, details, meta, named, panel, ruled, said};
use crate::shared::{Port, Request};

pub(crate) const NAME: &str = "비용";
const LIMIT: &str = "한도(달러)";
const LIMIT_SECTION: &str = "이 세션의 한도";
/// A price for what is sent and one for what comes back.
const PRICES: usize = 2;
const SPENT: &str = "지금까지 쓴 금액 (추정)";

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
        .map(|words| said(&WARNING, k.fg.warning, words, k));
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
        .child(so_far(cost, k))
        .child(limit(page, cost, k, port))
        .children(groups)
        .child(details(page.details, k, flip, more));
    panel(top, k, port.ask, None).child(panel::body(k, "비용의 내용", content))
}

/// The share of the limit that is spent, as the sum above the bar, in thousandths. `None` without
/// a limit. What is held or given to parts stands below in words.
fn gone(cost: &Cost) -> Option<u32> {
    let limit = cost.limit.filter(|limit| *limit > 0 && !cost.damaged)?;
    u32::try_from(cost.spent.min(limit) * 1000 / limit).ok()
}

/// The sum leads, and below it stands how far it is to the limit.
fn so_far(cost: &Cost, k: &Kit) -> El {
    let mut facts = cost.facts().into_iter();
    let sum = paragraph(cost.sum(), theme::TITLE, k.fg.neutral);
    // The limit comes first of the facts, and stands at the end of the bar.
    let limit = facts.next().map(|(name, value)| {
        row()
            .gap(S1)
            .child(tag(name, theme::SMALL, k.fg.subtle))
            .child(tag(value, theme::SMALL, k.fg.neutral))
    });
    let caption = row()
        .w_full()
        .flex_wrap()
        .justify_between()
        .gap(S2)
        .child(tag(SPENT, theme::SMALL, k.fg.subtle))
        .children(limit);
    let bar = gone(cost).map(|gone| col().w_full().pt(S2).child(progress(k, gone, 1000)));
    let rest = facts.map(|(name, value)| panel::amount(name, value, k));
    col()
        .key(SPENT)
        .role("group")
        .label(SPENT)
        .w_full()
        .child(sum)
        .child(caption)
        .children(bar)
        .child(panel::rows(rest).pt(S2))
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
    let now = cost.limit.map_or_else(|| "예: $5".to_owned(), dollars);
    let input = TextInput::new(&page.field)
        .label(LIMIT)
        .placeholder(now)
        .on_edit(move |state: &mut S| &mut get_mut(state).field)
        .on_change(move |state: &mut S, _| get_mut(state).wrong = false)
        .on_submit(move |state: &mut S, tx| set(state, port, tx));
    let without = (cost.limit.is_some() || cost.damaged).then(|| {
        let none = quiet("한도 없이 계속하기", k);
        let none = none.on_press(move |state: &mut S, tx: &mut Tx| {
            let order = Order::Limit(None);
            (port.ask)(state, Request::Send(Command::Order(order)), tx);
        });
        none.build(k)
    });
    let entry = row()
        .w_full()
        .gap(S2)
        .center_y()
        .child(field(input, k).grow(1.0).min_w(0.0))
        .child(
            primary("정하기", k)
                .on_press(move |state: &mut S, tx: &mut Tx| set(state, port, tx))
                .build(k),
        )
        .children(without);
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
    panel::section(LIMIT_SECTION, None, k).child(written)
}

/// What is chosen by its price: one choice in each row, and the prices below each other.
fn group<S: 'static>(part: Group, k: &Kit, ask: fn(&mut S, Request, &mut Tx)) -> El {
    // What a choice costs by the token stands at its end, and all else below it.
    let columns = part.switches.iter().map(|one| one.prices.len()).max();
    let in_columns = columns == Some(PRICES);
    let names = part.switches.first().filter(|_| in_columns).map(|one| {
        let names = one.prices.iter();
        let names = names.map(|(name, _)| column(tag(name.as_str(), theme::SMALL, k.fg.subtle)));
        row()
            .w_full()
            .child(meta("100만 토큰마다", k).grow(1.0))
            .children(names)
    });
    let one = |switch: Switch| {
        let order = switch.order;
        let toggle = move |state: &mut S, tx: &mut Tx| {
            ask(state, Request::Send(Command::Order(order.clone())), tx);
        };
        let words = |words, font, ink| paragraph(words, font, ink).selectable(false);
        let prices = switch.prices.iter();
        let prices: Vec<El> = if in_columns {
            let ends =
                prices.map(|(_, price)| column(tag(price.as_str(), theme::UI, k.fg.neutral)));
            let name = named(switch.name.as_str(), k).grow(1.0);
            vec![row().w_full().child(name).children(ends)]
        } else {
            let each = prices.map(|(name, price)| {
                row()
                    .w_full()
                    .justify_between()
                    .child(meta(name.as_str(), k))
                    .child(tag(price.as_str(), theme::SMALL, k.fg.neutral))
            });
            let name = words(switch.name.clone(), theme::UI, k.fg.neutral);
            [name].into_iter().chain(each).collect()
        };
        let note = (!switch.note.is_empty()).then(|| words(switch.note, theme::SMALL, k.fg.subtle));
        let content = col().children(prices).children(note);
        let choice = check_row(k, &switch.name, &switch.about, content, switch.on, toggle);
        // In the middle of its row, as those of other lists are.
        let air = (theme::ITEM.0 - theme::UI.line_height) / 2.0;
        choice.py(air).key(switch.name)
    };
    panel::section(part.title, None, k)
        .child(about(part.note, k))
        .child(
            col()
                .w_full()
                .pt(S1)
                .children(names)
                .child(ruled(part.switches.into_iter().map(one), k)),
        )
}

/// One of the columns of prices, which all end at one edge.
fn column(price: El) -> El {
    row().w(theme::PRICE).justify_end().child(price)
}
