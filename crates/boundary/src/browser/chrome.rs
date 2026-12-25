//! One Chrome with one tab, which shows pages of the project to the agent.
//!
//! Everything in the messages of Chrome that comes from a page is taken for hostile. What keeps
//! a page from getting anywhere is the listener of [`Pages`]. The gate here only keeps the page
//! that is shown when it wants to go where it cannot get to.

use std::net::{Ipv4Addr, UdpSocket};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use piecrust_policy::Policy;
use piecrust_policy::browser::{Address, Place, address};
use piecrust_policy::tunnel::{Denial, target};
use piecrust_proxy::Pages;
use secrecy::ExposeSecret;
use serde_json::{Value, json};
use tokio::task::spawn_blocking;
use tokio::time::{Instant, timeout, timeout_at};

use super::cdp::{Gone, Pipe};
use super::page::{Lines, cut, elements, frames_of};
use super::seat::Seat;

/// The first version that was measured. In others a switch may mean nothing.
const OLDEST: u32 = 159;
/// How long Chrome may take for an answer, and a page to load.
pub(super) const PATIENCE: Duration = Duration::from_secs(10);
/// The first page of a development server can take a minute.
const SLOW: &str = "the server has not answered yet";
/// What a page does right after it has loaded is a part of it.
const SETTLE: Duration = Duration::from_millis(300);
/// Until WebRTC has to say that it has found no way out. It says so at once.
const TRAP: Duration = Duration::from_secs(2);
/// The base64 of one picture. The window has 1280 by 800 points.
const PICTURE: usize = 4 << 20;
/// The characters of an address or a title in a line. The host of an address comes first.
const SHORT: usize = 200;

/// Asks WebRTC for a way to this port of the machine, and says what it found.
const WEBRTC: &str = "new Promise((done) => {
  const found = [], peer = new RTCPeerConnection({ iceServers: [{ urls: 'stun:127.0.0.1:PORT' }] });
  peer.onicecandidate = (e) => { if (e.candidate) found.push(e.candidate.candidate); else done(found.join()); };
  peer.createDataChannel(''); peer.createOffer().then((offer) => peer.setLocalDescription(offer));
  setTimeout(() => done('no end'), LIMIT); })";

/// Keeps a page where Chrome would show an error in its place, because it wants to go to an address
/// that belongs to another program. In a world of its own no page can take the listener away.
const STAY: &str = "navigation.addEventListener('navigate', (event) => {
  const to = event.destination.url;
  if (!/^(https?|about|blob|data):/.test(to)) { event.preventDefault(); piecrustStays(to); } });";

/// Why something did not work. The words are for the agent, which tells the user.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Problem {
    /// Chrome is to be let go: it has ended, or it does not answer. A page that hangs keeps the
    /// tab from going anywhere else.
    Gone,
    Said(String),
}

impl From<Gone> for Problem {
    fn from(_: Gone) -> Self {
        Self::Gone
    }
}

pub(super) fn said(words: impl Into<String>) -> Problem {
    Problem::Said(words.into())
}

/// Dropping it closes the pipes, and Chrome ends.
#[derive(Debug)]
pub(super) struct Chrome {
    pipe: Pipe,
    /// The way out of its pages.
    pages: Arc<Pages>,
    policy: Arc<Mutex<Policy>>,
    /// Chrome's name for what its tabs belong to.
    context: String,
    tab: Tab,
}

/// The tab, and what happened in it since the last look.
#[derive(Debug, Default)]
struct Tab {
    /// Chrome's name for the tab and for its outermost frame.
    target: String,
    /// Chrome's name for our connection to the tab.
    session: String,
    /// Whether it has been sent to a page yet.
    used: bool,
    loaded: bool,
    /// It has asked a server for a page, and nothing has come yet. Until then Chrome keeps back
    /// every order to the tab.
    asks: bool,
    troubles: Lines,
    said: Lines,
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
        "--mute-audio",
        "--disable-speech-api",
        "--deny-permission-prompts",
        "--disable-breakpad",
        // The last one starts a program once Chrome is gone, which brings its folder back.
        "--disable-features=MediaRouter,DialMediaRouteProvider,MacAppCodeSignClone",
        // Not `--force-webrtc-ip-handling-policy`, which does nothing.
        "--webrtc-ip-handling-policy=disable_non_proxied_udp",
        // The proxy resolves names. Without the exception Chrome does not find the proxy.
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
        // Otherwise it goes straight to every address of this machine.
        "--proxy-bypass-list=<-loopback>",
        "--window-size=1280,800",
    ]
    .map(str::to_owned)
    .into();
    switches.push(format!("--proxy-server={proxy}"));
    switches
}

