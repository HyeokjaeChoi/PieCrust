//! The buttons below the input that say which model answers and how full its memory is, and what
//! opens above them.

use piecrust_client::{Command, StatusPart};
use piecrust_core::Sourced;
use piecrust_core::status::{Effort, Order, Status};

use super::model::Chat;
use super::ui::focus;
use crate::shared::kit::theme::{self, S1, S3};
use crate::shared::kit::{El, Kit, Menu, MenuItem, MenuState, Placement, Tx, col, quiet, row, tag};
use crate::shared::{Port, Request};

/// The menus of these buttons.
#[derive(Default)]
pub(crate) struct Menus {
    pub(super) model: MenuState,
    effort: MenuState,
    usage: MenuState,
}

impl Menus {
    pub(crate) fn close(&mut self) {
        self.model.close();
        self.effort.close();
        self.usage.close();
    }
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
    // Its command opens it where it is not shown.
    let has_model = shows(StatusPart::Model) || chat.menus.model.is_open();
    let menu = |name: &'static str, words: String, of: fn(&mut Menus) -> &mut MenuState, open| {
        Menu::new(name)
            .label(name)
            // Both this and what holds it give way, so that a long name is cut inside them.
            .trigger(
                quiet(k, k.around(), format!("{name}, {words}"), words)
                    .shrink()
                    .min_w(0.0),
            )
            .placement(Placement::TopEnd)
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
        let name = model.name.as_str().to_owned();
        let offered = status.models.iter().map(|offered| {
            let item = MenuItem::new(offered.name.as_str()).radio(offered.id == model.id);
            orders(item, Order::Model(offered.id.as_str().to_owned()))
        });
        let menu = menu("모델", name, |menus| &mut menus.model, &chat.menus.model);
        let mut menu = offered.fold(menu, Menu::item);
        let folded = status
            .effort
            .filter(|_| narrow && shows(StatusPart::Effort));
        if let Some(effort) = folded {
            menu = efforts(menu.separator(), effort, "추론 ");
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
    let context = shows(StatusPart::Context).then(|| {
        let words = StatusPart::Context.of(status);
        words.unwrap_or_else(|| "컨텍스트".into())
    });
    let cost = StatusPart::Cost
        .of(status)
        .filter(|_| shows(StatusPart::Cost));
    let words: Vec<String> = context.into_iter().chain(cost).collect();
    let usage = status
        .usage
        .as_ref()
        .filter(|_| !words.is_empty())
        .map(|usage| {
            let words = words.join(" · ");
            let source = Status::SOURCE.label().to_owned();
            let lines = usage.lines().into_iter().chain([source]);
            let lines = lines.map(|line| tag(line, theme::SMALL, k.fg.muted));
            let compact = MenuItem::new("대화 압축")
                .description("앞의 대화를 요약해 컨텍스트를 줄입니다")
                .aria_disabled(!chat.session.takes(&Order::Compact));
            menu(
                "토큰과 비용",
                words,
                |menus| &mut menus.usage,
                &chat.menus.usage,
            )
            .custom(col().px(S3).py(S1).children(lines))
            .separator()
            .item(orders(compact, Order::Compact))
            .build(k, layers)
        });
    row()
        .shrink()
        .min_w(0.0)
        .children(model)
        .children(effort)
        .children(usage)
}
