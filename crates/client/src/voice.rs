//! Voice input: what was said becomes text for the input box, and nothing else.
//!
//! A UI holds one [`Dictation`]. It asks [`Dictation::poll`] a few times a second while
//! [`Dictation::is_live`], puts what comes back at the cursor, and shows [`Dictation::status`].
//! Nothing is sent. Dropping it ends the recording.
//!
//! The sound stays on this computer and never reaches a session process or a sandbox. On macOS a
//! helper app records and recognises, and only the words come back over a socket in a folder of
//! the user alone. It is opened through LaunchServices, so that the permission for the microphone
//! is asked for and kept for the helper, and not for the terminal and all that runs in it.
//! Elsewhere a recorder and whisper.cpp do it, with a model that the user has named.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use piecrust_core::Text;
use piecrust_protocol::Places;

mod work;

/// How long one recording may be.
const LIMIT: Duration = Duration::from_secs(60);
/// Characters of one dictation that go into the input box.
const MAX_WORDS: usize = 4000;
/// Characters of what was heard so far that the status shows. Hangul takes two columns each, so
/// more would not fit a narrow terminal.
const SHOWN: usize = 24;

/// What turns speech into text.
#[derive(Debug, Clone)]
pub enum Engine {
    /// `PieCrustVoice.app`, built by `scripts/build-voice.sh`. macOS only.
    App(PathBuf),
    /// A recorder that writes raw sound as `parec` does, and `whisper-cli`.
    Whisper {
        recorder: PathBuf,
        whisper: PathBuf,
        model: PathBuf,
    },
}

impl Engine {
    /// The helper beside this program on macOS. Elsewhere what `voice.json` in PieCrust's own
    /// folder names, where no sandbox may write. `Err` says how to set it up.
    pub fn find(home: &Path) -> Result<Self, String> {
        if cfg!(target_os = "macos") {
            let own = std::env::current_exe().and_then(std::fs::canonicalize);
            own.ok().and_then(|own| Self::app(&own)).ok_or_else(|| {
                "음성 입력 프로그램이 없습니다. macOS 26 이상에서 scripts/build-voice.sh로 만듭니다"
                    .to_owned()
            })
        } else if cfg!(unix) {
            Self::whisper(&Places::new(home).kept().join("voice.json"))
        } else {
            Err("이 시스템에는 음성 입력이 없습니다".to_owned())
        }
    }

    /// Beside the program, or where an app keeps its helpers. Never from `PATH` or a workspace.
    fn app(program: &Path) -> Option<Self> {
        let folder = program.parent()?;
        let helpers = folder.parent()?.join("Helpers");
        [folder, helpers.as_path()]
            .into_iter()
            .map(|folder| folder.join("PieCrustVoice.app"))
            .find(|app| app.join("Contents/MacOS/piecrust-voice").is_file())
            .map(Self::App)
    }

    fn whisper(settings: &Path) -> Result<Self, String> {
        let how = || {
            format!(
                "음성 입력: whisper.cpp를 설치하고 {}에 {{\"model\": \"모델 파일의 전체 경로\"}}를 적으세요",
                settings.display()
            )
        };
        let text = work::read_settings(settings).ok_or_else(how)?;
        let value: serde_json::Value = serde_json::from_slice(&text).map_err(|_| how())?;
        let named = |key: &str, otherwise: &str| {
            let path = PathBuf::from(value.get(key).and_then(|v| v.as_str()).unwrap_or(otherwise));
            // A relative path would be looked up in whatever folder the UI is in.
            (path.is_absolute() && path.is_file())
                .then_some(path)
                .ok_or_else(|| format!("음성 입력: {key} 파일이 없습니다. {}", how()))
        };
        Ok(Self::Whisper {
            recorder: named("recorder", "/usr/bin/parec")?,
            whisper: named("whisper", "/usr/local/bin/whisper-cli")?,
            model: named("model", "")?,
        })
    }
}

/// From the thread that works to the UI.
enum Heard {
    Listening,
    #[cfg_attr(
        not(target_os = "macos"),
        expect(dead_code, reason = "only the macOS helper says it")
    )]
    Partial(String),
    Text(String),
    #[cfg_attr(
        not(target_os = "macos"),
        expect(dead_code, reason = "only the macOS helper says it")
    )]
    Installed,
    #[cfg_attr(
        not(target_os = "macos"),
        expect(dead_code, reason = "only the macOS helper says it")
    )]
    NoModel,
    Failed(String),
}

struct Live {
    /// Dropping it ends the work and throws the recording away.
    stop: SyncSender<()>,
    heard: Receiver<Heard>,
    phase: Phase,
}

enum Phase {
    Opening,
    Listening { since: Instant, partial: String },
    Writing,
    Installing,
}

/// Voice input as one UI has it.
pub struct Dictation {
    engine: Result<Engine, String>,
    /// Where the socket or the recording lies for the time of one dictation.
    folder: PathBuf,
    live: Option<Live>,
    /// What went wrong, until the next try.
    note: Option<String>,
    no_model: bool,
    limit: Duration,
}

impl Dictation {
    pub fn new(home: &Path) -> Self {
        Self::of(Engine::find(home), Places::new(home).running())
    }

    /// With this engine, and `folder` for what lies on the disk while it works.
    pub fn with(engine: Engine, folder: &Path) -> Self {
        Self::of(Ok(engine), folder)
    }

