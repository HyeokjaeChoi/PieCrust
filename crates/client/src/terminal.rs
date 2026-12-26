//! The terminal of the session as both UIs show it: what they ask for and when, and the bytes of
//! each key.
//!
//! At most one look that waits is on its way, and one piece of what was typed. So a session process
//! that is slow makes the screen late, and nothing piles up.

use piecrust_core::Text;
pub use piecrust_protocol::terminal::{
    BOLD, COLORS, DIM, INVERSE, ITALIC, MAX_COLUMNS, MAX_ROWS, Modes, Run, Screen, TerminalAsk,
    UNDERLINE, WARNING,
};
use piecrust_protocol::terminal::{MAX_BACK, MAX_TYPED};
use piecrust_protocol::{Ask, Found};

/// Bytes that were typed and are not at the shell yet.
const MAX_WAITING: usize = 64 << 10;
const TOO_LONG: &str = "붙여 넣기에는 너무 깁니다. 64KB까지 됩니다";

/// Begin anew with every session, and with every [`Update::Attached`](crate::Update::Attached).
/// What a method returns is to be sent to the session process.
#[derive(Debug, Default)]
pub struct Terminal {
    /// Rows and columns of its place on the screen. `None` while it is not there.
    place: Option<(u16, u16)>,
    /// The newest one that came.
    screen: Option<Screen>,
    failed: Option<Text>,
    /// An answer to [`TerminalAsk::Open`] is on its way.
    opens: bool,
    looks: bool,
    /// So is a look at other lines.
    jumps: bool,
    back: u16,
    /// The newest shell that an answer was about, and how much was typed at it. The screen is older
    /// than this while other lines are looked at.
    shell: u64,
    typed: u64,
    /// Not at that shell yet. The first of them may be on their way.
    waiting: Vec<u8>,
    types: bool,
    refused: bool,
}

/// What there is to say of the shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell<'a> {
    Opens,
    Runs,
    /// With this exit status.
    Ended(i32),
    /// With a sentence for the user.
    Failed(&'a str),
}

impl Terminal {
    /// It has a place of this size. A shell that has ended stays on the screen until the user wants
    /// another one.
    pub fn show(&mut self, rows: u16, columns: u16) -> Vec<Ask> {
        let place = Some((rows, columns));
        let before = std::mem::replace(&mut self.place, place);
        if before == place {
            return Vec::new();
        }
        let shell = self.shell();
        match (before, shell) {
            (_, Shell::Ended(_) | Shell::Failed(_)) => Vec::new(),
            // It takes the new size when it is there.
            (_, Shell::Opens) if self.opens => Vec::new(),
            (None, _) => self.open(),
            (Some(_), _) => vec![Ask::Terminal(TerminalAsk::Size { rows, columns })],
        }
    }

    /// Its place is gone. The shell goes on.
    pub fn hide(&mut self) {
        self.place = None;
    }

    /// Starts a shell, also after the last one.
    pub fn open(&mut self) -> Vec<Ask> {
        let Some((rows, columns)) = self.place.filter(|_| !self.opens) else {
            return Vec::new();
        };
        self.opens = true;
        self.failed = None;
        self.back = 0;
        self.waiting.clear();
        vec![Ask::Terminal(TerminalAsk::Open { rows, columns })]
    }

    /// Ends the shell with everything in it.
    pub fn close(&self) -> Vec<Ask> {
        vec![Ask::Terminal(TerminalAsk::Close)]
    }

