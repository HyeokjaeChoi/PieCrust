//! The place of the page: the picture of it, and what the pointer, the keyboard and the input
//! method do there. All places and sizes that go out are in points of the page.

use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::thread;

use piecrust_client::attach::{Upload, image_type};
use piecrust_client::browser::{
    Button, Cursor as PageCursor, Held, Input, MAX_PICTURE, MAX_TYPED, Mouse, Picture, SIDES,
    ToBrowser,
};
use piecrust_core::Text;

use super::{BODY, Page};
use crate::shared::kit::{
    Cursor, Drag, El, Ime, Key, KeyEvent, Kit, Mods, Phase, Pixels, PointerButton, PointerEvent,
    Raw, SurfaceFit, Tx, Waker, WheelEvent, col, dom_code, dom_key, el, page_picture,
};
use crate::shared::{Port, Request};

/// A size is said once it has lasted this long.
const SETTLES: f64 = 0.2;
/// Points of the outline around the element that is picked.
const MARK: f32 = 2.0;
const CUT: &str = "길어서 앞의 32 KiB만 넣었습니다";

#[derive(Default)]
pub(super) struct Screen {
    waker: Option<Waker>,
    /// The size of the place in points, as the last layout had it.
    place: Option<(f32, f32)>,
    /// What was last said with `Watch`: `None` while this window does not watch.
    watching: Option<(u16, u16)>,
    /// A new size, and when it is said if it stays.
    settles: Option<((u16, u16), f64)>,
    /// An approval card was open at the last look.
    covered: bool,
    picture: Option<Shown>,
    decoding: Option<Job>,
    /// The newest picture that waits for the one before it.
    waiting: Option<Picture>,
    /// Numbers of pictures whose `Drawn` is to be said.
    done: Vec<u64>,
    /// Something may be down at the page.
    holds: bool,
    /// The button of the drag that goes on.
    pressed: Option<Button>,
    /// The last move since the last look: a move for each event would be too many.
    moved: Option<Input>,
    /// What is left of the wheel below a whole point.
    rest: (f32, f32),
    /// Keys that the page heard go down, by their code, or their name where there is none.
    down: Vec<String>,
    composing: bool,
    focused: bool,
    /// The answer to a copy is waited for. `true` if it is a cut.
    cutting: Option<bool>,
}

struct Shown {
    tab: u32,
    /// The size of the page in points. The picture has more pixels.
    size: (u16, u16),
    pixels: Pixels,
    /// What the pixels were read from.
    jpeg: Vec<u8>,
}

struct Job {
    number: u64,
    tab: u32,
    size: (u16, u16),
    read: Receiver<Option<(Vec<u8>, Raw)>>,
}

/// What the rest of the window says of the panel.
pub(super) struct Sight {
    pub(super) seen: bool,
    /// An approval card is open.
    pub(super) covered: bool,
    /// Another window watches.
    pub(super) elsewhere: bool,
    pub(super) shown: Option<u32>,
}

impl Screen {
    pub(super) fn wakes(&mut self, waker: Waker) {
        self.waker = Some(waker);
    }

    /// For another session: only what is this window's own stays.
    pub(super) fn forgotten(self) -> Self {
        Self {
            waker: self.waker,
            place: self.place,
            ..Self::default()
        }
    }

    pub(super) fn sized(&mut self, width: f32, height: f32) {
        self.place = Some((width, height));
    }

    pub(super) fn is_focused(&self) -> bool {
        self.focused
    }

    /// Whether this window has said `Watch`, and no `Leave` after it.
    pub(super) fn watches(&self) -> bool {
        self.watching.is_some()
    }

    /// Another window watches, or the link is gone.
    pub(super) fn unwatched(&mut self) {
        self.watching = None;
        self.settles = None;
    }

    /// The user is not at the page any more: what was to be copied from it comes too late.
    pub(super) fn forgets_copy(&mut self) {
        self.cutting = None;
    }

    pub(super) fn watch_here(&mut self) -> Option<ToBrowser> {
        let size = self.size()?;
        self.watching = Some(size);
        self.holds = true;
        Some(watch(size))
    }

    fn size(&self) -> Option<(u16, u16)> {
        // The float cast saturates, and the range is within the number's.
        let side = |points: f32| (points as u16).clamp(*SIDES.start(), *SIDES.end());
        self.place
            .map(|(width, height)| (side(width), side(height)))
    }

    /// Everything that is down at the page comes up, once.
    fn let_go(&mut self) -> Option<Input> {
        self.moved = None;
        self.pressed = None;
        self.down.clear();
        std::mem::take(&mut self.holds).then_some(Input::LetGo)
    }

