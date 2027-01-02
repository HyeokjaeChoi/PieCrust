//! A tab as somebody uses it who waits for what comes of it: the agent, and the check at the start.

use std::collections::HashMap;
use std::time::Duration;

use piecrust_policy::browser::{Act, Address};
use serde_json::{Value, json};
use tokio::time::{Instant, sleep_until};

use super::cdp::Gone;
use super::chrome::{
    ADDRESS, Chrome, HEIGHT, PATIENCE, Problem, SHORT, SLOW, State, WIDTH, WORLD, said, text,
};
use super::page::{Lines, cut, elements, frames_of};
use super::panel::code_of;

/// What a page does right after it has loaded is a part of it.
const SETTLE: Duration = Duration::from_millis(300);
/// The points that the agent scrolls at once.
const STEP: i32 = 600;
/// The bytes of a picture in base64.
const PICTURE: usize = 4 << 20;

/// Makes room for a text in the field that this is, or puts it in where nobody can type it. It runs
/// in a world of its own, where a page cannot have put something else in the place of its words.
const FILL: &str = "function (text) {
  const kind = this.localName === 'input' ? this.type : this.localName;
  const tell = () => { for (const what of ['input', 'change']) this.dispatchEvent(new Event(what, { bubbles: true })); };
  if (this.disabled || this.readOnly) return 'it cannot be changed';
  if (kind === 'select') {
    const all = [...this.options], one = all.find((option) => option.label === text) ?? all.find((option) => option.value === text);
    if (!one) return 'it has no such option';
    one.selected = true; tell(); return 'done';
  }
  if (['date', 'time', 'datetime-local', 'month', 'week', 'color', 'range'].includes(kind)) {
    const before = this.value;
    this.value = text;
    if (this.value !== text) { this.value = before; return `this is no value for a field of the kind ${kind}`; }
    tell(); return 'done';
  }
  if (['checkbox', 'radio', 'button', 'submit', 'reset', 'image', 'file', 'hidden'].includes(kind)) return 'nothing can be typed into it';
  if (kind !== 'input' && !('select' in this) && !this.isContentEditable) return 'nothing can be typed into it';
  this.focus();
  if ('select' in this) this.select(); else getSelection().selectAllChildren(this);
  return 'type';
}";

/// One tab. It may be closed by now, and then every order says so.
#[derive(Debug)]
pub(super) struct Page<'a> {
    pub(super) chrome: &'a Chrome,
    pub(super) number: u32,
}

