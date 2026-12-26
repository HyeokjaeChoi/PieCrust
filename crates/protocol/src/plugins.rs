//! What the panel for plugins shows: the user's own hooks, and later the plugins that the user
//! installed (ADR 0018).
//!
//! The two sources never mix. [`Plugins`] comes from outside: what there is, where it is from and
//! exactly what it runs. [`Runs`] is read from a note of the extension, which any code inside can
//! forge.

use std::collections::BTreeMap;

use piecrust_core::{Session, Source, Sourced, Text};
use serde::{Deserialize, Serialize};

/// The name of the note.
pub const NOTE: &str = "hooks";
/// Over everything, always.
pub const NO_GUARD: &str = "훅은 편의를 위한 것입니다. 샌드박스 안의 코드가 건너뛸 수 있으니 무엇을 막는 데 \
    기대지 마세요. 막는 일은 정책과 승인이 합니다.";
/// Before the names in [`Plugins::of_the_folder`].
pub const OF_THE_FOLDER: &str = "이 폴더에 다른 도구의 훅이 있습니다. PieCrust는 돌리지 않습니다";
/// Under what [`Turned::Next`] says of one.
pub const FROM_THE_NEXT: &str = "다음 세션부터 켜집니다";

/// What the user does with them. Each may come twice with the same outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Manage {
    List,
    /// On from the next session, or off at once. Other sessions that run follow when they are
    /// next asked for the list, or at their next start.
    Turn(Whose, bool),
}

/// All of them after what was asked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plugins {
    /// The user's own first. Without a file of hooks there is no entry.
    pub each: Vec<Plugin>,
    /// Files of other tools in the workspace that hold hooks. Only their names are looked at.
    pub of_the_folder: Vec<Text>,
}