    /// Returns what the browser is to hear, and whether the window is to be drawn again.
    pub(super) fn follow(&mut self, sight: Sight, now: f64, tx: &mut Tx) -> (Vec<ToBrowser>, bool) {
        let mut say = Vec::new();
        // Under a card the page is not there, and its place has the keyboard no more. rune does
        // not say so for an element that is gone.
        let focused = !sight.covered && tx.focus_within(BODY);
        let moved = std::mem::replace(&mut self.focused, focused) != focused;
        let was = std::mem::replace(&mut self.covered, sight.covered);
        let card = sight.covered && !was;
        if card {
            self.composing = false;
        }
        // One, whoever sees it first: since a `Watch` something may be down at the page.
        if card || moved && !focused {
            self.forgets_copy();
            say.extend(self.let_go().map(ToBrowser::Input));
        }
        say.extend(self.moved.take().map(ToBrowser::Input));
        match (sight.seen, self.size(), self.watching) {
            (false, _, Some(_)) => {
                say.extend(self.let_go().map(ToBrowser::Input));
                say.push(ToBrowser::Leave);
                self.unwatched();
            }
            (true, Some(_), None) if !sight.elsewhere => {
                say.extend(self.watch_here());
            }
            (true, Some(size), Some(said)) if said != size => {
                let due = match self.settles {
                    Some((to, due)) if to == size => due,
                    _ => now + SETTLES,
                };
                if now >= due {
                    say.extend(self.watch_here());
                    self.settles = None;
                } else {
                    self.settles = Some((size, due));
                    tx.wake_at(due);
                }
            }
            _ => self.settles = None,
        }
        self.read(sight.shown);
        say.extend(self.done.drain(..).map(ToBrowser::Drawn));
        let changed = moved || !say.is_empty();
        (say, changed)
    }

    pub(super) fn arrived(&mut self, picture: Picture) {
        if self.decoding.is_none() {
            self.decode(picture);
        } else if let Some(older) = self.waiting.replace(picture) {
            self.done.push(older.number);
        }
    }

    /// Off the thread of the window: a picture of a page takes a while.
    fn decode(&mut self, picture: Picture) {
        let Picture {
            number,
            tab,
            width,
            height,
            jpeg,
        } = picture;
        let (send, read) = sync_channel(1);
        let waker = self.waker.clone();
        thread::spawn(move || {
            // The window may have gone.
            send.send(decoded(jpeg)).ok();
            if let Some(waker) = waker {
                waker();
            }
        });
        self.decoding = Some(Job {
            number,
            tab,
            size: (width, height),
            read,
        });
    }

    /// Takes the picture that has been read, if one has.
    fn read(&mut self, shown: Option<u32>) {
        let read = match self.decoding.as_ref().map(|job| job.read.try_recv()) {
            None | Some(Err(TryRecvError::Empty)) => return,
            Some(read) => read.ok().flatten(),
        };
        let Some(job) = self.decoding.take() else {
            return;
        };
        let (width, height) = job.size;
        let read = read.filter(|_| Some(job.tab) == shown && width > 0 && height > 0);
        if let Some((jpeg, (pixels_wide, pixels_high, rgba))) = read {
            match &mut self.picture {
                Some(picture) => {
                    picture.pixels.set(pixels_wide, pixels_high, rgba);
                    picture.tab = job.tab;
                    picture.size = job.size;
                    picture.jpeg = jpeg;
                }
                None => {
                    self.picture = Some(Shown {
                        tab: job.tab,
                        size: job.size,
                        pixels: Pixels::from_rgba(pixels_wide, pixels_high, rgba),
                        jpeg,
                    });
                }
            }
        }
        self.done.push(job.number);
        if let Some(next) = self.waiting.take() {
            self.decode(next);
        }
    }

    /// The picture of this tab, the points of the window for one of its page, and where it begins
    /// in the place: the agent's page keeps its size, which may be another one.
    fn drawn(&self, tab: Option<u32>) -> Option<(&Shown, f32, f32)> {
        let picture = self
            .picture
            .as_ref()
            .filter(|shown| Some(shown.tab) == tab)?;
        let (width, height) = self.place?;
        let (wide, high) = picture.size;
        let scale = (width / f32::from(wide))
            .min(height / f32::from(high))
            .min(1.0);
        // In the middle, and on a whole point.
        let left = ((width - f32::from(wide) * scale) / 2.0).floor().max(0.0);
        Some((picture, scale, left))
    }