impl Page<'_> {
    pub(super) async fn call(&self, method: &str, params: Value) -> Result<Value, Problem> {
        self.chrome.call(Some(self.number), method, params).await
    }

    /// What a script says that the page can see and change.
    pub(super) async fn evaluate(&self, script: &str) -> Result<String, Problem> {
        let look = json!({ "expression": script, "awaitPromise": true, "returnByValue": true });
        let told = self.call("Runtime.evaluate", look).await?;
        Ok(text(&told, "/result/value"))
    }

    /// Shows this address and waits until it is there.
    pub(super) async fn open(&self, address: &Address) -> Result<(), Problem> {
        self.go(address.as_str()).await
    }

    pub(super) async fn go(&self, address: &str) -> Result<(), Problem> {
        let until = Instant::now() + self.chrome.patience();
        self.chrome.with(|state| {
            if let Some(tab) = state.tab_mut(self.number) {
                tab.loaded = false;
            }
        });
        let went = self.call("Page.navigate", json!({ "url": address })).await;
        if went == Err(said(SLOW)) {
            return Ok(());
        }
        let failed = text(&went?, "/errorText");
        if !failed.is_empty() {
            let failed = cut(&failed, SHORT);
            return Err(said(format!("the page did not open: {failed}")));
        }
        self.load(until).await
    }

    /// Waits until the page is there. One may load for ever and show something all the same.
    async fn load(&self, until: Instant) -> Result<(), Problem> {
        let there = |state: &State| match state.tab(self.number) {
            Some(tab) => tab.loaded.then_some(Ok(())),
            None => Some(Err(Problem::Gone)),
        };
        if let Some(is) = self.chrome.wait(until, there).await {
            is?;
            self.settle().await;
            // By then it may have gone on to another place.
            self.chrome.wait(until, there).await.transpose()?;
        }
        Ok(())
    }

    pub(super) async fn settle(&self) {
        sleep_until(Instant::now() + SETTLE).await;
    }

    /// Waits a while for a server that has not said anything yet.
    pub(super) async fn arrive(&self) {
        let there = |state: &State| match state.tab(self.number) {
            Some(tab) if tab.asks => None,
            _ => Some(()),
        };
        self.chrome.wait(Instant::now() + PATIENCE, there).await;
    }

    /// Uses the page as a user would, and waits for what comes of it.
    pub(super) async fn act(&self, act: &Act) -> Result<(), Problem> {
        // Beside a window of its own the page would not hear of it.
        let alone = |state: &State| match state.tab(self.number) {
            Some(tab) if !tab.leaving.is_empty() => None,
            _ => Some(()),
        };
        self.chrome.wait(Instant::now() + PATIENCE, alone).await;
        match act {
            Act::Click(element) => {
                let (node, _) = self.element(*element)?;
                let gone = |_| said(format!("e{element} is gone or cannot be seen. Look again"));
                self.call("DOM.scrollIntoViewIfNeeded", node.clone())
                    .await
                    .map_err(gone)?;
                let quads = self.call("DOM.getContentQuads", node).await.map_err(gone)?;
                let (x, y) = middle(&quads).ok_or_else(|| gone(Problem::Gone))?;
                self.mouse("mouseMoved", x, y, json!({})).await?;
                let left = json!({ "button": "left", "clickCount": 1 });
                self.mouse("mousePressed", x, y, left.clone()).await?;
                self.mouse("mouseReleased", x, y, left).await?;
            }
            Act::Type { element, text } => self.fill(*element, text).await?,
            Act::Press(name) => self.press(name).await?,
            Act::Scroll { down } => {
                let way = json!({ "deltaX": 0, "deltaY": if *down { STEP } else { -STEP } });
                let (x, y) = (f64::from(WIDTH) / 2.0, f64::from(HEIGHT) / 2.0);
                self.mouse("mouseWheel", x, y, way).await?;
            }
        }
        self.settle().await;
        let loads = |state: &mut State| state.tab(self.number).is_some_and(|tab| !tab.loaded);
        match self.chrome.with(loads) {
            true => self.load(Instant::now() + PATIENCE).await,
            false => Ok(()),
        }
    }

    /// Chrome's name for an element, and for the frame that it is in.
    fn element(&self, number: u32) -> Result<(Value, String), Problem> {
        let frame = |state: &mut State| state.tab(self.number)?.elements.get(&number).cloned();
        match self.chrome.with(frame) {
            Some(frame) => Ok((json!({ "backendNodeId": number }), frame)),
            None => Err(said(format!(
                "there is no e{number} on the page. Look again"
            ))),
        }
    }

    async fn mouse(&self, kind: &str, x: f64, y: f64, more: Value) -> Result<(), Problem> {
        let mut event = json!({ "type": kind, "x": x, "y": y });
        if let (Some(event), Value::Object(more)) = (event.as_object_mut(), more) {
            event.extend(more);
        }
        self.call("Input.dispatchMouseEvent", event).await.map(drop)
    }

    async fn press(&self, name: &str) -> Result<(), Problem> {
        let (key, text) = match name {
            "Space" => (" ", " "),
            "Enter" => (name, "\r"),
            _ => (name, ""),
        };
        // Without `nativeVirtualKeyCode`, which makes pictures of a page stop.
        let mut event = json!({
            "type": "keyDown", "key": key, "code": name, "text": text,
            "windowsVirtualKeyCode": code_of(key, name),
        });
        self.call("Input.dispatchKeyEvent", event.clone()).await?;
        if let Some(event) = event.as_object_mut() {
            event.insert("type".to_owned(), json!("keyUp"));
            event.remove("text");
        }
        self.call("Input.dispatchKeyEvent", event).await.map(drop)
    }

    async fn fill(&self, element: u32, words: &str) -> Result<(), Problem> {
        let (mut node, frame) = self.element(element)?;
        let world = json!({ "frameId": frame, "worldName": WORLD });
        let gone = |_| said(format!("e{element} is gone. Look again"));
        let world = self.call("Page.createIsolatedWorld", world).await;
        let world = world.map_err(gone)?;
        if let Some(node) = node.as_object_mut() {
            let world = world.get("executionContextId").cloned();
            node.insert(
                "executionContextId".to_owned(),
                world.unwrap_or(Value::Null),
            );
        }
        let node = self.call("DOM.resolveNode", node).await.map_err(gone)?;
        let call = json!({
            "objectId": text(&node, "/object/objectId"), "functionDeclaration": FILL,
            "arguments": [{ "value": words }], "returnByValue": true,
        });
        let done = self.call("Runtime.callFunctionOn", call).await?;
        match text(&done, "/result/value").as_str() {
            "done" => Ok(()),
            "type" if words.is_empty() => self.press("Backspace").await,
            "type" => {
                let words = json!({ "text": words });
                self.call("Input.insertText", words).await.map(drop)
            }
            why => Err(said(cut(why, SHORT))),
        }
    }

    /// What the page shows and what went wrong since the last look, and a picture in base64.
    pub(super) async fn look(&self, picture: bool) -> Result<(String, Option<String>), Problem> {
        let until = Instant::now() + PATIENCE;
        loop {
            match self.read(picture).await {
                // Chrome refuses while the next page takes the place of this one.
                Err(Problem::Said(_)) if Instant::now() < until => self.settle().await,
                Ok((_, Some(picture))) if picture.is_empty() || picture.len() > PICTURE => {
                    return Err(said("the picture is too large"));
                }
                seen => return seen,
            }
        }
    }

    async fn read(&self, picture: bool) -> Result<(String, Option<String>), Problem> {
        let now = |state: &mut State| {
            let tab = state.tab(self.number)?;
            Some((tab.asks, tab.loaded, tab.wanted.clone(), tab.pages))
        };
        let (asks, loaded, wanted, nth) = self.chrome.with(now).ok_or(Problem::Gone)?;
        if asks {
            let address = cut(&wanted, ADDRESS);
            return Ok((
                format!("address: {address}\n{SLOW}. Look again later.\n"),
                None,
            ));
        }
        let history = self.call("Page.getNavigationHistory", json!({})).await?;
        let at = history.get("currentIndex").and_then(Value::as_u64);
        let at = |what: &str| text(&history, &format!("/entries/{}/{what}", at.unwrap_or(0)));
        let mut page = format!(
            "address: {}\ntitle: {}\n",
            cut(&at("url"), ADDRESS),
            cut(&at("title"), SHORT)
        );
        if !loaded {
            page.push_str("The page is still loading.\n");
        }
        let frames = self.call("Page.getFrameTree", json!({})).await?;
        let mut found = HashMap::new();
        for (nth, (frame, at)) in frames_of(&frames).into_iter().enumerate() {
            let which = json!({ "frameId": frame });
            // It may be gone by now.
            let tree = match self.call("Accessibility.getFullAXTree", which).await {
                Err(Problem::Said(_)) if nth > 0 => continue,
                tree => tree?,
            };
            page.push('\n');
            if nth > 0 {
                page.extend(["frame: ", &cut(&at, ADDRESS), "\n"]);
            }
            let numbers = elements(&tree, &mut page).into_iter();
            found.extend(numbers.map(|number| (number, frame.clone())));
        }
        page.push('\n');
        let picture = match picture {
            true => {
                let how = json!({ "format": "jpeg", "quality": 80 });
                let taken = self.call("Page.captureScreenshot", how).await?;
                Some(text(&taken, "/data"))
            }
            false => None,
        };
        // Said only once, and so after everything that can fail.
        self.chrome.change(|state| {
            // Chrome keeps frames of other sites apart, and the frames above do not name them.
            let mut left_out = Lines::default();
            for address in state.apart(self.number) {
                left_out.add(address);
            }
            left_out.take("Frames of other sites, which are left out:", &mut page);
            let Some(tab) = state.tab_mut(self.number) else {
                return Ok(());
            };
            // In the next page they may mean something else.
            if tab.pages == nth {
                tab.elements = found;
            }
            tab.said.take("What the page asked for:", &mut page);
            tab.troubles.take("Errors since the last look:", &mut page);
            if !tab.blocked.is_empty() {
                page.push_str("Hosts that are not open. browser_open asks the user for one:\n");
                let hosts = tab.blocked.iter();
                hosts.for_each(|host| page.extend(["- ", host, "\n"]));
            }
            Ok::<_, Gone>(())
        })?;
        Ok((page, picture))
    }
}

/// The middle of the first part of an element that has a size, where a click meets it.
fn middle(quads: &Value) -> Option<(f64, f64)> {
    let quads = quads.get("quads")?.as_array()?;
    quads.iter().find_map(|quad| {
        let quad: Option<Vec<f64>> = quad.as_array()?.iter().map(Value::as_f64).collect();
        let [ax, ay, bx, by, cx, cy, dx, dy] = <[f64; 8]>::try_from(quad?).ok()?;
        let size =
            (ax * by - bx * ay) + (bx * cy - cx * by) + (cx * dy - dx * cy) + (dx * ay - ax * dy);
        (size.abs() >= 1.0).then_some(((ax + bx + cx + dx) / 4.0, (ay + by + cy + dy) / 4.0))
    })
}
