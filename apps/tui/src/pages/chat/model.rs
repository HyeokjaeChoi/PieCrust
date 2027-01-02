//! Where the reader is in the conversation, and what the keys do.

use crossterm::event::{KeyEvent, KeyModifiers};
use piecrust_client::attach::{Attachment, Reader, SHOWN_AFTER, STILL_READING, Tray};
use piecrust_client::files::Files;
use piecrust_client::pull::Unread;
use piecrust_client::slash::{self, Meaning, Offer, meaning, offers};
use piecrust_client::voice::Dictation;
use piecrust_client::{Ask, Command, MAX_PROMPT, Naming, Recall, Vim, VimKey, latin};
use piecrust_core::{Asked, Event, Item, ItemId, Session, Text, Turn};
use std::sync::Arc;
use std::time::Duration;

use super::find::Find;
use super::layout::{Row, Shelf, can_unfold};
use crate::shared::draft::Draft;
use crate::shared::menu::Entry;
use crate::shared::scroll::Scroll;
use crate::shared::{Reply, keys, theme};

/// A row of an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Place {
    pub(super) item: ItemId,
    pub(super) row: usize,
}

/// Some rows of one item that are on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Shown {
    pub(super) item: ItemId,
    pub(super) from: usize,
    pub(super) to: usize,
}

/// Whether a run goes on that a message can follow or steer.
/// A command of the user for the sandbox, if it can run now.
fn shell(command: &str, session: &Session) -> Reply {
    if command.is_empty() {
        Reply::Say("! 뒤에 샌드박스 안에서 실행할 명령을 쓰세요")
    } else if session.turn() == Turn::Ended {
        Reply::Say("끝난 세션입니다. /세션에서 고르면 이어집니다")
    } else if session.shell_runs() {
        Reply::Say("앞의 명령이 아직 실행 중입니다. 중단하거나 기다리세요")
    } else if !session.takes_shell() {
        Reply::Say("지금은 실행할 수 없습니다. 잠시 뒤에 다시 보내세요")
    } else {
        Reply::Send(Command::Shell(command.to_owned()))
    }
}

pub(super) fn goes_on(session: &Session) -> bool {
    matches!(session.turn(), Turn::Waiting | Turn::Running)
}

#[derive(Default)]
pub(crate) struct Chat {
    pub(super) draft: Draft,
    /// What the UI does itself when it is written behind a `/`.
    commands: &'static [Entry],
    menu: slash::Menu,
    /// The files behind an `@`.
    pub(super) naming: Naming,
    /// Of the one list that is open.
    pub(super) menu_scroll: Scroll,
    pub(super) shelf: Shelf,
    /// The first row on the screen. Without one the screen follows the end.
    anchor: Option<Place>,
    /// The picked item, while the keys go to the transcript and not to the input.
    pub(super) picked: Option<ItemId>,
    /// The keys go to the words to look for.
    pub(super) find: Option<Find>,
    pub(super) shown: Vec<Shown>,
    /// Which earlier prompt is in the input.
    recall: Recall,
    /// The modes of vim, if the user turned them on.
    pub(super) vim: Option<Vim>,
    pub(super) height: usize,
    /// Columns of the whole page. The transcript may have fewer.
    pub(super) width: usize,
    /// The files that go with the next prompt.
    pub(crate) tray: Tray,
    /// Reads the files that the user names, off the thread of the loop.
    pub(crate) reader: Reader,
    /// Those of them that are shown as being read.
    shown_reading: Vec<u64>,
    /// The files of the tray that the last frame shows.
    pub(super) drawn: Vec<Arc<[u8]>>,
    /// Voice input. `None` in a UI that was given none.
    pub(super) voice: Option<Dictation>,
    /// A log that was put into the input, until the user has had it in sight.
    pub(crate) log: Unread,
    /// The input before dictated words came, and the text with them.
    dictated: Option<(Draft, String)>,
    /// The dictated words are to be sent: the conversation by voice.
    sends: bool,
    /// The question that Enter in the input answers. Not one that came while something else was
    /// being written: that is still a message of its own.
    answers: Option<String>,
}