    /// The picture of this tab that is drawn, as it came.
    pub(super) fn drawn_jpeg(&self, tab: u32) -> Option<&[u8]> {
        let (picture, ..) = self.drawn(Some(tab))?;
        Some(&picture.jpeg)
    }

    /// Where in the page a place of the window is. What is outside is at its edge.
    fn point(&self, tab: Option<u32>, x: f32, y: f32) -> Option<(u16, u16)> {
        let (picture, scale, left) = self.drawn(tab)?;
        let to =
            |at: f32, side: u16| (at / scale).clamp(0.0, f32::from(side.saturating_sub(1))) as u16;
        Some((to(x - left, picture.size.0), to(y, picture.size.1)))
    }

    /// Whole points of the wheel. The rest waits for more.
    fn wheeled(&mut self, right: f32, down: f32) -> (i16, i16) {
        let whole = |rest: &mut f32, more: f32| {
            let all = *rest + more;
            *rest = all - all.trunc();
            all.trunc() as i16
        };
        (
            whole(&mut self.rest.0, right),
            whole(&mut self.rest.1, down),
        )
    }

    /// A key that went down or up. The code is the key's own, whatever is typed with it.
    fn key(&mut self, key: &KeyEvent, code: Option<&str>, down: bool) -> Option<Input> {
        let name = dom_key(&key.key)?;
        let code = code.unwrap_or_default();
        let which = if code.is_empty() { name.as_ref() } else { code };
        if down {
            if !self.down.iter().any(|held| held == which) {
                self.down.push(which.to_owned());
            }
            self.holds = true;
        } else {
            let at = self.down.iter().position(|held| held == which)?;
            self.down.swap_remove(at);
        }
        let held = held(key.mods);
        let text = match &key.key {
            _ if !down || held.ctrl || held.meta => "",
            Key::Text(text) => text,
            Key::Enter => "\r",
            _ => "",
        };
        Some(Input::Key {
            down,
            key: name.into_owned(),
            code: code.to_owned(),
            text: text.to_owned(),
            held,
        })
    }

    fn commit(&mut self, text: &str) -> Option<Input> {
        let text = typed(text);
        self.holds |= !text.is_empty();
        (!text.is_empty()).then(|| Input::Commit(text.to_owned()))
    }
}

fn mouse(does: Mouse, (x, y): (u16, u16), button: Button, clicks: u32, mods: Mods) -> Input {
    Input::Mouse {
        does,
        x,
        y,
        button,
        clicks: u8::try_from(clicks).unwrap_or(u8::MAX),
        held: held(mods),
    }
}

fn watch((width, height): (u16, u16)) -> ToBrowser {
    ToBrowser::Watch { width, height }
}

/// What of a picture that came can be drawn. Only a JPEG, told by its bytes.
fn decoded(jpeg: String) -> Option<(Vec<u8>, Raw)> {
    if jpeg.len() > MAX_PICTURE {
        return None;
    }
    let bytes = Upload {
        name: String::new(),
        data: jpeg,
    }
    .bytes()?;
    if image_type(&bytes) != Some("image/jpeg") {
        return None;
    }
    let raw = page_picture(&bytes)?;
    Some((bytes, raw))
}

fn held(mods: Mods) -> Held {
    Held {
        alt: mods.alt,
        ctrl: mods.ctrl,
        meta: mods.logo || mods.cmd && !mods.ctrl,
        shift: mods.shift,
    }
}

/// At most `MAX_TYPED` bytes, cut between two characters.
fn typed(text: &str) -> &str {
    text.split_at(text.floor_char_boundary(MAX_TYPED)).0
}

fn say<S: 'static>(state: &mut S, port: Port<S, Page>, input: Input, tx: &mut Tx) {
    (port.ask)(state, Request::Browser(ToBrowser::Input(input)), tx);
}

/// Text that the user finished or pasted, for the page. The panel says if not all of it goes.
fn commits<S: 'static>(state: &mut S, port: Port<S, Page>, text: &str, tx: &mut Tx) {
    if let Some(input) = (port.get_mut)(state).screen.commit(text) {
        say(state, port, input, tx);
    }
    // After the input: what was said before it is over with it.
    if text.len() > MAX_TYPED {
        (port.get_mut)(state).said = Some(Text::new(CUT));
    }
}