    pub fn shell(&self) -> Shell<'_> {
        match (&self.failed, &self.screen) {
            (Some(why), _) => Shell::Failed(why.as_str()),
            (None, Some(screen)) if !self.opens => screen.ended.map_or(Shell::Runs, Shell::Ended),
            (None, _) => Shell::Opens,
        }
    }

    pub fn screen(&self) -> Option<&Screen> {
        self.screen.as_ref()
    }

    /// Why the last thing that was pasted did not go in.
    pub fn note(&self) -> Option<&'static str> {
        self.refused.then_some(TOO_LONG)
    }

    /// A key that was pressed for the shell.
    pub fn press(&mut self, key: Key<'_>, held: Held) -> Vec<Ask> {
        let keys = bytes(key, held, self.modes());
        self.types(&keys)
    }

    /// Something from the clipboard. It cannot press a key that the user does not see: whatever is
    /// neither text nor a new line is left out.
    pub fn paste(&mut self, text: &str) -> Vec<Ask> {
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        let text = text.replace(|c: char| c.is_control() && !matches!(c, '\r' | '\t'), "");
        if self.modes().paste {
            self.types(format!("\u{1b}[200~{text}\u{1b}[201~").as_bytes())
        } else {
            self.types(text.as_bytes())
        }
    }

    /// Shows lines further back, or fewer if it is negative.
    pub fn scroll(&mut self, lines: i32) -> Vec<Ask> {
        let back = i32::from(self.back).saturating_add(lines);
        let back = u16::try_from(back.max(0)).unwrap_or(MAX_BACK).min(MAX_BACK);
        if back == self.back || self.screen.is_none() {
            return Vec::new();
        }
        self.back = back;
        self.jump()
    }

    /// The answer to what was asked here. Others are passed over.
    pub fn arrived(&mut self, ask: &Ask, found: Found) -> Vec<Ask> {
        let (Ask::Terminal(ask), Found::Terminal(found)) = (ask, found) else {
            return Vec::new();
        };
        match ask {
            TerminalAsk::Open { .. } => self.opens = false,
            TerminalAsk::Look { seen: 0, .. } => self.jumps = false,
            TerminalAsk::Look { .. } => self.looks = false,
            TerminalAsk::Type { .. } => self.types = false,
            TerminalAsk::Size { .. } | TerminalAsk::Close => {}
        }
        let screen = match found {
            Ok(screen) => *screen,
            Err(why) => {
                self.failed = Some(why);
                self.waiting.clear();
                return Vec::new();
            }
        };
        if screen.shell > self.shell {
            // Another UI may have ended the one that these were for and started this one.
            self.waiting.clear();
            (self.shell, self.typed) = (screen.shell, screen.typed);
        } else if screen.shell == self.shell {
            if let TerminalAsk::Type { shell, at, .. } = ask
                && *shell == self.shell
            {
                let went = screen.typed.saturating_sub(*at);
                let went = usize::try_from(went).unwrap_or(usize::MAX);
                self.waiting.drain(..went.min(self.waiting.len()));
            }
            self.typed = self.typed.max(screen.typed);
            if screen.ended.is_some() {
                self.waiting.clear();
            }
        }
        let mut asks = Vec::new();
        if let TerminalAsk::Open { rows, columns } = *ask
            && let Some((rows, columns)) = self.place.filter(|place| *place != (rows, columns))
        {
            asks.push(Ask::Terminal(TerminalAsk::Size { rows, columns }));
        }
        let of_these_lines = match ask {
            TerminalAsk::Look { back, .. } => *back == self.back,
            _ => self.back == 0,
        };
        let newer = |known: &Screen| screen.version >= known.version;
        if of_these_lines && self.screen.as_ref().is_none_or(newer) {
            // There may be fewer lines than that.
            self.back = screen.back;
            self.screen = Some(screen);
        } else if let TerminalAsk::Look { seen: 0, .. } = ask {
            asks.extend(self.jump());
        }
        asks.extend(self.look());
        asks.extend(self.send());
        asks
    }

    fn modes(&self) -> Modes {
        self.screen
            .as_ref()
            .map_or_else(Modes::default, |screen| screen.modes)
    }

    fn types(&mut self, keys: &[u8]) -> Vec<Ask> {
        if self.shell() != Shell::Runs {
            return Vec::new();
        }
        self.refused = self.waiting.len() + keys.len() > MAX_WAITING;
        if self.refused {
            return Vec::new();
        }
        self.waiting.extend_from_slice(keys);
        let mut asks = self.send();
        // Whoever types wants to see where it goes.
        if self.back > 0 {
            self.back = 0;
            asks.extend(self.jump());
        }
        asks
    }

    /// The next piece, if none is on its way.
    fn send(&mut self) -> Vec<Ask> {
        if self.types || self.waiting.is_empty() {
            return Vec::new();
        }
        let keys: Vec<u8> = self.waiting.iter().copied().take(MAX_TYPED).collect();
        self.types = true;
        vec![Ask::Terminal(TerminalAsk::Type {
            shell: self.shell,
            at: self.typed,
            keys,
        })]
    }

    /// Waits for something new, while somebody looks and at the end: lines further back stand still.
    fn look(&mut self) -> Vec<Ask> {
        let follows = self.place.is_some() && self.back == 0 && self.shell() == Shell::Runs;
        let Some(screen) = self.screen.as_ref().filter(|_| follows && !self.looks) else {
            return Vec::new();
        };
        self.looks = true;
        vec![Ask::Terminal(TerminalAsk::Look {
            seen: screen.version,
            back: 0,
        })]
    }

    fn jump(&mut self) -> Vec<Ask> {
        if std::mem::replace(&mut self.jumps, true) {
            return Vec::new();
        }
        vec![Ask::Terminal(TerminalAsk::Look {
            seen: 0,
            back: self.back,
        })]
    }
}