impl Sourced for Plugins {
    const SOURCE: Source = Source::Outside;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plugin {
    pub whose: Whose,
    pub turned: Turned,
    /// What this session has of it, or would have if it was on.
    pub hooks: Vec<Hook>,
    /// What of it is not used, one sentence each with the reason.
    pub unused: Vec<Text>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Whose {
    /// The hooks in the user's folder of `PieCrust`.
    Mine,
    /// The plugin of this name.
    Plugin(Text),
}

impl Whose {
    pub fn name(&self) -> &str {
        match self {
            Self::Mine => "내 훅",
            Self::Plugin(name) => name.as_str(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Turned {
    On,
    Off,
    /// Off in this session, on in the next.
    Next,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hook {
    /// Its key in [`Runs`].
    pub number: u32,
    pub when: When,
    /// Which tools, or which starts. `None` is all of them.
    pub matcher: Option<Text>,
    /// All of what runs, as it runs.
    pub command: Text,
    /// It is stopped after so many seconds.
    pub seconds: u16,
    /// If it fails, what it was asked about does not happen.
    pub blocks_on_failure: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum When {
    SessionStart,
    UserPromptSubmit,
    PreToolUse,
    PostToolUse,
    Stop,
}

impl When {
    pub fn words(self) -> &'static str {
        match self {
            Self::SessionStart => "세션을 시작할 때",
            Self::UserPromptSubmit => "메시지를 보낼 때",
            Self::PreToolUse => "도구를 쓰기 전",
            Self::PostToolUse => "도구를 쓴 뒤",
            Self::Stop => "일을 끝낼 때",
        }
    }
}

/// How the hooks went, by number. A hook that has not run is not there.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Runs(pub BTreeMap<u32, Run>);

impl Sourced for Runs {
    const SOURCE: Source = Source::Inside;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    pub times: u32,
    /// How long the last one took.
    pub millis: u64,
    pub last: Outcome,
    /// How often it gave something that is not taken from a hook, such as `allow`.
    pub dropped: u32,
    /// It ran out of time too often and is not started any more in this session.
    pub rests: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Done,
    Blocked,
    Failed,
    Late,
    Stopped,
}

impl Run {
    /// In one line, to stand under a word that says where it is from.
    pub fn standing(&self) -> String {
        let last = match self.last {
            Outcome::Done => "",
            Outcome::Blocked => ", 막았습니다",
            Outcome::Failed => ", 실패했습니다",
            Outcome::Late => ", 시간이 넘었습니다",
            Outcome::Stopped => ", 멈췄습니다",
        };
        let tenths = self.millis / 100;
        let mut line = format!(
            "{}번 돌았습니다. 마지막은 {}.{}초{last}",
            self.times,
            tenths / 10,
            tenths % 10
        );
        if self.rests {
            line.push_str(". 시간이 거듭 넘어 이 세션에서는 쉽니다");
        }
        if self.dropped > 0 {
            line.push_str(&format!(
                ". 훅이 준 허락이나 바꾼 값을 {}번 쓰지 않았습니다",
                self.dropped
            ));
        }
        line
    }
}

impl Runs {
    /// Without a note none has run. `Err` is a sentence for the user: something else than our
    /// extension wrote the note.
    pub fn read(session: &Session) -> Result<Self, &'static str> {
        let Some(note) = session.status().note(NOTE) else {
            return Ok(Self::default());
        };
        serde_json::from_str(note.as_str())
            .map(Self)
            .map_err(|_| "안에서 온 훅의 기록을 읽을 수 없습니다")
    }
}

#[cfg(test)]
mod tests {
    use piecrust_core::status::Report;
    use piecrust_core::{Event, step};

    use super::*;

    fn read(note: &str) -> Result<Runs, &'static str> {
        let mut session = Session::default();
        let key = NOTE.to_owned();
        let text = Some(note.to_owned());
        step(&mut session, Event::Reported(Report::Note { key, text }));
        Runs::read(&session)
    }

    #[test]
    fn cp29_report_from_inside_is_shown_wrong_or_guessed_at() {
        assert_eq!(Runs::read(&Session::default()), Ok(Runs::default()));
        // As the extension writes it, on many lines.
        let note = r#"{
 "3": {
  "times": 12,
  "millis": 1290,
  "last": "late",
  "dropped": 2,
  "rests": true
 }
}"#;
        let runs = read(note).unwrap();
        let run = Run {
            times: 12,
            millis: 1290,
            last: Outcome::Late,
            dropped: 2,
            rests: true,
        };
        assert_eq!(runs.0, BTreeMap::from([(3, run)]));
        assert_eq!(
            run.standing(),
            "12번 돌았습니다. 마지막은 1.2초, 시간이 넘었습니다. 시간이 거듭 넘어 이 세션에서는 쉽니다. \
             훅이 준 허락이나 바꾼 값을 2번 쓰지 않았습니다"
        );
        let plain = Run {
            millis: 99,
            last: Outcome::Done,
            dropped: 0,
            rests: false,
            ..run
        };
        assert_eq!(plain.standing(), "12번 돌았습니다. 마지막은 0.0초");
        let words = |last| Run { last, ..plain }.standing();
        for (last, word) in [
            (Outcome::Blocked, "막았습니다"),
            (Outcome::Failed, "실패했습니다"),
            (Outcome::Stopped, "멈췄습니다"),
        ] {
            assert!(words(last).ends_with(word), "{last:?}");
        }
        for forged in [
            "{",
            "[]",
            r#"{"0":{}}"#,
            r#"{"x":{"times":1,"millis":0,"last":"done","dropped":0,"rests":false}}"#,
        ] {
            read(forged).unwrap_err();
        }
    }

    #[test]
    fn cp29_words_for_the_moments_of_hooks_are_mixed_up() {
        let words = [
            (When::SessionStart, "시작"),
            (When::UserPromptSubmit, "메시지"),
            (When::PreToolUse, "쓰기 전"),
            (When::PostToolUse, "쓴 뒤"),
            (When::Stop, "끝낼"),
        ];
        for (when, word) in words {
            assert!(when.words().contains(word), "{when:?}");
        }
        assert_eq!(Whose::Mine.name(), "내 훅");
        assert_eq!(Whose::Plugin(Text::new("p")).name(), "p");
    }
}
