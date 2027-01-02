//! The panels at both sides of the conversation and below it. Each one is an icon, a shortcut and a
//! page.
//!
//! A new panel is a slice in `pages`, a module below this one with its [`Panel`], and one line
//! each in [`PANELS`], in [`Beside`] and in [`Beside::arrived`]. The icon, its tooltip, the
//! shortcut, the help, the width and what is remembered follow from the [`Panel`].
//! An entry means that the panel works: there is no icon for one that is still to come.
//! An approval is not a panel. It covers all of them.

mod aside;
mod browser;
mod changes;
mod cost;
mod environment;
mod files;
mod git;
mod goal;
mod guidance;
mod jobs;
mod mcp;
mod parts;
mod sessions;
mod terminal;
mod todo;

pub(super) use browser::{PORT as BROWSER_PORT, seen as sees_browser};

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::rc::Rc;

use piecrust_client::{Ask, Found, LayoutFile};

use super::App;
use crate::pages::diff::Diff;
use crate::pages::{memory, plugins, pull};
use crate::shared::kit::theme::{MEASURE, PAGE, RAIL, S5, TALK, TWO_COLUMNS, WINDOW};
use crate::shared::kit::{El, Icon, Ime, KeyEvent, Kit, Sign, Tx, scrolls};
use crate::shared::panel;

/// Left says which conversation, right what belongs to it, and the bottom is a sheet below both.
pub(super) use crate::shared::kit::Edge as Side;

pub(super) struct Panel {
    /// Its name in the file of the layout. It never changes.
    pub id: &'static str,
    pub side: Side,
    /// At the right and at the bottom: its icon is always in the rail. Otherwise the menu below those reaches it,
    /// and its icon is there only while it is open.
    pub often: bool,
    pub name: &'static str,
    pub icon: &'static Icon,
    /// What is pressed with the command key, and whether Shift is too.
    pub key: (&'static str, bool),
    /// At least, at first and at most. Where less than the least is left beside the conversation,
    /// a panel on the right covers it. At the bottom these are heights.
    pub width: (f32, f32, f32),
    /// What the icon says while the panel is closed, too.
    pub sign: Option<fn(&App) -> Option<Sign>>,
    /// Asks for what the panel shows. It runs when the panel opens. On the right it also
    /// runs when a run has settled, if the panel is open or has a sign.
    pub read: fn(&mut App),
    /// Moves the keyboard into the panel, when it opens.
    pub focus: fn(&App, &mut Tx),
    pub view: fn(&App, &Rc<Kit>, Place) -> El,
}

/// Where a panel is drawn.
#[derive(Clone, Copy)]
pub(super) struct Place {
    pub width: f32,
    /// How far its bar keeps clear of the buttons of the window.
    pub inset: f32,
    /// The conversation is under it, so it shows the way back.
    pub covers: bool,
}

/// In the order of their icons.
pub(super) static PANELS: &[Panel] = &[
    sessions::PANEL,
    changes::PANEL,
    files::PANEL,
    git::PANEL,
    jobs::PANEL,
    terminal::PANEL,
    browser::PANEL,
    todo::PANEL,
    goal::PANEL,
    aside::PANEL,
    guidance::PANEL,
    parts::PANEL,
    mcp::PANEL,
    cost::PANEL,
    environment::PANEL,
];

impl App {
    /// The keys that scroll, for the panel at the right. Returns whether `key` is one.
    pub(super) fn scrolls_panel(&self, key: &KeyEvent, tx: &mut Tx) -> bool {
        let what = match self.layout.right().map(|panel| panel.id) {
            Some("changes") => "diff/scroll",
            // Without a file only the tree is there.
            Some("files") if !self.beside.files.has_file() => "tree/rows",
            _ => panel::BODY,
        };
        scrolls(key, what, tx)
    }
}

/// Runs with every turn of the window. Returns whether a panel shows something else by now.
pub(super) fn tick(app: &mut App, now: f64, tx: &mut Tx) -> bool {
    let runs = jobs::counts(app);
    let copied = app.beside.git.copied.tick(now);
    let moved = app.tick_memory(now, tx) | app.tick_parts(now, tx);
    let pulled = app.tick_pull(now, tx);
    let counts = app.tick_plugins(now, tx);
    let went = terminal::tick(app, tx);
    app.beside.jobs.tick(now, runs, tx) || copied || moved || pulled || counts || went
}

/// Words of the input method that no field took.
pub(super) fn ime(app: &mut App, event: &Ime) -> bool {
    terminal::ime(app, event)
}

/// Something pasted that no field took.
pub(super) fn paste(app: &mut App, pasted: &str) {
    terminal::paste(app, pasted);
}

/// What the panels on the right and at the bottom hold of the open session. With another session it
/// begins anew.
#[derive(Default)]
pub(super) struct Beside {
    aside: aside::Page,
    pub(super) browser: browser::Page,
    changes: Diff,
    cost: cost::Page,
    environment: environment::Page,
    pub(super) files: files::Page,
    git: git::Page,
    pub(super) pull: Option<pull::Page>,
    /// In the place of none, for what outlives a page that is gone.
    no_pull: pull::Page,
    goal: goal::Page,
    guidance: guidance::Page,
    jobs: jobs::Page,
    memory: memory::Page,
    pub(super) mcp: mcp::Page,
    pub(super) parts: parts::Page,
    pub(super) plugins: plugins::Page,
    pub(super) terminal: terminal::Page,
    todo: todo::Page,
}

impl Beside {
    /// What another session begins with.
    pub(super) fn anew(&self) -> Self {
        Self {
            terminal: self.terminal.anew(),
            ..Self::default()
        }
    }