/// The path behind `/첨부` or `/attach`, as a terminal writes a file that was dropped on it: in
/// quotes, or with `\` before blanks. On Windows `\` separates folders, and a terminal quotes.
pub(crate) fn attached_path(written: &str) -> Option<String> {
    let rest = written.strip_prefix("/첨부 ");
    let rest = rest.or_else(|| written.strip_prefix("/attach "))?.trim();
    let quoted = ['\'', '"']
        .into_iter()
        .find_map(|quote| rest.strip_prefix(quote)?.strip_suffix(quote));
    let path = quoted.map_or_else(
        || {
            let mut escaped = false;
            let kept = rest.chars().filter(|c| {
                escaped = cfg!(unix) && !escaped && *c == '\\';
                !escaped
            });
            kept.collect()
        },
        str::to_owned,
    );
    (!path.is_empty()).then_some(path)
}

impl Chat {
    pub(crate) fn new(commands: &'static [Entry]) -> Self {
        Self {
            commands,
            ..Self::default()
        }
    }

    /// As the settings say. A mode that is there stays.
    pub(crate) fn set_vim(&mut self, on: bool) {
        self.vim = on.then(|| self.vim.take().unwrap_or_default());
    }

    /// Returns whether vim took the key.
    pub(crate) fn vim_key(&mut self, key: VimKey, session: &Session) -> bool {
        let Some(vim) = &mut self.vim else {
            return false;
        };
        if self.picked.is_some() || self.find.is_some() {
            return false;
        }
        // A question is answered with its number in either mode.
        if let VimKey::Char(c) = key
            && vim.is_normal()
            && c.is_ascii_digit()
            && session.question().is_some()
            && self.draft.text().bytes().all(|b| b.is_ascii_digit())
        {
            return false;
        }
        let (mut text, mut cursor) = (self.draft.text().to_owned(), self.draft.cursor());
        let taken = vim.key(key, &mut text, &mut cursor);
        if taken {
            self.draft.set(text, cursor);
        }
        taken
    }

    pub(crate) fn has_command(&self) -> bool {
        self.draft.text().starts_with('/')
    }

    /// Another session is shown. The input stays.
    pub(crate) fn attached(&mut self) {
        // What was said belongs to where it was said.
        self.drop_dictation();
        *self = Self {
            voice: self.voice.take(),
            log: std::mem::take(&mut self.log),
            draft: std::mem::take(&mut self.draft),
            commands: self.commands,
            vim: self.vim.take().map(|mut vim| {
                vim.start_over();
                vim
            }),
            height: self.height,
            width: self.width,
            tray: std::mem::take(&mut self.tray),
            reader: std::mem::take(&mut self.reader),
            shown_reading: std::mem::take(&mut self.shown_reading),
            ..Self::default()
        };
    }

    /// Takes all files off: those of the tray, and those that are being read. Says what to tell
    /// the user, where it is another workspace than the one they were picked for.
    pub(crate) fn leave_files(&mut self) -> Option<String> {
        let read = self.reader.cancel_all();
        self.tray.leave(read)
    }

    /// The names of the files that are shown as being read.
    pub(super) fn reading(&self) -> Vec<String> {
        let mut waiting = self.reader.waiting();
        waiting.retain(|it| self.shown_reading.contains(&it.id));
        waiting.into_iter().map(|it| it.name).collect()
    }

    /// Call it with every turn. Returns whether another file is shown as being read, or none.
    pub(crate) fn turn_files(&mut self, now: Duration, covered: bool) -> bool {
        if covered {
            self.tray.unseen();
        } else {
            self.tray.turn(now);
        }
        let waiting = self.reader.waiting().into_iter();
        let long = waiting.filter(|it| it.named + SHOWN_AFTER <= now);
        let shown: Vec<u64> = long.map(|it| it.id).collect();
        let changed = shown != self.shown_reading;
        self.shown_reading = shown;
        changed
    }

    /// When the files need a turn after `now`, without a key.
    pub(crate) fn files_change_at(&self, now: Duration) -> Option<Duration> {
        let waiting = self.reader.waiting().into_iter();
        let shows = waiting.map(|it| it.named + SHOWN_AFTER);
        shows
            .filter(|at| *at > now)
            .chain(self.tray.opens_at(now))
            .min()
    }

    /// The last frame has reached the terminal.
    pub(crate) fn files_written(&mut self, now: Duration) {
        let drawn = &self.drawn;
        let shows = |file: &Attachment| drawn.iter().any(|it| Arc::ptr_eq(it, &file.bytes));
        self.tray.on_screen(now, shows);
    }

