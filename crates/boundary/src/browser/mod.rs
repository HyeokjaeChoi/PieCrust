//! The browser of a session: the user's own Chrome without a window, with a directory that is
//! thrown away, in which the agent opens pages of the project and looks at them.
//!
//! The agent asks by way of the proxy (`POST /browser`). Its pages get as far as code in the
//! sandbox does, by a listener of their own, and never to the real loopback. So nobody has to be
//! asked before one is opened, except about a host that nobody has decided about, and that is the
//! same question as for the sandbox.
//!
//! The user has tabs of their own in the same Chrome, and sees and uses all of them by way of a
//! UI ([`Panel`]). The agent is told nothing of those tabs. Those of the project share one set of
//! cookies with the tab of the agent. Those of the web have one of their own and reach every host
//! outside, but nothing in the sandbox.
//!
//! A tab of the project also shows files of the workspace, each because the user opens it or a page
//! of the workspace uses it. The listener reads them as the files panel does.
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
mod panel;
mod seat;
mod tab;
#[cfg(test)]
mod tests;

use std::fmt;
use std::hash::{BuildHasher, RandomState};
use std::mem;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use piecrust_core::Text;
use piecrust_policy::Policy;
use piecrust_policy::browser::{Place, Request, address, address_of, file_at, wrap};
use piecrust_policy::host_command::Reach;
use piecrust_policy::tunnel::Denial;
use piecrust_protocol::ToUi;
use piecrust_protocol::browser::{
    Browser as Seen, Copied, Engine, Input, MAX_TABS, MAX_TYPED, Mouse, SIDES, ToBrowser, Watched,
};
use piecrust_proxy::{PageRequest, Reader, Way};
use tokio::sync::{Semaphore, mpsc, watch};
use tokio::task::{AbortHandle, JoinSet, spawn_blocking};
use tokio::time::{Instant, sleep_until};

use self::chrome::{
    Both, Chrome, HEIGHT, NOT_HERE, Problem, Running, Unfit, WIDTH, decide, denied, for_user, said,
    switches,
};
use self::page::cut;
use self::panel::Watcher;
pub(crate) use self::seat::{Seat, beside};
use self::tab::Page;
use crate::Servers;
use crate::host_command::Commands;

/// How long Chrome goes on without a tab.
const IDLE: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 60 });
/// The time between two views of the browser for one UI.
const VIEWS: Duration = Duration::from_millis(100);
/// What the user has asked for and what is not done yet.
const JOBS: usize = 8;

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
pub(crate) struct Launcher {
    pub(crate) seat: Seat,
    pub(crate) servers: Servers,
    pub(crate) policy: Arc<Mutex<Policy>>,
    pub(crate) reach: Reach,
    pub(crate) folders: Vec<PathBuf>,
    /// The files of the workspace, for the pages of the project.
    pub(crate) reader: Reader,
}

impl fmt::Debug for Launcher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Launcher").finish_non_exhaustive()
    }
}

/// Dropping it lets Chrome go. [`Seat::end`] waits until it is gone.
#[derive(Debug)]
#[must_use]
pub(crate) struct Browser {
    desk: Arc<Desk>,
    _tasks: JoinSet<()>,
}

impl Browser {
    /// Must be called inside the runtime of the proxy.
    pub(crate) fn new(launcher: Launcher, requests: mpsc::Receiver<PageRequest>) -> Self {
        let (jobs, asked) = mpsc::channel(JOBS);
        let desk = Arc::new(Desk::new(launcher, jobs));
        let mut tasks = JoinSet::new();
        tasks.spawn(serve(Arc::clone(&desk), requests));
        tasks.spawn(tend(Arc::clone(&desk), asked));
        Self {
            desk,
            _tasks: tasks,
        }
    }

    pub(crate) fn panel(&self) -> Panel {
        Panel(Arc::clone(&self.desk))
    }
}

