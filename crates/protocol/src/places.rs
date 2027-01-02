//! Where a session's files lie. The UI and the session process must agree on it.

use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Bytes that the path of a socket may have on macOS.
pub const MAX_SOCKET_PATH: usize = 103;

/// The name of a session for as long as it is in the list, over any number of processes. It
/// becomes part of paths, so it is 16 characters of `0-9a-f` and nothing else.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SessionId(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotAnId;

impl fmt::Display for NotAnId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not the id of a session")
    }
}

impl std::error::Error for NotAnId {}

impl SessionId {
    pub fn new(random: u64) -> Self {
        Self(format!("{random:016x}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for SessionId {
    type Error = NotAnId;

    fn try_from(text: String) -> Result<Self, NotAnId> {
        let hex = |byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
        let good = text.len() == 16 && text.bytes().all(hex);
        good.then_some(Self(text)).ok_or(NotAnId)
    }
}

impl FromStr for SessionId {
    type Err = NotAnId;

    fn from_str(text: &str) -> Result<Self, NotAnId> {
        text.to_owned().try_into()
    }
}

impl From<SessionId> for String {
    fn from(id: SessionId) -> Self {
        id.0
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The name of the policy file in [`Places::policy`].
pub const POLICY_FILE: &str = "policy.toml";

/// The name of the file in [`Places::kept`] where the user writes down servers of their own that
/// answer as a model. Every process that names models reads it once, before anything else.
pub const MODELS_FILE: &str = "models.toml";
/// Bytes of it. Nobody writes a longer one by hand.
pub const MAX_MODELS_FILE: u64 = 64 * 1024;

/// PieCrust's own directories. No sandbox may reach into either:
///
/// - `~/Library/Application Support/PieCrust`, on Linux `~/.local/share/piecrust`: what stays.
///   `workspaces/<path>/policy.toml` is the policy of a workspace, with `%2F` for every `/` in its
///   path; `sessions/<id>/` what is kept of a session, with its lock; `window` how the window is
///   laid out; `models.toml` the servers of the user's own that answer as a model.
/// - `~/.piecrust`: what goes with the process: `<id>.sock`, `<id>.token`, and the directories
///   that the sandboxes write in. It is short because the path of a socket must be.
///
/// `~/.piecrust-work` lies beside them, because a sandbox does reach into it: each session that
/// works in a folder of its own has that folder there.
#[derive(Debug, Clone)]
pub struct Places {
    kept: PathBuf,
    running: PathBuf,
    folders: PathBuf,
}

impl Places {
    pub fn new(home: &Path) -> Self {
        Self {
            kept: home.join(if cfg!(target_os = "linux") {
                ".local/share/piecrust"
            } else {
                "Library/Application Support/PieCrust"
            }),
            running: home.join(".piecrust"),
            folders: home.join(".piecrust-work"),
        }
    }

    /// Everything that stays.
    pub fn kept(&self) -> &Path {
        &self.kept
    }

    /// Everything that goes with the process.
    pub fn running(&self) -> &Path {
        &self.running
    }

    /// The folders that sessions have to themselves.
    pub fn folders(&self) -> &Path {
        &self.folders
    }

    /// Where the policy file of a workspace lies. The whole path is one name, so that a workspace
    /// inside another one has nothing to do with the directory of that one. `/a/b` is `%2Fa%2Fb`.
    ///
    /// ponytail: a name has 255 bytes at most. The session does not start in a workspace whose
    /// path is longer, and says so. Shorten it with a cryptographic hash if anybody meets that.
    pub fn policy(&self, workspace: &Path) -> PathBuf {
        let mut name = String::new();
        // A path that is no text is refused when the session starts.
        for character in workspace.to_string_lossy().chars() {
            match character {
                '%' => name.push_str("%25"),
                '/' => name.push_str("%2F"),
                ':' => name.push_str("%3A"),
                '\\' => name.push_str("%5C"),
                _ => name.push(character),
            }
        }
        self.kept.join("workspaces").join(name)
    }

    /// A directory for each session, named by its id.
    pub fn sessions(&self) -> PathBuf {
        self.kept.join("sessions")
    }

    /// What the list shows of a session, the path of its workspace among it. The session process
    /// writes it, and a UI reads that one path.
    pub fn about(&self, id: &SessionId) -> PathBuf {
        self.sessions().join(id.as_str()).join("about.json")
    }

    /// Locked by the session process for as long as it lives. The socket and the token mean
    /// nothing without that: a process that was killed leaves them behind.
    pub fn lock(&self, id: &SessionId) -> PathBuf {
        self.sessions().join(id.as_str()).join("lock")
    }

    /// May be longer than [`MAX_SOCKET_PATH`], and then nothing can listen there.
    pub fn socket(&self, id: &SessionId) -> PathBuf {
        self.running.join(format!("{id}.sock"))
    }

    pub fn token(&self, id: &SessionId) -> PathBuf {
        self.running.join(format!("{id}.token"))
    }
}
