//! Every slash command, with its key. The help is written from it.

use crossterm::event::KeyEvent;
use piecrust_client::Action;

use crate::app::help;
use crate::pages::{diff, doctor, environment, files, git, guidance, jobs, model, settings, todo};
use crate::shared::menu::{Does, Entry};
use crate::shared::{Place, keys};

/// In the order in which the help shows them. An overlay is one line here and a module in
/// `pages`.
pub(crate) const MENU: &[Entry] = &[
    diff::ENTRY,
    files::ENTRY,
    git::ENTRY,
    jobs::ENTRY,
    todo::ENTRY,
    todo::PLAN,
    guidance::ENTRY,
    environment::ENTRY,
    model::ENTRY,
    model::COMPACT,
    Entry {
        names: ["세션", "sessions"],
        key: Some(keys::SESSIONS),
        about: "다른 세션 고르기",
        does: Does::Go(Place::Sessions),
    },
    Entry {
        names: ["새로", "new"],
        key: None,
        about: "이 폴더에서 새 세션",
        does: Does::Go(Place::New),
    },
    Entry {
        names: ["종료", "end"],
        key: None,
        about: "세션 끝내기",
        does: Does::Go(Place::End),
    },
    Entry {
        names: ["찾기", "find"],
        key: None,
        about: "이 대화에서 찾기. Ctrl+O 다음 /도 됩니다",
        does: Does::Go(Place::Find),
    },
    settings::ENTRY,
    doctor::ENTRY,
    help::ENTRY,
];

/// A slash command that the user may give another key.
pub(super) struct Named {
    pub(super) entry: &'static Entry,
    /// What its own key is called in the settings.
    pub(super) default: Option<String>,
}

impl Named {
    pub(super) fn action(&self) -> Action<'_> {
        Action {
            id: self.entry.names[1],
            name: self.entry.names[0],
            default: self.default.as_deref(),
        }
    }
}

/// All but the help, whose key is a character that is typed.
pub(super) fn actions() -> Vec<Named> {
    let others = MENU.iter().filter(|entry| entry.names != help::ENTRY.names);
    let named = |entry: &'static Entry| Named {
        entry,
        default: entry.key.as_ref().and_then(keys::name_of),
    };
    others.map(named).collect()
}

pub(super) fn by_key(key: &KeyEvent) -> Option<&'static Entry> {
    let is = |entry: &&Entry| keys::of(entry.names[1], entry.key).is_some_and(|own| own.is(key));
    MENU.iter().find(is)
}
