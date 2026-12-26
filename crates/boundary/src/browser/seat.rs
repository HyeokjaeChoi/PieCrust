//! Where the browser of a session lives: its process, its directory, and the end of both.

use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, ChildStdout};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use piecrust_sandbox::Browser;

/// Below the directory, what Chrome calls its user data.
const DATA: &str = "data";
/// A page with a bad certificate cannot be passed, also not with a click. The second says the
/// same as a switch does: Chrome drops switches that it does not know without a word, and this
/// one has changed its name before. The third keeps every tab from files, and from addresses that
/// start a program of the user: a click on `mailto:` opened their letters.
/// The fourth keeps Chrome from connecting to hosts that no page asked for: it looked for its
/// search engine beside every tab of the web.
const PREFERENCES: &str = r#"{"ssl":{"error_override_allowed":false},
"webrtc":{"ip_handling_policy":"disable_non_proxied_udp"},
"policy":{"url_blocklist":["*"],"url_allowlist":["http://*","https://*","data:*"]},
"net":{"network_prediction_options":2}}"#;
/// Chrome's other processes may write for a moment after it has ended.
const PATIENCE: Duration = Duration::from_secs(10);

/// Every clone means the same browser.
#[derive(Debug, Clone)]
pub(crate) struct Seat(Arc<Mutex<Taken>>);

#[derive(Debug)]
struct Taken {
    /// Beside the directory of the session, where nothing inside gets to.
    directory: PathBuf,
    chrome: Option<Browser>,
    /// The session is over, and no browser starts any more.
    over: bool,
}

/// The directory of the browser of the session with this directory.
pub(crate) fn beside(session: &Path) -> PathBuf {
    session.with_extension("browser")
}

impl Seat {
    pub(crate) fn new(session: &Path) -> Self {
        Self(Arc::new(Mutex::new(Taken {
            directory: beside(session),
            chrome: None,
            over: false,
        })))
    }

    /// Starts Chrome with a directory of its own that holds nothing yet, once the last one is gone.
    /// Blocks.
    pub(super) fn start(
        &self,
        program: &Path,
        switches: &[String],
    ) -> io::Result<(ChildStdin, ChildStdout)> {
        let mut taken = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        taken.clear()?;
        if taken.over {
            return Err(io::Error::other("the session is over"));
        }
        let data = taken.directory.join(DATA);
        let mut private = DirBuilder::new();
        private.recursive(true).mode(0o700);
        private.create(data.join("Default"))?;
        fs::write(data.join("Default/Preferences"), PREFERENCES)?;
        let mut all = vec![format!("--user-data-dir={}", data.display())];
        all.extend_from_slice(switches);
        let (chrome, to, from) = Browser::start(program, all, &taken.directory)?;
        taken.chrome = Some(chrome);
        Ok((to, from))
    }

    /// Ends the browser and takes its directory away. The pipes to it have to be closed, or it is
    /// killed after a while. Blocks.
    pub(super) fn clear(&self) -> io::Result<()> {
        let mut taken = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        taken.clear()
    }

    /// The same, for good. The next start of a session sees to what stays.
    pub(crate) fn end(&self) {
        let mut taken = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        taken.over = true;
        drop(taken.clear());
    }
}

impl Taken {
    fn clear(&mut self) -> io::Result<()> {
        if let Some(chrome) = self.chrome.take() {
            chrome.end()?;
        }
        if self.directory.symlink_metadata().is_err() {
            return Ok(());
        }
        piecrust_sandbox::remove(&self.directory, PATIENCE)
    }
}