    /// Call it after each event of the session.
    pub(crate) fn session_changed(&mut self, event_grew_text: bool) {
        self.shelf.session_changed(event_grew_text);
    }

    /// Call it after each input. The app asks the session.
    pub(crate) fn asks(&mut self) -> Option<Ask> {
        self.naming.follow(self.draft.before());
        self.naming.ask()
    }

    /// Whether the files that it asked for have not come.
    pub(crate) fn waits_for_files(&self) -> bool {
        self.naming.waits()
    }

    pub(crate) fn files_arrived(&mut self, files: Result<Files, Text>) {
        self.naming.arrived(files);
    }

    pub(crate) fn grows_text(event: &Event) -> bool {
        matches!(event, Event::BlockGrew { .. })
    }

    pub(crate) fn follows_end(&self) -> bool {
        self.anchor.is_none()
    }

    /// Whether the keys go to the transcript and not to the input.
    pub(crate) fn is_picking(&self) -> bool {
        self.picked.is_some() || self.find.is_some()
    }

    /// Whether a character that is typed goes into a text.
    pub(crate) fn is_writing(&self) -> bool {
        self.find.is_some() || self.picked.is_none() && self.has_draft()
    }

    /// The first rows of the transcript are on the screen.
    pub(super) fn shows_start(&self, session: &Session) -> bool {
        let first = session.transcript().iter().next();
        match (self.shown.first(), first) {
            (Some(shown), Some((id, _))) => shown.item == id && shown.from == 0,
            _ => true,
        }
    }

    pub(crate) fn paste(&mut self, pasted: &str) -> Reply {
        if let Some(find) = &mut self.find {
            find.paste(pasted);
            return Reply::Redraw;
        }
        self.picked = None;
        self.draft.insert(pasted);
        Reply::Redraw
    }

    pub(crate) fn listens(&mut self, voice: Option<Dictation>) {
        self.voice = voice;
    }

    /// Starts to listen, or ends and keeps what was said.
    pub(crate) fn dictate(&mut self) {
        if let Some(voice) = &mut self.voice {
            voice.toggle();
        }
    }

    /// Turns the conversation by voice on or off.
    pub(crate) fn converse(&mut self, session: &Session) {
        if let Some(voice) = &mut self.voice {
            voice.converse(session);
        }
    }

    pub(crate) fn is_conversing(&self) -> bool {
        self.voice.as_ref().is_some_and(Dictation::is_conversing)
    }

    pub(crate) fn is_reading(&self) -> bool {
        self.voice.as_ref().is_some_and(Dictation::is_reading)
    }

    /// Reads on in the answer. Returns whether the screen changes with it.
    pub(crate) fn read_aloud(&mut self, session: &Session, waits: bool) -> bool {
        let voice = self.voice.as_mut();
        voice.is_some_and(|voice| voice.follow(session, waits))
    }

    /// Returns whether it was reading.
    pub(crate) fn hush(&mut self) -> bool {
        self.voice.as_mut().is_some_and(Dictation::hush)
    }

    /// Another session is shown.
    pub(crate) fn reset_reading(&mut self, session: &Session) {
        if let Some(voice) = &mut self.voice {
            voice.reset(session);
        }
    }

    /// What the words that were just dictated send. Nothing answers a question by voice, nothing
    /// is sent past a card, and not from elsewhere than the input.
    pub(crate) fn send_heard(&mut self, session: &Session, card: bool) -> Option<Reply> {
        if !std::mem::take(&mut self.sends) {
            return None;
        }
        let elsewhere = self.picked.is_some() || self.find.is_some();
        let reads = self.reader.is_reading();
        if card || elsewhere || reads || self.log.waits() || session.question().is_some() {
            if let Some(voice) = &mut self.voice {
                voice.kept_back();
            }
            return None;
        }
        Some(self.submit(session, false))
    }

    /// Only on the user's own wish: macOS fetches its speech model.
    fn get_voice_model(&mut self) -> Reply {
        let Some(voice) = self.voice.as_mut().filter(|voice| voice.offers_install()) else {
            return Reply::Say("받을 음성 모델이 없습니다. 먼저 /받아쓰기를 해 보세요");
        };
        voice.install();
        self.clear_draft();
        Reply::Redraw
    }