    /// Runs before each frame. Returns whether a panel shows something else now.
    pub(super) fn follow(&mut self) -> bool {
        self.files.search()
    }

    /// The session has a new goal.
    pub(super) fn new_goal(&mut self) {
        self.goal = goal::Page::default();
    }

    pub(super) fn job_rows(&self) -> Option<(usize, usize)> {
        self.jobs.rows()
    }

    /// Returns an address that the user asked to see in their own browser.
    pub(super) fn arrived(&mut self, ask: &Ask, found: Found) -> Option<(u16, String)> {
        match found {
            // `App::aside_arrived` has the rest of it.
            Found::Asides(_) => drop(self.aside.arrived(ask, &found)),
            Found::Changes(found) => self.changes.arrived(found),
            Found::Environment(found) => self.environment.found = Some(found),
            found @ (Found::Files(_) | Found::Folders(_) | Found::File(..)) => {
                self.files.arrived(found);
            }
            Found::Git(found) => self.git.arrived(found),
            Found::Instructions(found) => self.guidance.found = Some(found),
            Found::Commands(found) => self.jobs.arrived(found),
            Found::Review(found) => self.changes.reviewed(found),
            Found::Memory(found) => self.memory.arrived(found),
            Found::Mcp(found) => self.mcp.found = Some(found),
            found @ (Found::Parts(_) | Found::PartsStarted(_)) => self.parts.arrived(ask, found),
            found @ (Found::Plugins(_) | Found::PluginFolder(_) | Found::PluginFile(..)) => {
                self.plugins.arrived(ask, found);
            }
            found @ Found::Terminal(_) => self.terminal.arrived(ask, found),
            Found::Pull(found) => {
                if let (Some(page), Ask::Pull(ask)) = (&mut self.pull, ask) {
                    page.arrived(ask, found);
                }
            }
            Found::Branch(_) | Found::Points(..) | Found::WaysBack(_) | Found::TakeBack(_) => {}
            found @ (Found::Offered(..) | Found::Withdrawn(..)) => {
                return self.browser.arrived(found);
            }
        }
        None
    }
}

/// The panel that a side shows, or showed last.
struct Dock {
    panel: &'static Panel,
    open: bool,
}

/// Which panels are open and how wide. What of it is seen depends on the width of the window.
pub(super) struct Layout {
    pub panels: &'static [Panel],
    left: Dock,
    right: Dock,
    bottom: Dock,
    /// The session with which the sheet at the bottom was last seen.
    session: Option<String>,
    /// In a narrow window the left panel is a page of its own, and only while it is asked for.
    pub page: bool,
    /// The widths that the user chose.
    widths: BTreeMap<&'static str, f32>,
    /// How wide the last frame was. What a key does depends on what it covers.
    pub window: Cell<f32>,
    /// And how high.
    pub height: Cell<f32>,
    /// How much of it is neither for the conversation nor for the sheet at the bottom.
    pub taken: Cell<f32>,
    /// Whether the system asks for less motion.
    pub still: Cell<bool>,
    /// Remembers all of this for the next window.
    file: Option<LayoutFile>,
}

impl Layout {
    pub(super) fn new(panels: &'static [Panel], file: Option<LayoutFile>) -> Self {
        let first = |side, or| panels.iter().find(|panel| panel.side == side).unwrap_or(or);
        let mut layout = Self {
            panels,
            left: Dock {
                panel: first(Side::Left, &PANELS[0]),
                open: true,
            },
            right: Dock {
                panel: first(Side::Right, &PANELS[1]),
                open: false,
            },
            bottom: Dock {
                panel: first(Side::Bottom, &terminal::PANEL),
                open: false,
            },
            session: None,
            page: false,
            widths: BTreeMap::new(),
            window: Cell::new(WINDOW.0),
            height: Cell::new(WINDOW.1),
            taken: Cell::new(0.0),
            still: Cell::new(false),
            file,
        };
        if let Some(text) = layout.file.as_ref().and_then(LayoutFile::read) {
            layout.remember(&text);
        }
        layout
    }