impl Drop for Browser {
    /// A UI may still have the desk.
    fn drop(&mut self) {
        self.desk.now().running = None;
    }
}

/// The browser of a session, whether Chrome runs or not.
#[derive(Debug)]
struct Desk {
    launcher: Launcher,
    now: Mutex<Now>,
    /// Chrome is started once, however many want it.
    starting: Semaphore,
    /// Told whenever anything about the browser may have changed.
    changed: Arc<watch::Sender<()>>,
    jobs: mpsc::Sender<Job>,
}

#[derive(Debug, Default)]
struct Now {
    running: Option<Running>,
    starts: bool,
    /// Why there is no Chrome although somebody wanted it.
    failed: Option<String>,
    watcher: Option<Watcher>,
    /// Why something did not happen that no tab knows of.
    notice: Option<String>,
    uis: u64,
}

/// What the user wants and what takes its time.
#[derive(Debug)]
enum Job {
    Open {
        wanted: String,
        new_tab: bool,
        /// The kind of tab. Otherwise the address says it.
        way: Option<Way>,
    },
    /// A file of the workspace, by its address.
    View(String),
    Ask(String),
    Copy,
    /// The element at this place.
    Take(u16, u16),
}

/// Does one request of the agent after the other. It has one tab, and what it sees of it has to
/// be what its last request made of it.
async fn serve(desk: Arc<Desk>, mut requests: mpsc::Receiver<PageRequest>) {
    while let Some(request) = requests.recv().await {
        // Whoever stops the work waits no longer. The page stays as it is by then.
        let done = tokio::select! {
            () = request.gone() => continue,
            done = desk.answer(request.request()) => done,
        };
        // Nobody works with Chrome any more.
        desk.changed.send_replace(());
        match done {
            Ok((text, picture)) => request.tell(false, &text, picture.as_deref()),
            Err(Problem::Said(why)) => request.tell(true, &format!("Not done: {why}."), None),
            Err(Problem::Unfit(why)) => request.tell(true, &format!("Not done: {why}."), None),
            Err(Problem::Gone) => {
                let gone = "The browser or its page did not answer any more. It is closed now, \
                            and browser_open starts a new one.";
                request.tell(true, gone, None);
            }
        }
    }
}

/// Does what the user wants, opens the windows of their pages, and lets Chrome go when nobody
/// has a tab any more.
async fn tend(desk: Arc<Desk>, mut jobs: mpsc::Receiver<Job>) {
    let mut changed = desk.changed.subscribe();
    let mut work = JoinSet::new();
    let mut last_open: Option<AbortHandle> = None;
    let mut idle: Option<Instant> = None;
    let mut there = false;
    loop {
        let job = tokio::select! {
            job = jobs.recv(), if work.len() < JOBS => match job {
                Some(job) => job,
                None => return,
            },
            Some(_) = work.join_next() => {
                changed.mark_changed();
                continue;
            }
            Ok(()) = changed.changed() => {
                let was_there = mem::replace(&mut there, desk.has_chrome());
                if was_there && !there {
                    let desk = Arc::clone(&desk);
                    work.spawn(async move { desk.clear().await });
                }
                idle = desk
                    .is_idle()
                    .then(|| idle.unwrap_or_else(|| Instant::now() + IDLE));
                // Otherwise it is looked for again when some of the work is done.
                let window = (work.len() < JOBS).then(|| desk.window()).flatten();
                let Some((wanted, way)) = window else {
                    continue;
                };
                Job::Open {
                    wanted,
                    new_tab: true,
                    way: Some(way),
                }
            }
            () = sleep_until(idle.unwrap_or_else(Instant::now)), if idle.is_some() => {
                idle = None;
                if desk.is_idle() {
                    desk.now().running = None;
                    desk.changed.send_replace(());
                }
                continue;
            }
        };
        let same_tab = matches!(job, Job::Open { new_tab: false, .. });
        if let (true, Some(last)) = (same_tab, last_open.take()) {
            // The user wants to go elsewhere by now.
            last.abort();
        }
        let desk = Arc::clone(&desk);
        let task = work.spawn(async move { desk.work(job).await });
        if same_tab {
            last_open = Some(task);
        }
    }
}