/// A key, whatever the system calls it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key<'a> {
    /// What it writes.
    Text(&'a str),
    Enter,
    Tab,
    Escape,
    Backspace,
    Delete,
    Insert,
    Up,
    Down,
    Right,
    Left,
    Home,
    End,
    PageUp,
    PageDown,
    /// From 1 to 12.
    Function(u8),
}

/// The keys that are held meanwhile.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Held {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

/// What an xterm sends. Nothing for what it has no bytes for.
fn bytes(key: Key<'_>, held: Held, modes: Modes) -> Vec<u8> {
    let letter = |last: char| match (code(held), modes.arrows) {
        (1, false) => format!("\u{1b}[{last}"),
        (1, true) => format!("\u{1b}O{last}"),
        (held, _) => format!("\u{1b}[1;{held}{last}"),
    };
    let number = |number: u8| match code(held) {
        1 => format!("\u{1b}[{number}~"),
        held => format!("\u{1b}[{number};{held}~"),
    };
    let sent = match key {
        Key::Text(text) => match held.ctrl {
            true => control(text).map_or_else(|| text.to_owned(), String::from),
            false => text.to_owned(),
        },
        Key::Enter => "\r".to_owned(),
        Key::Tab if held.shift => return b"\x1b[Z".to_vec(),
        Key::Tab => "\t".to_owned(),
        Key::Escape => "\u{1b}".to_owned(),
        Key::Backspace => "\u{7f}".to_owned(),
        Key::Up => return letter('A').into(),
        Key::Down => return letter('B').into(),
        Key::Right => return letter('C').into(),
        Key::Left => return letter('D').into(),
        Key::End => return letter('F').into(),
        Key::Home => return letter('H').into(),
        Key::Insert => return number(2).into(),
        Key::Delete => return number(3).into(),
        Key::PageUp => return number(5).into(),
        Key::PageDown => return number(6).into(),
        Key::Function(key) => return function(key, code(held)).into(),
    };
    match held.alt {
        true => format!("\u{1b}{sent}").into(),
        false => sent.into(),
    }
}

/// How the bytes of a key say what is held.
fn code(held: Held) -> u8 {
    1 + u8::from(held.shift) + 2 * u8::from(held.alt) + 4 * u8::from(held.ctrl)
}

fn function(key: u8, held: u8) -> String {
    let number = match key {
        1..=4 => {
            let last = char::from(b'O' + key);
            return match held {
                1 => format!("\u{1b}O{last}"),
                _ => format!("\u{1b}[1;{held}{last}"),
            };
        }
        5 => 15,
        6..=10 => key + 11,
        11 | 12 => key + 12,
        _ => return String::new(),
    };
    match held {
        1 => format!("\u{1b}[{number}~"),
        _ => format!("\u{1b}[{number};{held}~"),
    }
}