    /// Takes what it understands: a panel may be gone since, and the user may edit the file.
    fn remember(&mut self, text: &str) {
        for line in text.lines() {
            let mut words = line.split(' ');
            let panel = words.next().and_then(|id| self.of_id(id));
            let (Some(panel), Some(state)) = (panel, words.next()) else {
                continue;
            };
            if state != "-" {
                *self.dock(panel.side) = Dock {
                    panel,
                    open: state == "open",
                };
            }
            if let Some(width) = words.next().and_then(|width| width.parse().ok()) {
                self.resize(panel, Some(width));
            }
        }
        // A window begins with the conversation in sight.
        self.right.open &= !self.covers();
        // And no shell starts unasked.
        self.bottom.open = false;
    }

    /// One line for each panel: whether its side shows it (`open`), showed it last (`closed`) or
    /// neither (`-`), and the width if the user chose one.
    fn written(&self) -> String {
        let mut text = String::new();
        for panel in self.panels {
            let dock = match panel.side {
                Side::Left => Some(&self.left),
                Side::Right => Some(&self.right),
                // A window begins without it, so only its height is kept.
                Side::Bottom => None,
            };
            let state = match dock.map(|dock| (dock.panel.id == panel.id, dock.open)) {
                None | Some((false, _)) => "-",
                Some((true, true)) => "open",
                Some((true, false)) => "closed",
            };
            let width = self.widths.get(panel.id);
            let width = width.map_or_else(String::new, |width| format!(" {width}"));
            let _in_memory = writeln!(text, "{} {state}{width}", panel.id);
        }
        text
    }

    pub(super) fn save(&self) {
        if let Some(file) = &self.file {
            file.write(&self.written());
        }
    }

    fn dock(&mut self, side: Side) -> &mut Dock {
        match side {
            Side::Left => &mut self.left,
            Side::Right => &mut self.right,
            Side::Bottom => &mut self.bottom,
        }
    }

    pub(super) fn on(&self, side: Side) -> impl Iterator<Item = &'static Panel> + use<> {
        self.panels.iter().filter(move |panel| panel.side == side)
    }