/// Says that Chrome starts for as long as it is there.
struct Starts<'a>(&'a Desk);

impl Drop for Starts<'_> {
    fn drop(&mut self) {
        self.0.now().starts = false;
        self.0.changed.send_replace(());
    }
}

impl Desk {
    fn new(launcher: Launcher, jobs: mpsc::Sender<Job>) -> Self {
        Self {
            launcher,
            now: Mutex::default(),
            starting: Semaphore::new(1),
            changed: Arc::new(watch::Sender::new(())),
            jobs,
        }
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        let mut now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        if now.running.as_ref().is_some_and(|it| it.chrome.is_gone()) {
            now.running = None;
            now.failed = Some("브라우저가 끝났습니다. 주소를 열면 다시 띄웁니다".to_owned());
        }
        now
    }

    fn running(&self) -> Option<Arc<Chrome>> {
        let now = self.now();
        now.running.as_ref().map(|it| Arc::clone(&it.chrome))
    }

    /// One runs or starts.
    fn has_chrome(&self) -> bool {
        let now = self.now();
        now.starts || now.running.is_some()
    }

    /// Sees to it that a Chrome that was let go is gone. On a busy machine it does not always end
    /// when its pipes close.
    async fn clear(&self) {
        let _nobody_starts_one = self.starting.acquire().await;
        if self.running().is_none() {
            let seat = self.launcher.seat.clone();
            // What stays is seen to by the next start, and by the end of the session.
            let _cleared = spawn_blocking(move || seat.clear()).await;
        }
    }

    /// Nobody has a tab, and nobody is about to make one.
    fn is_idle(&self) -> bool {
        let now = self.now();
        now.running.as_ref().is_some_and(|running| {
            // It and its task that hears.
            Arc::strong_count(&running.chrome) <= 2
                && running.chrome.with(|state| state.tabs.is_empty())
        })
    }

    fn window(&self) -> Option<(String, Way)> {
        self.running()?.with(|state| state.view.window.take())
    }

    fn notice(&self, why: String) {
        self.now().notice = Some(why);
        self.changed.send_replace(());
    }

    async fn chrome(&self) -> Result<Arc<Chrome>, Problem> {
        let _one = self.starting.acquire().await;
        if let Some(chrome) = self.running() {
            return Ok(chrome);
        }
        {
            let mut now = self.now();
            (now.starts, now.failed) = (true, None);
        }
        self.changed.send_replace(());
        let _starts = Starts(self);
        let started = self.launcher.start(Arc::clone(&self.changed)).await;
        let mut now = self.now();
        match started {
            Ok(running) => {
                running.chrome.watch(now.watcher);
                let chrome = Arc::clone(&running.chrome);
                now.running = Some(running);
                Ok(chrome)
            }
            Err(why) => {
                now.failed = Some(why.for_user());
                Err(why.into())
            }
        }
    }

    /// What the page shows, for the model, and a picture in base64.
    async fn answer(&self, request: &Request) -> Result<(String, Option<String>), Problem> {
        let mut picture = false;
        if let Request::Open(address) = request {
            self.open(address).await?;
        }
        let none = || said("no page is open yet. Open one with browser_open");
        let chrome = self.running().ok_or_else(none)?;
        let page = chrome.of_agent().ok_or_else(none)?;
        match request {
            Request::Open(_) => {}
            Request::Look { picture: wanted } => {
                picture = *wanted;
                page.arrive().await;
            }
            Request::Act(act) => page.act(act).await?,
        }
        let (page, picture) = page.look(picture).await?;
        // Made up after the page has said all this, so that it cannot say it.
        let mark = format!("{:016x}", RandomState::new().hash_one(0_u8));
        Ok((wrap(&mark, page.trim_end()), picture))
    }