impl Chrome {
    /// Starts it and lets nobody use it before it has shown that it keeps to its proxy.
    pub(super) async fn start(
        seat: &Seat,
        program: &Path,
        switches: Vec<String>,
        pages: Arc<Pages>,
        policy: Arc<Mutex<Policy>>,
    ) -> Result<Self, Problem> {
        let (seat, program) = (seat.clone(), program.to_owned());
        let started = spawn_blocking(move || {
            let (to, from) = seat.start(&program, &switches)?;
            Pipe::new(to, from)
        });
        let pipe = match started.await {
            Ok(Ok(pipe)) => pipe,
            Ok(Err(error)) => return Err(said(format!("the browser did not start: {error}"))),
            Err(_) => return Err(Problem::Gone),
        };
        let mut chrome = Self {
            pipe,
            pages,
            policy,
            context: String::new(),
            tab: Tab::default(),
        };
        match chrome.set_up().await {
            Err(Problem::Gone) => return Err(said("the browser ended as soon as it had started")),
            other => other?,
        }
        chrome.check().await?;
        Ok(chrome)
    }

    async fn set_up(&mut self) -> Result<(), Problem> {
        let version = self.browser("Browser.getVersion", json!({})).await?;
        let product = text(&version, "/product");
        let major = product.split_once('/').map_or("", |(_, version)| version);
        let major = major.split('.').next().unwrap_or_default().parse();
        if !major.is_ok_and(|major: u32| major >= OLDEST) {
            return Err(said(format!(
                "the browser is too old: {product}. It has to be {OLDEST} or newer"
            )));
        }
        let documents = json!([{ "urlPattern": "*", "resourceType": "Document" }]);
        let gate = json!({ "handleAuthRequests": true, "patterns": documents });
        self.browser("Fetch.enable", gate).await?;
        let new_tabs = json!({
            "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true,
            "filter": [{ "type": "page" }],
        });
        self.browser("Target.setAutoAttach", new_tabs).await?;
        // Without `disposeOnDetach`: with it, 159 runs on for ever when its pipes close.
        let context = json!({
            "proxyServer": self.pages.address(), "proxyBypassList": "<-loopback>",
        });
        let made = self.browser("Target.createBrowserContext", context).await?;
        self.context = text(&made, "/browserContextId");
        let none =
            json!({ "behavior": "deny", "browserContextId": self.context, "eventsEnabled": true });
        self.browser("Browser.setDownloadBehavior", none).await?;
        self.new_tab().await
    }

    async fn new_tab(&mut self) -> Result<(), Problem> {
        self.tab = Tab::default();
        let blank = json!({ "url": "about:blank", "browserContextId": self.context });
        self.browser("Target.createTarget", blank).await?;
        let attached = async {
            while self.tab.session.is_empty() {
                let message = self.pipe.next().await?;
                self.hear(&message)?;
            }
            Ok::<_, Gone>(())
        };
        timeout(PATIENCE, attached)
            .await
            .map_err(|_| Problem::Gone)??;
        // An authenticator that holds nothing, instead of the one of this machine.
        for domain in ["Page", "Runtime", "Log", "Inspector", "WebAuthn"] {
            self.tab(&format!("{domain}.enable"), json!({})).await?;
        }
        let tell = json!({ "name": "piecrustStays", "executionContextName": "piecrust" });
        self.tab("Runtime.addBinding", tell).await?;
        let stay = json!({ "source": STAY, "worldName": "piecrust" });
        self.tab("Page.addScriptToEvaluateOnNewDocument", stay)
            .await?;
        self.tab("Runtime.runIfWaitingForDebugger", json!({}))
            .await?;
        Ok(())
    }