    fn of(engine: Result<Engine, String>, folder: &Path) -> Self {
        Self {
            engine,
            folder: folder.to_owned(),
            live: None,
            note: None,
            no_model: false,
            limit: LIMIT,
        }
    }

    /// Starts to listen, or ends and keeps what was said. Before anything was heard, and while
    /// the words are made or a model comes, it does nothing: [`Self::cancel`] ends those.
    pub fn toggle(&mut self) {
        match self.live.as_ref().map(|live| &live.phase) {
            None => self.start(false),
            Some(Phase::Listening { .. }) => self.stop(),
            Some(_) => {}
        }
    }

    /// Ends the recording. The words come with a later [`Self::poll`].
    pub fn stop(&mut self) {
        if let Some(live) = &mut self.live {
            match live.phase {
                Phase::Listening { .. } => {
                    // A thread that has gone has said why.
                    live.stop.try_send(()).ok();
                    live.phase = Phase::Writing;
                }
                // Nothing was heard yet.
                Phase::Opening => self.live = None,
                Phase::Writing | Phase::Installing => {}
            }
        }
    }

    /// Throws the recording away. Also puts away what went wrong.
    pub fn cancel(&mut self) {
        self.live = None;
        self.note = None;
        self.no_model = false;
    }

    /// Lets macOS fetch its speech model. Only on the user's own wish.
    pub fn install(&mut self) {
        if self.live.is_none() {
            self.start(true);
        }
    }

    pub fn is_live(&self) -> bool {
        self.live.is_some()
    }

    /// Speech is being taken in or written down. A message that is sent now would go without it.
    pub fn is_recording(&self) -> bool {
        let phase = self.live.as_ref().map(|live| &live.phase);
        phase.is_some_and(|phase| !matches!(phase, Phase::Installing))
    }

    /// The last try found no model: the UI offers 「받기」, which calls [`Self::install`].
    pub fn offers_install(&self) -> bool {
        self.no_model
    }

    /// The line to show. `None`: nothing to say.
    pub fn status(&self) -> Option<String> {
        let Some(live) = &self.live else {
            return self.note.clone();
        };
        Some(match &live.phase {
            Phase::Opening => "마이크를 켜는 중".to_owned(),
            Phase::Listening { since, partial } => {
                let seconds = since.elapsed().as_secs().min(self.limit.as_secs());
                let limit = self.limit.as_secs();
                let skip = partial.chars().count().saturating_sub(SHOWN);
                let tail: String = partial.chars().skip(skip).collect();
                format!(
                    "● 듣는 중 {}:{:02} / {}:{:02} {tail}",
                    seconds / 60,
                    seconds % 60,
                    limit / 60,
                    limit % 60,
                )
            }
            Phase::Writing => "글로 바꾸는 중".to_owned(),
            Phase::Installing => "한국어 음성 모델을 받는 중".to_owned(),
        })
    }

    /// Takes in what has happened. Returns the words to put at the cursor, once.
    pub fn poll(&mut self) -> Option<String> {
        loop {
            let live = self.live.as_mut()?;
            let heard = match live.heard.try_recv() {
                Ok(heard) => heard,
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => Heard::Failed("음성 입력이 끊겼습니다".into()),
            };
            match heard {
                Heard::Listening => {
                    live.phase = Phase::Listening {
                        since: Instant::now(),
                        partial: String::new(),
                    };
                }
                Heard::Partial(words) => {
                    if let Phase::Listening { partial, .. } = &mut live.phase {
                        *partial = clean(&words);
                    }
                }
                Heard::Text(words) => {
                    self.live = None;
                    let words = clean(&words);
                    if words.is_empty() {
                        self.note = Some("알아들은 말이 없습니다".into());
                        return None;
                    }
                    return Some(words);
                }
                Heard::Installed => {
                    self.live = None;
                    self.note = Some("음성 모델을 받았습니다. 다시 켜세요".into());
                }
                Heard::NoModel => {
                    self.live = None;
                    self.no_model = true;
                    self.note = Some("한국어 음성 모델이 없습니다".into());
                }
                Heard::Failed(why) => {
                    self.live = None;
                    self.note = Some(why);
                }
            }
        }
    }

    fn start(&mut self, install: bool) {
        self.cancel();
        let engine = match &self.engine {
            Ok(engine) => engine.clone(),
            Err(how) => {
                self.note = Some(how.clone());
                return;
            }
        };
        let (stop, stops) = sync_channel(1);
        let (says, heard) = sync_channel(64);
        let (folder, limit) = (self.folder.clone(), self.limit);
        thread::spawn(move || work::work(engine, &folder, install, limit, &stops, &says));
        let phase = if install {
            Phase::Installing
        } else {
            Phase::Opening
        };
        self.live = Some(Live { stop, heard, phase });
    }
}

/// One line that is safe to draw and to type: what a paste would make of it, without the breaks.
fn clean(words: &str) -> String {
    let line: String = words
        .chars()
        .take(MAX_WORDS)
        .map(|c| match c {
            '\n' | '\r' | '\t' | '\u{2028}' | '\u{2029}' => ' ',
            c => c,
        })
        .collect();
    Text::new(line.trim()).as_str().to_owned()
}

#[cfg(test)]
mod tests;