    /// Opens what the agent wants in its tab.
    async fn open(&self, wanted: &str) -> Result<(), Problem> {
        let to = address(wanted).map_err(|refusal| said(refusal.to_string()))?;
        if let Place::Inside(port) = to.place()
            && !self.launcher.servers.runs(*port).await
        {
            let running = self.launcher.servers.running();
            let running: Vec<String> = running.iter().map(ToString::to_string).collect();
            let others = match running.as_slice() {
                [] => "No server runs in the sandbox".to_owned(),
                ports => format!("Servers run on {}", ports.join(", ")),
            };
            return Err(said(format!(
                "no server runs on port {port} of the sandbox. {others}"
            )));
        }
        let chrome = self.chrome().await?;
        if let Place::Outside(host) = to.place() {
            let name = host.to_string();
            if let Err(Denial::NotListed(host)) = decide(&self.launcher.policy, &name) {
                chrome.pages.project.ask(host).await.map_err(said)?;
            }
            decide(&self.launcher.policy, &name).map_err(|denial| said(denied(&denial)))?;
        }
        let page = match chrome.of_agent() {
            Some(page) => page,
            None => chrome.make(true, Way::Project, (WIDTH, HEIGHT)).await?,
        };
        page.open(&to).await
    }

    async fn work(&self, job: Job) {
        let done = match job {
            Job::Open {
                wanted,
                new_tab,
                way,
            } => self.open_for_user(&wanted, new_tab, way).await,
            Job::View(address) => self.view_file(&address).await,
            Job::Ask(host) => self.ask(host).await,
            Job::Copy => self.copy().await,
            Job::Take(x, y) => self.take(x, y).await,
        };
        if let Err(why) = done {
            self.notice(why);
        }
    }

    /// The error is for the user.
    async fn open_for_user(
        &self,
        wanted: &str,
        new_tab: bool,
        way: Option<Way>,
    ) -> Result<(), String> {
        if let (None, Some(path)) = (way, file_at(wanted)) {
            return self.file_again(&address_of(&path), new_tab).await;
        }
        let to = address(wanted).map_err(|refusal| for_user(refusal).to_owned())?;
        if let Place::Inside(port) = to.place()
            && !self.launcher.servers.runs(*port).await
        {
            return Err(format!("샌드박스 안의 {port}번 포트에 서버가 없습니다"));
        }
        let way = way.unwrap_or(match to.place() {
            Place::Inside(_) => Way::Project,
            Place::Outside(_) => Way::Web,
        });
        // Why there is none is told as the state of the browser.
        let Ok(chrome) = self.chrome().await else {
            return Ok(());
        };
        let shown = |state: &mut chrome::State| {
            let tab = state.tab(state.view.shown?)?;
            (tab.way == way).then_some(tab.number)
        };
        let page = match chrome.with(shown) {
            Some(number) if !new_tab => Page {
                chrome: &chrome,
                number,
            },
            _ => self.one_more(&chrome, way).await?,
        };
        // What goes wrong stands in the tab, as in every browser.
        drop(page.open(&to).await);
        Ok(())
    }

