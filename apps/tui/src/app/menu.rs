//! Every slash command, with its key. The help is written from it.

use crossterm::event::KeyEvent;

use crate::app::help;
use crate::pages::{diff, environment, files, git, model};
use crate::shared::menu::{Does, Entry};
use crate::shared::{Place, keys};

/// In the order in which the help shows them. An overlay is one line here and a module in
/// `pages`.
pub(crate) const MENU: &[Entry] = &[
    diff::ENTRY,
    files::ENTRY,
    git::ENTRY,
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
        names: ["내보내기", "export"],
        key: None,
        about: "이 대화를 Markdown 파일로 저장",
        does: Does::Go(Place::Export),
    },
    Entry {
        names: ["가져오기", "import"],
        key: None,
        about: "다른 도구의 대화 파일로 세션 만들기",
        does: Does::Go(Place::Import),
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
    help::ENTRY,
];

pub(super) fn by_key(key: &KeyEvent) -> Option<&'static Entry> {
    let is = |entry: &&Entry| entry.key.as_ref().is_some_and(|own| own.is(key));
    MENU.iter().find(is)
}
