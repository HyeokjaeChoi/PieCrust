//! The buttons in the input that say which model answers and how hard it thinks, those below it
//! that say how full its memory is and what it cost, and what opens above them.

use piecrust_client::{Command, StatusPart};
use piecrust_core::makers::Maker;
use piecrust_core::status::{Effort, Model, Order, Status};
use piecrust_core::{Sourced, cost, keys};

use super::model::Chat;
use super::ui::focus;
use crate::shared::kit::theme::{self, S1, S2, S3};
use crate::shared::kit::{
    El, Kit, Menu, MenuEntry, MenuItem, MenuState, Placement, Tx, chosen, col, el, inline, picker,
    quiet_item, tag,
};
use crate::shared::{Port, Request};

/// The menus of these buttons.
#[derive(Default)]
pub(crate) struct Menus {
    pub(super) model: MenuState,
    effort: MenuState,
    usage: MenuState,
    /// How tall the input was drawn. The menus open above it, so that what is written stays in
    /// sight.
    pub(super) input: f32,
    /// The makers without a key are shown beside the models.
    makers: bool,
    /// Those with one, whose key can be replaced.
    keyed: bool,
}

impl Menus {
    pub(crate) fn close(&mut self) {
        self.model.close();
        self.effort.close();
        self.usage.close();
        (self.makers, self.keyed) = (false, false);
    }

    pub(crate) fn is_open(&self) -> bool {
        self.model.is_open() || self.effort.is_open() || self.usage.is_open()
    }

    /// For another session: all are closed, and the input is as tall as it was. The toolkit tells
    /// only what changes.
    pub(super) fn anew(&self) -> Self {
        Self {
            input: self.input,
            ..Self::default()
        }
    }
}

/// The key of the model that is chosen, in the menu of the models.
const CHOSEN: &str = "chosen model";
/// A name of more letters than this takes two lines in the menu, where others have one.
const LONG_NAME: usize = 26;
/// What lies above the input. A menu that is longer than that scrolls: over its button it would
/// take what is under the pointer.
pub(super) const ABOVE: &str = "above the input";

/// A menu that opens shall show what is chosen, however long its list is. rune gives the row the
/// keyboard and scrolls to it only at the first arrow.
pub(super) fn reveal_chosen(tx: &mut Tx) {
    tx.scroll_into_view(CHOSEN);
}

#[derive(Default)]
pub(super) struct Buttons {
    pub(super) model: Option<El>,
    pub(super) effort: Option<El>,
    pub(super) usage: Option<El>,
    pub(super) cost: Option<El>,
}