    /// An empty tab of the user, which is shown.
    async fn one_more<'a>(&self, chrome: &'a Chrome, way: Way) -> Result<Page<'a>, String> {
        let of_user = |tab: &&chrome::Tab| !tab.of_agent;
        if chrome.with(|state| state.tabs.iter().filter(of_user).count()) >= MAX_TABS {
            return Err(format!("탭은 {MAX_TABS}개까지 엽니다"));
        }
        let size = self.now().watcher.map(|watcher| watcher.size);
        let size = size.unwrap_or((WIDTH, HEIGHT));
        let made = chrome.make(false, way, size).await;
        let page = made.map_err(|_| "탭을 열지 못했습니다".to_owned())?;
        let _gone_too = chrome.change(|state| state.show(Some(page.number)));
        Ok(page)
    }

    /// Enter on the address of a file. A page can put any such address there by going to it, so
    /// this opens only what the user has opened by its button. Where the tab merely stands at the
    /// address it loads again: Chrome keeps whose page sent it there, and the listener decides as
    /// it did.
    async fn file_again(&self, address: &str, new_tab: bool) -> Result<(), String> {
        let chrome = self.running();
        let opened = |state: &mut chrome::State| state.tabs.iter().any(|tab| tab.file == address);
        if chrome.as_ref().is_some_and(|chrome| chrome.with(opened)) {
            return self.view_file(address).await;
        }
        let stands = |state: &mut chrome::State| {
            let tab = state.tab(state.view.shown?)?;
            (!new_tab && tab.address == address).then_some(tab.number)
        };
        let Some((chrome, number)) = chrome.and_then(|it| it.with(stands).map(|tab| (it, tab)))
        else {
            return Err(NOT_HERE.to_owned());
        };
        let _gone_too = chrome.change(|state| state.reload(number));
        Ok(())
    }

    /// Shows a file of the workspace in a tab of its own, and its newest state if it has one. Only
    /// for a press of the user: the address goes to the listener with the word that opens it.
    async fn view_file(&self, address: &str) -> Result<(), String> {
        let Ok(chrome) = self.chrome().await else {
            return Ok(());
        };
        let there = |state: &mut chrome::State| {
            let mut tabs = state.tabs.iter();
            let tab =
                tabs.find(|tab| tab.ready && tab.file == address && tab.address == address)?;
            Some(tab.number)
        };
        let page = match chrome.with(there) {
            Some(number) => Page {
                chrome: &chrome,
                number,
            },
            None => self.one_more(&chrome, Way::Project).await?,
        };
        let _gone_too = chrome.change(|state| {
            if let Some(tab) = state.tab_mut(page.number) {
                address.clone_into(&mut tab.file);
            }
            state.show(Some(page.number))
        });
        drop(page.go(address).await);
        Ok(())
    }

    /// Asks about a host that the page wanted, and shows the page anew if it may have it.
    async fn ask(&self, host: String) -> Result<(), String> {
        let Some(chrome) = self.running() else {
            return Ok(());
        };
        let wants = |state: &mut chrome::State| {
            let tab = state.tab(state.view.shown?)?;
            tab.blocked.contains(&host).then_some(tab.number)
        };
        let Some(number) = chrome.with(wants) else {
            return Ok(());
        };
        match decide(&self.launcher.policy, &host) {
            Ok(()) => {}
            Err(Denial::NotListed(asked)) => {
                let answer = chrome.pages.project.ask(asked).await;
                answer.map_err(|_| format!("허용하지 않았습니다: {host}"))?;
            }
            Err(_) => return Err(format!("정책이 막은 곳입니다: {host}")),
        }
        let _gone_too = chrome.change(|state| {
            if let Some(tab) = state.tab_mut(number) {
                tab.blocked.retain(|other| *other != host);
            }
            state.reload(number)
        });
        Ok(())
    }

    async fn copy(&self) -> Result<(), String> {
        let Some(chrome) = self.running() else {
            return Ok(());
        };
        let text = chrome.selected().await;
        if !text.is_empty() {
            if text.len() > MAX_TYPED {
                self.notice("길어서 앞의 32 KiB만 복사했습니다".to_owned());
            }
            let copied = |state: &mut chrome::State| {
                state.view.copied = Some(Copied(cut_bytes(text)));
                Ok(())
            };
            let _gone_too = chrome.change(copied);
        }
        Ok(())
    }

    async fn take(&self, x: u16, y: u16) -> Result<(), String> {
        let Some(chrome) = self.running() else {
            return Ok(());
        };
        let taken = chrome.element(x, y).await;
        let taken = taken.ok_or_else(|| "요소를 읽지 못했습니다".to_owned())?;
        let _gone_too = chrome.change(|state| {
            state.view.taken = Some(taken);
            Ok(())
        });
        Ok(())
    }

    fn view(&self, ui: u64) -> Seen {
        let now = self.now();
        let running = now.running.as_ref();
        let seen = running.map(|it| it.chrome.with(|state| state.view()));
        let mut seen = seen.unwrap_or_default();
        seen.engine = match (&now.failed, running) {
            (_, Some(_)) => Engine::Running,
            _ if now.starts => Engine::Starting,
            (Some(why), _) => Engine::Failed(Text::new(&cut(why, chrome::ADDRESS))),
            _ => Engine::Off,
        };
        seen.watched = match now.watcher {
            None => Watched::ByNobody,
            Some(watcher) if watcher.ui == ui => Watched::Here,
            Some(_) => Watched::Elsewhere,
        };
        seen.notice = seen.notice.or_else(|| now.notice.as_deref().map(Text::new));
        seen
    }
}