/// The picture, which takes the pointer and the keyboard.
pub(super) fn view<S: 'static>(page: &Page, k: &Kit, port: Port<S, Page>) -> El {
    let shown = page.browser.shown;
    let cursor = match page.browser.cursor {
        _ if page.browser.picks => Cursor::Crosshair,
        PageCursor::Arrow => Cursor::Default,
        PageCursor::Hand => Cursor::Pointer,
        PageCursor::Text => Cursor::Text,
    };
    let mut screen = col()
        .key(BODY)
        .role("application")
        .label("페이지")
        .focusable(true)
        .w_full()
        .h_full()
        .cursor(cursor)
        .pointer_buttons([
            PointerButton::Primary,
            PointerButton::Secondary,
            PointerButton::Middle,
        ])
        .on_drag(move |state: &mut S, drag: &mut Drag, tx: &mut Tx| {
            drags(state, port, drag, tx);
        })
        .on_pointer_move_local(move |state: &mut S, at: PointerEvent, tx: &mut Tx| {
            let page = (port.get_mut)(state);
            if !at.pressing
                && let Some(to) = page.screen.point(page.browser.shown, at.x, at.y)
            {
                let moves = mouse(Mouse::Moves, to, Button::Left, 0, tx.mods());
                page.screen.moved = Some(moves);
            }
        })
        .on_wheel(move |state: &mut S, wheel: WheelEvent, tx: &mut Tx| {
            let page = (port.get_mut)(state);
            let shown = page.browser.shown;
            let Some((_, scale, _)) = page.screen.drawn(shown) else {
                return false;
            };
            let Some((x, y)) = page.screen.point(shown, wheel.x, wheel.y) else {
                return false;
            };
            // rune says which way the content goes, the page which way it is scrolled.
            let (right, down) = page.screen.wheeled(-wheel.dx / scale, -wheel.dy / scale);
            if right != 0 || down != 0 {
                let held = held(wheel.mods);
                let input = Input::Wheel {
                    x,
                    y,
                    right,
                    down,
                    held,
                };
                say(state, port, input, tx);
            }
            true
        })
        .on_key(move |state: &mut S, key: &KeyEvent, tx: &mut Tx| {
            // The app's shortcuts come first.
            if matches!(key.key, Key::Command(_)) {
                return false;
            }
            // Esc ends the picking, and is not for the page then.
            if key.key == Key::Escape && (port.get)(state).browser.picks {
                (port.ask)(state, Request::Browser(ToBrowser::Pick(false)), tx);
                return true;
            }
            let code = tx.physical_key().and_then(dom_code);
            let input = (port.get_mut)(state).screen.key(key, code, true);
            if let Some(input) = input {
                say(state, port, input, tx);
            }
            true
        })
        .on_key_up(move |state: &mut S, key: &KeyEvent, tx: &mut Tx| {
            let code = tx.physical_key().and_then(dom_code);
            let input = (port.get_mut)(state).screen.key(key, code, false);
            let heard = input.is_some();
            if let Some(input) = input {
                say(state, port, input, tx);
            }
            heard
        })
        .on_focus_lost(move |state: &mut S, tx: &mut Tx| {
            if let Some(input) = (port.get_mut)(state).screen.let_go() {
                say(state, port, input, tx);
            }
        });
    let Some((picture, scale, left)) = page.screen.drawn(shown) else {
        return screen;
    };
    let (wide, high) = picture.size;
    // Beside a page that is smaller than its place.
    screen = screen.fill(k.bg.basement.rest).child(
        el().absolute(left, 0.0)
            .role("img")
            .label("페이지 화면")
            .size(f32::from(wide) * scale, f32::from(high) * scale)
            .pixels_fit(&picture.pixels, SurfaceFit::Fill),
    );
    // What the next press takes. It takes none itself: the press is for the page.
    if let Some(mark) = page.browser.mark.filter(|_| page.browser.picks) {
        let at = |points: u16| f32::from(points) * scale;
        let frame = el()
            .absolute(at(mark.x), at(mark.y))
            .size(at(mark.width), at(mark.height))
            .border(MARK, k.fg.accent)
            .fill(k.alpha(k.fg.accent, 0.2))
            .role("img")
            .label("고를 요소")
            .key("browser mark");
        // A second line inside, which stands out on a page that has the colour of the first.
        let within = |points: u16| (at(points) - 2.0 * MARK).max(0.0);
        let inner = el()
            .absolute(at(mark.x) + MARK, at(mark.y) + MARK)
            .size(within(mark.width), within(mark.height))
            .border(1.0, k.fg.on_accent)
            .key("browser mark inside");
        screen = screen.child(
            el().absolute(left, 0.0)
                .size(at(wide), at(high))
                .clip_rounded(0.0)
                .child(frame)
                .child(inner),
        );
    }
    if page.screen.focused {
        // Where the input method puts its list of words.
        let caret = page.browser.caret;
        let (x, y, height) = caret.map_or((0, 0, 0), |caret| (caret.x, caret.y, caret.height));
        screen = screen.child(
            el().absolute(left + f32::from(x) * scale, f32::from(y) * scale)
                // Without a size it would not be drawn, and the input method would stay off.
                .size(1.0, (f32::from(height) * scale).max(1.0))
                .ime_cursor(),
        );
    }
    screen
}

