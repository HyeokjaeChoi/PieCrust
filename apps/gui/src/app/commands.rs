//! What the window does when it is written behind a `/`, for the menu above the input. Every
//! panel is in it by itself.

use std::rc::Rc;

use piecrust_client::{Command, slash};
use piecrust_core::status::Order;

use super::panels::{MEMORY_KEY, Panel};
use super::ui::{DICTATE, FIND, HELP, NEW, keys};
use super::{App, Dialog};
use crate::shared::kit::Tx;
use crate::shared::{Own, Request};

struct Entry {
    names: [&'static str; 2],
    /// It does the same, with the command key.
    key: Option<(&'static str, bool)>,
    does: fn(&mut App, &mut Tx),
}

const COMMANDS: &[Entry] = &[
    Entry {
        names: ["모델", "model"],
        key: None,
        does: |app, _| app.chat.choose_model(),
    },
    Entry {
        names: ["대화 압축", "compact"],
        key: None,
        does: |app, tx| app.ask(Request::Send(Command::Order(Order::Compact)), tx),
    },
    Entry {
        names: ["검토", "review"],
        key: None,
        does: |app, tx| app.ask(Request::Send(Command::Submit(slash::REVIEW.to_owned())), tx),
    },
    Entry {
        names: ["지침 초안", "init"],
        key: None,
        does: |app, tx| app.ask(Request::Send(Command::Submit(slash::INIT.to_owned())), tx),
    },
    Entry {
        names: ["계획", "plan"],
        key: None,
        does: |app, tx| {
            let plans = !app.chat.session().plans();
            app.ask(Request::Send(Command::Order(Order::Plan(plans))), tx);
        },
    },
    Entry {
        names: ["기억", "memory"],
        key: Some(MEMORY_KEY),
        does: |app, tx| app.memory(false, tx),
    },
    Entry {
        names: ["새 세션", "new"],
        key: Some(NEW),
        does: |app, tx| app.ask(Request::New, tx),
    },
    Entry {
        names: ["다른 폴더에서 새 세션", "folder"],
        key: None,
        does: |app, tx| app.pick_folder(tx),
    },
    Entry {
        names: ["대화 내보내기", "export"],
        key: None,
        does: App::export_open,
    },
    Entry {
        names: ["대화 가져오기", "import"],
        key: None,
        does: App::import,
    },
    Entry {
        names: ["세션 끝내기", "end"],
        key: None,
        does: |app, _| {
            if app.lives() {
                app.ask_to_end();
            } else {
                app.chat.say("끝낼 세션이 없습니다");
            }
        },
    },
    Entry {
        names: ["대화에서 찾기", "find"],
        key: Some(FIND),
        does: |app, tx| app.find(tx),
    },
    Entry {
        names: ["받아쓰기", "dictate"],
        key: Some(DICTATE),
        does: |app, _| app.chat.dictate(),
    },
    Entry {
        names: ["도움말과 단축키", "help"],
        key: Some(HELP),
        does: |app, _| app.dialog = Some(Dialog::Shortcuts),
    },
];

pub(super) fn all(panels: &'static [Panel]) -> Rc<[Own]> {
    let panels = panels.iter().map(|panel| Own {
        names: [panel.name, panel.id],
        key: Some(keys(panel.key)),
    });
    let others = COMMANDS.iter().map(|entry| Own {
        names: entry.names,
        key: entry.key.map(keys),
    });
    panels.chain(others).collect()
}

impl App {
    /// By the English name.
    pub(super) fn run(&mut self, name: &str, tx: &mut Tx) {
        self.chat.sent();
        if let Some(entry) = COMMANDS.iter().find(|entry| entry.names[1] == name) {
            (entry.does)(self, tx);
        } else if let Some(panel) = self.layout.of_id(name) {
            if self.layout.shows(panel) {
                (panel.focus)(tx);
            } else {
                self.toggle(panel, tx);
            }
        }
    }
}