    pub(crate) fn is_dictating(&self) -> bool {
        self.voice.as_ref().is_some_and(Dictation::is_live)
    }

    /// A card takes the keys: a recording ends, and its words still come.
    pub(crate) fn cut_dictation(&mut self) {
        if let Some(voice) = &mut self.voice {
            voice.cut();
        }
    }

    /// The page goes: a recording is thrown away.
    pub(crate) fn cover_dictation(&mut self) {
        if let Some(voice) = &mut self.voice {
            voice.cover();
        }
    }

    /// The frame with the dictated words is on the screen.
    pub(crate) fn words_seen(&mut self) {
        if let Some(voice) = &mut self.voice {
            voice.seen();
        }
    }

    /// Throws away what is under way.
    pub(crate) fn drop_dictation(&mut self) {
        if let Some(voice) = &mut self.voice {
            voice.cancel();
        }
    }

    /// Takes in what voice input heard. Returns whether the screen changes with it.
    pub(crate) fn hear(&mut self) -> bool {
        let Some(voice) = &mut self.voice else {
            return false;
        };
        let before = voice.status();
        let words = voice.poll();
        let changed = words.is_some() || voice.status() != before;
        if let Some(words) = words {
            if voice.sends_now() {
                // Only what was said alone, and never a command.
                self.sends = self.draft.text().is_empty() && !words.starts_with(['/', '!']);
                if !self.sends {
                    voice.kept_back();
                }
            }
            // At the cursor. What sends it comes after.
            let without = self.draft.clone();
            self.mention(&words);
            self.dictated = Some((without, self.draft.text().to_owned()));
        }
        changed
    }

    /// The keys of voice input, before those of the page. `works` says whether Esc has a run to
    /// stop. Returns whether the key was one of them.
    pub(crate) fn dictation_key(&mut self, key: &KeyEvent, works: bool) -> bool {
        let undoable = self.can_undo_dictation();
        let Some(voice) = &mut self.voice else {
            return false;
        };
        // Words that have just come have not been read: what would send them is dropped.
        if voice.holds_enter() && (keys::ENTER.is(key) || keys::STEER.is(key)) {
            return true;
        }
        let out = keys::ESCAPE.is(key) || keys::INTERRUPT.is(key);
        if voice.is_recording() && keys::ENTER.is(key) {
            voice.stop();
        } else if voice.is_live() && out
            // What went wrong is put away, where Esc has nothing else to do.
            || voice.status().is_some() && keys::ESCAPE.is(key) && !works
        {
            voice.cancel();
        } else if undoable && keys::UNDO_DICTATION.is(key) {
            if let Some((without, _)) = self.dictated.take() {
                self.draft = without;
                voice.taken_back();
            }
        } else {
            return false;
        }
        true
    }

    pub(super) fn can_undo_dictation(&self) -> bool {
        let dictated = self.dictated.as_ref();
        dictated.is_some_and(|(_, with)| with == self.draft.text())
    }

    /// The words for a file, at the cursor and apart from the words around it.
    pub(crate) fn mention(&mut self, file: &str) {
        let apart = if self.draft.ends_word() { " " } else { "" };
        self.paste(&format!("{apart}{file} "));
    }

    /// The submitted prompt is on its way.
    pub(crate) fn sent(&mut self) {
        // What voice input said went wrong is old now.
        if !self.is_dictating() {
            self.drop_dictation();
        }
        self.tray.sent();
        self.clear_draft();
        self.anchor = None;
    }

    /// A prompt that the session did not take is in the input again, behind what is there.
    pub(crate) fn returned(&mut self, prompt: &str) {
        self.recall.end();
        // Behind a `!` command the words would run as part of it.
        if self.draft.text().starts_with('!') && !prompt.starts_with('!') {
            let both = format!("{prompt}\n{}", self.draft.text());
            self.draft.replace(&both);
        } else {
            self.draft.append(prompt);
        }
    }

