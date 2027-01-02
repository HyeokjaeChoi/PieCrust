//! What the user sees of the browser and does in it.
//!
//! One UI watches at a time. It gets pictures of the tab that is shown, and its keys and clicks
//! go into that tab. In a tab of the project **keys never go to a page outside**, because all of
//! those share their cookies with the tab of the agent: whoever logged in there would lend the
//! agent the account. The tabs of the web have cookies of their own.

use std::sync::Mutex;

use piecrust_core::Text;
use piecrust_policy::Policy;
use piecrust_protocol::browser::{
    Browser, Button, Caret, Copied, Cursor, Go, Held, Input, MAX_PICTURE, MAX_TYPED, Mark, Mouse,
    Picture, Tab as Shown, Taken, ToBrowser,
};
use piecrust_proxy::Way;
use serde_json::{Value, json};
use tokio::time::Instant;

use super::cdp::Gone;
use super::chrome::{
    ADDRESS, Chrome, PATIENCE, SHORT, State, Tab, What, is_outside, metrics, text,
};
use super::page::cut;
use super::tab::Page;

/// Orders of the user that a page may leave without an answer. A page that hangs takes none.
const MOST_UNANSWERED: usize = 50;
/// The characters of the name of a key.
const KEY: usize = 32;
/// Keys that are down at once.
const KEYS: usize = 16;

/// Where the page would write, what it says about the place of the mouse, and its title. It runs
/// in a world of its own, and the page can still say what it wants by its looks.
// ponytail: in a field of one line this is the place of the field and not of the caret, which the
// web does not tell. A copy of the field with the text before the caret would.
const PROBE: &str = "((x, y) => {
  const at = document.elementFromPoint(x, y), title = String(document.title).slice(0, 1000);
  const shape = at ? getComputedStyle(at).cursor : '';
  const cursor = shape === 'pointer' ? 'hand' : shape === 'text' || shape === 'auto' && at.isContentEditable ? 'text' : '';
  let focus = document.activeElement;
  while (focus?.shadowRoot?.activeElement) focus = focus.shadowRoot.activeElement;
  const kind = focus?.localName === 'input' ? focus.type : focus?.localName;
  const fields = ['textarea', 'iframe', 'text', 'search', 'email', 'url', 'tel', 'number'];
  if (!fields.includes(kind) && !focus?.isContentEditable) return [title, cursor];
  const lines = focus.isContentEditable && getSelection().rangeCount ? getSelection().getRangeAt(0).getClientRects() : [];
  const box = lines[0] ?? focus.getBoundingClientRect();
  return [title, cursor, box.left, box.top, box.height];
})";

/// The characters of the HTML of an element, and of what stands before it.
const HTML: usize = 2 << 10;
/// Whatever is at this place, however deep: its box, where it is in the page, and its HTML. What
/// nobody sees in the page is mostly not in there, and so is not said by the user either.
// ponytail: an `iframe` with a padding or a `transform` has its insides elsewhere.
const TAKE: &str = "((x, y) => {
  const all = ['id', 'class', 'role', 'name', 'type', 'href', 'aria-label', 'data-testid'];
  let at = document.elementFromPoint(x, y), left = 0, top = 0;
  for (let deep = 0; deep < 16; deep++) {
    let inner = at?.shadowRoot?.elementFromPoint(x - left, y - top);
    if (!inner && at?.contentDocument) {
      const box = at.getBoundingClientRect();
      left += box.left + at.clientLeft;
      top += box.top + at.clientTop;
      inner = at.contentDocument.elementFromPoint(x - left, y - top);
    }
    if (!inner || inner === at) break;
    at = inner;
  }
  if (!at) return null;
  const path = [];
  for (let one = at; one && path.length < 5; one = one.parentElement ?? one.getRootNode().host) {
    const [id, classes] = ['id', 'class'].map((name) => one.getAttribute(name)?.trim());
    path.unshift(one.localName + (id ? '#' + id : '') + (classes ? '.' + classes.replace(/\\s+/g, '.') : ''));
  }
  let html = '';
  const write = (node) => {
    if (html.length > LIMIT) return;
    if (node.nodeType === Node.TEXT_NODE) html += node.data.replace(/\\s+/g, ' ').replaceAll('<', '&lt;');
    if (node.nodeType !== Node.ELEMENT_NODE || /^(script|style|noscript|template)$/.test(node.localName)) return;
    const given = all.filter((name) => node.hasAttribute(name))
      .map((name) => ` ${name}=${JSON.stringify(node.getAttribute(name).slice(0, 200))}`);
    html += `<${node.localName}${given.join('')}>`;
    node.childNodes.forEach(write);
    if (!/^(input|img|br|hr)$/.test(node.localName)) html += `</${node.localName}>`;
  };
  write(at);
  const box = at.getBoundingClientRect();
  const [where, what] = [path.join(' > '), html].map((text) => text.slice(0, 2 * LIMIT));
  return [box.left + left, box.top + top, box.width, box.height, where, what, scrollX, scrollY];
})";

/// Why a key did not go anywhere.
pub(super) const SHARED: &str = "이 탭은 에이전트와 함께 써서 바깥 페이지에는 글을 넣지 않습니다. \
                      로그인은 웹 탭에서 하세요";
pub(super) const HANGS: &str = "페이지가 답하지 않습니다";

/// The UI that watches, and the points of its place for a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Watcher {
    pub(super) ui: u64,
    pub(super) size: (u16, u16),
}

