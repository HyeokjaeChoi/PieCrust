//! Every slash command, with its key. The help is written from it.

use crossterm::event::KeyEvent;
use piecrust_client::{Command, slash};

use crate::app::help;
use crate::pages::{diff, environment, files, git, guidance, jobs, model, todo};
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
        names: ["검토", "review"],
        key: None,
        about: "이 세션에서 바뀐 것을 에이전트가 검토",
        does: Does::Send(|| Command::Submit(slash::REVIEW.to_owned())),
    },
    Entry {
        names: ["지침 초안", "init"],
        key: None,
        about: "에이전트가 AGENTS.md를 써서 바뀐 파일로 내놓기",
        does: Does::Send(|| Command::Submit(slash::INIT.to_owned())),
    },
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
    help::ENTRY,
];

pub(super) fn by_key(key: &KeyEvent) -> Option<&'static Entry> {
    let is = |entry: &&Entry| entry.key.as_ref().is_some_and(|own| own.is(key));
    MENU.iter().find(is)
}
