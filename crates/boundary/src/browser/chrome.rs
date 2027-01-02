//! One Chrome with its tabs. The agent has one of them, and the others are the user's.
//!
//! Everything in the messages of Chrome that comes from a page is taken for hostile. What keeps
//! a page from getting anywhere is the listener of [`Pages`]. The gate here only keeps the page
//! that is shown when it wants to go where it cannot get to.
//!
//! One task hears Chrome and writes down what it says. Everybody else gives orders and reads what
//! is written there, so that a page which holds up one of them does not hold up the others.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::net::{Ipv4Addr, UdpSocket};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use piecrust_core::Text;
use piecrust_policy::Policy;
use piecrust_policy::browser::{FILES, Place, Refusal, address};
use piecrust_policy::tunnel::{Denial, target};
use piecrust_protocol::browser::{Asks, Caret, Cursor};
use piecrust_proxy::{Pages, Way};
use secrecy::ExposeSecret;
use serde_json::{Value, json};
use tokio::sync::{oneshot, watch};
use tokio::task::{JoinSet, spawn_blocking};
use tokio::time::{Instant, timeout, timeout_at};

use super::cdp::{Gone, Messages, Orders, open};
use super::page::{Lines, cut};
use super::panel::{Down, View};
use super::seat::Seat;
use super::tab::Page;

/// The first version that was measured. In others a switch may mean nothing.
const OLDEST: u32 = 159;
/// How long Chrome may take for an answer, and a page to load.
pub(super) const PATIENCE: Duration = Duration::from_secs(10);
/// The same while it starts. A machine that has not read Chrome from its disk yet, or starts a lot
/// at once, took more than 10 seconds for the first answer.
const START: Duration = Duration::from_secs(30);
/// The first page of a development server can take a minute.
pub(super) const SLOW: &str = "the server has not answered yet";
/// Until WebRTC has to say that it has found no way out. It says so at once.
const TRAP: Duration = Duration::from_secs(2);
/// The points of the agent's pages.
pub(super) const WIDTH: u16 = 1280;
pub(super) const HEIGHT: u16 = 800;
/// Why a file of the workspace is not opened from here.
pub(super) const NOT_HERE: &str = "워크스페이스의 파일은 파일 패널에서 엽니다";
/// The characters of an address or a title in a line. The host of an address comes first.
pub(super) const SHORT: usize = 200;
/// The characters of a whole address.
pub(super) const ADDRESS: usize = 2048;
/// Hosts that a page may want and be told of.
const MOST_BLOCKED: usize = 20;
/// Frames in a page whose place is known, and frames in frames.
const MOST_FRAMES: usize = 1000;
const DEEPEST: usize = 16;

/// Asks WebRTC for a way to this port of the machine, and says what it found.
const WEBRTC: &str = "new Promise((done) => {
  const found = [], peer = new RTCPeerConnection({ iceServers: [{ urls: 'stun:127.0.0.1:PORT' }] });
  peer.onicecandidate = (e) => { if (e.candidate) found.push(e.candidate.candidate); else done('end:' + found.join()); };
  peer.createDataChannel(''); peer.createOffer().then((offer) => peer.setLocalDescription(offer));
  setTimeout(() => done('no end'), LIMIT); })";

/// Where our own scripts run in a page. The page cannot change what they see there.
pub(super) const WORLD: &str = "piecrust";
/// Keeps a page where Chrome would show an error in its place, because it wants to go to an address
/// that belongs to another program. In a world of its own no page can take the listener away.
const STAY: &str = "navigation.addEventListener('navigate', (event) => {
  const to = event.destination.url;
  if (!/^(https?|about|blob|data):/.test(to)) { event.preventDefault(); piecrustStays(to); } });";
/// Has the list of a `select` drawn in the page when somebody opens it. Chrome would show it in a
/// window of its own, which is in no picture.
const LISTS: &str = "addEventListener('pointerdown', (event) => {
  const select = event.composedPath().find((one) => one.localName === 'select');
  if (!select || select.multiple || select.size > 1 || 'piecrust' in select.dataset) return;
  const sheet = new CSSStyleSheet();
  sheet.replaceSync('select[data-piecrust], select[data-piecrust]::picker(select) { appearance: base-select }');
  const root = select.getRootNode();
  root.adoptedStyleSheets = [...root.adoptedStyleSheets, sheet];
  select.dataset.piecrust = '';
}, true);";

/// Why something did not work.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Problem {
    /// The tab is no more, or all of Chrome: closed, crashed, or it does not answer.
    Gone,
    Unfit(Unfit),
    /// The words are for the agent, which tells the user.
    Said(String),
}

/// Why there is no browser that can be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Unfit {
    NotThere,
    TooOld(String),
    GoesAround,
    Ended,
    Other(String),
}

impl fmt::Display for Unfit {
    /// For the agent.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotThere => f.write_str(
                "there is no Chrome, Chromium, Edge or Brave on this computer. Tell the user \
                 that the browser needs one",
            ),
            Self::TooOld(product) => write!(
                f,
                "the browser is too old: {product}. It has to be {OLDEST} or newer"
            ),
            Self::GoesAround => f.write_str("this Chrome does not keep to PieCrust's limits"),
            Self::Ended => f.write_str("the browser stopped while it was starting"),
            Self::Other(why) => write!(f, "the browser did not start: {why}"),
        }
    }
}

impl Unfit {
    pub(super) fn for_user(&self) -> String {
        match self {
            Self::NotThere => "이 컴퓨터에 Chrome, Chromium, Edge, Brave가 없습니다. \
                               하나를 설치하세요"
                .to_owned(),
            Self::TooOld(product) => {
                format!("브라우저가 너무 오래되었습니다: {product}. {OLDEST} 이상이어야 합니다")
            }
            Self::GoesAround => {
                "이 Chrome은 PieCrust의 제한을 따르지 않아서 쓰지 않습니다".to_owned()
            }
            Self::Ended => "브라우저가 시작하다가 멈췄습니다".to_owned(),
            Self::Other(why) => format!("브라우저를 띄우지 못했습니다: {why}"),
        }
    }
}

impl From<Gone> for Problem {
    fn from(_: Gone) -> Self {
        Self::Gone
    }
}

impl From<Unfit> for Problem {
    fn from(why: Unfit) -> Self {
        Self::Unfit(why)
    }
}