#[derive(Debug, Default)]
pub(super) struct View {
    pub(super) watcher: Option<Watcher>,
    pub(super) shown: Option<u32>,
    /// The tab that Chrome sends pictures of.
    filmed: Option<u32>,
    /// The pictures that the UI is not done with: our number, and Chrome's.
    undrawn: Vec<(u64, i64)>,
    /// The number of the last picture.
    pub(super) last: u64,
    /// For the UI that watches, and none but the newest.
    pub(super) picture: Option<Picture>,
    pub(super) copied: Option<Copied>,
    pub(super) taken: Option<Taken>,
    /// The next press takes an element.
    pub(super) picks: bool,
    /// The one under the mouse.
    mark: Option<Mark>,
    /// Why something did not happen, until the user does something else, and the address if a tab
    /// of the web opens it.
    pub(super) notice: Option<(String, Option<String>)>,
    /// A window that the user opened in a page of theirs, and the kind of tab for it.
    pub(super) window: Option<(String, Way)>,
}

/// The keys and buttons of the user in one tab.
#[derive(Debug, Default)]
pub(super) struct Down {
    buttons: u8,
    at: (u16, u16),
    /// The number, the name and the place of each key.
    keys: Vec<(u8, String, String)>,
    writes: bool,
    pub(super) unanswered: usize,
    /// For when the windows of the page are gone.
    held: Vec<Input>,
    /// Asked where the caret is, and not told yet.
    probing: bool,
    /// Something has happened since.
    stale: bool,
}

impl Chrome {
    /// Somebody else watches from now on, or nobody.
    pub(super) fn watch(&self, watcher: Option<Watcher>) {
        let _gone_too = self.change(|state| state.watch(watcher));
    }

    /// The text that the user has selected in the page.
    pub(super) async fn selected(&self) -> String {
        let shown = |state: &mut State| Some(state.tab(state.view.shown?)?.number);
        let Some(number) = self.with(shown) else {
            return String::new();
        };
        let page = Page {
            chrome: self,
            number,
        };
        // The keys before it may be what selects, and Chrome answers a question before it has come
        // to them.
        let answered = |state: &State| match state.tab(number) {
            Some(tab) if tab.down.unanswered > 0 || !tab.down.held.is_empty() => None,
            _ => Some(()),
        };
        if self
            .wait(Instant::now() + PATIENCE, answered)
            .await
            .is_none()
        {
            return String::new();
        }
        // One more than what is copied, and not all of a page that has no end.
        let look = format!("String(getSelection()).slice(0, {})", MAX_TYPED + 1);
        page.evaluate(&look).await.unwrap_or_default()
    }

    /// The element at this place of the page that is shown.
    pub(super) async fn element(&self, x: u16, y: u16) -> Option<Taken> {
        let shown = |state: &mut State| {
            let tab = state.tab(state.view.shown?)?;
            let page = (tab.number, tab.pages);
            Some((page, tab.size, tab.address.clone(), take(tab, x, y)))
        };
        let ((number, nth), size, address, look) = self.with(shown)?;
        let page = Page {
            chrome: self,
            number,
        };
        let told = page.call("Runtime.evaluate", look).await.ok()?;
        let place = place_of(&told)?;
        let scrolled = |nth: usize| number_of(&told, nth).unwrap_or_default();
        let of = |nth: &str| cut(&text(&told, &format!("/result/value/{nth}")), HTML);
        let element = Text::new(&format!("{}\n{}", of("4"), of("5")));
        let jpeg = match in_sight(place, size) {
            Some(mark) => {
                // Counted from where the page begins, and not from what of it is seen.
                let (x, y) = (
                    i32::from(mark.x) + scrolled(6),
                    i32::from(mark.y) + scrolled(7),
                );
                let clip = json!({
                    "x": x, "y": y, "width": mark.width, "height": mark.height, "scale": 1,
                });
                let how = json!({ "format": "jpeg", "quality": 80, "clip": clip });
                page.call("Page.captureScreenshot", how).await.ok()
            }
            None => None,
        };
        let jpeg = jpeg.map(|jpeg| text(&jpeg, "/data"));
        // Otherwise it may be a picture of the next page.
        let still = |state: &mut State| Some(state.tab(number)?.pages == nth);
        self.with(still).filter(|still| *still)?;
        Some(Taken {
            address: Text::new(&cut(&address, ADDRESS)),
            element,
            jpeg: jpeg
                .filter(|jpeg| jpeg.len() <= MAX_PICTURE)
                .unwrap_or_default(),
        })
    }

    /// What the user wants of the tabs that are there. The rest takes its time and is done
    /// elsewhere.
    pub(super) fn obey(&self, order: ToBrowser) {
        let _gone_too = self.change(|state| match order {
            ToBrowser::Show(tab) if state.tab(tab).is_some_and(|tab| tab.ready) => {
                state.show(Some(tab))
            }
            ToBrowser::Close(tab) => state.close(tab),
            ToBrowser::Go(way) => state.go(way),
            ToBrowser::Reply(question, answer) => state.reply(question, answer),
            ToBrowser::Input(input) => state.input(input, &self.policy),
            ToBrowser::Drawn(number) => state.drawn(number),
            ToBrowser::Pick(on) => state.pick(on),
            _ => Ok(()),
        });
    }
}