/// The control character of a key that is pressed with Ctrl.
fn control(text: &str) -> Option<char> {
    let mut chars = text.chars();
    let (Some(one), None) = (chars.next(), chars.next()) else {
        return None;
    };
    match one.to_ascii_uppercase() {
        one @ '@'..='_' => char::from_u32(u32::from(one) & 0x1f),
        ' ' | '2' => Some('\0'),
        // The keys that had them on a VT220. Some terminals tell of Ctrl+\ as Ctrl+4.
        one @ '3'..='7' => char::from_u32(u32::from(one) - u32::from('3') + 0x1b),
        '?' | '8' => Some('\u{7f}'),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(ask: TerminalAsk) -> Ask {
        Ask::Terminal(ask)
    }

    fn found(version: u64, typed: u64) -> Screen {
        Screen {
            version,
            shell: 1,
            typed,
            columns: 80,
            ..Screen::default()
        }
    }

    fn answer(terminal: &mut Terminal, asked: TerminalAsk, screen: Screen) -> Vec<Ask> {
        terminal.arrived(&ask(asked), Found::Terminal(Ok(Box::new(screen))))
    }

    const OPEN: TerminalAsk = TerminalAsk::Open {
        rows: 24,
        columns: 80,
    };

    fn look(seen: u64, back: u16) -> TerminalAsk {
        TerminalAsk::Look { seen, back }
    }

    fn keys(at: u64, keys: &str) -> TerminalAsk {
        let keys = keys.as_bytes().to_vec();
        TerminalAsk::Type { shell: 1, at, keys }
    }

    /// One that runs, with a look under way.
    fn running() -> Terminal {
        let mut terminal = Terminal::default();
        assert_eq!(terminal.show(24, 80), [ask(OPEN)]);
        assert_eq!(terminal.shell(), Shell::Opens);
        assert_eq!(answer(&mut terminal, OPEN, found(1, 0)), [ask(look(1, 0))]);
        assert_eq!(terminal.shell(), Shell::Runs);
        terminal
    }

    #[test]
    fn cp23_key_is_lost_or_sent_twice_by_the_ui() {
        let mut terminal = running();
        let type_ =
            |terminal: &mut Terminal, text| terminal.press(Key::Text(text), Held::default());
        assert_eq!(type_(&mut terminal, "a"), [ask(keys(0, "a"))]);
        // The next ones wait for the answer.
        assert_eq!(type_(&mut terminal, "b"), []);
        assert_eq!(type_(&mut terminal, "가"), []);
        let sent = answer(&mut terminal, keys(0, "a"), found(2, 1));
        assert_eq!(sent, [ask(keys(1, "b가"))]);
        // There was room for a part of it, and a letter may be cut.
        let rest = TerminalAsk::Type {
            shell: 1,
            at: 3,
            keys: "가".as_bytes().get(1..).unwrap_or_default().to_vec(),
        };
        let sent = answer(&mut terminal, keys(1, "b가"), found(3, 3));
        assert_eq!(sent, [ask(rest.clone())]);
        // For nothing.
        assert_eq!(
            answer(&mut terminal, rest.clone(), found(4, 3)),
            [ask(rest.clone())]
        );
        assert_eq!(answer(&mut terminal, rest, found(5, 5)), []);

        // What was typed at a shell that has ended does not go to the next one.
        assert_eq!(type_(&mut terminal, "c"), [ask(keys(5, "c"))]);
        assert_eq!(type_(&mut terminal, "d"), []);
        let ended = Screen {
            ended: Some(0),
            ..found(6, 5)
        };
        assert_eq!(answer(&mut terminal, look(1, 0), ended.clone()), []);
        assert_eq!(terminal.shell(), Shell::Ended(0));
        assert_eq!(type_(&mut terminal, "e"), []);
        assert_eq!(answer(&mut terminal, keys(5, "c"), ended), []);
        assert_eq!(terminal.open(), [ask(OPEN)]);
        assert_eq!(terminal.open(), []);
        let next = |version, typed| Screen {
            shell: 2,
            ..found(version, typed)
        };
        let sent = answer(&mut terminal, OPEN, next(7, 0));
        assert_eq!(sent, [ask(look(7, 0))]);
        let at_the_next = |at, text: &str| TerminalAsk::Type {
            shell: 2,
            at,
            keys: text.into(),
        };
        assert_eq!(type_(&mut terminal, "f"), [ask(at_the_next(0, "f"))]);

        // Another UI ended this one too and started a third, and no answer has said so.
        assert_eq!(type_(&mut terminal, "rm -rf build\r"), []);
        let third = |version| Screen {
            shell: 3,
            ..found(version, 0)
        };
        assert_eq!(answer(&mut terminal, at_the_next(0, "f"), third(9)), []);
        let fresh = TerminalAsk::Type {
            shell: 3,
            at: 0,
            keys: b"g".to_vec(),
        };
        assert_eq!(type_(&mut terminal, "g"), [ask(fresh.clone())]);
        // An answer about the second one that comes late takes nothing away.
        assert_eq!(type_(&mut terminal, "h"), []);
        let late = Screen {
            ended: Some(0),
            ..next(8, 1)
        };
        assert_eq!(answer(&mut terminal, look(7, 0), late).len(), 1);
        assert_eq!(terminal.waiting, b"gh");
    }

    #[test]
    fn cp23_key_is_lost_while_older_lines_are_looked_at() {
        let mut terminal = running();
        let type_ =
            |terminal: &mut Terminal, text| terminal.press(Key::Text(text), Held::default());
        assert_eq!(type_(&mut terminal, "a"), [ask(keys(0, "a"))]);
        assert_eq!(terminal.scroll(5), [ask(look(0, 5))]);
        // This screen is not shown, and still it says how much was typed.
        assert_eq!(answer(&mut terminal, keys(0, "a"), found(2, 1)), []);
        assert_eq!(terminal.screen().unwrap().version, 1);
        assert_eq!(type_(&mut terminal, "b"), [ask(keys(1, "b"))]);
    }

    #[test]
    fn cp23_terminal_shows_an_older_screen_or_stands_still() {
        let mut terminal = running();
        // It looks again after each answer, whatever came in between.
        assert_eq!(
            answer(&mut terminal, look(1, 0), found(3, 0)),
            [ask(look(3, 0))]
        );
        assert_eq!(answer(&mut terminal, keys(0, ""), found(2, 0)), []);
        assert_eq!(terminal.screen().unwrap().version, 3);

        // Lines further back stand still, however long the wheel turns.
        assert_eq!(terminal.scroll(-1), []);
        assert_eq!(terminal.scroll(5), [ask(look(0, 5))]);
        assert_eq!(terminal.scroll(5), []);
        let back = |version, back| Screen {
            back,
            ..found(version, 0)
        };
        assert_eq!(
            answer(&mut terminal, look(0, 5), back(4, 5)),
            [ask(look(0, 10))]
        );
        assert_eq!(terminal.screen().unwrap().version, 3);
        // There were only seven.
        assert_eq!(answer(&mut terminal, look(0, 10), back(4, 7)), []);
        assert_eq!(terminal.screen().unwrap().back, 7);
        assert_eq!(answer(&mut terminal, look(3, 0), found(5, 0)), []);
        assert_eq!(terminal.screen().unwrap().back, 7);
        // Whoever types is at the end again, and it goes on.
        let sent = terminal.press(Key::Enter, Held::default());
        assert_eq!(sent, [ask(keys(0, "\r")), ask(look(0, 0))]);
        assert_eq!(
            answer(&mut terminal, look(0, 0), found(5, 0)),
            [ask(look(5, 0))]
        );

        // Nobody looks while it is not on the screen.
        terminal.hide();
        assert_eq!(answer(&mut terminal, look(5, 0), found(6, 1)), []);
        assert_eq!(terminal.show(24, 80), [ask(OPEN)]);
        assert_eq!(terminal.show(30, 90), []);
        let size = TerminalAsk::Size {
            rows: 30,
            columns: 90,
        };
        let sent = answer(&mut terminal, OPEN, found(6, 1));
        assert_eq!(sent, [ask(size), ask(look(6, 0))]);

        let why = Found::Terminal(Err(Text::new("no")));
        assert_eq!(terminal.arrived(&ask(look(6, 0)), why), []);
        assert_eq!(terminal.shell(), Shell::Failed("no"));
        assert_eq!(terminal.show(31, 90), []);
        assert_eq!(terminal.open().len(), 1);
    }

    #[test]
    fn cp23_paste_presses_a_key_or_is_cut() {
        let mut terminal = running();
        let pasted = terminal.paste("a\r\nb\n\u{1b}[201~\u{3}\u{9b}c\td");
        assert_eq!(pasted, [ask(keys(0, "a\rb\r[201~c\td"))]);
        let marks = Screen {
            modes: Modes {
                paste: true,
                ..Modes::default()
            },
            ..found(2, 12)
        };
        assert_eq!(answer(&mut terminal, keys(0, "a\rb\r[201~c\td"), marks), []);
        let long = "x".repeat(MAX_TYPED);
        let sent = terminal.paste(&long);
        let [Ask::Terminal(TerminalAsk::Type { at: 12, keys, .. })] = &*sent else {
            panic!("{sent:?}");
        };
        assert!(keys.starts_with(b"\x1b[200~x") && keys.len() == MAX_TYPED);
        assert_eq!(terminal.waiting.len(), MAX_TYPED + 12);
        assert_eq!(
            terminal.paste(&"x".repeat(MAX_WAITING - MAX_TYPED - 23)),
            []
        );
        assert_eq!(terminal.note(), Some(TOO_LONG));
        assert_eq!(terminal.waiting.len(), MAX_TYPED + 12);
        assert_eq!(
            terminal.paste(&"x".repeat(MAX_WAITING - MAX_TYPED - 24)),
            []
        );
        assert_eq!(terminal.note(), None);
        assert_eq!(terminal.waiting.len(), MAX_WAITING);
    }

    #[test]
    fn cp23_key_has_other_bytes_than_in_a_terminal() {
        let none = Held::default();
        let ctrl = Held { ctrl: true, ..none };
        let alt = Held { alt: true, ..none };
        let shift = Held {
            shift: true,
            ..none
        };
        let all = Held {
            shift: true,
            alt: true,
            ctrl: true,
        };
        let modes = Modes::default();
        let arrows = Modes {
            arrows: true,
            paste: false,
        };
        for (key, held, modes, sent) in [
            (Key::Text("가"), none, modes, "가"),
            (Key::Text("c"), ctrl, modes, "\u{3}"),
            (Key::Text("C"), ctrl, modes, "\u{3}"),
            (Key::Text("["), ctrl, modes, "\u{1b}"),
            (Key::Text("_"), ctrl, modes, "\u{1f}"),
            (Key::Text(" "), ctrl, modes, "\0"),
            (Key::Text("?"), ctrl, modes, "\u{7f}"),
            (Key::Text("1"), ctrl, modes, "1"),
            (Key::Text("2"), ctrl, modes, "\0"),
            (Key::Text("3"), ctrl, modes, "\u{1b}"),
            (Key::Text("4"), ctrl, modes, "\u{1c}"),
            (Key::Text("7"), ctrl, modes, "\u{1f}"),
            (Key::Text("8"), ctrl, modes, "\u{7f}"),
            (Key::Text("9"), ctrl, modes, "9"),
            (Key::Text("\u{12}"), ctrl, modes, "\u{12}"),
            (Key::Text("ab"), ctrl, modes, "ab"),
            (Key::Text("b"), alt, modes, "\u{1b}b"),
            (Key::Text("b"), all, modes, "\u{1b}\u{2}"),
            (Key::Enter, none, modes, "\r"),
            (Key::Enter, alt, modes, "\u{1b}\r"),
            (Key::Tab, none, modes, "\t"),
            (Key::Tab, shift, modes, "\u{1b}[Z"),
            (Key::Escape, none, modes, "\u{1b}"),
            (Key::Backspace, none, modes, "\u{7f}"),
            (Key::Up, none, modes, "\u{1b}[A"),
            (Key::Up, none, arrows, "\u{1b}OA"),
            (Key::Down, none, arrows, "\u{1b}OB"),
            (Key::Right, ctrl, arrows, "\u{1b}[1;5C"),
            (Key::Left, alt, modes, "\u{1b}[1;3D"),
            (Key::Home, none, modes, "\u{1b}[H"),
            (Key::End, all, modes, "\u{1b}[1;8F"),
            (Key::Insert, none, modes, "\u{1b}[2~"),
            (Key::Delete, shift, modes, "\u{1b}[3;2~"),
            (Key::PageUp, none, arrows, "\u{1b}[5~"),
            (Key::PageDown, none, modes, "\u{1b}[6~"),
            (Key::Function(1), none, modes, "\u{1b}OP"),
            (Key::Function(4), ctrl, modes, "\u{1b}[1;5S"),
            (Key::Function(5), none, modes, "\u{1b}[15~"),
            (Key::Function(6), none, modes, "\u{1b}[17~"),
            (Key::Function(10), none, modes, "\u{1b}[21~"),
            (Key::Function(11), none, modes, "\u{1b}[23~"),
            (Key::Function(12), shift, modes, "\u{1b}[24;2~"),
            (Key::Function(13), none, modes, ""),
        ] {
            let bytes = bytes(key, held, modes);
            assert_eq!(bytes, sent.as_bytes(), "{key:?} {held:?} {modes:?}");
        }
    }
}