/// While a browser starts, everything that goes wrong is a reason not to use it.
impl From<Problem> for Unfit {
    fn from(problem: Problem) -> Self {
        match problem {
            Problem::Gone => Self::Ended,
            Problem::Unfit(why) => why,
            Problem::Said(why) => Self::Other(why),
        }
    }
}

pub(super) fn said(words: impl Into<String>) -> Problem {
    Problem::Said(words.into())
}

/// One thing for the tabs of the project and one for those of the web.
#[derive(Debug, Default)]
pub(super) struct Both<T> {
    pub(super) project: T,
    pub(super) web: T,
}

impl<T> Both<T> {
    fn of(&self, way: Way) -> &T {
        match way {
            Way::Project => &self.project,
            Way::Web => &self.web,
        }
    }
}

#[derive(Debug)]
pub(super) struct Chrome {
    /// The ways out of its pages.
    pub(super) pages: Both<Arc<Pages>>,
    pub(super) policy: Arc<Mutex<Policy>>,
    /// Told whenever the state may have changed.
    changed: Arc<watch::Sender<()>>,
    state: Mutex<State>,
}

/// Dropping it lets Chrome go.
#[derive(Debug)]
pub(super) struct Running {
    pub(super) chrome: Arc<Chrome>,
    _hearing: JoinSet<()>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.chrome.leave();
    }
}

#[derive(Debug, Default)]
pub(super) struct State {
    /// `None` once Chrome is let go.
    orders: Option<Orders>,
    /// It has shown that it keeps to its limits.
    started: bool,
    /// Chrome's names for what its tabs belong to. Each has cookies and a proxy of its own.
    contexts: Both<String>,
    waiting: HashMap<u64, (Option<u32>, What)>,
    pub(super) tabs: Vec<Tab>,
    last: u32,
    /// The number of the last question of a page.
    asked: u32,
    /// How many windows of pages are gone, which a test has no other way to know.
    #[cfg(test)]
    pub(super) gone: usize,
    /// For a test: windows of pages of which we have not heard yet.
    #[cfg(test)]
    untold: Option<Vec<Window>>,
    /// New ones that came before Chrome said which one is ours.
    windows: Vec<Window>,
    /// The frames that Chrome keeps apart because they are of another site, at any depth: the tab
    /// or the frame around each, and its address.
    pub(super) frames: HashMap<String, (String, String)>,
    pub(super) view: View,
}

/// A window that stands still before its first page, by Chrome's names for it, for our connection
/// to it and for the tab that has opened it.
#[derive(Debug)]
struct Window {
    target: String,
    session: String,
    opener: String,
}

/// What an answer is for.
#[derive(Debug)]
pub(super) enum What {
    Nothing,
    Answer(oneshot::Sender<Result<Value, String>>),
    /// The name of a new tab.
    Target(u32),
    /// Without this a tab is not used.
    SetUp,
    Ready,
    History,
    Probe,
    Input,
}

/// A tab, and what happened in it.
#[derive(Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "they are facts about a page that change on their own"
)]
pub(super) struct Tab {
    pub(super) number: u32,
    pub(super) of_agent: bool,
    pub(super) way: Way,
    /// Its limits are in force. Before that nobody sees it.
    pub(super) ready: bool,
    /// Chrome's name for the tab and for its outermost frame.
    pub(super) target: String,
    /// Chrome's name for our connection to the tab.
    session: String,
    pub(super) size: (u16, u16),
    /// Where it is. It changes when a page has come, and not when one is asked for.
    pub(super) address: String,
    /// The last page that it asked for.
    pub(super) wanted: String,
    /// The address of the file of the workspace that the user opened in it, or nothing.
    pub(super) file: String,
    /// How many pages have come.
    pub(super) pages: u32,
    pub(super) title: String,
    /// The entries before and after this one in its history.
    pub(super) back: Option<i64>,
    pub(super) forward: Option<i64>,
    pub(super) loaded: bool,
    /// It has asked a server for a page, and nothing has come yet. Until then Chrome keeps back
    /// nearly every order to the tab.
    pub(super) asks: bool,
    /// The frames in it that Chrome does not keep apart.
    frames: HashSet<String>,
    /// One of those is of an address outside, or could be.
    pub(super) mixed: bool,
    /// The elements that the agent's last look gave a number, and the frame that each is in.
    pub(super) elements: HashMap<u32, String>,
    /// For the agent, since its last look.
    pub(super) troubles: Lines,
    pub(super) said: Lines,
    /// For the user, since the page came.
    pub(super) errors: Lines,
    /// Hosts that the page wanted and that nobody has decided about.
    pub(super) blocked: Vec<String>,
    pub(super) dialog: Option<Asks>,
    /// Chrome's name for where our own scripts run in the page.
    pub(super) world: String,
    /// The windows of its pages that are not gone yet, by our connection to each. Until then
    /// Chrome gives the page no input, and says that it did.
    pub(super) leaving: Vec<String>,
    pub(super) down: Down,
    pub(super) caret: Option<Caret>,
    pub(super) cursor: Cursor,
}

/// The switches for the start. Nothing here may ever be `--no-sandbox`, `--disable-web-security` or
/// `--remote-debugging-port`.
pub(super) fn switches(proxy: &str) -> Vec<String> {
    let mut switches: Vec<String> = [
        "--headless=new",
        "--remote-debugging-pipe",
        "--no-startup-window",
        "--no-first-run",
        "--no-default-browser-check",
        "--disable-default-apps",
        "--disable-extensions",
        "--disable-component-extensions-with-background-pages",
        "--disable-component-update",
        "--disable-background-networking",
        "--disable-sync",
        "--metrics-recording-only",
        // The user's keychain is none of its business.
        "--use-mock-keychain",
        "--password-store=basic",
        // Otherwise macOS does not run a page for seconds while other programs keep it busy. Chrome
        // takes even the page that the user looks at for a hidden one.
        "--disable-renderer-backgrounding",
        "--mute-audio",
        "--disable-speech-api",
        "--deny-permission-prompts",
        "--disable-breakpad",
        // The last one starts a program once Chrome is gone, which brings its folder back.
        "--disable-features=MediaRouter,DialMediaRouteProvider,WebPayments,MacAppCodeSignClone",
        // What a page gets to the devices and to the screen of this machine by. For Bluetooth
        // macOS asks the user in the name of PieCrust, or ends Chrome.
        "--disable-blink-features=WebBluetooth,Serial,WebUSB,WebHID,GetDisplayMedia,EyeDropperAPI,\
         WebShare,DocumentPictureInPictureAPI",
        // Not `--force-webrtc-ip-handling-policy`, which does nothing.
        "--webrtc-ip-handling-policy=disable_non_proxied_udp",
        // The proxy resolves names. Without the exception Chrome does not find the proxy.
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
        // Otherwise it goes straight to every address of this machine.
        "--proxy-bypass-list=<-loopback>",
    ]
    .map(str::to_owned)
    .into();
    switches.push(format!("--proxy-server={proxy}"));
    switches.push(format!("--window-size={WIDTH},{HEIGHT}"));
    // Of what the user sees, and only from the start on. See `metrics` for the agent.
    switches.push("--force-device-scale-factor=2".to_owned());
    switches
}