impl State {
    fn watch(&mut self, watcher: Option<Watcher>) -> Result<(), Gone> {
        if self.view.watcher == watcher && watcher.is_some() {
            return Ok(());
        }
        self.view.watcher = watcher;
        (self.view.copied, self.view.taken) = (None, None);
        if watcher.is_none() {
            // Nobody would answer it.
            let asks = |tab: &&Tab| tab.dialog.is_some();
            let asking = self.tabs.iter().filter(asks).map(|tab| tab.number);
            for number in asking.collect::<Vec<_>>() {
                self.answer(number, None)?;
            }
        }
        self.film()
    }

    pub(super) fn show(&mut self, tab: Option<u32>) -> Result<(), Gone> {
        self.view.shown = tab;
        self.film()
    }

    /// Has pictures made of the tab that is shown if anybody watches, and of no other.
    fn film(&mut self) -> Result<(), Gone> {
        if self.view.picks {
            self.pick(false)?;
        }
        let focus = |of_agent: bool| json!({ "enabled": of_agent });
        if let Some(number) = self.view.filmed.take() {
            let (mut of_agent, mut let_go) = (false, Vec::new());
            if let Some(tab) = self.tab_mut(number) {
                of_agent = tab.of_agent;
                match tab.leaving.is_empty() {
                    true => let_go = tab.down.let_go(),
                    false => tab.down.hold(Input::LetGo),
                }
            }
            for (method, params) in let_go {
                self.order(Some(number), method, params, What::Nothing)?;
            }
            self.order(
                Some(number),
                "Page.stopScreencast",
                json!({}),
                What::Nothing,
            )?;
            // The agent uses its tab also when nobody looks. The others may rest.
            let method = "Emulation.setFocusEmulationEnabled";
            self.order(Some(number), method, focus(of_agent), What::Nothing)?;
        }
        self.view.undrawn.clear();
        self.view.picture = None;
        let (Some(watcher), Some(number)) = (self.view.watcher, self.view.shown) else {
            return Ok(());
        };
        self.view.filmed = Some(number);
        let Some(tab) = self.tab_mut(number) else {
            return Ok(());
        };
        if !tab.of_agent && tab.size != watcher.size {
            tab.size = watcher.size;
            let method = "Emulation.setDeviceMetricsOverride";
            self.order(
                Some(number),
                method,
                metrics(watcher.size, false),
                What::Nothing,
            )?;
        }
        let method = "Emulation.setFocusEmulationEnabled";
        self.order(Some(number), method, focus(true), What::Nothing)?;
        // Without limits of its own it takes them for much smaller ones.
        let how = json!({
            "format": "jpeg", "quality": 80, "maxFramesInFlight": 2,
            "maxWidth": 4096, "maxHeight": 4096,
        });
        self.order(Some(number), "Page.startScreencast", how, What::Nothing)
    }

    /// Chrome has a picture. It makes no more than two before it hears that they are drawn.
    pub(super) fn filmed(&mut self, number: u32, message: &Value) -> Result<(), Gone> {
        let theirs = message.pointer("/params/sessionId").and_then(Value::as_i64);
        let (Some(theirs), Some(tab)) = (theirs, self.tab(number)) else {
            return Ok(());
        };
        let (width, height) = tab.size;
        let jpeg = text(message, "/params/data");
        if self.view.filmed != Some(number) {
            return Ok(());
        }
        self.view.last += 1;
        self.view.undrawn.push((self.view.last, theirs));
        if jpeg.len() > MAX_PICTURE {
            return self.drawn(self.view.last);
        }
        self.view.picture = Some(Picture {
            number: self.view.last,
            tab: number,
            width,
            height,
            jpeg,
        });
        // Chrome does not say when a title changes. What changes with it to be seen does.
        self.probe(number)
    }

    /// The UI is done with this picture, and with those before it that it was not sent.
    fn drawn(&mut self, number: u64) -> Result<(), Gone> {
        let (done, left) = std::mem::take(&mut self.view.undrawn)
            .into_iter()
            .partition::<Vec<_>, _>(|(ours, _)| *ours <= number);
        self.view.undrawn = left;
        let filmed = self.view.filmed;
        for (_, theirs) in done {
            let which = json!({ "sessionId": theirs });
            self.order(filmed, "Page.screencastFrameAck", which, What::Nothing)?;
        }
        Ok(())
    }

    fn pick(&mut self, on: bool) -> Result<(), Gone> {
        let Some(number) = self.view.filmed else {
            return Ok(());
        };
        (self.view.picks, self.view.mark) = (on, None);
        self.probe(number)
    }

    /// Whether the user takes an element when they press a button now. They are done with picking
    /// then.
    pub(super) fn takes(&mut self) -> Result<bool, Gone> {
        let shown = self.view.shown.and_then(|number| self.tab(number));
        let takes = self.view.picks && shown.is_some_and(|tab| tab.dialog.is_none());
        if takes {
            self.pick(false)?;
        }
        Ok(takes)
    }

    fn go(&mut self, way: Go) -> Result<(), Gone> {
        let Some(tab) = self.view.shown.and_then(|number| self.tab(number)) else {
            return Ok(());
        };
        let number = tab.number;
        let entry = match way {
            Go::Back => tab.back,
            Go::Forward => tab.forward,
            Go::Reload => return self.reload(number),
            Go::Stop => {
                return self.order(Some(number), "Page.stopLoading", json!({}), What::Nothing);
            }
        };
        let Some(entry) = entry else {
            return Ok(());
        };
        let to = json!({ "entryId": entry });
        self.order(
            Some(number),
            "Page.navigateToHistoryEntry",
            to,
            What::Nothing,
        )
    }