fn cut_bytes(mut text: String) -> String {
    text.truncate(text.floor_char_boundary(MAX_TYPED));
    text
}

/// The browser for the UIs.
#[derive(Debug, Clone)]
pub struct Panel(Arc<Desk>);

impl Panel {
    pub fn viewer(&self) -> Viewer {
        let mut now = self.0.now();
        now.uis += 1;
        Viewer {
            ui: now.uis,
            desk: Arc::clone(&self.0),
            changed: self.0.changed.subscribe(),
            seen: Seen::default(),
            next: Instant::now(),
        }
    }
}

/// What one UI sees of the browser. It watches no more once this is dropped.
#[derive(Debug)]
pub struct Viewer {
    desk: Arc<Desk>,
    ui: u64,
    changed: watch::Receiver<()>,
    seen: Seen,
    /// When it may be told of a change again.
    next: Instant,
}

/// What one UI does with the browser.
#[derive(Debug, Clone)]
pub struct Hands {
    desk: Arc<Desk>,
    ui: u64,
}

impl Viewer {
    pub fn hands(&self) -> Hands {
        Hands {
            desk: Arc::clone(&self.desk),
            ui: self.ui,
        }
    }

    /// The next message for this UI: a picture, copied text, or what has changed. May be dropped
    /// anywhere.
    pub async fn next(&mut self) -> ToUi {
        loop {
            if let Some(message) = self.picture() {
                return message;
            }
            let now = Instant::now();
            let due = self.next <= now;
            if due {
                self.next = now + VIEWS;
                let seen = self.desk.view(self.ui);
                if seen != self.seen {
                    self.seen = seen.clone();
                    return ToUi::Browser(Box::new(seen));
                }
            }
            tokio::select! {
                changed = self.changed.changed() => if changed.is_err() {
                    std::future::pending::<()>().await;
                },
                // What changed in the meantime.
                () = sleep_until(self.next), if !due => {}
            }
        }
    }

    fn picture(&self) -> Option<ToUi> {
        let now = self.desk.now();
        let here = now.watcher.is_some_and(|watcher| watcher.ui == self.ui);
        let running = now.running.as_ref().filter(|_| here)?;
        running.chrome.with(|state| {
            let copied = state.view.copied.take().map(ToUi::Copied);
            let taken = || state.view.taken.take().map(ToUi::Taken);
            let words = copied.or_else(taken);
            words.or_else(|| state.view.picture.take().map(ToUi::Picture))
        })
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.hands().obey(ToBrowser::Leave);
    }
}

