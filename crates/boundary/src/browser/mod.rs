//! The browser of a session: the user's own Chrome without a window, with a directory that is
//! thrown away, in which the agent opens pages of the project and looks at them.
//!
//! The agent asks by way of the proxy (`POST /browser`). Its pages get as far as code in the
//! sandbox does, by a listener of their own, and never to the real loopback. So nobody has to be
//! asked before one is opened, except about a host that nobody has decided about, and that is the
//! same question as for the sandbox.
//!
//! # What still gets through
//!
//! - What a page says to the model. It is wrapped and called data, and no more can be done.
//! - A hole in Chrome: it runs outside of our sandbox, in its own.
//! - A version of Chrome that asks the system for names in spite of the switch: the check at the
//!   start does not see that.

mod cdp;
mod chrome;
mod page;
mod seat;
#[cfg(test)]
mod tests;

use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use piecrust_policy::Policy;
use piecrust_policy::browser::{Place, Request, address, wrap};
use piecrust_policy::host_command::Reach;
use piecrust_policy::tunnel::Denial;
use piecrust_proxy::PageRequest;
use tokio::sync::mpsc;
use tokio::task::{JoinSet, spawn_blocking};

use self::chrome::{Chrome, Problem, decide, denied, said, switches};
pub(crate) use self::seat::{Seat, beside};
use crate::Servers;
use crate::host_command::Commands;

/// Below `/Applications` and `~/Applications`.
#[cfg(target_os = "macos")]
const PROGRAMS: [&str; 4] = [
    "Google Chrome.app/Contents/MacOS/Google Chrome",
    "Chromium.app/Contents/MacOS/Chromium",
    "Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
    "Brave Browser.app/Contents/MacOS/Brave Browser",
];
/// Below `/usr/bin`.
#[cfg(target_os = "linux")]
const PROGRAMS: [&str; 6] = [
    "google-chrome-stable",
    "google-chrome",
    "chromium",
    "chromium-browser",
    "microsoft-edge-stable",
    "brave-browser",
];

/// What the browser is made of. It starts when it is first needed.
#[derive(Debug)]
pub(crate) struct Launcher {
    pub(crate) seat: Seat,
    pub(crate) servers: Servers,
    pub(crate) policy: Arc<Mutex<Policy>>,
    pub(crate) reach: Reach,
    pub(crate) home: PathBuf,
}

/// Dropping it lets Chrome go. [`Seat::end`] waits until it is gone.
#[derive(Debug)]
#[must_use]
pub(crate) struct Browser {
    _task: JoinSet<()>,
}

impl Browser {
    /// Must be called inside the runtime of the proxy.
    pub(crate) fn new(launcher: Launcher, requests: mpsc::Receiver<PageRequest>) -> Self {
        let mut task = JoinSet::new();
        task.spawn(run(launcher, requests));
        Self { _task: task }
    }
}

/// Does one request after the other. There is one tab, and what the agent sees of it has to be
/// what its last request made of it.
async fn run(launcher: Launcher, mut requests: mpsc::Receiver<PageRequest>) {
    let mut chrome = None;
    loop {
        let request = tokio::select! {
            request = requests.recv() => match request {
                Some(request) => request,
                None => return,
            },
            // A page goes on without anybody who asks: it opens dialogs and goes elsewhere.
            () = listen(&mut chrome) => {
                chrome = None;
                continue;
            }
        };
        // Whoever stops the work waits no longer. The page stays as it is by then.
        let done = tokio::select! {
            () = request.gone() => continue,
            done = launcher.answer(&mut chrome, request.request()) => done,
        };
        match done {
            Ok((text, picture)) => request.tell(false, &text, picture.as_deref()),
            Err(Problem::Said(why)) => request.tell(true, &format!("Not done: {why}."), None),
            Err(Problem::Gone) => {
                let gone = "The browser or its page did not answer any more. It is closed now, \
                            and browser_open starts a new one.";
                request.tell(true, gone, None);
            }
        }
    }
}

/// Returns when Chrome is gone.
async fn listen(chrome: &mut Option<Chrome>) {
    match chrome {
        Some(chrome) => drop(chrome.meanwhile(std::future::pending::<()>()).await),
        None => std::future::pending().await,
    }
}