impl Chrome {
    /// Starts it and lets nobody use it before it has shown that it keeps to its proxy.
    pub(super) async fn start(
        seat: &Seat,
        program: &Path,
        switches: Vec<String>,
        pages: Both<Arc<Pages>>,
        policy: Arc<Mutex<Policy>>,
        changed: Arc<watch::Sender<()>>,
    ) -> Result<Running, Unfit> {
        let (seat, program) = (seat.clone(), program.to_owned());
        let started = spawn_blocking(move || {
            let (to, from) = seat.start(&program, &switches)?;
            open(to, from)
        });
        let (orders, messages) = match started.await {
            Ok(Ok(both)) => both,
            Ok(Err(error)) => return Err(Unfit::Other(error.to_string())),
            Err(_) => return Err(Unfit::Ended),
        };
        let state = State {
            orders: Some(orders),
            ..State::default()
        };
        let chrome = Arc::new(Self {
            pages,
            policy,
            changed,
            state: Mutex::new(state),
        });
        let mut hearing = JoinSet::new();
        hearing.spawn(hear(Arc::clone(&chrome), messages));
        let running = Running {
            chrome,
            _hearing: hearing,
        };
        running.chrome.set_up().await?;
        for way in [Way::Project, Way::Web] {
            running.chrome.check(way).await?;
        }
        running.chrome.with(|state| state.started = true);
        Ok(running)
    }

    async fn set_up(&self) -> Result<(), Problem> {
        let version = self.browser("Browser.getVersion", json!({})).await?;
        let product = text(&version, "/product");
        let major = product.split_once('/').map_or("", |(_, version)| version);
        let major = major.split('.').next().unwrap_or_default().parse();
        if !major.is_ok_and(|major: u32| major >= OLDEST) {
            return Err(Unfit::TooOld(cut(&product, SHORT)).into());
        }
        let documents = json!([{ "urlPattern": "*", "resourceType": "Document" }]);
        let gate = json!({ "handleAuthRequests": true, "patterns": documents });
        self.browser("Fetch.enable", gate).await?;
        let new_tabs = json!({
            "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true,
            "filter": [{ "type": "page" }],
        });
        self.browser("Target.setAutoAttach", new_tabs).await?;
        let frames = json!({ "discover": true, "filter": [{ "type": "iframe" }] });
        self.browser("Target.setDiscoverTargets", frames).await?;
        let contexts = Both {
            project: self.context(Way::Project).await?,
            web: self.context(Way::Web).await?,
        };
        self.change(|state| {
            state.contexts = contexts;
            Ok(())
        })?;
        Ok(())
    }

    /// What the tabs of one kind belong to, and that none of them downloads anything.
    async fn context(&self, way: Way) -> Result<String, Problem> {
        // Without `disposeOnDetach`: with it, 159 runs on for ever when its pipes close.
        let how = json!({
            "proxyServer": self.pages.of(way).address(), "proxyBypassList": "<-loopback>",
        });
        let made = self.browser("Target.createBrowserContext", how).await?;
        let context = text(&made, "/browserContextId");
        let none =
            json!({ "behavior": "deny", "browserContextId": context, "eventsEnabled": true });
        self.browser("Browser.setDownloadBehavior", none).await?;
        Ok(context)
    }