    pub(super) fn of_id(&self, id: &str) -> Option<&'static Panel> {
        self.panels.iter().find(|panel| panel.id == id)
    }

    /// The panel that the one icon of the right side opens in a narrow window.
    pub(super) fn last(&self) -> &'static Panel {
        self.right.panel
    }

    pub(super) fn narrow(&self) -> bool {
        self.window.get() < TWO_COLUMNS
    }

    /// A page lies where the conversation would be drawn.
    pub(super) fn hides_conversation(&self) -> bool {
        self.hides_right() || self.covers()
    }

    /// The panel on the left is a page over everything, also over the panel on the right.
    pub(super) fn hides_right(&self) -> bool {
        self.narrow() && self.left().is_some()
    }

    /// The panel on the left, if it is open in a window like this one.
    pub(super) fn left(&self) -> Option<&'static Panel> {
        let open = if self.narrow() {
            self.page
        } else {
            self.left.open
        };
        open.then_some(self.left.panel)
    }

    /// The panel on the right, also under the page of the left one.
    pub(super) fn right(&self) -> Option<&'static Panel> {
        self.right.open.then_some(self.right.panel)
    }

    /// The sheet at the bottom, unless the page of the left panel lies over it.
    pub(super) fn bottom(&self) -> Option<&'static Panel> {
        let hidden = self.narrow() && self.page;
        (self.bottom.open && !hidden).then_some(self.bottom.panel)
    }

    /// A session shows. With another one the sheet at the bottom closes: no shell starts unasked.
    pub(super) fn attached(&mut self, session: &str) -> bool {
        let again = self.session.as_deref() == Some(session);
        if !again {
            self.session = Some(session.to_owned());
            self.bottom.open = false;
        }
        again
    }

    fn shown(&self, side: Side) -> Option<&'static Panel> {
        match side {
            Side::Left => self.left(),
            Side::Right => self.right(),
            Side::Bottom => self.bottom(),
        }
    }

    pub(super) fn shows(&self, panel: &Panel) -> bool {
        let shown = self.shown(panel.side);
        shown.is_some_and(|shown| shown.id == panel.id)
    }

    pub(super) fn show(&mut self, panel: &'static Panel, open: bool) {
        let narrow = self.narrow();
        let dock = self.dock(panel.side);
        dock.panel = panel;
        if panel.side == Side::Left && narrow {
            self.page = open;
        } else {
            dock.open = open;
            self.page = false;
        }
    }

    /// The least and the most of a panel beside the conversation, or below it.
    pub(super) fn range(&self, panel: &Panel) -> (f32, f32) {
        let (least, _, most) = panel.width;
        let room = match panel.side {
            Side::Left => self.window.get() - RAIL - PAGE,
            Side::Right => self.window.get() - RAIL - PAGE - self.width_of(Side::Left),
            Side::Bottom => self.below(),
        };
        (least, room.clamp(least, most))
    }

    /// How high a sheet at the bottom can be.
    fn below(&self) -> f32 {
        self.height.get() - self.taken.get() - TALK
    }

    /// Whether the window is high enough for the sheet of this panel.
    pub(super) fn fits(&self, panel: &Panel) -> bool {
        panel.width.0 <= self.below()
    }

    /// Nothing if the panel is closed. At the bottom it is a height.
    pub(super) fn width_of(&self, side: Side) -> f32 {
        let Some(panel) = self.shown(side) else {
            return 0.0;
        };
        let chosen = self.widths.get(panel.id).copied();
        let (least, most) = self.range(panel);
        chosen.unwrap_or(panel.width.1).clamp(least, most).floor()
    }

    /// Whether the panel on the right leaves no room for the conversation.
    pub(super) fn covers(&self) -> bool {
        self.right().is_some_and(|panel| {
            let beside = self.width_of(Side::Left) + RAIL + PAGE;
            self.narrow() || self.window.get() - beside < panel.width.0
        })
    }

    /// How wide the row below the input is, where the conversation is shown. It is known before
    /// the layout, so that nothing of the row waits for a second frame.
    pub(super) fn row(&self) -> f32 {
        (self.page() - 2.0 * S5).min(MEASURE)
    }

    /// How wide what lies between the two sides and the rail is.
    pub(super) fn page(&self) -> f32 {
        let rail = if self.narrow() { 0.0 } else { RAIL };
        let sides = self.width_of(Side::Left) + self.width_of(Side::Right);
        self.window.get() - rail - sides
    }

    /// `None` is the width it had at first.
    pub(super) fn resize(&mut self, panel: &'static Panel, width: Option<f32>) {
        let (least, _, most) = panel.width;
        match width.filter(|width| width.is_finite()) {
            Some(width) => self.widths.insert(panel.id, width.clamp(least, most)),
            None => self.widths.remove(panel.id),
        };
    }
}

/// Every panel, with a count on some icons, for the pictures of the example `gui-replay`.
#[cfg(feature = "tooling")]
pub(super) mod planned {
    use super::{
        Panel, Sign, aside, browser, changes, cost, environment, files, git, goal, guidance, jobs,
        mcp, parts, sessions, terminal, todo,
    };

