//! What the user chose for both UIs: one file in PieCrust's folder, which no sandbox reaches. It
//! says how things look, how they are called and how the input is typed into. Nothing in it can switch off the sandbox or an
//! approval. What only one build knows stays in the file.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::PathBuf;

use piecrust_core::Session;
use piecrust_core::cost::dollars;
use piecrust_protocol::Places;
use serde_json::{Map, Value};

use crate::Config;

/// More than this is nothing that a UI wrote.
const MOST: u64 = 64 << 10;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Theme {
    /// As the system, or the terminal, has it.
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    fn id(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Self::System => "시스템",
            Self::Light => "라이트",
            Self::Dark => "다크",
        }
    }
}

/// What the status line can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum StatusPart {
    Model,
    Effort,
    Context,
    Cost,
}

impl StatusPart {
    pub const ALL: [Self; 4] = [Self::Model, Self::Effort, Self::Context, Self::Cost];

    fn id(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Effort => "effort",
            Self::Context => "context",
            Self::Cost => "cost",
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Self::Model => "모델",
            Self::Effort => "추론 강도",
            Self::Context => "컨텍스트",
            Self::Cost => "비용",
        }
    }

    /// What it shows of the session, once that is known. The harness says all but the cost.
    pub fn of(self, session: &Session) -> Option<String> {
        let status = session.status();
        match self {
            Self::Model => Some(status.model.as_ref()?.name.as_str().to_owned()),
            Self::Effort => Some(format!("추론 {}", status.effort?.words())),
            Self::Context => {
                let percent = status.usage.as_ref()?.context.as_ref()?.percent()?;
                Some(format!("컨텍스트 {percent}%"))
            }
            // An estimate.
            Self::Cost => {
                let cost = Some(session.cost()).filter(|cost| !cost.damaged)?;
                Some(format!("약 {}", dollars(cost.spent)))
            }
        }
    }
}

/// What one UI works with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub theme: Theme,
    /// Whether to tell the user of what waits while the UI is not in front.
    pub notify: bool,
    /// Whether the input takes the keys of vim.
    pub vim: bool,
    pub status: BTreeSet<StatusPart>,
    /// The keys that the user changed in this UI, action to chord. [`rebind`](crate::rebind) and
    /// [`bound`](crate::bound) say what of it counts.
    pub keys: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            notify: true,
            vim: false,
            status: [StatusPart::Model, StatusPart::Effort, StatusPart::Context].into(),
            keys: BTreeMap::new(),
        }
    }
}

impl Settings {
    /// What is not understood is as if it were not there.
    fn of(file: &Map<String, Value>, ui: &str) -> Self {
        let mut settings = Self::default();
        let theme = file.get("theme").and_then(Value::as_str);
        if let Some(theme) = Theme::ALL.into_iter().find(|t| Some(t.id()) == theme) {
            settings.theme = theme;
        }
        if let Some(notify) = file.get("notify").and_then(Value::as_bool) {
            settings.notify = notify;
        }
        if let Some(vim) = file.get("vim").and_then(Value::as_bool) {
            settings.vim = vim;
        }
        if let Some(shown) = file.get("status").and_then(Value::as_array) {
            let shows = |part: &StatusPart| shown.iter().any(|id| id.as_str() == Some(part.id()));
            settings.status = StatusPart::ALL.into_iter().filter(shows).collect();
        }
        let keys = file.get("keys").and_then(|keys| keys.get(ui)?.as_object());
        for (action, chord) in keys.into_iter().flatten() {
            if let Some(chord) = chord.as_str() {
                settings.keys.insert(action.clone(), chord.to_owned());
            }
        }
        settings
    }
}

/// The file, as one of the UIs sees it.
#[derive(Debug, Clone)]
pub struct SettingsFile {
    path: PathBuf,
    /// Each has keys of its own.
    ui: &'static str,
}

impl SettingsFile {
    pub fn new(config: &Config, ui: &'static str) -> Self {
        let path = Places::new(&config.home).kept().join("settings.json");
        Self { path, ui }
    }

    /// An empty one if there is no file.
    fn whole(&self) -> io::Result<Map<String, Value>> {
        let mut text = Vec::new();
        match File::open(&self.path) {
            Ok(file) => file.take(MOST + 1).read_to_end(&mut text)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
            Err(error) => return Err(error),
        };
        if text.len() as u64 > MOST {
            return Err(io::Error::other("too long"));
        }
        Ok(serde_json::from_slice(&text)?)
    }