    /// An empty tab, once everything that limits its pages is in force.
    pub(super) async fn make(
        &self,
        of_agent: bool,
        way: Way,
        size: (u16, u16),
    ) -> Result<Page<'_>, Problem> {
        let number = self.change(|state| {
            state.last += 1;
            let number = state.last;
            state.tabs.push(Tab {
                number,
                of_agent,
                way,
                size,
                loaded: true,
                ..Tab::default()
            });
            let context = state.contexts.of(way);
            let blank = json!({ "url": "about:blank", "browserContextId": context });
            state.order(None, "Target.createTarget", blank, What::Target(number))?;
            Ok(number)
        })?;
        let ready = |state: &State| match state.tab(number) {
            Some(tab) => tab.ready.then_some(true),
            None => Some(false),
        };
        match self.wait(Instant::now() + self.patience(), ready).await {
            Some(true) => Ok(Page {
                chrome: self,
                number,
            }),
            Some(false) => Err(Problem::Gone),
            None => {
                self.leave();
                Err(Problem::Gone)
            }
        }
    }

    /// Looks at the ways around the proxy that a version of Chrome may leave open: loopback, which
    /// it does not take for a proxy's business by itself, WebRTC, which has a way of its own, and
    /// what is no request at all. Chrome drops a switch that it does not know without a word.
    async fn check(&self, way: Way) -> Result<(), Problem> {
        // In a tab of its own, so that no page can go back to ours.
        let page = self.make(false, way, (WIDTH, HEIGHT)).await?;
        let (address, word) = self.pages.of(way).probe();
        let shown = match page.go(&address).await {
            Err(Problem::Said(_)) => String::new(),
            went => {
                went?;
                page.evaluate("document.body.innerText").await?
            }
        };
        if shown != word {
            return Err(Unfit::GoesAround.into());
        }
        // Neither does it when it opens what the profile forbids, a file or a program: the lists of
        // whoever manages this computer take the place of ours. No program has the second address.
        for address in ["file:///", "piecrust-check:"] {
            let to = json!({ "url": address });
            let refused = text(&page.call("Page.navigate", to).await?, "/errorText");
            if refused != "net::ERR_BLOCKED_BY_ADMINISTRATOR" {
                return Err(Unfit::GoesAround.into());
            }
        }
        let trap = || -> std::io::Result<UdpSocket> {
            let trap = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
            trap.set_nonblocking(true)?;
            Ok(trap)
        };
        let trap = trap().map_err(|error| said(error.to_string()))?;
        let port = trap.local_addr().map_err(|error| said(error.to_string()))?;
        let script = WEBRTC
            .replace("PORT", &port.port().to_string())
            .replace("LIMIT", &TRAP.as_millis().to_string());
        let found = page.evaluate(&script).await?;
        let nothing_came = trap
            .recv(&mut [0])
            .is_err_and(|error| error.kind() == std::io::ErrorKind::WouldBlock);
        if found != "end:" || !nothing_came {
            return Err(Unfit::GoesAround.into());
        }
        Ok(self.change(|state| state.close(page.number))?)
    }

    /// The tab of the agent, if it has one.
    pub(super) fn of_agent(&self) -> Option<Page<'_>> {
        self.with(|state| {
            let mut tabs = state.tabs.iter();
            tabs.find(|tab| tab.of_agent && tab.ready)
                .map(|tab| tab.number)
        })
        .map(|number| Page {
            chrome: self,
            number,
        })
    }

    pub(super) fn with<T>(&self, work: impl FnOnce(&mut State) -> T) -> T {
        work(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The same, and whoever waits for something looks again.
    pub(super) fn change<T>(
        &self,
        work: impl FnOnce(&mut State) -> Result<T, Gone>,
    ) -> Result<T, Gone> {
        let done = self.with(work);
        if done.is_err() {
            self.leave();
        }
        self.changed.send_replace(());
        done
    }

    /// Closes the pipes, and Chrome ends.
    pub(super) fn leave(&self) {
        self.with(|state| *state = State::default());
        self.changed.send_replace(());
    }

    pub(super) fn patience(&self) -> Duration {
        match self.with(|state| state.started) {
            true => PATIENCE,
            false => START,
        }
    }

    pub(super) fn is_gone(&self) -> bool {
        self.with(|state| state.orders.is_none())
    }

    /// Waits for something to be in the state. `None` when the time is over.
    pub(super) async fn wait<T>(
        &self,
        until: Instant,
        look: impl Fn(&State) -> Option<T>,
    ) -> Option<T> {
        let mut changed = self.changed.subscribe();
        let found = async {
            loop {
                if let Some(found) = self.with(|state| look(state)) {
                    return Some(found);
                }
                changed.changed().await.ok()?;
            }
        };
        timeout_at(until, found).await.ok().flatten()
    }

    pub(super) async fn browser(&self, method: &str, params: Value) -> Result<Value, Problem> {
        self.call(None, method, params).await
    }

    /// Asks for something, in this tab or of Chrome as a whole. May be dropped anywhere.
    pub(super) async fn call(
        &self,
        tab: Option<u32>,
        method: &str,
        params: Value,
    ) -> Result<Value, Problem> {
        let (tell, answer) = oneshot::channel();
        self.change(|state| state.order(tab, method, params, What::Answer(tell)))?;
        #[cfg(test)]
        let since = Instant::now();
        let answer = timeout(self.patience(), answer).await;
        // The only word of why a test failed, when the runner was too slow for Chrome.
        #[cfg(test)]
        if !matches!(answer, Ok(Ok(_))) {
            eprintln!("{method}: no answer in {:?}", since.elapsed());
        }
        match answer {
            Ok(Ok(Ok(answer))) => Ok(answer),
            Ok(Ok(Err(error))) => {
                let error = cut(&error, SHORT);
                Err(said(format!("the browser refused {method}: {error}")))
            }
            Ok(Err(_)) => Err(Problem::Gone),
            Err(_) => {
                self.change(|state| match tab {
                    // Chrome keeps the order back until the server has said its first word.
                    Some(number) if state.tab(number).is_some_and(|tab| tab.asks) => {
                        Ok(Err(said(SLOW)))
                    }
                    // A page that hangs takes its tab with it, and not the others.
                    Some(number) => state.close(number).map(|()| Err(Problem::Gone)),
                    None => Err(Gone),
                })?
            }
        }
    }

    /// Takes in what Chrome says. `Err` when it is to be let go.
    pub(super) fn hear(&self, mut message: Value) -> Result<(), Gone> {
        self.change(|state| match message.get("id").and_then(Value::as_u64) {
            Some(id) => state.answered(id, &mut message),
            None => match message.get("sessionId").and_then(Value::as_str) {
                None => self.heard(state, &message),
                Some(session) => {
                    // One that is not there is closed.
                    let of = |tab: &Tab| tab.session == session;
                    match state.tabs.iter().find(|tab| of(tab)).map(|tab| tab.number) {
                        Some(number) => state.happened(number, &message, &self.policy),
                        None => Ok(()),
                    }
                }
            },
        })
    }

    /// What Chrome says about itself and not about a tab.
    fn heard(&self, state: &mut State, message: &Value) -> Result<(), Gone> {
        let of = |path: &str| text(message, &format!("/params{path}"));
        match message.get("method").and_then(Value::as_str) {
            Some("Fetch.requestPaused") => self.pass(state, message)?,
            Some("Fetch.authRequired") => {
                // Chrome asks for the proxy's password, or a server asks for the user's.
                let ours = [&self.pages.project, &self.pages.web]
                    .into_iter()
                    .find(|pages| {
                        of("/authChallenge/source") == "Proxy"
                            && of("/authChallenge/origin") == pages.address()
                    });
                let answer = if let Some(pages) = ours {
                    let (user, password) = pages.credentials();
                    let password = password.expose_secret();
                    json!({ "response": "ProvideCredentials", "username": user, "password": password })
                } else {
                    json!({ "response": "CancelAuth" })
                };
                let answer =
                    json!({ "requestId": of("/requestId"), "authChallengeResponse": answer });
                state.order(None, "Fetch.continueWithAuth", answer, What::Nothing)?;
            }
            Some("Target.attachedToTarget") => {
                state.arrived(Window {
                    target: of("/targetInfo/targetId"),
                    session: of("/sessionId"),
                    opener: of("/targetInfo/openerId"),
                })?;
            }
            Some("Target.detachedFromTarget") => {
                let session = of("/sessionId");
                let gone = state.tabs.iter().find(|tab| tab.session == session);
                if let Some(number) = gone.map(|tab| tab.number) {
                    state.close(number)?;
                }
                state.left(&session, &self.policy)?;
            }
            // It tells of the tabs too, which have us attached.
            Some("Target.targetCreated" | "Target.targetInfoChanged")
                if of("/targetInfo/type") == "iframe" =>
            {
                let around = (of("/targetInfo/parentId"), of("/targetInfo/url"));
                state.frames.insert(of("/targetInfo/targetId"), around);
            }
            Some("Target.targetDestroyed") => drop(state.frames.remove(&of("/targetId"))),
            Some("Browser.downloadWillBegin") => {
                let (address, tab) = (of("/url"), state.tab_of(&of("/frameId")));
                let agent = format!("a download, which was not made: {address}");
                let user = "내려받기는 하지 않습니다. 내 브라우저에서 여세요";
                state.miss(tab, &agent, user, None);
            }
            _ => {}
        }
        Ok(())
    }

    /// Lets the tab go where the listener lets it anyway, and otherwise keeps the page that it
    /// shows. What a frame in the page asks for is up to the listener alone.
    fn pass(&self, state: &mut State, message: &Value) -> Result<(), Gone> {
        let request = text(message, "/params/requestId");
        let to = text(message, "/params/request/url");
        let frame = text(message, "/params/frameId");
        let tab = state.tabs.iter_mut().find(|tab| tab.target == frame);
        let mut opens = false;
        let whole = tab.map(|tab| {
            let (own, _) = self.pages.of(tab.way).probe();
            // A page of the workspace may go to others of it. Which page asks, only the listener
            // sees.
            let file = !tab.file.is_empty() && to.starts_with(FILES);
            opens = file && to == tab.file;
            let refused = (to != own && !file).then(|| refuses(tab.way, &to, &self.policy));
            let refused = refused.flatten();
            if refused.is_none() {
                tab.wanted.clone_from(&to);
            }
            (tab.number, refused)
        });
        if let Some(number) = whole
            .as_ref()
            .map_or_else(|| state.tab_of(&frame), |it| Some(it.0))
        {
            state.wants(number, &to, &self.policy);
            if let Some(tab) = state.tab_mut(number) {
                // Before the page is there, so that no key gets into it first.
                tab.mixed |= whole.is_none() && is_outside(&to, &self.policy);
            }
        }
        let Some((number, Some(refused))) = whole else {
            let headers = |given: &serde_json::Map<String, Value>| {
                let (name, word) = self.pages.project.view();
                let ours = json!({ "name": name, "value": word.expose_secret() });
                let given = given.iter();
                let given = given.map(|(name, value)| json!({ "name": name, "value": value }));
                given.chain([ours]).collect::<Value>()
            };
            let given = message.pointer("/params/request/headers");
            let given = given.and_then(Value::as_object).filter(|_| opens);
            let go_on = match given.map(headers) {
                Some(headers) => json!({ "requestId": request, "headers": headers }),
                None => json!({ "requestId": request }),
            };
            return state.order(None, "Fetch.continueRequest", go_on, What::Nothing);
        };
        let agent = refused.agent;
        let agent = format!("another page, which was not opened: {to} ({agent})");
        state.miss(Some(number), &agent, &refused.user, refused.elsewhere);
        // This reason keeps the page. Others show an error in its place.
        let no = json!({ "requestId": request, "errorReason": "Aborted" });
        state.order(None, "Fetch.failRequest", no, What::Nothing)
    }
}

/// Why a tab does not go somewhere.
struct Refused {
    agent: String,
    user: String,
    /// The whole address, if a tab of the web goes there.
    elsewhere: Option<String>,
}

/// Why an address cannot be opened.
pub(super) fn for_user(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::Plain => "바깥은 https 주소만 엽니다",
        Refusal::Port => "바깥은 443번 포트만 엽니다",
        Refusal::Host => "localhost나 도메인 이름이 있는 주소만 엽니다",
        _ => "열 수 없는 주소입니다",
    }
}

