//! What the user chose, as the window does it: the settings, the shortcuts, and what is told
//! while the window is not in front.

use std::rc::Rc;

use piecrust_client::{Action, Check, Notice, Settings, SettingsFile, Theme, Watch, bound, rebind};

use super::panels::Panel;
use crate::pages::settings::{Shortcut, Shown};
use crate::shared::Change;
use crate::shared::kit::{ColorScheme, Notification, Steps, bring_to_front, post};

/// What goes out of the window.
pub(crate) enum Outside<'a> {
    /// A notification about this session.
    Tell(Notice, &'a str),
    /// The window comes to the front, after a click on one.
    Front,
}

/// As the system does it. A test listens instead.
pub(super) fn system(outside: Outside<'_>) {
    match outside {
        // One for each session: what is new takes the place of what it said before. No word of
        // the session is in it, and it has no buttons.
        Outside::Tell(notice, session) => {
            post(&Notification::new(session, "PieCrust").body(notice.words()));
        }
        Outside::Front => bring_to_front(),
    }
}

/// What can have a shortcut besides the panels, with its own.
const COMMANDS: [(&str, &str, &str); 6] = [
    ("new", "새 세션", "cmd+n"),
    ("find", "대화에서 찾기", "cmd+f"),
    ("dictate", "받아쓰기", "cmd+shift+r"),
    ("memory", "기억", "cmd+shift+m"),
    ("settings", "설정", "cmd+,"),
    ("help", "도움말과 단축키", "cmd+/"),
];

struct Named {
    id: &'static str,
    name: &'static str,
    default: String,
}

/// The letter on the key that types this Hangul on the Korean keyboard of two sets. rune for
/// macOS names a key with Cmd by what it types without Cmd.
pub(super) fn latin(hangul: char) -> Option<char> {
    // The last seven are with Shift.
    "ㅁㅠㅊㅇㄷㄹㅎㅗㅑㅓㅏㅣㅡㅜㅐㅔㅂㄱㄴㅅㅕㅍㅈㅌㅛㅋㅃㅉㄸㄲㅆㅒㅖ"
        .chars()
        .zip("abcdefghijklmnopqrstuvwxyzqwertop".chars())
        .find_map(|(typed, letter)| (typed == hangul).then_some(letter))
}

/// A letter with the command key, and Shift with a letter only: the other signs need it on some
/// keyboards and not on others.
pub(super) fn chord(letter: char, shift: bool) -> String {
    let shift = if shift && letter.is_alphabetic() {
        "shift+"
    } else {
        ""
    };
    format!("cmd+{shift}{}", letter.to_lowercase())
}

/// The system and the fields take these: copy, paste, cut, all, undo, quit, close, hide and
/// minimize. Only the last is free with Shift.
fn reserved(chord: &str) -> bool {
    let Some(rest) = chord.strip_prefix("cmd+") else {
        return true;
    };
    if rest == "shift+m" {
        return false;
    }
    let mut letters = rest.strip_prefix("shift+").unwrap_or(rest).chars();
    let (Some(letter), None) = (letters.next(), letters.next()) else {
        return true;
    };
    !letter.is_ascii_graphic() || "cvxazqwhm".contains(letter)
}

/// The caps of a shortcut, as the system writes them.
pub(super) fn caps(chord: &str) -> Vec<String> {
    let rest = chord.strip_prefix("cmd+").unwrap_or(chord);
    let (shift, letter) = match rest.strip_prefix("shift+") {
        Some(letter) => (true, letter),
        None => (false, rest),
    };
    let mac = cfg!(target_os = "macos");
    let mut caps = match (mac, shift) {
        (true, true) => vec!["⇧", "⌘"],
        (true, false) => vec!["⌘"],
        (false, true) => vec!["Ctrl", "Shift"],
        (false, false) => vec!["Ctrl"],
    };
    let letter = letter.to_uppercase();
    caps.push(&letter);
    caps.into_iter().map(str::to_owned).collect()
}

/// A shortcut in one word.
pub(super) fn words(chord: &str) -> String {
    caps(chord).join(if cfg!(target_os = "macos") { "" } else { "+" })
}