/// Only what the harness has said so far and the user wants to see.
pub(super) fn buttons<S: 'static>(
    chat: &Chat,
    // Then the reasoning effort has no button, and is chosen with the model.
    narrow: bool,
    k: &Kit,
    port: Port<S, Chat>,
    layers: &mut Vec<El>,
) -> Buttons {
    let status = chat.session.status();
    let shows = |part| chat.status.contains(&part);
    // Its command opens it where it is not shown, and that it costs twice as much is always shown.
    let has_model =
        shows(StatusPart::Model) || chat.menus.model.is_open() || chat.session.is_fast();
    // While there is no conversation the input is in the middle, with more room below it.
    let starts = chat.items.is_empty();
    let menu = |name: &'static str, trigger, of: fn(&mut Menus) -> &mut MenuState, open| {
        Menu::new(name)
            .label(name)
            .trigger(trigger)
            .min_width(theme::MENU)
            .max_width(theme::MENU)
            .boundary(if starts { "" } else { ABOVE })
            .open_state(open, move |state: &mut S| {
                of(&mut (port.get_mut)(state).menus)
            })
    };
    // In the input, near its lower edge. Both this and what holds it give way, so that a long name
    // is cut inside them.
    let picks = |name: &'static str, words: String, of, open| {
        let menu = menu(name, picker(k, name, words).shrink().min_w(0.0), of, open);
        if starts {
            menu.placement(Placement::BottomStart).gutter(S2 + S1)
        } else {
            menu.placement(Placement::TopStart)
                .gutter(chat.menus.input - theme::BUTTON - S2 + S1)
        }
    };
    let orders = |item: MenuItem, order: Order| {
        item.on_select_tx(move |state: &mut S, tx: &mut Tx| {
            (port.ask)(state, Request::Send(Command::Order(order.clone())), tx);
            focus(tx);
        })
    };
    let efforts = |menu: Menu, effort: Effort, before: &str, width: f32| {
        let offered = status.efforts.iter().map(|offered: &Effort| {
            let words = format!("{before}{}", offered.words());
            let on = *offered == effort;
            let item = MenuItem::new(words).radio(on).lead(chosen(k, on, width));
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
            let on = offered.id == model.id;
            let name = offered.name.as_str();
            let mut item = MenuItem::new(name)
                .radio(on)
                .lead(chosen(k, on, theme::WIDE_MENU))
                .wrap(name.chars().count() > LONG_NAME);
            if chat.session.cost().fast.contains(&offered.id) {
                item = item.description(cost::fast());
            }
            if on {
                item = item.key(CHOSEN);
            }
            orders(item, Order::Model(offered.id.as_str().to_owned()))
        };
        // In the order of the makers. A model that is in no maker's group is not offered.
        let (ready, without): (Vec<_>, Vec<_>) = status
            .by_maker()
            .into_iter()
            .partition(|(_, models)| !models.is_empty());
        let with = ready.iter().map(|(maker, _)| *maker);
        let with: Vec<_> = with.filter(|maker| !maker.is_keyless()).collect();
        let mut menu = picks("모델", name, |menus| &mut menus.model, &chat.menus.model)
            .min_width(theme::WIDE_MENU)
            .max_width(theme::WIDE_MENU)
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
        // Before pi has said its models, nobody knows which have one. They are a list of their own,
        // so that the models that can be chosen are seen without scrolling.
        let keys = |title: &str,
                    makers: Vec<&'static Maker>,
                    open: bool,
                    of: fn(&mut Menus) -> &mut bool| {
            let makers = makers.into_iter().map(|maker| {
                let item = quiet_item(k, maker.name);
                MenuEntry::item(item.on_select_tx(move |state: &mut S, tx| {
                    (port.ask)(state, Request::Key(maker), tx);
                }))
            });
            quiet_item(k, title)
                .submenu(makers.collect(), open)
                .on_submenu(move |state: &mut S, open| {
                    *of(&mut (port.get_mut)(state).menus) = open;
                })
        };
        if !status.models.is_empty() && !without.is_empty() {
            let title = format!("API key가 없는 제공사 {}곳", without.len());
            let makers = without.into_iter().map(|(maker, _)| maker).collect();
            let item = keys(&title, makers, chat.menus.makers, |menus| &mut menus.makers);
            menu = menu.separator().item(item);
        }
        if !with.is_empty() {
            menu = menu.item(keys("API key 바꾸기", with, chat.menus.keyed, |menus| {
                &mut menus.keyed
            }));
        }
        let folded = status
            .effort
            .filter(|_| narrow && shows(StatusPart::Effort));
        if let Some(effort) = folded {
            menu = efforts(menu.separator(), effort, "추론 ", theme::WIDE_MENU);
        }
        // Its name is all that can be long.
        let button = menu.build(k, layers);
        button.shrink().min_w(0.0)
    });
    // In a narrow window the menu of the model has it, if that is there.
    let apart = shows(StatusPart::Effort) && !(narrow && has_model && status.model.is_some());
    let effort = status.effort.filter(|_| apart).map(|effort| {
        let words = format!("추론 {}", effort.words());
        let menu = picks(
            "추론 강도",
            words,
            |menus| &mut menus.effort,
            &chat.menus.effort,
        );
        efforts(menu, effort, "", theme::MENU).build(k, layers)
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
        let trigger = inline(k, k.bg.default, format!("토큰, {words}"), words);
        menu("토큰", trigger, |menus| &mut menus.usage, &chat.menus.usage)
            .placement(Placement::TopEnd)
            // Over the input, and the gap between it and the button.
            .gutter(chat.menus.input + S2)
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
        inline(k, k.bg.default, format!("비용, {words}"), words).on_press(
            move |state: &mut S, tx: &mut Tx| {
                (port.ask)(state, Request::Open("cost"), tx);
            },
        )
    });
    Buttons {
        model,
        effort,
        usage,
        cost,
    }
}