impl Hands {
    /// Does what the user of this UI wants, or lets it be done. Whoever does not watch only gets
    /// to watch.
    pub fn obey(&self, order: ToBrowser) {
        let mut now = self.desk.now();
        let chrome = now.running.as_ref().map(|it| Arc::clone(&it.chrome));
        let here = now.watcher.is_some_and(|watcher| watcher.ui == self.ui);
        let watcher = match &order {
            ToBrowser::Watch { width, height } => {
                let side = |side: &u16| *side.clamp(SIDES.start(), SIDES.end());
                Some(Watcher {
                    ui: self.ui,
                    size: (side(width), side(height)),
                })
            }
            _ if !here => return,
            ToBrowser::Leave => None,
            _ => now.watcher,
        };
        if watcher != now.watcher {
            now.watcher = watcher;
            if let Some(chrome) = chrome {
                chrome.watch(watcher);
            }
            drop(now);
            self.desk.changed.send_replace(());
            return;
        }
        let more = match &order {
            ToBrowser::Drawn(_) => false,
            ToBrowser::Input(input) => !panel::does_nothing(input),
            _ => true,
        };
        if more {
            // What was said of the last thing is over.
            now.notice = None;
            if let Some(chrome) = &chrome {
                let _gone_too = chrome.change(|state| {
                    state.view.notice = None;
                    Ok(())
                });
            }
        }
        let pressed = match order {
            ToBrowser::Input(Input::Mouse {
                does: Mouse::Presses,
                x,
                y,
                ..
            }) => Some((x, y)),
            _ => None,
        };
        let takes = |chrome: &Arc<Chrome>| chrome.change(chrome::State::takes) == Ok(true);
        let takes = pressed.filter(|_| chrome.as_ref().is_some_and(takes));
        let job = match order {
            _ if let Some((x, y)) = takes => Job::Take(x, y),
            ToBrowser::Watch { .. } | ToBrowser::Leave => return,
            ToBrowser::Open { address, new_tab } => Job::Open {
                wanted: address,
                new_tab,
                way: None,
            },
            ToBrowser::View(path) => Job::View(address_of(path.as_str())),
            ToBrowser::AskHost(host) => Job::Ask(host),
            ToBrowser::Copy => Job::Copy,
            order => {
                drop(now);
                match chrome {
                    Some(chrome) => chrome.obey(order),
                    // What was said is over all the same.
                    None => {
                        self.desk.changed.send_replace(());
                    }
                }
                return;
            }
        };
        if self.desk.jobs.try_send(job).is_err() {
            now.notice = Some("한꺼번에 너무 많이 열었습니다. 잠시 뒤에 다시 하세요".to_owned());
        }
        drop(now);
        self.desk.changed.send_replace(());
    }
}

impl Launcher {
    async fn start(&self, changed: Arc<watch::Sender<()>>) -> Result<Running, Unfit> {
        // Also what is left of one whose start was cut off.
        let (seat, reach) = (self.seat.clone(), self.reach.clone());
        let folders = self.folders.clone();
        let looked = spawn_blocking(move || {
            let cleared = seat.clear();
            cleared.map(|()| program(&reach, &folders))
        });
        let found = match looked.await {
            Ok(Ok(found)) => found,
            Ok(Err(error)) => {
                return Err(Unfit::Other(format!(
                    "the last browser is still there: {error}"
                )));
            }
            Err(_) => return Err(Unfit::Ended),
        };
        let program = found.ok_or(Unfit::NotThere)?;
        let pages = |way| match self.servers.pages(way, Arc::clone(&self.reader)) {
            Ok(pages) => Ok(Arc::new(pages)),
            Err(error) => Err(Unfit::Other(error.to_string())),
        };
        let pages = Both {
            project: pages(Way::Project)?,
            web: pages(Way::Web)?,
        };
        let switches = switches(&pages.project.address());
        let policy = Arc::clone(&self.policy);
        Chrome::start(&self.seat, &program, switches, pages, policy, changed).await
    }
}

/// Where programs of the system and of the user are.
pub(crate) fn folders(home: &Path) -> Vec<PathBuf> {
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