pub(super) struct Choices {
    pub(super) settings: Settings,
    /// Of the command that the diagnosis asks for.
    pub(super) steps: Steps,
    file: Option<SettingsFile>,
    actions: Vec<Named>,
    /// The shortcut that each action has now.
    bound: Vec<(&'static str, Option<String>)>,
    pub(super) watch: Watch,
    pub(super) in_front: bool,
    pub(super) outside: Rc<dyn Fn(Outside<'_>)>,
    /// Why what was asked last was not done, and the action whose row says it, if it is about
    /// one. It is set here alone, so that the words never come without their row.
    problem: Option<(Option<&'static str>, String)>,
    pub(super) takes_key: Option<&'static str>,
    /// The settings show the page of the shortcuts.
    pub(super) shortcuts: bool,
    /// What the diagnosis found, once it is there.
    pub(super) checks: Option<Vec<Check>>,
}

impl Choices {
    pub(super) fn new(panels: &'static [Panel], file: Option<SettingsFile>) -> Self {
        let commands = COMMANDS.into_iter().map(|(id, name, default)| Named {
            id,
            name,
            default: default.to_owned(),
        });
        let panels = panels.iter().map(|panel| {
            let (letter, shift) = panel.key;
            let letter = letter.chars().next().unwrap_or_default();
            Named {
                id: panel.id,
                name: panel.name,
                default: chord(letter, shift),
            }
        });
        let mut choices = Self {
            settings: file.as_ref().map(SettingsFile::read).unwrap_or_default(),
            file,
            actions: commands.chain(panels).collect(),
            bound: Vec::new(),
            watch: Watch::default(),
            // A window opens in front, and says so when it leaves.
            in_front: true,
            outside: Rc::new(system),
            problem: None,
            takes_key: None,
            shortcuts: false,
            checks: None,
            steps: Steps::default(),
        };
        choices.bind();
        choices
    }

    fn actions(actions: &[Named]) -> Vec<Action<'_>> {
        let actions = actions.iter().map(|named| Action {
            id: named.id,
            name: named.name,
            default: Some(&named.default),
        });
        actions.collect()
    }

    fn bind(&mut self) {
        let actions = Self::actions(&self.actions);
        let chords = bound(&actions, &self.settings.keys, reserved);
        let bound = self.actions.iter().zip(chords);
        self.bound = bound
            .map(|(named, chord)| (named.id, chord.map(str::to_owned)))
            .collect();
    }

    pub(super) fn shortcut(&self, id: &str) -> Option<&str> {
        let (_, chord) = self.bound.iter().find(|(known, _)| *known == id)?;
        chord.as_deref()
    }

    /// The action that this shortcut is for.
    pub(super) fn action(&self, chord: &str) -> Option<&'static str> {
        let has = |(_, known): &&(&str, Option<String>)| known.as_deref() == Some(chord);
        self.bound.iter().find(has).map(|(id, _)| *id)
    }

    pub(super) fn scheme(&self) -> ColorScheme {
        match self.settings.theme {
            Theme::System => ColorScheme::System,
            Theme::Light => ColorScheme::Light,
            Theme::Dark => ColorScheme::Dark,
        }
    }

    /// `None` follows the system.
    pub(super) fn dark(&self) -> Option<bool> {
        match self.settings.theme {
            Theme::System => None,
            Theme::Light => Some(false),
            Theme::Dark => Some(true),
        }
    }

    pub(super) fn change(&mut self, change: Change) {
        self.problem = None;
        self.takes_key = None;
        match change {
            Change::Capture(takes) => return self.takes_key = takes,
            Change::Shortcuts(shown) => return self.shortcuts = shown,
            _ => {}
        }
        let at = match change {
            Change::Key(id, _) => Some(id),
            _ => None,
        };
        let actions = Self::actions(&self.actions);
        let mut refused = None;
        let apply = |settings: &mut Settings| match change {
            Change::Theme(theme) => settings.theme = theme,
            Change::Notify(notify) => settings.notify = notify,
            Change::Vim(vim) => settings.vim = vim,
            Change::Status(part, true) => {
                settings.status.insert(part);
            }
            Change::Status(part, false) => {
                settings.status.remove(&part);
            }
            Change::Key(id, chord) => {
                let chord = chord.as_deref();
                let done = rebind(&actions, &mut settings.keys, reserved, id, chord);
                refused = done.err();
            }
            Change::Capture(_) | Change::Shortcuts(_) => {}
        };
        let kept = match &self.file {
            Some(file) => file.change(apply),
            None => {
                let mut settings = self.settings.clone();
                apply(&mut settings);
                Ok(settings)
            }
        };
        match kept {
            Ok(settings) => {
                self.settings = settings;
                self.problem = refused.map(|why| (at, why));
            }
            Err(why) => self.problem = Some((at, why)),
        }
        self.bind();
    }

    /// Says why the key that the user pressed is no shortcut. The action waits for another.
    pub(super) fn refuse(&mut self, id: &'static str, why: &str) {
        self.problem = Some((Some(id), why.to_owned()));
    }

    /// Nothing is waited for, nothing is left to say, and the settings begin at their first page.
    pub(super) fn forget(&mut self) {
        self.shortcuts = false;
        (self.problem, self.takes_key) = (None, None);
    }

    /// Tells of it, if the window is not in front and the user wants to hear.
    pub(super) fn tell(&self, notice: Notice, session: Option<&str>) {
        if self.settings.notify
            && !self.in_front
            && let Some(session) = session
        {
            (self.outside)(Outside::Tell(notice, session));
        }
    }

    pub(super) fn shown(&self) -> Shown<'_> {
        let shortcuts = self.actions.iter().map(|named| {
            let chord = self.shortcut(named.id);
            Shortcut {
                id: named.id,
                name: named.name,
                panel: !COMMANDS.iter().any(|(id, ..)| *id == named.id),
                caps: chord.map(caps).unwrap_or_default(),
                chosen: chord != Some(&*named.default),
            }
        });
        Shown {
            settings: &self.settings,
            shortcuts: shortcuts.collect(),
            takes_key: self.takes_key,
            keys: self.shortcuts,
            problem: self.problem.as_ref().map(|(at, why)| (*at, why.as_str())),
        }
    }
}