    /// Words of a page behind what is in the input, as [`returned`](Self::returned) puts them. If
    /// that would be more than can be sent, nothing changes.
    pub(crate) fn quote(&mut self, words: &str) -> Result<(), &'static str> {
        if self.draft.text().len() + words.len() >= MAX_PROMPT {
            return Err("넣으면 256KiB가 넘어 넣지 않았습니다. 쓰던 글은 그대로입니다");
        }
        self.returned(words);
        Ok(())
    }

    /// The session did not take a prompt. It and its files are in the composer again.
    pub(crate) fn refused(&mut self, prompt: &str) {
        self.returned(prompt);
        self.tray.returned();
    }

    pub(crate) fn written(&self) -> &str {
        self.draft.text()
    }

    pub(crate) fn has_draft(&self) -> bool {
        !self.draft.text().is_empty()
    }

    pub(crate) fn clear_draft(&mut self) {
        self.recall.end();
        self.draft.clear();
        if let Some(vim) = &mut self.vim {
            vim.start_over();
        }
    }

    pub(crate) fn key(&mut self, key: &KeyEvent, session: &Session) -> Reply {
        self.follow_question(session);
        self.menu.follow(self.draft.text());
        if let Some(reply) = self.scroll_key(key, session) {
            return reply;
        }
        if self.find.is_some() {
            return self.find_key(key, session);
        }
        if let Some(picked) = self.picked {
            return self.picking_key(key, session, picked);
        }
        if keys::PICK.is(key) {
            self.picked = session.transcript().iter().next_back().map(|(id, _)| id);
            return match self.picked {
                Some(id) => {
                    self.reveal(session, id);
                    Reply::Redraw
                }
                None => Reply::Say("아직 기록이 없습니다"),
            };
        }
        if let Some(reply) = self.menu_key(key, session) {
            return reply;
        }
        if let Some(c) = keys::typed(key)
            && self.vim_key(
                VimKey::Char(latin(c, key.modifiers == KeyModifiers::SHIFT)),
                session,
            )
        {
            return Reply::Redraw;
        }
        // There Backspace only moves, and Delete cuts as `x` does.
        for (binding, c) in [(keys::BACKSPACE, 'h'), (keys::DELETE, 'x')] {
            if binding.is(key)
                && self.vim.as_ref().is_some_and(Vim::is_normal)
                && self.vim_key(VimKey::Char(c), session)
            {
                return Reply::Redraw;
            }
        }
        if keys::ENTER.is(key) {
            return self.submit(session, false);
        }
        if keys::STEER.is(key) && goes_on(session) && self.has_draft() {
            return self.submit(session, true);
        }
        if keys::OLDER.is(key) || keys::NEWER.is(key) {
            return Reply::redraw_if(self.recall(session, keys::OLDER.is(key)));
        }
        // An arrow that has nowhere to go in the input scrolls. Terminals also send arrows for
        // the wheel on the alternate screen, so the wheel works without taking the mouse, and
        // the terminal's own selection still does.
        for (binding, up) in [(keys::UP, true), (keys::DOWN, false)] {
            if binding.is(key) {
                let moved = self.draft.move_row(up, self.draft_width());
                return Reply::redraw_if(moved || self.scroll(session, up, 1));
            }
        }
        Reply::redraw_if(self.draft.key(key))
    }

    /// Puts the prompt before or after the recalled one into the input. After the last one comes
    /// what was being written.
    fn recall(&mut self, session: &Session, older: bool) -> bool {
        let next = self.recall.step(session, self.draft.text(), older);
        next.inspect(|text| self.draft.replace(text)).is_some()
    }

    /// The commands that fit what is written, and the one that Enter takes. Nothing while there
    /// are none, or after the user closed them.
    pub(super) fn open_menu<'a>(
        &self,
        session: &'a Session,
    ) -> Option<(Vec<Offer<'static, 'a, Entry>>, usize)> {
        let written = self.draft.text();
        let picked = self
            .menu
            .picked(written)
            .filter(|_| self.picked.is_none() && self.find.is_none())?;
        let offers = offers(written, self.commands, session);
        let last = offers.len().checked_sub(1)?;
        Some((offers, picked.min(last)))
    }

    /// The files that fit the name behind an `@`, while the keys go to the input.
    pub(super) fn open_naming(&self) -> Option<&Naming> {
        let writes = self.picked.is_none() && self.find.is_none();
        (writes && self.naming.open().is_some()).then_some(&self.naming)
    }

    /// Returns whether one was open.
    pub(crate) fn close_menu(&mut self, session: &Session) -> bool {
        if self.open_menu(session).is_some() {
            self.menu.close(self.draft.text());
        } else if self.open_naming().is_some() {
            self.naming.close();
        } else {
            return false;
        }
        true
    }

    fn naming_key(&mut self, key: &KeyEvent) -> Option<Reply> {
        let naming = self.open_naming()?;
        let picked = naming.picked();
        let next = if keys::UP.is(key) {
            picked.saturating_sub(1)
        } else if keys::DOWN.is(key) {
            picked + 1
        } else if keys::ENTER.is(key) {
            if let Some((at, file)) = naming.take(picked) {
                self.draft.rewrite(at, &file);
                return Some(Reply::Redraw);
            }
            // Whoever is faster than the list does not mean to send half of a name.
            return naming.waits().then_some(Reply::Nothing);
        } else {
            return None;
        };
        self.naming.pick(next);
        Some(Reply::redraw_if(self.naming.picked() != picked))
    }

    fn menu_key(&mut self, key: &KeyEvent, session: &Session) -> Option<Reply> {
        let Some((offers, picked)) = self.open_menu(session) else {
            return self.naming_key(key);
        };
        let next = if keys::UP.is(key) {
            picked.saturating_sub(1)
        } else if keys::DOWN.is(key) {
            (picked + 1).min(offers.len() - 1)
        } else if keys::ENTER.is(key) {
            let written = match offers.get(picked)? {
                Offer::Own(entry) => return Some(Reply::Run(entry)),
                Offer::Prompt(command) => format!("/{}", command.name.as_str()),
            };
            // Something may have to follow it, so only what is written already is sent.
            if self.draft.text() == written {
                return None;
            }
            self.draft.replace(&format!("{written} "));
            return Some(Reply::Redraw);
        } else {
            return None;
        };
        self.menu.pick(self.draft.text(), next);
        Some(Reply::redraw_if(next != picked))
    }

    pub(super) fn follow_question(&mut self, session: &Session) {
        let asked = session.question().map(|asked| &asked.id);
        // What is being dictated counts as written.
        let dictating = self.voice.as_ref().is_some_and(Dictation::is_recording);
        if asked.is_some() && !dictating && self.draft.text().is_empty() {
            self.answers = asked.cloned();
        }
    }

    /// The question, if Enter answers it.
    pub(super) fn answers<'a>(&self, session: &'a Session) -> Option<&'a Asked> {
        let asked = session.question();
        asked.filter(|asked| self.answers.as_ref() == Some(&asked.id))
    }

    /// The number of a choice stands for it, and 0 passes the question over.
    fn answer(&self, asked: &Asked) -> Command {
        let typed = self.draft.text().trim();
        let number = typed.parse::<usize>().ok();
        let choice = number.and_then(|n| asked.choices.get(n.checked_sub(1)?));
        let answer = match choice {
            Some(choice) => Some(choice.as_str().to_owned()),
            None if number == Some(0) => None,
            None => Some(self.draft.text().to_owned()),
        };
        let id = asked.id.clone();
        Command::Reply { id, answer }
    }

    fn submit(&mut self, session: &Session, steers: bool) -> Reply {
        // A file that is still being read counts as a file.
        let reads = self.reader.is_reading();
        let files = reads || !self.tray.files().is_empty();
        if self.draft.text().trim().is_empty() && !files {
            // In the conversation by voice, Enter in the empty input is the press that listens.
            if self.is_conversing() && session.question().is_none() {
                self.dictate();
                return Reply::Redraw;
            }
            return Reply::Nothing;
        }
        // Not in the list of commands: the line of voice input names it when it is of use.
        if matches!(
            self.draft.text().trim_end(),
            "/받아쓰기 받기" | "/dictate get"
        ) {
            return self.get_voice_model();
        }
        if let Some(path) = attached_path(self.draft.text()) {
            return Reply::Attach(path);
        }
        match meaning(self.draft.text(), self.commands, session) {
            Meaning::Prompt => {}
            Meaning::Own(entry) => return Reply::Run(entry),
            Meaning::With(entry, words) => return Reply::Begin(entry, words.to_owned()),
            Meaning::Unknown => {
                return Reply::Say("없는 명령이라 보내지 않았습니다. /도움말에 목록이 있습니다");
            }
        }
        if let Some(command) = self.draft.text().strip_prefix('!') {
            return shell(command.trim(), session);
        }
        match session.turn() {
            Turn::Idle if !session.takes_prompts() => {
                Reply::Say("앞의 대화를 요약하는 중입니다. 끝난 뒤에 보낼 수 있습니다")
            }
            Turn::Idle | Turn::Waiting | Turn::Running if reads => Reply::Say(STILL_READING),
            Turn::Running
                if !steers
                    && !files
                    && let Some(asked) = self.answers(session) =>
            {
                Reply::Send(self.answer(asked))
            }
            Turn::Idle | Turn::Waiting | Turn::Running if self.tray.held().is_some() => {
                Reply::Say("비밀이 든 파일로 보입니다. 보내려면 같은 /첨부를 한 번 더 하세요")
            }
            Turn::Idle | Turn::Waiting | Turn::Running => {
                let (text, steers) = (self.draft.text().to_owned(), steers && goes_on(session));
                Reply::Send(if files {
                    let files = self.tray.uploads();
                    Command::Attach {
                        text,
                        steers,
                        files,
                    }
                } else if steers {
                    Command::Steer(text)
                } else {
                    Command::Submit(text)
                })
            }
            Turn::Stopping => Reply::Say("멈추는 중입니다. 멈춘 뒤에 보낼 수 있습니다"),
            Turn::Ended => Reply::Say("끝난 세션입니다. /세션에서 고르면 이어집니다"),
        }
    }

    fn scroll_key(&mut self, key: &KeyEvent, session: &Session) -> Option<Reply> {
        let page = self.height.saturating_sub(2).max(1);
        let moved = if keys::PAGE_UP.is(key) {
            self.scroll(session, true, page)
        } else if keys::PAGE_DOWN.is(key) {
            self.scroll(session, false, page)
        } else if keys::TOP.is(key) {
            let first = session.transcript().iter().next();
            self.go_to(session, first.map(|(item, _)| Place { item, row: 0 }))
        } else if keys::BOTTOM.is(key) {
            self.go_to(session, None)
        } else {
            return None;
        };
        Some(Reply::redraw_if(moved))
    }

    fn picking_key(&mut self, key: &KeyEvent, session: &Session, picked: ItemId) -> Reply {
        let transcript = session.transcript();
        let next = if keys::UP.is(key) {
            transcript.iter().rev().find(|(id, _)| *id < picked)
        } else if keys::DOWN.is(key) {
            transcript.iter().find(|(id, _)| *id > picked)
        } else if keys::ESCAPE.is(key) || keys::PICK.is(key) {
            self.picked = None;
            return Reply::Redraw;
        } else if keys::FIND.is(key) {
            self.find("");
            return Reply::Redraw;
        } else if keys::TOGGLE.is(key) {
            if !transcript.get(picked).is_some_and(can_unfold) {
                return Reply::Say("이 항목은 접힌 부분이 없습니다");
            }
            self.shelf.toggle(picked);
            self.reveal(session, picked);
            return Reply::Redraw;
        } else if keys::ENTER.is(key) {
            let text = transcript.get(picked).map(text_of);
            return text.map_or(Reply::Nothing, Reply::Copy);
        } else {
            return Reply::Nothing;
        };
        let Some((id, _)) = next else {
            return Reply::Nothing;
        };
        self.picked = Some(id);
        self.reveal(session, id);
        Reply::Redraw
    }

    /// Scrolls to the item unless its first row is on the screen.
    fn reveal(&mut self, session: &Session, id: ItemId) {
        let visible = |shown: &Shown| shown.item == id && shown.from == 0;
        self.settle(session);
        if !self.shown.iter().any(visible) {
            self.go_to(session, Some(Place { item: id, row: 0 }));
        }
    }

    /// Scrolls to the row unless it is on the screen. Some rows above it are shown too.
    pub(super) fn show_row(&mut self, session: &Session, place: Place) {
        self.settle(session);
        let visible =
            |shown: &Shown| shown.item == place.item && (shown.from..shown.to).contains(&place.row);
        if !self.shown.iter().any(visible) {
            self.go_to(session, Some(place));
            self.scroll(session, true, self.height / 3);
        }
    }

    /// Returns whether the screen shows something else now.
    fn go_to(&mut self, session: &Session, anchor: Option<Place>) -> bool {
        let before = (self.anchor.is_none(), self.shown.first().copied());
        self.anchor = anchor;
        self.settle(session);
        before != (self.anchor.is_none(), self.shown.first().copied())
    }

    fn scroll(&mut self, session: &Session, up: bool, rows: usize) -> bool {
        self.settle(session);
        let Some(top) = self.shown.first().copied() else {
            return false;
        };
        let transcript = session.transcript();
        let mut left = rows;
        let mut place = Place {
            item: top.item,
            row: top.from,
        };
        while up && left > 0 {
            if place.row >= left {
                place.row -= left;
                break;
            }
            left -= place.row;
            place.row = 0;
            let Some((id, item)) = transcript.iter().rev().find(|(id, _)| *id < place.item) else {
                break;
            };
            place = Place {
                item: id,
                row: self.shelf.rows(id, item).len(),
            };
        }
        if !up {
            for (id, item) in transcript.iter().skip_while(|(id, _)| *id < top.item) {
                let row = if id == place.item { place.row } else { 0 };
                let rows = self.shelf.rows(id, item).len();
                place = Place {
                    item: id,
                    row: row + left,
                };
                if row + left < rows {
                    break;
                }
                left -= rows - row;
            }
        }
        self.go_to(session, Some(place))
    }

    /// Call it before painting, and never paint with another size.
    pub(super) fn resize(&mut self, session: &Session, width: usize, height: usize) {
        if width != self.shelf.width() {
            // Find the text that was at the top again.
            let top = self.anchor.and_then(|place| {
                let item = session.transcript().get(place.item)?;
                let row = *self.shelf.rows(place.item, item).get(place.row)?;
                Some((place.item, item, row))
            });
            self.shelf.set_width(width);
            if let Some((id, item, old)) = top {
                let same = |row: &Row| row.part == old.part && row.start <= old.start;
                let row = self.shelf.rows(id, item).iter().rposition(same);
                self.anchor = Some(Place {
                    item: id,
                    row: row.unwrap_or_default(),
                });
            }
        }
        self.height = height;
        self.begin_find(session);
        self.settle(session);
    }

    /// Works out what is on the screen. Looks only at the items there.
    // ponytail: away from the end it first walks past the items before or behind, some ten
    // nanoseconds each. Give core's transcript a lookup by id if 65,000 items turn out slow.
    fn settle(&mut self, session: &Session) {
        let transcript = session.transcript();
        self.shown.clear();
        let mut left = self.height;
        let mut at_end = true;
        if let Some(anchor) = self.anchor {
            let last = transcript.iter().next_back().map(|(id, _)| id);
            for (id, item) in transcript.iter().skip_while(|(id, _)| *id < anchor.item) {
                if left == 0 {
                    break;
                }
                let rows = self.shelf.rows(id, item).len();
                let from = if id == anchor.item { anchor.row } else { 0 };
                // The row may be gone since the item was folded or cut short.
                let from = from.min(rows - 1);
                let to = rows.min(from + left);
                left -= to - from;
                self.shown.push(Shown { item: id, from, to });
                at_end = to == rows && Some(id) == last;
            }
        }
        // Nothing is left below: show a full screen up to the end, and follow it from now on.
        if at_end {
            self.anchor = None;
            self.shown.clear();
            left = self.height;
            for (id, item) in transcript.iter().rev() {
                if left == 0 {
                    break;
                }
                let to = self.shelf.rows(id, item).len();
                let from = to.saturating_sub(left);
                left -= to - from;
                self.shown.push(Shown { item: id, from, to });
            }
            self.shown.reverse();
        }
        if let (Some(first), Some(last)) = (self.shown.first(), self.shown.last()) {
            self.shelf.keep(first.item, last.item);
        }
    }

    fn draft_width(&self) -> usize {
        draft_width(self.width)
    }
}

/// The text of an item as it was, without the breaks and signs of the screen.
fn text_of(item: &Item) -> String {
    match item {
        Item::User(text)
        | Item::Answer(text, _)
        | Item::Thinking(text, _)
        | Item::Dismissed(text)
        | Item::Notice(text)
        | Item::HarnessStderr(text)
        | Item::Announcement(text)
        | Item::Problem(text) => text.as_str().to_owned(),
        Item::Tool(tool) => [&tool.name, &tool.input, &tool.output]
            .map(Text::as_str)
            .join("\n"),
    }
}

/// The width that the input has for text on a screen of a width. The last column is for the
/// cursor.
pub(super) fn draft_width(screen: usize) -> usize {
    screen.saturating_sub(usize::from(theme::INDENT) + 1).max(1)
}