    pub(super) fn reload(&mut self, number: u32) -> Result<(), Gone> {
        self.order(Some(number), "Page.reload", json!({}), What::Nothing)
    }

    fn reply(&mut self, question: u32, answer: Option<String>) -> Result<(), Gone> {
        let asked = |number| {
            let dialog = self.tab(number)?.dialog.as_ref()?;
            (dialog.number == question).then_some(number)
        };
        match self.view.shown.and_then(asked) {
            Some(number) => self.answer(number, answer),
            None => Ok(()),
        }
    }

    fn answer(&mut self, number: u32, answer: Option<String>) -> Result<(), Gone> {
        let asks = self.tab_mut(number).and_then(|tab| tab.dialog.take());
        if asks.is_none() {
            return Ok(());
        }
        let answer = json!({
            "accept": answer.is_some(), "promptText": cut(&answer.unwrap_or_default(), ADDRESS),
        });
        let method = "Page.handleJavaScriptDialog";
        self.order(Some(number), method, answer, What::Nothing)
    }

    /// Whether any part of what a tab shows is of somebody outside, and the agent has its cookies.
    pub(super) fn is_foreign(&self, number: u32, policy: &Mutex<Policy>) -> bool {
        let Some(tab) = self.tab(number) else {
            return true;
        };
        if tab.way == Way::Web {
            return false;
        }
        // One whose tab is not known may be in this one.
        let mut apart = self.frames.iter();
        let foreign_apart = apart.any(|(frame, (_, at))| {
            is_outside(at, policy) && self.tab_of(frame).is_none_or(|of| of == number)
        });
        let comes = tab.asks && is_outside(&tab.wanted, policy);
        tab.mixed || comes || is_outside(&tab.address, policy) || foreign_apart
    }

    /// Whether nothing that the user writes may get into this tab. Says so then.
    pub(super) fn withholds(&mut self, number: u32, policy: &Mutex<Policy>) -> bool {
        let foreign = self.is_foreign(number, policy);
        if foreign {
            let at = self.tab(number).map(|tab| tab.address.clone());
            let elsewhere = at.filter(|at| is_outside(at, policy) && at.starts_with("https:"));
            self.view.notice = Some((SHARED.to_owned(), elsewhere));
        }
        foreign
    }

    fn input(&mut self, input: Input, policy: &Mutex<Policy>) -> Result<(), Gone> {
        match self.view.shown {
            Some(number) => self.put(number, input, policy),
            None => Ok(()),
        }
    }

    /// A window of a page is gone. What the user has done in the page meanwhile gets there now, if
    /// it still may.
    pub(super) fn left(&mut self, session: &str, policy: &Mutex<Policy>) -> Result<(), Gone> {
        let opener = |tab: &&mut Tab| tab.leaving.iter().any(|window| window == session);
        let Some(tab) = self.tabs.iter_mut().find(opener) else {
            return Ok(());
        };
        tab.leaving.retain(|window| window != session);
        if !tab.leaving.is_empty() {
            return Ok(());
        }
        let number = tab.number;
        #[cfg(test)]
        {
            self.gone += 1;
        }
        for input in std::mem::take(&mut tab.down.held) {
            self.put(number, input, policy)?;
        }
        Ok(())
    }

    pub(super) fn put(
        &mut self,
        number: u32,
        input: Input,
        policy: &Mutex<Policy>,
    ) -> Result<(), Gone> {
        let writes = matches!(
            input,
            Input::Key { .. } | Input::Preedit(_) | Input::Commit(_)
        );
        if writes && self.withholds(number, policy) {
            return Ok(());
        }
        let picks = self.view.picks;
        let Some(tab) = self.tab_mut(number) else {
            return Ok(());
        };
        if tab.dialog.is_some() && input != Input::LetGo {
            return Ok(());
        }
        if let Input::Mouse {
            does: Mouse::Moves,
            x,
            y,
            ..
        } = input
            && picks
        {
            tab.down.at = (x, y);
            return self.probe(number);
        }
        let down = &mut tab.down;
        if down.unanswered + down.held.len() >= MOST_UNANSWERED && input != Input::LetGo {
            // The mouse may come by a page that is only busy.
            if !does_nothing(&input) {
                self.view.notice = Some((HANGS.to_owned(), None));
            }
            return Ok(());
        }
        // ponytail: what comes before Chrome tells of the window is lost, which are some
        // milliseconds. One input at a time, each after the answer to the last, would not be.
        if !tab.leaving.is_empty() {
            down.hold(input);
            return Ok(());
        }
        let orders = down.take(input);
        down.unanswered += orders.len();
        for (method, params) in orders {
            self.order(Some(number), method, params, What::Input)?;
        }
        Ok(())
    }

    /// Asks where the caret is now, what is under the mouse, and for the title.
    pub(super) fn probe(&mut self, number: u32) -> Result<(), Gone> {
        if self.view.filmed != Some(number) {
            return Ok(());
        }
        let picks = self.view.picks;
        let Some(tab) = self.tab_mut(number) else {
            return Ok(());
        };
        tab.down.stale = tab.down.probing;
        if tab.world.is_empty() || tab.down.probing {
            return Ok(());
        }
        tab.down.probing = true;
        let (x, y) = tab.down.at;
        let look = match picks {
            true => take(tab, x, y),
            false => ask(tab, &format!("{PROBE}({x}, {y})")),
        };
        self.order(Some(number), "Runtime.evaluate", look, What::Probe)
    }