fn refuses(way: Way, to: &str, policy: &Mutex<Policy>) -> Option<Refused> {
    let refused = |agent: String, user: &str, elsewhere: Option<String>| {
        // With the whole address beside it.
        let user = match elsewhere {
            Some(_) => user.to_owned(),
            None => format!("{user}: {}", cut(to, SHORT)),
        };
        Some(Refused {
            agent,
            user,
            elsewhere,
        })
    };
    if to.starts_with(FILES) {
        let agent = "a file of the workspace, which only the user opens";
        return refused(agent.to_owned(), NOT_HERE, None);
    }
    let to = match address(to) {
        Ok(to) => to,
        Err(refusal) => return refused(refusal.to_string(), for_user(refusal), None),
    };
    match (way, to.place()) {
        (Way::Project, Place::Inside(_)) | (Way::Web, Place::Outside(_)) => None,
        // The agent has no such tab.
        (Way::Web, Place::Inside(_)) => {
            let user = "웹 탭에서는 샌드박스 안의 서버로 가지 않습니다";
            refused(String::new(), user, None)
        }
        (Way::Project, Place::Outside(host)) => {
            let denial = decide(policy, &host.to_string()).err()?;
            let user = match denial {
                Denial::NotListed(_) => "정책이 열지 않은 곳입니다",
                _ => "정책이 막은 곳입니다",
            };
            refused(denied(&denial), user, Some(to.as_str().to_owned()))
        }
    }
}

/// Until Chrome is gone or is to be let go.
async fn hear(chrome: Arc<Chrome>, mut messages: Messages) {
    while let Ok(message) = messages.next().await {
        if chrome.hear(message).is_err() {
            return;
        }
    }
    chrome.leave();
}

impl State {
    /// An order to this tab, which may be closed by now, or to Chrome as a whole.
    pub(super) fn order(
        &mut self,
        tab: Option<u32>,
        method: &str,
        params: Value,
        what: What,
    ) -> Result<(), Gone> {
        let session = match tab {
            None => None,
            Some(number) => match self.tabs.iter().find(|tab| tab.number == number) {
                Some(tab) => Some(tab.session.as_str()),
                None => return Ok(()),
            },
        };
        let orders = self.orders.as_mut().ok_or(Gone)?;
        let id = orders.order(session, method, params)?;
        if !matches!(what, What::Nothing) {
            self.waiting.insert(id, (tab, what));
        }
        Ok(())
    }