    /// Looks at the ways around the proxy that a version of Chrome may leave open: loopback, which
    /// it does not take for a proxy's business by itself, WebRTC, which has a way of its own, and
    /// what is no request at all. Chrome drops a switch that it does not know without a word.
    async fn check(&mut self) -> Result<(), Problem> {
        let goes_around = || said("this Chrome does not keep to PieCrust's limits");
        let (address, word) = self.pages.probe();
        let word = word.to_owned();
        let shown = match self.go(&address).await {
            Err(Problem::Said(_)) => String::new(),
            went => {
                went?;
                self.evaluate("document.body.innerText").await?
            }
        };
        if shown != word {
            return Err(goes_around());
        }
        // Neither does it when it opens what the profile forbids, a file or a program: the lists of
        // whoever manages this computer take the place of ours. No program has the second address.
        for address in ["file:///", "piecrust-check:"] {
            let to = json!({ "url": address });
            let refused = text(&self.tab("Page.navigate", to).await?, "/errorText");
            if refused != "net::ERR_BLOCKED_BY_ADMINISTRATOR" {
                return Err(goes_around());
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
        let found = self.evaluate(&script).await?;
        let nothing_came = trap
            .recv(&mut [0])
            .is_err_and(|error| error.kind() == std::io::ErrorKind::WouldBlock);
        if !found.is_empty() || !nothing_came {
            return Err(goes_around());
        }
        // No page of the agent's can go back to ours in a tab of its own.
        let ours = json!({ "targetId": self.tab.target });
        self.new_tab().await?;
        self.browser("Target.closeTarget", ours).await.map(drop)
    }

    /// The word of a page about itself.
    async fn evaluate(&mut self, expression: &str) -> Result<String, Problem> {
        let how = json!({ "expression": expression, "awaitPromise": true, "returnByValue": true });
        let seen = self.tab("Runtime.evaluate", how).await?;
        Ok(text(&seen, "/result/value"))
    }

    async fn browser(&mut self, method: &str, params: Value) -> Result<Value, Problem> {
        self.call(false, method, params).await
    }

    pub(super) async fn tab(&mut self, method: &str, params: Value) -> Result<Value, Problem> {
        self.call(true, method, params).await
    }

    /// Asks for something and hears everything else meanwhile. May be dropped anywhere: an answer
    /// that nobody waits for is no answer to anything.
    async fn call(&mut self, tab: bool, method: &str, params: Value) -> Result<Value, Problem> {
        let session = tab.then_some(self.tab.session.as_str());
        let id = self.pipe.order(session, method, params)?;
        let answer = async {
            loop {
                let mut message = self.pipe.next().await?;
                if message.get("id").and_then(Value::as_u64) != Some(id) {
                    self.hear(&message)?;
                    continue;
                }
                if message.get("error").is_some() {
                    let error = cut(&text(&message, "/error/message"), SHORT);
                    return Err(said(format!("the browser refused {method}: {error}")));
                }
                return Ok(message.get_mut("result").map_or(Value::Null, Value::take));
            }
        };
        match timeout(PATIENCE, answer).await {
            Ok(answer) => answer,
            Err(_) if tab && self.tab.asks => Err(said(SLOW)),
            Err(_) => Err(Problem::Gone),
        }
    }

    /// Waits for something else and hears Chrome meanwhile.
    pub(super) async fn meanwhile<T>(&mut self, other: impl Future<Output = T>) -> Result<T, Gone> {
        tokio::pin!(other);
        loop {
            tokio::select! {
                done = &mut other => return Ok(done),
                message = self.pipe.next() => self.hear(&message?)?,
            }
        }
    }

    pub(super) fn pages(&self) -> Arc<Pages> {
        Arc::clone(&self.pages)
    }

    /// Shows this address and waits until it is there.
    pub(super) async fn open(&mut self, address: &Address) -> Result<(), Problem> {
        self.tab.used = true;
        self.go(address.as_str()).await
    }

    async fn go(&mut self, address: &str) -> Result<(), Problem> {
        self.tab.loaded = false;
        let until = Instant::now() + PATIENCE;
        let went = self.tab("Page.navigate", json!({ "url": address })).await;
        if went == Err(said(SLOW)) {
            return Ok(());
        }
        let failed = text(&went?, "/errorText");
        if !failed.is_empty() {
            return Err(said(format!(
                "the page did not open: {}",
                cut(&failed, SHORT)
            )));
        }
        // A page may load for ever and show something all the same.
        if self.wait(until, |tab| tab.loaded).await? {
            self.settle().await?;
            // By then it may have gone on to another place.
            self.wait(until, |tab| tab.loaded).await?;
        }
        Ok(())
    }

    /// Whether the tab was like this before the time was over.
    async fn wait(&mut self, until: Instant, done: fn(&Tab) -> bool) -> Result<bool, Gone> {
        while !done(&self.tab) {
            let Ok(message) = timeout_at(until, self.pipe.next()).await else {
                return Ok(false);
            };
            self.hear(&message?)?;
        }
        Ok(true)
    }

    /// Waits a while for a server that has not said anything yet.
    pub(super) async fn arrive(&mut self) -> Result<(), Gone> {
        let until = Instant::now() + PATIENCE;
        self.wait(until, |tab| !tab.asks).await.map(drop)
    }

    pub(super) async fn settle(&mut self) -> Result<(), Gone> {
        let hear = self.meanwhile(std::future::pending::<()>());
        timeout(SETTLE, hear)
            .await
            .map_or(Ok(()), |gone| gone.map(drop))
    }

    /// What the page shows and what went wrong since the last look, and a picture in base64.
    pub(super) async fn look(
        &mut self,
        picture: bool,
    ) -> Result<(String, Option<String>), Problem> {
        if !self.tab.used {
            return Err(said("no page is open yet. Open one with browser_open"));
        }
        let which = json!({ "targetId": self.tab.target });
        let info = self.browser("Target.getTargetInfo", which).await?;
        if self.tab.asks {
            let address = cut(&text(&info, "/targetInfo/url"), 2048);
            return Ok((
                format!("address: {address}\n{SLOW}. Look again later.\n"),
                None,
            ));
        }
        let frames = self.tab("Page.getFrameTree", json!({})).await?;
        let title = text(&info, "/targetInfo/title");
        let mut page = format!(
            "address: {}\ntitle: {}\n",
            cut(&text(&info, "/targetInfo/url"), 2048),
            cut(&title, SHORT)
        );
        if !self.tab.loaded {
            page.push_str("The page is still loading.\n");
        }
        for (nth, (frame, at)) in frames_of(&frames).into_iter().enumerate() {
            let which = json!({ "frameId": frame });
            // It may be gone by now.
            let tree = match self.tab("Accessibility.getFullAXTree", which).await {
                Err(Problem::Said(_)) if nth > 0 => continue,
                tree => tree?,
            };
            page.push('\n');
            if nth > 0 {
                page.extend(["frame: ", &cut(&at, 2048), "\n"]);
            }
            elements(&tree, &mut page);
        }
        page.push('\n');
        // Chrome keeps frames of other sites apart, and the frames above do not name them.
        let apart = json!({ "filter": [{ "type": "iframe" }] });
        let apart = self.browser("Target.getTargets", apart).await?;
        let apart = apart.pointer("/targetInfos").and_then(Value::as_array);
        let mut left_out = Lines::default();
        for frame in apart.into_iter().flatten() {
            if text(frame, "/browserContextId") == self.context {
                left_out.add(&text(frame, "/url"));
            }
        }
        left_out.take("Frames of other sites, which are left out:", &mut page);
        let tab = &mut self.tab;
        tab.said.take("What the page asked for:", &mut page);
        tab.troubles.take("Errors since the last look:", &mut page);
        let undecided = self.pages.undecided();
        if !undecided.is_empty() {
            page.push_str("Hosts that are not open. browser_open asks the user for one:\n");
            undecided
                .iter()
                .for_each(|host| page.extend(["- ", host, "\n"]));
        }
        if !picture {
            return Ok((page, None));
        }
        let how = json!({ "format": "jpeg", "quality": 80 });
        let taken = self.tab("Page.captureScreenshot", how).await?;
        let picture = text(&taken, "/data");
        if picture.is_empty() || picture.len() > PICTURE {
            return Err(said("the picture is too large"));
        }
        Ok((page, Some(picture)))
    }

    /// Takes in what Chrome says by itself.
    pub(super) fn hear(&mut self, message: &Value) -> Result<(), Gone> {
        // What has none is about the browser, and otherwise about a tab, which may be closed.
        let session = message.get("sessionId").and_then(Value::as_str);
        if session.is_some_and(|session| session != self.tab.session) {
            return Ok(());
        }
        let of = |path: &str| text(message, &format!("/params{path}"));
        match message.get("method").and_then(Value::as_str) {
            Some("Fetch.requestPaused") => self.pass(message)?,
            Some("Fetch.authRequired") => {
                // Chrome asks for the proxy's password, or a server asks for the user's.
                let ours = of("/authChallenge/source") == "Proxy"
                    && of("/authChallenge/origin") == self.pages.address();
                let answer = if ours {
                    let (user, password) = self.pages.credentials();
                    let password = password.expose_secret();
                    json!({ "response": "ProvideCredentials", "username": user, "password": password })
                } else {
                    json!({ "response": "CancelAuth" })
                };
                let answer =
                    json!({ "requestId": of("/requestId"), "authChallengeResponse": answer });
                self.pipe.order(None, "Fetch.continueWithAuth", answer)?;
            }
            Some("Target.attachedToTarget") => {
                let (target, session) = (of("/targetInfo/targetId"), of("/sessionId"));
                if self.tab.session.is_empty() {
                    (self.tab.target, self.tab.session) = (target, session);
                } else {
                    // A window that a page opens. It stands still until the last order, and in this
                    // order it goes without having asked for anything.
                    let which = json!({ "targetId": target });
                    self.pipe.order(None, "Target.closeTarget", which)?;
                    let go_on = "Runtime.runIfWaitingForDebugger";
                    self.pipe.order(Some(&session), go_on, json!({}))?;
                }
            }
            Some("Target.detachedFromTarget") if of("/sessionId") == self.tab.session => {
                return Err(Gone);
            }
            Some("Inspector.targetCrashed") => return Err(Gone),
            // Frames in it load and go on their own. A request alone is no sign that the tab goes
            // anywhere: a link with `download` makes one too.
            Some("Page.frameStartedLoading") if of("/frameId") == self.tab.target => {
                (self.tab.asks, self.tab.loaded) = (true, false);
            }
            // Another place in the same page is such an end too, and no load.
            Some("Page.frameNavigated") if of("/frame/id") == self.tab.target => {
                self.tab.asks = false;
            }
            Some("Page.frameStoppedLoading") if of("/frameId") == self.tab.target => {
                self.tab.loaded = true;
                self.tab.asks = false;
            }
            Some("Runtime.bindingCalled") => {
                let line = format!("another program, which was not started: {}", of("/payload"));
                self.tab.said.add(&line);
            }
            Some("Page.windowOpen") => {
                let line = format!("a new window, which was not opened: {}", of("/url"));
                self.tab.said.add(&line);
            }
            Some("Browser.downloadWillBegin") => {
                let line = format!("a download, which was not made: {}", of("/url"));
                self.tab.said.add(&line);
            }
            Some("Page.javascriptDialogOpening") => {
                let kind = of("/type");
                // Not letting a page go would hold up what the agent asks for next.
                let accept = json!({ "accept": kind == "beforeunload" });
                let session = Some(self.tab.session.as_str());
                self.pipe
                    .order(session, "Page.handleJavaScriptDialog", accept)?;
                let line = format!("{kind}, which was dismissed: {}", of("/message"));
                self.tab.said.add(&line);
            }
            Some("Runtime.exceptionThrown") => {
                let thrown = of("/exceptionDetails/exception/description");
                let line = match thrown.is_empty() {
                    true => of("/exceptionDetails/text"),
                    false => thrown,
                };
                self.tab.troubles.add(&line);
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
                self.tab.troubles.add(&format!("console.error: {line}"));
            }
            Some("Log.entryAdded") if of("/entry/level") == "error" => {
                let line = format!("{} {}", of("/entry/text"), of("/entry/url"));
                self.tab.troubles.add(&line);
            }
            _ => {}
        }
        Ok(())
    }

    /// Lets the tab go where the listener lets it anyway, and otherwise keeps the page that it
    /// shows. What a frame in the page asks for is up to the listener alone.
    fn pass(&mut self, message: &Value) -> Result<(), Gone> {
        let request = text(message, "/params/requestId");
        let to = text(message, "/params/request/url");
        let whole_tab = text(message, "/params/frameId") == self.tab.target;
        let (own, _) = self.pages.probe();
        let refused = (whole_tab && to != own)
            .then(|| self.refuses(&to))
            .flatten();
        let Some(why) = refused else {
            let go_on = json!({ "requestId": request });
            return self
                .pipe
                .order(None, "Fetch.continueRequest", go_on)
                .map(drop);
        };
        let line = format!("another page, which was not opened: {to} ({why})");
        self.tab.said.add(&line);
        // This reason keeps the page. Others show an error in its place.
        let no = json!({ "requestId": request, "errorReason": "Aborted" });
        self.pipe.order(None, "Fetch.failRequest", no).map(drop)
    }

    fn refuses(&self, to: &str) -> Option<String> {
        match address(to) {
            Err(refusal) => Some(refusal.to_string()),
            Ok(address) => match address.place() {
                Place::Inside(_) => None,
                Place::Outside(host) => decide(&self.policy, &host.to_string())
                    .err()
                    .map(|denial| denied(&denial)),
            },
        }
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

fn text(message: &Value, path: &str) -> String {
    let text = message.pointer(path).and_then(Value::as_str);
    text.unwrap_or_default().to_owned()
}