    pub(super) fn probed(&mut self, number: u32, told: &Value) -> Result<(), Gone> {
        let picks = self.view.picks;
        let Some(tab) = self.tab_mut(number) else {
            return Ok(());
        };
        tab.down.probing = false;
        let stale = tab.down.stale;
        if picks {
            let size = tab.size;
            self.view.mark = place_of(told).and_then(|place| in_sight(place, size));
            return match stale {
                true => self.probe(number),
                false => Ok(()),
            };
        }
        let of = |nth: usize| told.pointer(&format!("/result/value/{nth}"));
        let point = |nth: usize| {
            let at = of(nth)?.as_f64()?.clamp(0.0, f64::from(u16::MAX));
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "it is in the bounds"
            )]
            Some(at as u16)
        };
        if let Some(title) = of(0).and_then(Value::as_str) {
            tab.title = cut(title, SHORT);
        }
        tab.cursor = match of(1).and_then(Value::as_str) {
            Some("hand") => Cursor::Hand,
            Some("text") => Cursor::Text,
            _ => Cursor::Arrow,
        };
        tab.caret = match (point(2), point(3), point(4)) {
            (Some(x), Some(y), Some(height)) => Some(Caret { x, y, height }),
            _ => None,
        };
        match stale {
            true => self.probe(number),
            false => Ok(()),
        }
    }

    /// Everything but the engine and who watches.
    pub(super) fn view(&self) -> Browser {
        let of = |text: &str, most: usize| Text::new(&cut(text, most));
        let tabs = self.tabs.iter().filter(|tab| tab.ready);
        let tabs = tabs.map(|tab| Shown {
            id: tab.number,
            of_agent: tab.of_agent,
            web: tab.way == Way::Web,
            title: of(&tab.title, SHORT),
            // Until the first page is there, where it is to come from.
            address: match tab.address.as_str() {
                "" | "about:blank" => of(&tab.wanted, ADDRESS),
                address => of(address, ADDRESS),
            },
            loading: !tab.loaded,
            back: tab.back.is_some(),
            forward: tab.forward.is_some(),
        });
        let (notice, elsewhere) = self.view.notice.clone().unzip();
        // One that is cut off would lead elsewhere.
        let elsewhere = elsewhere.flatten().filter(|to| to.len() <= ADDRESS);
        let mut view = Browser {
            tabs: tabs.collect(),
            shown: self.view.shown,
            notice: notice.map(|why| of(&why, ADDRESS)),
            elsewhere: elsewhere.map(|to| Text::new(&to)),
            picks: self.view.picks,
            mark: self.view.mark,
            ..Browser::default()
        };
        if let Some(tab) = self.view.shown.and_then(|number| self.tab(number)) {
            view.blocked = tab.blocked.iter().map(|host| Text::new(host)).collect();
            view.errors = tab.errors.iter().map(Text::new).collect();
            view.asks.clone_from(&tab.dialog);
            view.caret = tab.caret;
            view.cursor = tab.cursor;
        }
        view
    }
}

/// Asks this where our own scripts run in the page of the tab.
fn ask(tab: &Tab, script: &str) -> Value {
    json!({ "expression": script, "uniqueContextId": tab.world, "returnByValue": true })
}

fn take(tab: &Tab, x: u16, y: u16) -> Value {
    let script = TAKE.replace("LIMIT", &HTML.to_string());
    ask(tab, &format!("{script}({x}, {y})"))
}

/// The box that [`TAKE`] has found: its left side, its top, its width and its height.
fn place_of(told: &Value) -> Option<[i32; 4]> {
    let of = |nth| number_of(told, nth);
    Some([of(0)?, of(1)?, of(2)?, of(3)?])
}

/// The part of a box that a view of this size shows.
fn in_sight([left, top, width, height]: [i32; 4], size: (u16, u16)) -> Option<Mark> {
    let part = |from: i32, long: i32, most: u16| {
        let end = u16::try_from((from + long).clamp(0, most.into())).ok()?;
        let start = u16::try_from(from.clamp(0, most.into())).ok()?;
        end.checked_sub(start)
            .filter(|long| *long > 0)
            .map(|long| (start, long))
    };
    let ((x, width), (y, height)) = (part(left, width, size.0)?, part(top, height, size.1)?);
    Some(Mark {
        x,
        y,
        width,
        height,
    })
}

/// One of the numbers that a script of ours answers, in whole points.
fn number_of(told: &Value, nth: usize) -> Option<i32> {
    let number = told.pointer(&format!("/result/value/{nth}"))?.as_f64()?;
    #[expect(clippy::cast_possible_truncation, reason = "it is in the bounds")]
    Some(number.round().clamp(-1e8, 1e8) as i32)
}

impl Down {
    fn hold(&mut self, input: Input) {
        if input != Input::LetGo || self.held.last() != Some(&input) {
            self.held.push(input);
        }
    }