fn drags<S: 'static>(state: &mut S, port: Port<S, Page>, drag: &mut Drag, tx: &mut Tx) {
    let page = (port.get_mut)(state);
    let shown = page.browser.shown;
    let screen = &mut page.screen;
    if drag.phase == Phase::Down {
        screen.pressed = match tx.button() {
            PointerButton::Primary => Some(Button::Left),
            PointerButton::Secondary => Some(Button::Right),
            PointerButton::Middle => Some(Button::Middle),
            _ => None,
        };
    }
    let Some(button) = screen.pressed else {
        return;
    };
    if drag.phase == Phase::Up && drag.cancelled() {
        // Nothing was let go where it was: the page forgets the button.
        if let Some(input) = screen.let_go() {
            say(state, port, input, tx);
        }
        return;
    }
    let Some(to) = screen.point(shown, drag.x, drag.y) else {
        return;
    };
    let does = match drag.phase {
        Phase::Down => Mouse::Presses,
        Phase::Move => Mouse::Moves,
        Phase::Up => Mouse::LetsGo,
    };
    let input = mouse(does, to, button, drag.clicks, tx.mods());
    if does == Mouse::Moves {
        screen.moved = Some(input);
        return;
    }
    screen.moved = None;
    screen.holds = true;
    if does == Mouse::LetsGo {
        screen.pressed = None;
    }
    say(state, port, input, tx);
}

/// ⌘C, ⌘X, ⌘V and the other chords that no one else wants, while the page has the keyboard.
pub(super) fn chord<S: 'static>(
    state: &mut S,
    port: Port<S, Page>,
    letter: char,
    key: &KeyEvent,
    tx: &mut Tx,
) {
    match letter {
        'c' | 'x' => {
            (port.get_mut)(state).screen.cutting = Some(letter == 'x');
            (port.ask)(state, Request::Browser(ToBrowser::Copy), tx);
        }
        'v' => tx.read_clipboard(move |state: &mut S, content, tx| {
            commits(state, port, content.text(), tx);
        }),
        _ => {
            let code = tx.physical_key().and_then(dom_code);
            // macOS does not say when a key that went down with ⌘ comes up.
            for down in [true, false] {
                let input = (port.get_mut)(state).screen.key(key, code, down);
                if let Some(input) = input {
                    say(state, port, input, tx);
                }
            }
        }
    }
}

/// The text that was selected in the page, for a copy or a cut that was asked for. Only while the
/// user is still there: `card` says that an approval card is open, of which this turn may be the
/// first.
pub(crate) fn copied<S: 'static>(
    state: &mut S,
    port: Port<S, Page>,
    text: &str,
    card: bool,
    tx: &mut Tx,
) {
    let screen = &mut (port.get_mut)(state).screen;
    let Some(cut) = screen.cutting.take() else {
        return;
    };
    if text.is_empty() || card || !tx.focus_within(BODY) {
        return;
    }
    tx.copy(text);
    if !cut {
        return;
    }
    let key = KeyEvent {
        key: Key::Backspace,
        mods: Mods::NONE,
    };
    for down in [true, false] {
        let input = (port.get_mut)(state)
            .screen
            .key(&key, Some("Backspace"), down);
        if let Some(input) = input {
            say(state, port, input, tx);
        }
    }
}

/// What the input method composes and finishes, while the page has the keyboard. A letter that it
/// has no part in comes as a key, and never as both.
pub(crate) fn ime<S: 'static>(state: &mut S, port: Port<S, Page>, ime: &Ime, tx: &mut Tx) -> bool {
    let screen = &mut (port.get_mut)(state).screen;
    // What was composed here ends here, wherever the keyboard has gone.
    if !screen.focused && !screen.composing {
        return false;
    }
    let input = match ime {
        Ime::Preedit(text, ..) => {
            let composed = std::mem::replace(&mut screen.composing, !text.is_empty());
            let said = composed || screen.composing;
            screen.holds |= said;
            said.then(|| Input::Preedit(typed(text).to_owned()))
        }
        Ime::Commit(text) => {
            screen.composing = false;
            commits(state, port, text, tx);
            return true;
        }
        _ => return false,
    };
    if let Some(input) = input {
        say(state, port, input, tx);
    }
    true
}