    pub(super) fn tab(&self, number: u32) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.number == number)
    }

    pub(super) fn tab_mut(&mut self, number: u32) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|tab| tab.number == number)
    }

    /// The tab that a frame is in, however deep.
    pub(super) fn tab_of(&self, frame: &str) -> Option<u32> {
        let mut at = frame;
        for _ in 0..DEEPEST {
            let has = |tab: &&Tab| tab.target == at || tab.frames.contains(at);
            if let Some(tab) = self.tabs.iter().find(has) {
                return Some(tab.number);
            }
            at = &self.frames.get(at)?.0;
        }
        None
    }

    /// The addresses of the frames in this tab that Chrome keeps apart.
    pub(super) fn apart(&self, number: u32) -> Vec<&str> {
        let all = self.frames.iter();
        let of = all.filter(|(frame, _)| self.tab_of(frame) == Some(number));
        let mut apart: Vec<&str> = of.map(|(_, (_, address))| address.as_str()).collect();
        apart.sort_unstable();
        apart
    }

    fn answered(&mut self, id: u64, message: &mut Value) -> Result<(), Gone> {
        let Some((tab, what)) = self.waiting.remove(&id) else {
            return Ok(());
        };
        let error = message.get("error").is_some();
        let result = message.get_mut("result").map_or(Value::Null, Value::take);
        match (what, tab) {
            (What::Answer(tell), _) => {
                let answer = match error {
                    true => Err(text(message, "/error/message")),
                    false => Ok(result),
                };
                // Whoever asked may have gone.
                drop(tell.send(answer));
            }
            (What::Target(number), _) if error => self.close(number)?,
            (What::Target(number), _) => self.made(number, &text(&result, "/targetId"))?,
            (What::SetUp, Some(number)) if error => self.close(number)?,
            (What::Ready, Some(number)) => {
                if let Some(tab) = self.tab_mut(number) {
                    tab.ready = true;
                }
                if self.view.shown.is_none() {
                    self.show(Some(number))?;
                }
            }
            (What::History, Some(number)) => {
                if let Some(tab) = self.tab_mut(number) {
                    tab.remember(&result);
                }
            }
            (What::Probe, Some(number)) => self.probed(number, &result)?,
            (What::Input, Some(number)) => {
                if let Some(tab) = self.tab_mut(number) {
                    tab.down.unanswered = tab.down.unanswered.saturating_sub(1);
                }
                self.probe(number)?;
            }
            _ => {}
        }
        Ok(())
    }

    /// Chrome has said which window is the new tab.
    fn made(&mut self, number: u32, target: &str) -> Result<(), Gone> {
        match self.tab_mut(number) {
            Some(tab) => target.clone_into(&mut tab.target),
            // It was closed meanwhile.
            None => {
                let which = json!({ "targetId": target });
                self.order(None, "Target.closeTarget", which, What::Nothing)?;
            }
        }
        for window in std::mem::take(&mut self.windows) {
            self.arrived(window)?;
        }
        Ok(())
    }

    fn arrived(&mut self, window: Window) -> Result<(), Gone> {
        let ours = |tab: &&mut Tab| tab.target == window.target && tab.session.is_empty();
        if let Some(tab) = self.tabs.iter_mut().find(ours) {
            tab.session = window.session;
            let number = tab.number;
            return self.equip(number);
        }
        // Ours have no opener.
        if window.opener.is_empty() && self.tabs.iter().any(|tab| tab.target.is_empty()) {
            self.windows.push(window);
            return Ok(());
        }
        #[cfg(test)]
        if !window.opener.is_empty()
            && let Some(untold) = &mut self.untold
        {
            untold.push(window);
            return Ok(());
        }
        let opener = |tab: &&mut Tab| tab.target == window.opener;
        if let Some(tab) = self.tabs.iter_mut().find(opener) {
            tab.leaving.push(window.session.clone());
        }
        // A window that a page opens. It stands still until the last order, and in this order it
        // goes without having asked for anything.
        let which = json!({ "targetId": window.target });
        self.order(None, "Target.closeTarget", which, What::Nothing)?;
        let orders = self.orders.as_mut().ok_or(Gone)?;
        let go_on = "Runtime.runIfWaitingForDebugger";
        let go_on = orders.order(Some(&window.session), go_on, json!({}));
        go_on.map(drop)
    }

    /// From now on Chrome is as late with its word of a new window as it likes.
    #[cfg(test)]
    pub(super) fn hold_back_windows(&mut self) {
        self.untold = Some(Vec::new());
    }

    #[cfg(test)]
    pub(super) fn held_back(&self) -> usize {
        self.untold.as_ref().map_or(0, Vec::len)
    }

    /// The word of them comes now.
    #[cfg(test)]
    pub(super) fn hear_of_windows(&mut self) -> Result<(), Gone> {
        for window in self.untold.take().unwrap_or_default() {
            self.arrived(window)?;
        }
        Ok(())
    }

    /// Everything that a tab needs before its first page.
    fn equip(&mut self, number: u32) -> Result<(), Gone> {
        let tab = self.tab(number);
        let (size, of_agent) = tab.map_or_else(Default::default, |tab| (tab.size, tab.of_agent));
        for (method, params) in [
            ("Page.enable", json!({})),
            ("Runtime.enable", json!({})),
            ("Log.enable", json!({})),
            ("Inspector.enable", json!({})),
            // An authenticator that holds nothing, instead of the one of this machine.
            ("WebAuthn.enable", json!({})),
            // Otherwise a click could wait for a window that nobody sees.
            (
                "Page.setInterceptFileChooserDialog",
                json!({ "enabled": true }),
            ),
            (
                "Runtime.addBinding",
                json!({ "name": "piecrustStays", "executionContextName": WORLD }),
            ),
            (
                "Page.addScriptToEvaluateOnNewDocument",
                json!({ "source": format!("{STAY}{LISTS}"), "worldName": WORLD }),
            ),
            (
                "Emulation.setDeviceMetricsOverride",
                metrics(size, of_agent),
            ),
            (
                "Emulation.setFocusEmulationEnabled",
                json!({ "enabled": of_agent }),
            ),
        ] {
            self.order(Some(number), method, params, What::SetUp)?;
        }
        let go_on = "Runtime.runIfWaitingForDebugger";
        self.order(Some(number), go_on, json!({}), What::Ready)
    }

    /// Whoever waits for it hears that it is gone.
    pub(super) fn close(&mut self, number: u32) -> Result<(), Gone> {
        let Some(at) = self.tabs.iter().position(|tab| tab.number == number) else {
            return Ok(());
        };
        let tab = self.tabs.remove(at);
        self.waiting.retain(|_, (of, _)| *of != Some(number));
        if !tab.target.is_empty() {
            let which = json!({ "targetId": tab.target });
            self.order(None, "Target.closeTarget", which, What::Nothing)?;
        }
        if self.view.shown == Some(number) {
            let next = self.tabs.iter().rfind(|tab| tab.ready);
            let next = next.map(|tab| tab.number);
            self.show(next)?;
        }
        Ok(())
    }

    /// Something that a page did not get, and the address if a tab of the web gets it. The agent
    /// hears of its own tab only.
    pub(super) fn miss(
        &mut self,
        tab: Option<u32>,
        agent: &str,
        user: &str,
        elsewhere: Option<String>,
    ) {
        if let Some(tab) = tab.and_then(|number| self.tab_mut(number))
            && tab.of_agent
        {
            tab.said.add(agent);
        }
        if tab.is_none() || tab == self.view.shown {
            self.view.notice = Some((user.to_owned(), elsewhere));
        }
    }

    /// The page asks for something at this address. Its host is noted if a word of the user could
    /// open it. The policy has no say in a tab of the web.
    fn wants(&mut self, number: u32, address: &str, policy: &Mutex<Policy>) {
        let secure = address.strip_prefix("https://");
        let Some(rest) = secure.or_else(|| address.strip_prefix("wss://")) else {
            return;
        };
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = rest.get(..end).unwrap_or_default();
        let host = authority.strip_suffix(":443").unwrap_or(authority);
        if let Err(Denial::NotListed(host)) = decide(policy, host)
            && let Some(tab) = self.tab_mut(number)
            && tab.way == Way::Project
        {
            tab.block(host.to_string());
        }
    }

    /// What Chrome says about one tab.
    fn happened(
        &mut self,
        number: u32,
        message: &Value,
        policy: &Mutex<Policy>,
    ) -> Result<(), Gone> {
        let of = |path: &str| text(message, &format!("/params{path}"));
        let watched = self.view.watcher.is_some();
        let Some(tab) = self.tab_mut(number) else {
            return Ok(());
        };
        match message.get("method").and_then(Value::as_str) {
            Some("Page.screencastFrame") => return self.filmed(number, message),
            Some("Inspector.targetCrashed") => {
                let (agent, user) = ("", "페이지가 멈춰서 탭을 닫았습니다");
                self.miss(Some(number), agent, user, None);
                return self.close(number);
            }
            // Frames in it load and go on their own. Another place in the same page is an end of
            // this too, and no load. A request alone is no sign that the tab goes anywhere: a link
            // with `download` makes one too.
            Some(event @ ("Page.frameStartedLoading" | "Page.frameStoppedLoading"))
                if of("/frameId") == tab.target =>
            {
                tab.loaded = event == "Page.frameStoppedLoading";
                tab.asks = !tab.loaded;
                if tab.loaded {
                    self.probe(number)?;
                }
                return self.recall(number);
            }
            Some("Page.frameNavigated") => {
                let mut address = of("/frame/unreachableUrl");
                if address.is_empty() {
                    address = of("/frame/url") + &of("/frame/urlFragment");
                }
                if of("/frame/id") == tab.target {
                    tab.came(address);
                    return self.recall(number);
                }
                tab.frame(of("/frame/id"));
                tab.mixed |= is_outside(&address, policy);
            }
            Some("Page.frameAttached") => tab.frame(of("/frameId")),
            // Otherwise it goes on elsewhere, and is still in the page.
            Some("Page.frameDetached") if of("/reason") != "swap" => {
                tab.frames.remove(&of("/frameId"));
            }
            Some("Page.navigatedWithinDocument") if of("/frameId") == tab.target => {
                tab.address = of("/url");
                return self.recall(number);
            }
            Some("Runtime.executionContextCreated")
                if of("/context/name") == WORLD && of("/context/auxData/frameId") == tab.target =>
            {
                tab.world = of("/context/uniqueId");
            }
            Some("Runtime.executionContextsCleared") => tab.world.clear(),
            Some("Page.fileChooserOpened") => {
                let agent = "a file, which it does not get";
                let user = "파일은 올릴 수 없습니다. 내 브라우저에서 여세요";
                self.miss(Some(number), agent, user, None);
            }
            Some("Runtime.bindingCalled") => {
                let to = of("/payload");
                let agent = format!("another program, which was not started: {to}");
                let user = format!("다른 프로그램은 열지 않습니다: {}", cut(&to, SHORT));
                self.miss(Some(number), &agent, &user, None);
            }
            Some("Page.windowOpen") => {
                let to = of("/url");
                let clicked = message.pointer("/params/userGesture") == Some(&json!(true));
                if clicked && !tab.of_agent && watched {
                    let way = tab.way;
                    let Some(refused) = refuses(way, &to, policy) else {
                        self.view.window = Some((to, way));
                        return Ok(());
                    };
                    self.wants(number, &to, policy);
                    self.miss(Some(number), "", &refused.user, refused.elsewhere);
                    return Ok(());
                }
                let agent = format!("a new window, which was not opened: {to}");
                let user = format!("새 창을 열지 않았습니다: {}", cut(&to, SHORT));
                self.miss(Some(number), &agent, &user, None);
            }
            Some("Page.javascriptDialogOpening") => {
                let (kind, words) = (of("/type"), of("/message"));
                // A page that is not let go would hold up what is asked for next.
                let leaves = kind == "beforeunload";
                let mine = watched && !tab.of_agent && !leaves;
                // An answer is as good as keys.
                let withheld = mine && kind == "prompt" && self.withholds(number, policy);
                self.asked = self.asked.wrapping_add(1);
                let question = self.asked;
                if mine
                    && !withheld
                    && let Some(tab) = self.tab_mut(number)
                {
                    tab.dialog = Some(Asks {
                        number: question,
                        choice: kind != "alert",
                        field: (kind == "prompt").then(|| shown(&of("/defaultPrompt"))),
                        text: shown(&words),
                    });
                    return Ok(());
                }
                let accept = json!({ "accept": leaves });
                let method = "Page.handleJavaScriptDialog";
                self.order(Some(number), method, accept, What::Nothing)?;
                if !leaves && !withheld {
                    let agent = format!("{kind}, which was dismissed: {words}");
                    let user = format!("페이지의 말: {}", cut(&words, SHORT));
                    self.miss(Some(number), &agent, &user, None);
                }
            }
            Some("Page.javascriptDialogClosed") => tab.dialog = None,
            Some("Runtime.exceptionThrown") => {
                let thrown = of("/exceptionDetails/exception/description");
                tab.trouble(&match thrown.is_empty() {
                    true => of("/exceptionDetails/text"),
                    false => thrown,
                });
            }
            Some("Runtime.consoleAPICalled") if of("/type") == "error" => {
                let arguments = message.pointer("/params/args").and_then(Value::as_array);
                let words = arguments.into_iter().flatten().map(|argument| {
                    match (argument.get("value"), argument.get("description")) {
                        (Some(Value::String(text)), _) | (None, Some(Value::String(text))) => {
                            text.clone()
                        }
                        (Some(value), _) => value.to_string(),
                        _ => String::new(),
                    }
                });
                let line = words.collect::<Vec<_>>().join(" ");
                tab.trouble(&format!("console.error: {line}"));
            }
            Some("Log.entryAdded") if of("/entry/level") == "error" => {
                let (line, at) = (of("/entry/text"), of("/entry/url"));
                tab.trouble(&format!("{line} {at}"));
                // The second is what it says of a WebSocket.
                let refused = [
                    "net::ERR_TUNNEL_CONNECTION_FAILED",
                    "a tunnel via proxy server failed",
                ];
                if refused.iter().any(|words| line.contains(words)) {
                    // Only the words name the address of a WebSocket.
                    let socket = line.split('\'').find(|part| part.starts_with("wss://"));
                    let to = socket.map_or(at, str::to_owned);
                    self.wants(number, &to, policy);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Asks where the tab is in its history, which also has the title.
    pub(super) fn recall(&mut self, number: u32) -> Result<(), Gone> {
        let method = "Page.getNavigationHistory";
        self.order(Some(number), method, json!({}), What::History)
    }
}

impl Tab {
    /// Another page has come.
    fn came(&mut self, address: String) {
        self.asks = false;
        self.pages += 1;
        self.address = address;
        // The numbers may mean something else in it.
        self.elements.clear();
        self.frames.clear();
        self.blocked.clear();
        self.mixed = false;
        self.errors = Lines::default();
        self.dialog = None;
        self.caret = None;
        self.cursor = Cursor::default();
        // No key that is down here goes up there.
        self.down = Down::default();
    }

    pub(super) fn block(&mut self, host: String) {
        if self.blocked.len() < MOST_BLOCKED && !self.blocked.contains(&host) {
            self.blocked.push(host);
        }
    }

    fn remember(&mut self, history: &Value) {
        let entries = history.get("entries").and_then(Value::as_array);
        let at = history.get("currentIndex").and_then(Value::as_u64);
        let at = at.and_then(|at| usize::try_from(at).ok());
        let (Some(entries), Some(at)) = (entries, at) else {
            return;
        };
        let entry = |at: usize| entries.get(at)?.get("id")?.as_i64();
        (self.back, self.forward) = (at.checked_sub(1).and_then(entry), entry(at + 1));
        self.title = entries
            .get(at)
            .map_or_else(String::new, |entry| text(entry, "/title"));
    }

    fn frame(&mut self, frame: String) {
        if self.frames.len() < MOST_FRAMES {
            self.frames.insert(frame);
        } else {
            // Nobody knows any more what is in them.
            self.mixed = true;
        }
    }

    fn trouble(&mut self, line: &str) {
        if self.of_agent {
            self.troubles.add(line);
        }
        self.errors.add(line);
    }
}

/// The size of the pages in a tab. The window has the bars of a browser in it, also when nobody
/// sees them. The model gets pictures that are not larger than this, and the user's have twice as
/// many pixels.
pub(super) fn metrics((width, height): (u16, u16), of_agent: bool) -> Value {
    let scale = u8::from(of_agent);
    json!({ "width": width, "height": height, "deviceScaleFactor": scale, "mobile": false })
}

fn shown(text: &str) -> Text {
    Text::new(&cut(text, ADDRESS))
}

/// Whether a page at this address is one of somebody outside. Where the listener lets nobody go, no
/// page has come from, and Chrome shows an error there.
pub(super) fn is_outside(at: &str, policy: &Mutex<Policy>) -> bool {
    let wrapped = ["blob:", "filesystem:"];
    let inner = wrapped.iter().find_map(|scheme| at.strip_prefix(scheme));
    let at = inner.unwrap_or(at);
    // By scheme and host alone: what stands behind them is of the page's own making, and an address
    // that we would not send, such as one with a backslash, may still be where the page is.
    let from = at.find("://").map_or(0, |colon| colon + 3);
    let behind = at.get(from..).and_then(|rest| rest.find(['/', '?', '#']));
    let origin = behind.and_then(|end| at.get(..from + end)).unwrap_or(at);
    // The workspace is no more outside than a server in the sandbox.
    if FILES.strip_suffix('/') == Some(origin) {
        return false;
    }
    match address(origin) {
        Ok(address) => match address.place() {
            Place::Inside(_) => false,
            Place::Outside(host) => decide(policy, &host.to_string()).is_ok(),
        },
        // Chrome has not said yet where it is, or it is a page of the web that cannot be read.
        Err(_) => at.is_empty() || at.starts_with("http"),
    }
}

/// What the policy says about port 443 of a host now.
pub(super) fn decide(policy: &Mutex<Policy>, host: &str) -> Result<(), Denial> {
    // A thread died while it held the policy. Nothing is known, so nothing is open.
    let policy = policy.lock().map_err(|_| Denial::DeniedByPolicy)?;
    target(&policy, &format!("{host}:443")).map(drop)
}

pub(super) fn denied(denial: &Denial) -> String {
    match denial {
        Denial::NotListed(_) => "the host is not in the policy's domains",
        Denial::RefusedThisSession => "the user refused this host earlier in this session",
        _ => "the policy denies this host",
    }
    .to_owned()
}

pub(super) fn text(message: &Value, path: &str) -> String {
    let text = message.pointer(path).and_then(Value::as_str);
    text.unwrap_or_default().to_owned()
}