    /// What Chrome is told of this.
    fn take(&mut self, input: Input) -> Vec<(&'static str, Value)> {
        let (mouse, key) = ("Input.dispatchMouseEvent", "Input.dispatchKeyEvent");
        match input {
            Input::Mouse {
                does,
                x,
                y,
                button,
                clicks,
                held,
            } => {
                let (name, bit) = match button {
                    Button::Left => ("left", 1),
                    Button::Right => ("right", 2),
                    Button::Middle => ("middle", 4),
                };
                let kind = match does {
                    Mouse::Moves => "mouseMoved",
                    Mouse::Presses => "mousePressed",
                    Mouse::LetsGo => "mouseReleased",
                };
                match does {
                    Mouse::Moves => {}
                    Mouse::Presses => self.buttons |= bit,
                    // The page has not heard of the press.
                    Mouse::LetsGo if self.buttons & bit == 0 => return Vec::new(),
                    Mouse::LetsGo => self.buttons &= !bit,
                }
                self.at = (x, y);
                let name = if does == Mouse::Moves && self.buttons & bit == 0 {
                    "none"
                } else {
                    name
                };
                let event = json!({
                    "type": kind, "x": x, "y": y, "button": name, "buttons": self.buttons,
                    "clickCount": clicks.min(3), "modifiers": bits(held),
                });
                vec![(mouse, event)]
            }
            Input::Wheel {
                x,
                y,
                right,
                down,
                held,
            } => {
                let event = json!({
                    "type": "mouseWheel", "x": x, "y": y, "deltaX": right, "deltaY": down,
                    "modifiers": bits(held),
                });
                vec![(mouse, event)]
            }
            Input::Key {
                down,
                key: name,
                code,
                text,
                held,
            } => {
                if name.len() > KEY || code.len() > KEY || text.len() > KEY {
                    return Vec::new();
                }
                let number = code_of(&name, &code);
                let again = self.keys.iter().any(|(_, _, other)| *other == code);
                self.keys.retain(|(_, _, other)| *other != code);
                // Without `nativeVirtualKeyCode`, which makes the pictures stop.
                let mut event = json!({
                    "type": if down { "keyDown" } else { "keyUp" }, "key": name, "code": code,
                    "windowsVirtualKeyCode": number, "modifiers": bits(held),
                });
                if let (true, Some(event)) = (down, event.as_object_mut()) {
                    if !(held.ctrl || held.meta) {
                        let text = if number == 13 { "\r" } else { &text };
                        event.insert("text".to_owned(), json!(text));
                    }
                    event.insert("autoRepeat".to_owned(), json!(again));
                    let commands: Vec<&str> = command(number, held).into_iter().collect();
                    event.insert("commands".to_owned(), json!(commands));
                    // macOS does not say when a key comes up while ⌘ is down.
                    if self.keys.len() < KEYS && !held.meta {
                        self.keys.push((number, name, code));
                    }
                }
                vec![(key, event)]
            }
            Input::Preedit(text) => {
                if text.len() > MAX_TYPED {
                    return Vec::new();
                }
                self.writes = !text.is_empty();
                let end = text.encode_utf16().count();
                let event = json!({ "text": text, "selectionStart": end, "selectionEnd": end });
                vec![("Input.imeSetComposition", event)]
            }
            Input::Commit(text) => {
                if text.len() > MAX_TYPED {
                    return Vec::new();
                }
                self.writes = false;
                vec![("Input.insertText", json!({ "text": text }))]
            }
            Input::LetGo => self.let_go(),
        }
    }

    fn let_go(&mut self) -> Vec<(&'static str, Value)> {
        let (x, y) = self.at;
        let mut orders = Vec::new();
        for (name, bit) in [("left", 1), ("right", 2), ("middle", 4)] {
            if self.buttons & bit != 0 {
                self.buttons &= !bit;
                let event = json!({
                    "type": "mouseReleased", "x": x, "y": y, "button": name,
                    "buttons": self.buttons, "clickCount": 1,
                });
                orders.push(("Input.dispatchMouseEvent", event));
            }
        }
        for (number, key, code) in std::mem::take(&mut self.keys) {
            let event = json!({
                "type": "keyUp", "key": key, "code": code, "windowsVirtualKeyCode": number,
            });
            orders.push(("Input.dispatchKeyEvent", event));
        }
        if std::mem::take(&mut self.writes) {
            let nothing = json!({ "text": "", "selectionStart": 0, "selectionEnd": 0 });
            orders.push(("Input.imeSetComposition", nothing));
        }
        orders
    }
}

/// Whether the user only looks around with it.
pub(super) fn does_nothing(input: &Input) -> bool {
    let moves = matches!(
        input,
        Input::Mouse {
            does: Mouse::Moves,
            ..
        }
    );
    moves || matches!(input, Input::LetGo | Input::Wheel { .. })
}

fn bits(held: Held) -> u8 {
    let bit = |held: bool, bit: u8| if held { bit } else { 0 };
    bit(held.alt, 1) | bit(held.ctrl, 2) | bit(held.meta, 4) | bit(held.shift, 8)
}

