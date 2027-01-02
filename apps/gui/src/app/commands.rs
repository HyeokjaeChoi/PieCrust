//! What the window does when it is written behind a `/`, for the menu above the input. Every
//! panel is in it by itself.

use std::rc::Rc;

use piecrust_client::{Command, Open, slash};
use piecrust_core::status::Order;

use super::choices::{Choices, words};
use super::panels::Panel;
use super::{App, Dialog};
use crate::pages::{aside, chat};
use crate::shared::kit::Tx;
use crate::shared::{Own, Request};

/// Its English name is also what its shortcut is known by, if it can have one.
struct Entry {
    names: [&'static str; 2],
    does: fn(&mut App, &mut Tx),
}

/// What the panels are called together.
const OF_PANELS: &str = "패널";

/// In the order of the menu. What acts on the conversation comes first.
const COMMANDS: &[(&str, &[Entry])] = &[
    (
        "대화",
        &[
            Entry {
                names: ["모델", "model"],
                does: |app, tx| app.chat.choose_model(tx),
            },
            Entry {
                names: ["대화 압축", "compact"],
                does: |app, tx| app.ask(Request::Send(Command::Order(Order::Compact)), tx),
            },
            Entry {
                names: ["검토", "review"],
                does: |app, tx| {
                    app.ask(Request::Send(Command::Submit(slash::REVIEW.to_owned())), tx)
                },
            },
            Entry {
                names: ["지침 초안", "init"],
                does: |app, tx| app.ask(Request::Send(Command::Submit(slash::INIT.to_owned())), tx),
            },
            Entry {
                names: ["계획", "plan"],
                does: |app, tx| {
                    let plans = !app.chat.session().plans();
                    app.ask(Request::Send(Command::Order(Order::Plan(plans))), tx);
                },
            },
            Entry {
                names: ["갈라내기", "fork"],
                does: |app, _| app.ask_to_branch(None),
            },
            Entry {
                names: ["대화에서 찾기", "find"],
                does: |app, tx| app.find(tx),
            },
            Entry {
                names: ["받아쓰기", "dictate"],
                does: |app, tx| {
                    // Behind a page nothing would say that the microphone is on.
                    if !app.is_covered() {
                        app.chat.dictate();
                        chat::focus(tx);
                    }
                },
            },
            Entry {
                names: ["음성대화", "talk"],
                does: |app, tx| {
                    app.chat.converse();
                    chat::focus(tx);
                },
            },
            Entry {
                names: ["대화 내보내기", "export"],
                does: App::export_open,
            },
            Entry {
                names: ["대화 가져오기", "import"],
                does: App::import,
            },
        ],
    ),
    (
        "세션",
        &[
            Entry {
                names: ["새 세션", "new"],
                does: |app, tx| app.ask(Request::New, tx),
            },
            Entry {
                names: ["다른 폴더에서 새 세션", "folder"],
                does: |app, tx| app.pick_folder(Open::New, tx),
            },
            Entry {
                names: ["전용 폴더에서 새 세션", "worktree"],
                does: App::new_apart,
            },
            Entry {
                names: ["세션 끝내기", "end"],
                does: |app, _| {
                    if app.lives() {
                        app.ask_to_end();
                    } else {
                        app.chat.say("끝낼 세션이 없습니다");
                    }
                },
            },
        ],
    ),
    (
        OF_PANELS,
        &[Entry {
            names: ["기억", "memory"],
            does: |app, tx| app.memory(false, tx),
        }],
    ),
    (
        "앱",
        &[
            Entry {
                names: ["설정", "settings"],
                does: |app, _| app.open_settings(),
            },
            Entry {
                names: ["진단", "doctor"],
                does: |app, _| app.diagnose(),
            },
            Entry {
                names: ["도움말과 단축키", "help"],
                does: |app, _| app.dialog = Some(Dialog::Shortcuts),
            },
        ],
    ),
];

fn entries() -> impl Iterator<Item = &'static Entry> {
    COMMANDS.iter().flat_map(|(_, entries)| *entries)
}

pub(super) fn all(panels: &'static [Panel], choices: &Choices) -> Rc<[Own]> {
    let own = |group, names: [&'static str; 2]| Own {
        group,
        names,
        key: choices.shortcut(names[1]).map(words),
    };
    let each = COMMANDS.iter().flat_map(|(group, entries)| {
        let panels = panels.iter().filter(move |_| *group == OF_PANELS);
        let panels = panels.map(|panel| [panel.name, panel.id]);
        let names = panels.chain(entries.iter().map(|entry| entry.names));
        names.map(move |names| own(*group, names))
    });
    each.collect()
}

impl App {
    /// By the English name.
    pub(super) fn run(&mut self, name: &str, tx: &mut Tx) {
        self.chat.sent();
        self.open(name, tx);
        // Whoever writes these goes on writing in their panel.
        match name {
            "goal" => self.write_goal(tx),
            "btw" => aside::write(tx),
            _ => {}
        }
    }

    /// The same with the words behind the name. Only the user's own Enter leads here.
    pub(super) fn run_with(&mut self, name: &str, words: &str, tx: &mut Tx) {
        match name {
            "goal" => self.goal_words(words, tx),
            "btw" => self.ask_aside(words, tx),
            _ => {}
        }
    }

    /// The same, and what is written in the input stays there.
    pub(super) fn open(&mut self, name: &str, tx: &mut Tx) {
        if let Some(panel) = self.layout.of_id(name) {
            if self.layout.shows(panel) {
                (panel.focus)(self, tx);
            } else {
                self.toggle(panel, tx);
            }
        } else {
            self.does(name, tx);
        }
    }

    /// One of the commands that is no panel.
    pub(super) fn does(&mut self, name: &str, tx: &mut Tx) {
        if let Some(entry) = entries().find(|entry| entry.names[1] == name) {
            (entry.does)(self, tx);
        }
    }
}