impl Launcher {
    /// What the page shows, for the model, and a picture in base64. Lets go of a Chrome that is
    /// of no more use.
    async fn answer(
        &self,
        chrome: &mut Option<Chrome>,
        request: &Request,
    ) -> Result<(String, Option<String>), Problem> {
        let done = self.show(chrome, request).await;
        if done == Err(Problem::Gone) {
            *chrome = None;
        }
        done
    }

    async fn show(
        &self,
        chrome: &mut Option<Chrome>,
        request: &Request,
    ) -> Result<(String, Option<String>), Problem> {
        let picture = match request {
            Request::Open(address) => {
                self.open(chrome, address).await?;
                false
            }
            Request::Look { picture } => *picture,
        };
        let Some(chrome) = chrome else {
            return Err(said("no page is open yet. Open one with browser_open"));
        };
        if matches!(request, Request::Look { .. }) {
            chrome.arrive().await?;
        }
        let (page, picture) = chrome.look(picture).await?;
        // Made up after the page has said all this, so that it cannot say it.
        let mark = format!("{:016x}", RandomState::new().hash_one(0_u8));
        Ok((wrap(&mark, page.trim_end()), picture))
    }

    async fn open(&self, chrome: &mut Option<Chrome>, wanted: &str) -> Result<(), Problem> {
        let to = address(wanted).map_err(|refusal| said(refusal.to_string()))?;
        if let Place::Inside(port) = to.place()
            && !self.servers.runs(*port).await
        {
            let running = self.servers.running();
            let running: Vec<String> = running.iter().map(ToString::to_string).collect();
            let others = match running.as_slice() {
                [] => "No server runs in the sandbox".to_owned(),
                ports => format!("Servers run on {}", ports.join(", ")),
            };
            return Err(said(format!(
                "no server runs on port {port} of the sandbox. {others}"
            )));
        }
        let chrome = match chrome {
            Some(chrome) => chrome,
            None => chrome.insert(self.start().await?),
        };
        if let Place::Outside(host) = to.place() {
            let name = host.to_string();
            if let Err(Denial::NotListed(host)) = decide(&self.policy, &name) {
                let pages = chrome.pages();
                let answered = chrome.meanwhile(pages.ask(host)).await?;
                answered.map_err(said)?;
            }
            decide(&self.policy, &name).map_err(|denial| said(denied(&denial)))?;
        }
        chrome.open(&to).await
    }

    async fn start(&self) -> Result<Chrome, Problem> {
        // Also what is left of one whose start was cut off.
        let (seat, reach, home) = (self.seat.clone(), self.reach.clone(), self.home.clone());
        let looked = spawn_blocking(move || {
            let cleared = seat.clear();
            cleared.map(|()| program(&reach, &folders(&home)))
        });
        let found = match looked.await {
            Ok(Ok(found)) => found,
            Ok(Err(error)) => {
                return Err(said(format!("the last browser is still there: {error}")));
            }
            Err(_) => return Err(Problem::Gone),
        };
        let none = "there is no Chrome, Chromium, Edge or Brave on this computer. Tell the user \
                    that the browser needs one";
        let program = found.ok_or_else(|| said(none))?;
        let pages = self.servers.pages();
        let pages = Arc::new(pages.map_err(|error| said(error.to_string()))?);
        let switches = switches(&pages.address());
        let policy = Arc::clone(&self.policy);
        Chrome::start(&self.seat, &program, switches, pages, policy).await
    }
}

/// Where programs of the system and of the user are.
fn folders(home: &Path) -> Vec<PathBuf> {
    match cfg!(target_os = "macos") {
        true => vec!["/Applications".into(), home.join("Applications")],
        false => vec!["/usr/bin".into()],
    }
}

/// The first browser that is there. One that code in the sandbox can change is none.
fn program(reach: &Reach, folders: &[PathBuf]) -> Option<PathBuf> {
    let mut all = PROGRAMS
        .iter()
        .flat_map(|name| folders.iter().map(move |folder| folder.join(name)));
    all.find(|program| {
        let name = program.to_str();
        name.is_some_and(|name| Commands::out_of_reach(reach, name))
    })
}