/// The number that Windows gives a key and that pages read as `keyCode`. `key` is what it means
/// and `code` which one it is, by their names in the web.
pub(super) fn code_of(key: &str, code: &str) -> u8 {
    if let [letter @ (b'a'..=b'z' | b'A'..=b'Z')] = key.as_bytes() {
        return letter.to_ascii_uppercase();
    }
    let named = match key {
        "Backspace" => 8,
        "Tab" => 9,
        "Enter" => 13,
        "Shift" => 16,
        "Control" => 17,
        "Alt" => 18,
        "CapsLock" => 20,
        "Escape" => 27,
        " " => 32,
        "PageUp" => 33,
        "PageDown" => 34,
        "End" => 35,
        "Home" => 36,
        "ArrowLeft" => 37,
        "ArrowUp" => 38,
        "ArrowRight" => 39,
        "ArrowDown" => 40,
        "Insert" => 45,
        "Delete" => 46,
        "Meta" => 91,
        _ => 0,
    };
    if named != 0 {
        return named;
    }
    // A layout that has no Latin letters goes by the place of the key.
    let place = code
        .strip_prefix("Key")
        .or_else(|| code.strip_prefix("Digit"));
    if let Some([place]) = place.map(str::as_bytes) {
        return *place;
    }
    if let Some(Ok(number @ 1..=24)) = code.strip_prefix('F').map(str::parse::<u8>) {
        return 111 + number;
    }
    if let Some([digit @ b'0'..=b'9']) = code.strip_prefix("Numpad").map(str::as_bytes) {
        return 96 + (digit - b'0');
    }
    match code {
        "Semicolon" => 186,
        "Equal" => 187,
        "Comma" => 188,
        "Minus" => 189,
        "Period" => 190,
        "Slash" => 191,
        "Backquote" => 192,
        "BracketLeft" => 219,
        "Backslash" => 220,
        "BracketRight" => 221,
        "Quote" => 222,
        "NumpadMultiply" => 106,
        "NumpadAdd" => 107,
        "NumpadSubtract" => 109,
        "NumpadDecimal" => 110,
        "NumpadDivide" => 111,
        _ => 0,
    }
}

