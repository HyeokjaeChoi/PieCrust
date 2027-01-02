//! Every slash command, with its key. The help is written from it.

use crossterm::event::KeyEvent;
use piecrust_client::{Action, Command, slash};

use crate::app::help;
use crate::pages::{
    aside, branch, browser, cost, diff, doctor, environment, files, git, goal, guidance, jobs, mcp,
    memory, model, parts, plugins, settings, terminal, todo,
};
use crate::shared::menu::{Does, Entry};
use crate::shared::{Place, keys};

/// What the menu puts into the input, and the path follows.
const ATTACH: &str = "/첨부 ";

/// In the order in which the help shows them. An overlay is one line here and a module in
/// `pages`.
pub(crate) const MENU: &[Entry] = &[
    diff::ENTRY,
    files::ENTRY,
    git::ENTRY,
    jobs::ENTRY,
    terminal::ENTRY,
    terminal::CLOSE,
    todo::ENTRY,
    todo::PLAN,
    goal::ENTRY,
    aside::ENTRY,
    guidance::ENTRY,
    memory::ENTRY,
    parts::ENTRY,
    mcp::ENTRY,
    plugins::ENTRY,
    browser::ENTRY,
    environment::ENTRY,
    model::ENTRY,
    model::COMPACT,
    cost::ENTRY,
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
    branch::ENTRY,
    Entry {
        names: ["새로", "new"],
        key: None,
        about: "이 폴더에서 새 세션",
        does: Does::Go(Place::New),
    },
    Entry {
        names: ["전용 폴더", "worktree"],
        key: None,
        about: "이 저장소의 전용 폴더에서 새 세션",
        does: Does::Go(Place::Apart),
    },
    Entry {
        names: ["합치기 명령", "merge"],
        key: None,
        about: "전용 폴더의 브랜치를 합치는 git 명령 복사",
        does: Does::Go(Place::Merge),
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
    Entry {
        names: ["첨부", "attach"],
        key: None,
        about: "파일, 그림 붙이기: /첨부 경로. -는 모두 빼기",
        does: Does::Write(ATTACH),
    },
    Entry {
        names: ["받아쓰기", "dictate"],
        key: None,
        about: "말한 것을 입력란에. Enter로 끝내고 Esc로 버립니다",
        does: Does::Go(Place::Dictate),
    },
    Entry {
        names: ["음성대화", "talk"],
        key: None,
        about: "눌러 말하면 보내고 답을 읽어 줍니다. 다시 하면 끕니다",
        does: Does::Go(Place::Talk),
    },
    Entry {
        names: ["실행", "run"],
        key: None,
        about: "!명령: 샌드박스 안에서 바로 실행",
        does: Does::Write("!"),
    },
    Entry {
        names: ["되돌리기", "unqueue"],
        key: None,
        about: "대기 중인 메시지를 입력란으로 되돌리기",
        does: Does::Send(|| Command::Unqueue),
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