    /// What cannot be read is as if it were not there.
    pub fn read(&self) -> Settings {
        Settings::of(&self.whole().unwrap_or_default(), self.ui)
    }

    /// Reads the file anew, so that what the other UI wrote stays, and writes what `change` did.
    /// Returns what holds now. A file that cannot be read is left alone: the user may have written
    /// it, and may want it back. The error is a sentence for the user.
    pub fn change(&self, change: impl FnOnce(&mut Settings)) -> Result<Settings, String> {
        let mut file = self.whole().map_err(|_| {
            format!(
                "설정 파일을 읽을 수 없어 바꾸지 않았습니다. 파일을 고치거나 지우세요: {}",
                self.path.display()
            )
        })?;
        let before = Settings::of(&file, self.ui);
        let mut after = before.clone();
        change(&mut after);
        if after.theme != before.theme {
            file.insert("theme".into(), after.theme.id().into());
        }
        if after.notify != before.notify {
            file.insert("notify".into(), after.notify.into());
        }
        if after.vim != before.vim {
            file.insert("vim".into(), after.vim.into());
        }
        if after.status != before.status {
            let shown: Vec<&str> = after.status.iter().map(|part| part.id()).collect();
            file.insert("status".into(), shown.into());
        }
        if after.keys != before.keys {
            let keys = file.entry("keys").or_insert_with(|| Map::new().into());
            if !keys.is_object() {
                *keys = Map::new().into();
            }
            let chosen = after.keys.iter();
            let chosen = chosen.map(|(action, chord)| (action.clone(), chord.clone().into()));
            if let Some(keys) = keys.as_object_mut() {
                keys.insert(self.ui.into(), Value::Object(chosen.collect()));
            }
        }
        let written = self.write(&Value::Object(file));
        written.map_err(|error| format!("설정을 저장하지 못했습니다: {error}"))?;
        Ok(after)
    }

    /// Whole or not at all, because the other UI may read it meanwhile.
    fn write(&self, file: &Value) -> io::Result<()> {
        let mut folder = fs::DirBuilder::new();
        folder.recursive(true);
        // As the session process makes it, which takes no other.
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
        folder.create(self.path.parent().unwrap_or(&self.path))?;
        let next = self.path.with_extension("json.new");
        fs::write(&next, serde_json::to_vec_pretty(file)?)?;
        fs::rename(next, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use std::hash::{BuildHasher, RandomState};

    use super::*;

    #[test]
    fn cp12_setting_is_lost_or_a_broken_file_is_written_over() {
        let name = format!(
            "piecrust-settings-{:016x}",
            RandomState::new().hash_one(0_u8)
        );
        let home = std::env::temp_dir().join(name);
        let config = Config {
            program: PathBuf::new(),
            home: home.clone(),
        };
        let (tui, gui) = (
            SettingsFile::new(&config, "tui"),
            SettingsFile::new(&config, "gui"),
        );
        assert_eq!(tui.read(), Settings::default());
        tui.change(|s| s.theme = Theme::Dark).unwrap();
        tui.change(|s| drop(s.keys.insert("diff".into(), "alt+t".into())))
            .unwrap();
        // The other UI sees what is shared, and its own keys only.
        let seen = gui.read();
        assert_eq!((seen.theme, seen.keys.len()), (Theme::Dark, 0));
        // What a later build wrote, and a value that this one does not know, stay.
        let path = Places::new(&home).kept().join("settings.json");
        let mut text = fs::read_to_string(&path).unwrap();
        text = text.replace("\"dark\"", "\"solarized\", \"sandbox\": false");
        fs::write(&path, &text).unwrap();
        gui.change(|s| s.notify = false).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("solarized") && text.contains("sandbox") && text.contains("alt+t"));
        assert_eq!(tui.read().theme, Theme::System);
        assert!(!tui.read().notify);
        // Vim is off until the user turns it on, and then for both UIs.
        assert!(!gui.read().vim);
        gui.change(|s| s.vim = true).unwrap();
        assert!(tui.read().vim);
        fs::write(&path, "{ \"theme\": ").unwrap();
        assert!(tui.change(|s| s.notify = true).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{ \"theme\": ");
        assert_eq!(gui.read(), Settings::default());
        fs::remove_dir_all(home).unwrap();
    }
}