    pub(crate) static PLANNED: [Panel; 15] = [
        sessions::PANEL,
        Panel {
            sign: Some(|_| Some(sign(Some(3), "바뀐 파일 3"))),
            ..changes::PANEL
        },
        files::PANEL,
        git::PANEL,
        Panel {
            sign: Some(|_| Some(sign(Some(2), "실행 중 2"))),
            ..jobs::PANEL
        },
        terminal::PANEL,
        browser::PANEL,
        todo::PANEL,
        goal::PANEL,
        aside::PANEL,
        guidance::PANEL,
        parts::PANEL,
        Panel {
            sign: Some(|_| {
                let lost = sign(None, "연결 끊김 1");
                Some(Sign {
                    urgent: true,
                    ..lost
                })
            }),
            ..mcp::PANEL
        },
        cost::PANEL,
        environment::PANEL,
    ];

    fn sign(count: Option<usize>, words: &str) -> Sign {
        Sign {
            count,
            urgent: false,
            words: words.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cp12_gui_two_panels_answer_to_one_name_or_shortcut() {
        for (at, panel) in PANELS.iter().enumerate() {
            let (least, first, most) = panel.width;
            assert!(least <= first && first <= most, "{}", panel.id);
            assert!(!panel.id.contains(char::is_whitespace), "{}", panel.id);
            for other in PANELS.iter().skip(at + 1) {
                assert_ne!(panel.id, other.id);
                assert_ne!(panel.name, other.name);
                assert_ne!(panel.key, other.key);
            }
        }
    }

    #[test]
    fn cp12_gui_panels_leave_no_room_for_the_conversation() {
        let mut layout = Layout::new(PANELS, None);
        layout.show(&PANELS[1], true);
        for wish in [None, Some(0.0), Some(9999.0), Some(f32::NAN)] {
            layout.resize(&PANELS[0], wish);
            layout.resize(&PANELS[1], wish);
            for window in 480..2400 {
                let window = window as f32;
                layout.window.set(window);
                if layout.narrow() || layout.covers() {
                    continue;
                }
                let sides = layout.width_of(Side::Left) + layout.width_of(Side::Right);
                assert!(window - RAIL - sides >= PAGE, "{wish:?} {window}");
            }
        }
        // Nor above the sheet at the bottom.
        let terminal = layout.of_id("terminal").unwrap();
        layout.show(terminal, true);
        for wish in [None, Some(0.0), Some(9999.0), Some(f32::NAN)] {
            layout.resize(terminal, wish);
            for (height, taken) in (300..2400).flat_map(|high| [(high, 170), (high, 400)]) {
                layout.height.set(height as f32);
                layout.taken.set(taken as f32);
                let talk = (height - taken) as f32 - layout.width_of(Side::Bottom);
                assert_eq!(talk >= TALK, layout.fits(terminal), "{wish:?} {height}");
            }
        }
    }

    #[test]
    fn cp12_gui_next_window_forgets_the_panels() {
        let open = |text: &str| {
            let mut layout = Layout::new(PANELS, None);
            layout.remember(text);
            layout
        };
        let mut layout = open("");
        assert!(layout.shows(&PANELS[0]) && !layout.shows(&PANELS[1]));
        layout.show(&PANELS[0], false);
        layout.show(&PANELS[1], true);
        layout.resize(&PANELS[0], Some(300.0));
        let layout = open(&layout.written());
        assert!(!layout.shows(&PANELS[0]) && layout.shows(&PANELS[1]));
        assert_eq!(layout.widths, BTreeMap::from([("sessions", 300.0)]));

        // The sheet at the bottom is closed in the next window, and only its height is kept.
        let mut layout = open("");
        let terminal = layout.of_id("terminal").unwrap();
        layout.show(terminal, true);
        layout.resize(terminal, Some(400.0));
        for text in [layout.written(), "terminal open 400".into()] {
            let next = open(&text);
            assert!(!next.shows(terminal), "{text}");
            assert_eq!(next.widths.get("terminal"), Some(&400.0), "{text}");
        }

        // Not what this app wrote. The panel would cover the conversation of the next window.
        let layout = open("gone open 1\nsessions\n\nsessions - x\nchanges open inf\n\u{1b}[2J");
        assert!(layout.shows(&PANELS[0]) && layout.widths.is_empty());
        assert!(!layout.shows(&PANELS[1]));
    }
}