/// What macOS makes of some keys in a field. Chrome leaves it to the system, which does nothing
/// for a window that is not there. The other keys work by themselves.
fn command(number: u8, held: Held) -> Option<&'static str> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let Held {
        alt,
        ctrl,
        meta,
        shift,
    } = held;
    Some(match (number, meta, alt, ctrl, shift) {
        (b'A', true, false, false, false) => "selectAll",
        (b'Z', true, false, false, false) => "undo",
        (b'Z', true, false, false, true) => "redo",
        (8, true, false, false, _) => "deleteToBeginningOfLine",
        (37, true, false, false, false) => "moveToBeginningOfLine",
        (38, true, false, false, false) => "moveToBeginningOfDocument",
        (39, true, false, false, false) => "moveToEndOfLine",
        (40, true, false, false, false) => "moveToEndOfDocument",
        (37, true, false, false, true) => "moveToBeginningOfLineAndModifySelection",
        (38, true, false, false, true) => "moveToBeginningOfDocumentAndModifySelection",
        (39, true, false, false, true) => "moveToEndOfLineAndModifySelection",
        (40, true, false, false, true) => "moveToEndOfDocumentAndModifySelection",
        (37, false, true, false, true) => "moveWordLeftAndModifySelection",
        (39, false, true, false, true) => "moveWordRightAndModifySelection",
        (b'A', false, false, true, false) => "moveToBeginningOfParagraph",
        (b'E', false, false, true, false) => "moveToEndOfParagraph",
        (b'K', false, false, true, false) => "deleteToEndOfParagraph",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use piecrust_policy::path::PathFlavor;

    use super::super::chrome::Tab;
    use super::*;

    #[test]
    fn cp24_key_of_the_user_is_another_one_in_the_page() {
        for (key, code, number) in [
            ("a", "KeyA", 65),
            ("A", "KeyQ", 65),
            ("\u{3141}", "KeyA", 65),
            ("7", "Digit7", 55),
            ("&", "Digit7", 55),
            ("F1", "F1", 112),
            ("F24", "F24", 135),
            ("F25", "F25", 0),
            ("4", "Numpad4", 100),
            ("ArrowLeft", "Numpad4", 37),
            ("Enter", "NumpadEnter", 13),
            ("+", "NumpadAdd", 107),
            (" ", "Space", 32),
            (";", "Semicolon", 186),
            ("Meta", "MetaLeft", 91),
            ("Unidentified", "", 0),
        ] {
            assert_eq!(code_of(key, code), number, "{key} {code}");
        }
        let held = |alt, ctrl, meta, shift| Held {
            alt,
            ctrl,
            meta,
            shift,
        };
        for (number, held, does) in [
            (b'A', held(false, false, true, false), Some("selectAll")),
            (b'Z', held(false, false, true, true), Some("redo")),
            (
                37,
                held(false, false, true, false),
                Some("moveToBeginningOfLine"),
            ),
            (
                37,
                held(true, false, false, true),
                Some("moveWordLeftAndModifySelection"),
            ),
            (
                b'K',
                held(false, true, false, false),
                Some("deleteToEndOfParagraph"),
            ),
            (b'A', held(false, false, false, false), None),
            (37, held(false, false, false, false), None),
        ] {
            let does = does.filter(|_| cfg!(target_os = "macos"));
            assert_eq!(command(number, held), does, "{number}");
        }
    }

    fn key(down: bool, key: &str, text: &str, held: Held) -> Input {
        Input::Key {
            down,
            key: key.to_owned(),
            code: format!("Key{}", key.to_uppercase()),
            text: text.to_owned(),
            held,
        }
    }

    #[test]
    fn cp24_key_gets_to_an_outside_page_that_is_about_to_come() {
        let policy = "domains = ['open.example']";
        let policy = Policy::parse(policy, PathFlavor::Linux, |_| None).unwrap();
        let policy = Mutex::new(policy);
        let (inside, outside) = ("http://localhost:5173/", "https://open.example/login");
        for (asks, wanted, address, mixed, foreign) in [
            (false, "", inside, false, false),
            (true, inside, inside, false, false),
            (true, "https://not-open.example/", inside, false, false),
            (true, outside, inside, false, true),
            // It stayed where it was.
            (false, outside, inside, false, false),
            (false, "", outside, false, true),
            (false, "", inside, true, true),
        ] {
            let mut tab = Tab::default();
            (tab.asks, tab.mixed) = (asks, mixed);
            (tab.wanted, tab.address) = (wanted.to_owned(), address.to_owned());
            let mut state = State::default();
            state.tabs.push(tab);
            let case = format!("{asks} {wanted} {address} {mixed}");
            assert_eq!(state.is_foreign(0, &policy), foreign, "{case}");
        }
        // Where a page is may be an address that none of us would send: a backslash, a space, one
        // that has no end, or a host that cannot be read.
        let long = format!("{outside}#{}", "a".repeat(2100));
        let odd = [
            "https://open.example/login#\\",
            "https://open.example/login?next=a\\b",
            "https://open.example/login#a b",
            "blob:https://open.example/0b0e\\",
            "filesystem:https://open.example/temporary/a",
            "https://who@open.example/",
            &long,
        ];
        for at in odd {
            let mut tab = Tab::default();
            at.clone_into(&mut tab.address);
            let mut state = State::default();
            state.tabs.push(tab);
            assert!(state.is_foreign(0, &policy), "{at}");
        }
        // The same of a page inside stays inside, by each of its names and on any port.
        let own = [
            "http://localhost:5173/#\\",
            "http://127.0.0.1:5173/a b",
            "http://[::1]:5173/#\\",
            "http://localhost:6006/",
        ];
        for at in own {
            assert!(!is_outside(at, &policy), "{at}");
        }

        // A frame that Chrome keeps apart, in this tab or nobody knows where.
        for (around, at, foreign) in [
            ("tab", outside, true),
            ("tab", inside, false),
            ("tab", "", true),
            ("other", outside, false),
            ("nobody", outside, true),
            ("nobody", inside, false),
        ] {
            let mut state = State::default();
            for (number, target) in ["tab", "other"].into_iter().enumerate() {
                let mut tab = Tab::default();
                (tab.number, tab.target) = (u32::try_from(number).unwrap(), target.to_owned());
                inside.clone_into(&mut tab.address);
                state.tabs.push(tab);
            }
            let around = (around.to_owned(), "https://not-open.example/".to_owned());
            state.frames.insert("around".to_owned(), around);
            let frame = ("around".to_owned(), at.to_owned());
            state.frames.insert("frame".to_owned(), frame);
            assert_eq!(state.is_foreign(0, &policy), foreign, "{at}");
        }
    }

    /// The parts of an order that matter here.
    fn told(orders: Vec<(&'static str, Value)>) -> Vec<String> {
        let of = |(method, event): (&str, Value)| {
            let mut words = vec![method.replace("Input.", "")];
            for part in ["type", "key", "text", "button", "buttons", "autoRepeat"] {
                let part = event.get(part).filter(|part| **part != json!(false));
                words.extend(part.map(|part| part.to_string().replace('"', "")));
            }
            words.join(" ")
        };
        orders.into_iter().map(of).collect()
    }

    #[test]
    fn cp24_key_or_button_stays_down_in_a_page() {
        let mut down = Down::default();
        let mouse = |does, button| Input::Mouse {
            does,
            x: 1,
            y: 2,
            button,
            clicks: 1,
            held: Held::default(),
        };
        let shortcut = Held {
            meta: true,
            ..Held::default()
        };
        for (input, expected) in [
            (
                mouse(Mouse::Moves, Button::Left),
                "dispatchMouseEvent mouseMoved none 0",
            ),
            (
                mouse(Mouse::Presses, Button::Left),
                "dispatchMouseEvent mousePressed left 1",
            ),
            (
                mouse(Mouse::Moves, Button::Left),
                "dispatchMouseEvent mouseMoved left 1",
            ),
            (
                mouse(Mouse::Presses, Button::Right),
                "dispatchMouseEvent mousePressed right 3",
            ),
            (
                mouse(Mouse::LetsGo, Button::Left),
                "dispatchMouseEvent mouseReleased left 2",
            ),
            (
                key(true, "a", "a", Held::default()),
                "dispatchKeyEvent keyDown a a",
            ),
            (
                key(true, "a", "a", Held::default()),
                "dispatchKeyEvent keyDown a a true",
            ),
            (key(true, "b", "b", shortcut), "dispatchKeyEvent keyDown b"),
            (
                Input::Preedit("\u{d55c}".to_owned()),
                "imeSetComposition \u{d55c}",
            ),
        ] {
            assert_eq!(told(down.take(input)), [expected]);
        }
        let all = [
            "dispatchMouseEvent mouseReleased right 0",
            "dispatchKeyEvent keyUp a",
            "imeSetComposition ",
        ];
        assert_eq!(told(down.take(Input::LetGo)), all);
        assert_eq!(told(down.take(Input::LetGo)), [""; 0]);

        // Nothing that no key and no clipboard of a UI of ours has.
        let long = "x".repeat(MAX_TYPED + 1);
        for input in [
            key(true, &"x".repeat(KEY + 1), "", Held::default()),
            key(true, "x", &"x".repeat(KEY + 1), Held::default()),
            Input::Preedit(long.clone()),
            Input::Commit(long),
        ] {
            assert_eq!(told(down.take(input)), [""; 0]);
        }
    }
}
