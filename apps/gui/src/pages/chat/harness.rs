//! The buttons below the input that say which model answers and how full its memory is, and what
//! opens above them.

use piecrust_client::{Command, StatusPart};
use piecrust_core::status::{Effort, Model, Order, Status};
use piecrust_core::{Sourced, cost, keys};

use super::model::Chat;
use super::ui::focus;
use crate::shared::kit::theme::{self, S1, S2, S3};
use crate::shared::kit::{
    El, Kit, Menu, MenuItem, MenuState, Placement, Tx, col, el, quiet, quiet_item, row, tag,
};
use crate::shared::{Port, Request};

/// The menus of these buttons.
#[derive(Default)]
pub(crate) struct Menus {
    pub(super) model: MenuState,
    effort: MenuState,
    usage: MenuState,
    /// How tall the input was drawn. The menus of the row below it open above it.
    pub(super) input: f32,
}

impl Menus {
    pub(crate) fn close(&mut self) {
        self.model.close();
        self.effort.close();
        self.usage.close();
    }
}

/// The key of the model that is chosen, in the menu of the models.
const CHOSEN: &str = "chosen model";

/// A menu that opens shall show what is chosen, however long its list is. rune gives the row the
/// keyboard and scrolls to it only at the first arrow.
pub(super) fn reveal_chosen(tx: &mut Tx) {
    tx.scroll_into_view(CHOSEN);
}

/// Only what the harness has said so far and the user wants to see.
pub(super) fn buttons<S: 'static>(
    chat: &Chat,
    // Then the reasoning effort has no button, and is chosen with the model.
    narrow: bool,
    k: &Kit,
    port: Port<S, Chat>,
    layers: &mut Vec<El>,
) -> El {
    let status = chat.session.status();
    let shows = |part| chat.status.contains(&part);
    // Its command opens it where it is not shown, and that it costs twice as much is always shown.
    let has_model =
        shows(StatusPart::Model) || chat.menus.model.is_open() || chat.session.is_fast();
    let menu = |name: &'static str, words: String, of: fn(&mut Menus) -> &mut MenuState, open| {
        Menu::new(name)
            .label(name)
            // Both this and what holds it give way, so that a long name is cut inside them.
            .trigger(
                quiet(k, k.bg.basement, format!("{name}, {words}"), words)
                    .shrink()
                    .min_w(0.0),
            )
            .placement(Placement::TopEnd)
            // Over the input, and the gap between it and the button.
            .gutter(chat.menus.input + S2)
            .min_width(theme::MENU)
            .open_state(open, move |state: &mut S| {
                of(&mut (port.get_mut)(state).menus)
            })
    };
    let orders = |item: MenuItem, order: Order| {
        item.on_select_tx(move |state: &mut S, tx: &mut Tx| {
            (port.ask)(state, Request::Send(Command::Order(order.clone())), tx);
            focus(tx);
        })
    };
    let efforts = |menu: Menu, effort: Effort, before: &str| {
        let offered = status.efforts.iter().map(|offered: &Effort| {
            let words = format!("{before}{}", offered.words());
            let item = MenuItem::new(words).radio(*offered == effort);
            orders(item, Order::Effort(*offered))
        });
        offered.fold(menu, Menu::item)
    };
    let model = status.model.as_ref().filter(|_| has_model).map(|model| {
        let mut name = model.name.as_str().to_owned();
        if chat.session.is_fast() {
            name.push_str(" · 빠른 모드");
        }
        let offered = |offered: &Model| {
            let mut item = MenuItem::new(offered.name.as_str()).radio(offered.id == model.id);
            if chat.session.cost().fast.contains(&offered.id) {
                item = item.description(cost::fast());
            }
            if offered.id == model.id {
                item = item.key(CHOSEN);
            }
            orders(item, Order::Model(offered.id.as_str().to_owned()))
        };
        // In the order of the makers. A model that is in no maker's group is not offered.
        let (ready, without): (Vec<_>, Vec<_>) = status
            .by_maker()
            .into_iter()
            .partition(|(_, models)| !models.is_empty());
        let mut menu = menu("모델", name, |menus| &mut menus.model, &chat.menus.model)
            .on_toggle_tx(|_: &mut S, tx: &mut Tx| reveal_chosen(tx));
        for (nth, (maker, models)) in ready.into_iter().enumerate() {
            // So that a heading is nearer to its own models than to those above it.
            if nth > 0 {
                menu = menu.custom(el().h(S2));
            }
            let title = match maker.tried {
                true => maker.name.to_owned(),
                false => format!("{} · {}", maker.name, keys::UNTRIED),
            };
            // A screen reader hears it as the name of the group of the models below.
            menu = models
                .into_iter()
                .map(offered)
                .fold(menu.group_label(title), Menu::item);
        }
        let folded = status
            .effort
            .filter(|_| narrow && shows(StatusPart::Effort));
        if let Some(effort) = folded {
            menu = efforts(menu.separator(), effort, "추론 ");
        }
        // Before pi has said its models, nobody knows which have one.
        if !status.models.is_empty() && !without.is_empty() {
            // The number says that more follow where a small window cuts the list between rows.
            let title = format!("API key가 없는 제공사 {}곳", without.len());
            menu = menu.separator().group_label(title);
            for (maker, _) in without {
                let item = quiet_item(k, maker.name).on_select_tx(move |state: &mut S, tx| {
                    (port.ask)(state, Request::Key(maker), tx);
                });
                menu = menu.item(item);
            }
        }
        // Its name is all that can be long.
        let button = menu.build(k, layers);
        button.shrink().min_w(0.0)
    });
    // In a narrow window the menu of the model has it, if that is there.
    let apart = shows(StatusPart::Effort) && !(narrow && has_model && status.model.is_some());
    let effort = status.effort.filter(|_| apart).map(|effort| {
        let words = format!("추론 {}", effort.words());
        let menu = menu(
            "추론 강도",
            words,
            |menus| &mut menus.effort,
            &chat.menus.effort,
        );
        efforts(menu, effort, "").build(k, layers)
    });
    let usage = status.usage.as_ref().filter(|_| shows(StatusPart::Context));
    let usage = usage.map(|usage| {
        let words = StatusPart::Context.of(&chat.session);
        let words = words.unwrap_or_else(|| "컨텍스트".into());
        let source = Status::SOURCE.label().to_owned();
        let lines = usage.lines().into_iter().chain([source]);
        let lines = lines.map(|line| tag(line, theme::SMALL, k.fg.muted));
        // The menu has the keyboard on it, which an Enter that opened the menu shall not press.
        let compact = MenuItem::new("대화 압축")
            .description("앞의 대화를 요약해 컨텍스트를 줄입니다")
            .aria_disabled(!chat.session.takes(&Order::Compact));
        menu("토큰", words, |menus| &mut menus.usage, &chat.menus.usage)
            .on_toggle_tx(move |state: &mut S, tx: &mut Tx| {
                (port.ask)(state, Request::Moved, tx);
            })
            .custom(col().px(S3).py(S1).children(lines))
            .separator()
            .item(orders(compact, Order::Compact))
            .build(k, layers)
    });
    // Its panel has the rest.
    let cost = StatusPart::Cost.of(&chat.session);
    let cost = cost.filter(|_| shows(StatusPart::Cost)).map(|words| {
        quiet(k, k.bg.basement, format!("비용, {words}"), words).on_press(
            move |state: &mut S, tx: &mut Tx| {
                (port.ask)(state, Request::Open("cost"), tx);
            },
        )
    });
    row()
        .shrink()
        .min_w(0.0)
        .children(model)
        .children(effort)
        .children(usage)
        .children(cost)
}
