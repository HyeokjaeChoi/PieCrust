use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use piecrust_client::attach::{
    Attachment, Folders, Picked, Reader, SHOWN_AFTER, STILL_READING, Tray, Waiting, listed, written,
};
use piecrust_client::files::Files;
use piecrust_client::memory::HOLD;
use piecrust_client::plugins;
use piecrust_client::points::WAY_BACK;
use piecrust_client::slash::{self, Meaning, Offer, meaning, offers};
use piecrust_client::voice::Dictation;
use piecrust_client::{
    Ask, Command, MAX_PROMPT, Naming, Recall, State, StatusPart, Vim, VimKey, heading, taken_back,
};
use piecrust_core::{Asked, Event, Item, ItemId, Session, Text, Turn, USER_SHELL, step};

use super::call::{Part, parts};
use super::find::Find;
use super::harness::{self, Menus};
use crate::shared::kit::theme::{self, FEW_STEPS, S2, S5};
use crate::shared::kit::{
    ClipboardContent, Copied, Picture, Pictures, Steps, TextEdit, Tx, Waker, starts,
};
use crate::shared::sight::{Held, Sight};
use crate::shared::{Own, Request, Seat};

const NO_ROOM: &str = "넣으면 256KiB가 넘어 넣지 않았습니다. 쓰던 글은 그대로입니다";
/// A prompt longer than this many bytes starts folded.
pub(super) const LONG_PROMPT: usize = 8 * 1024;
/// Seconds after which voice input is asked again.
const HEARD_AGAIN: f64 = 0.2;

/// What an unfolded item needs beside its text.
#[derive(Clone)]
pub(super) struct Unfolded {
    /// The arguments of a tool.
    pub(super) parts: Rc<[Part]>,
    /// The lines of a tool's output.
    pub(super) starts: Rc<[usize]>,
    changes: bool,
}

/// Steps of work without anything else between them.
struct Work {
    first: ItemId,
    steps: usize,
    /// Something came after it, and none of its steps goes on. It never changes again.
    done: bool,
}

#[derive(Default)]
pub(crate) struct Chat {
    pub(crate) seat: Seat,
    /// Said above the input until the user closes it or goes on.
    pub(crate) told: Option<Text>,
    /// What was said last of files that are not in the tray.
    unread: Text,
    pub(super) workspace: Text,
    /// The same as it is named on the disk, for the files that are attached. Empty before.
    folder: Folders,
    pub(super) session: Session,
    /// The items that `session` still has, oldest first. They give a row its item.
    pub(super) items: VecDeque<ItemId>,
    /// How many items were dropped before the first of `items`.
    pub(super) forgotten: u64,
    /// Counts the sessions shown so far, so that no row is taken for one of another session.
    pub(crate) attached: u32,
    pub(super) unfolded: BTreeMap<ItemId, Unfolded>,
    /// Oldest first.
    works: VecDeque<Work>,
    /// Work that is over and still shows its steps, by its first one.
    shown: BTreeSet<ItemId>,
    /// The end of the conversation is out of sight.
    pub(super) behind: bool,
    /// Where the conversation and the input lie in the window, as `[x, y, width, height]`.
    pub(super) laid: [[f32; 4]; 2],
    pub(super) draft: TextEdit,
    /// Which earlier prompt is in the input, and its words as they were put there.
    recall: Recall,
    recalled: String,
    /// The modes of vim, if the user turned them on.
    pub(super) vim: Option<Vim>,
    pub(super) find: Option<Find>,
    /// Said under the input until the next key or answer.
    pub(super) note: Option<(&'static str, Tone)>,
    /// The last message that this window sent, if it went without files.
    said: Option<String>,
    /// Of an answer.
    pub(super) copied: Copied,
    /// The problem or answer whose button to try again was pressed. It does not press twice.
    retried: Option<ItemId>,
    /// Of the command that a problem of the start asks for.
    pub(super) steps: Steps,
    /// When the turn began, on the clock of the window, and the whole seconds since.
    since: Option<f64>,
    pub(super) seconds: u64,
    pub(crate) menus: Menus,
    /// What the window does itself when it is written behind a `/`.
    own: Rc<[Own]>,
    /// What the line under the input shows of the session, as the user chose it.
    pub(crate) status: BTreeSet<StatusPart>,
    slash: slash::Menu,
    /// The files behind an `@`.
    pub(super) naming: Naming,
    /// The question that Enter in the composer answers. Not one that came while something else was
    /// being written: that is still a message of its own.
    answers: Option<String>,
    /// The files that go with the next prompt.
    pub(super) tray: Tray,
    /// Reads the files that the user names, off the thread of the window.
    pub(super) reader: Reader,
    /// Those of them that are shown as being read.
    shown_reading: Vec<u64>,
    /// Whether the files above the input have reached the screen as they are.
    sight: Sight,
    /// Beside the files of the tray, the small picture of each that is an image.
    pub(super) pictures: Vec<Option<Picture>>,
    /// `None` without a window: then no picture is made.
    decoder: Option<Rc<Pictures>>,
    /// Voice input. `None` in a window that was given none.
    pub(super) voice: Option<Dictation>,
    /// A log has come into the input while the user may have been writing there. Until it has stood
    /// in sight for a while, nothing sends the input: that would send the words of others unread.
    log: Option<Held>,
    /// The dictated words are to be sent: the conversation by voice.
    sends: bool,
    /// The pictures of the prompts that this window sent with files, by what was written.
    sent_pictures: Vec<(String, Vec<Option<Picture>>)>,
}

/// Prompts whose pictures are kept.
const KEPT_PICTURES: usize = 8;

impl Chat {
    pub(crate) fn new(own: Rc<[Own]>) -> Self {
        Self {
            own,
            ..Self::default()
        }
    }

    /// The window's own commands, with the shortcuts that they have now.
    pub(crate) fn commands(&mut self, own: Rc<[Own]>) {
        self.own = own;
    }

    /// Another session is shown. The input stays.
    pub(crate) fn attach(&mut self, workspace: Text, folder: Folders, session: Session) {
        // What was said belongs to where it was said.
        self.drop_dictation();
        if let Some(voice) = &mut self.voice {
            voice.reset(&session);
        }
        // Files were judged by the folder they were picked for, and another one does not get them
        // unasked. Without a folder there is no other one yet: a session of another build.
        let other = !folder.workspace.as_os_str().is_empty() && folder != self.folder;
        let left = other.then(|| {
            let read = self.reader.cancel_all();
            self.tray.leave(read)
        });
        let left = left.flatten();
        self.tray.moved();
        let folder = if other {
            folder
        } else {
            std::mem::take(&mut self.folder)
        };
        // One that this window has seen already has been in the input.
        let is_new = session.untaken() != self.session.untaken();
        *self = Self {
            voice: self.voice.take(),
            log: self.log.take(),
            seat: self.seat,
            workspace,
            folder,
            session,
            attached: self.attached.wrapping_add(1),
            draft: std::mem::take(&mut self.draft),
            own: self.own.clone(),
            vim: self.vim.take().map(|mut vim| {
                vim.start_over();
                vim
            }),
            status: std::mem::take(&mut self.status),
            // What was about to be sent stays with the input.
            tray: std::mem::take(&mut self.tray),
            reader: std::mem::take(&mut self.reader),
            shown_reading: std::mem::take(&mut self.shown_reading),
            pictures: std::mem::take(&mut self.pictures),
            decoder: self.decoder.clone(),
            // Told again only of what moves.
            laid: self.laid,
            menus: self.menus.anew(),
            ..Self::default()
        };
        self.follow();
        if is_new {
            self.take_untaken();
        }
        if let Some(why) = left {
            self.pictures.clear();
            self.tell(Text::new(&why));
        }
    }

    /// The words that the harness never took go back into the input, or only stand in the
    /// conversation if something else is there.
    fn take_untaken(&mut self) {
        if self.session.untaken().is_empty() || self.has_draft() {
            return;
        }
        let untaken = self.session.untaken().to_vec();
        let (words, hint) = taken_back(&untaken);
        for words in words {
            self.returned(words);
        }
        self.report(hint);
    }

    /// The window is there, and wakes when a file is read or a picture is ready.
    pub(crate) fn decodes(&mut self, waker: Waker) {
        self.reader.wakes(waker.clone());
        self.decoder = Some(Rc::new(Pictures::new(waker)));
    }

    /// Whether a file that was named has not come yet.
    #[cfg(test)]
    pub(crate) fn waits_for_reads(&self) -> bool {
        !self.reader.waiting().is_empty()
    }

    /// Returns why it is not in the tray, which the input says as well.
    pub(crate) fn attach_file(&mut self, file: Attachment) -> Option<String> {
        let why = self.tray.add(file).err();
        if let Some(why) = &why {
            self.tell(Text::new(why));
        }
        self.look_at_tray();
        why
    }

    #[cfg(test)]
    pub(crate) fn reads_with(&mut self, read: piecrust_client::attach::ReadFile) {
        self.reader.reads_with(read);
    }

    /// Files that the user picked, dropped or pasted at `named`. Text of the workspace becomes
    /// its path. They only are handed over here, and come in [`files`](Self::files).
    pub(crate) fn attach_paths(&mut self, paths: &[PathBuf], named: Duration) {
        for path in paths {
            self.reader.read(path, String::new(), &self.folder, named);
        }
    }

    /// An image or files are attached, and words go into the input.
    pub(super) fn pasted(&mut self, content: &ClipboardContent, named: Duration) {
        if !content.files().is_empty() {
            self.attach_paths(content.files(), named);
        } else if let Some(image) = content.image() {
            let name = "붙여넣은 그림.png".to_owned();
            self.reader.bytes(name, image.png().to_vec(), named);
        } else if !content.text().is_empty() {
            self.draft.insert(content.text());
        }
    }

    pub(super) fn allow(&mut self, at: usize, pressed: Duration) {
        self.tray.allow(at, pressed);
        self.sight.lose();
    }

    pub(super) fn detach(&mut self, at: usize) {
        self.tray.remove(at);
        self.look_at_tray();
    }

    /// Ends the reading of one file.
    pub(super) fn stop_reading(&mut self, id: u64) {
        self.reader.cancel(id);
    }

    /// Those that are shown as being read.
    pub(super) fn reading(&self) -> Vec<Waiting> {
        let mut waiting = self.reader.waiting();
        waiting.retain(|it| self.shown_reading.contains(&it.id));
        waiting
    }

    /// Call it with every turn of the window. Takes in what has been read, shows what takes
    /// longer, and says since when the files above the input are in sight. `covered`: something
    /// is over them. Returns whether the screen changes.
    pub(crate) fn files<S: 'static>(
        &mut self,
        now: f64,
        covered: bool,
        tx: &mut Tx,
        sight: impl Fn(&mut S) -> &mut Sight + 'static,
    ) -> bool {
        let clock = Duration::try_from_secs_f64(now).unwrap_or_default();
        let done = self.reader.take();
        let mut changed = !done.is_empty();
        for done in done {
            match done.picked {
                Ok(Picked::Mention(file)) => self.mention(&file),
                Ok(Picked::File(file)) => {
                    if let Err(why) = self.tray.add_named(file, done.named) {
                        self.unread(&done.name, &why);
                    }
                }
                Err(why) => self.unread(&done.name, &why),
            }
        }
        if changed {
            self.look_at_tray();
        }

        let mut shown = Vec::new();
        for waiting in self.reader.waiting() {
            let at = waiting.named + SHOWN_AFTER;
            if at <= clock {
                shown.push(waiting.id);
            } else {
                tx.wake_at(at.as_secs_f64());
            }
        }
        if shown != self.shown_reading {
            self.shown_reading = shown;
            self.tray.moved();
            self.sight.lose();
            changed = true;
        }

        if covered {
            self.tray.unseen();
            self.sight.lose();
        } else if self.tray.files().iter().any(|file| file.secret) {
            if self.tray.turn(clock) {
                self.sight.lose();
            }
            if self.sight.turn(now, tx, move |state| Some(sight(state))) {
                self.tray.on_screen(clock, |_| true);
            }
            if let Some(at) = self.tray.opens_at(clock) {
                tx.wake_at(at.as_secs_f64());
            }
        }
        changed | self.decoder.as_ref().is_some_and(|it| it.advance())
    }

    pub(crate) fn sight(&mut self) -> &mut Sight {
        &mut self.sight
    }

    /// The files above the input may not stand where they did, or were not looked at.
    pub(crate) fn files_moved(&mut self) {
        self.tray.moved();
        self.sight.lose();
    }

    /// The files of the tray changed. The same bytes are decoded once, as long as a picture of
    /// them is held.
    fn look_at_tray(&mut self) {
        self.sight.lose();
        let decoder = self.decoder.as_deref();
        let files = self.tray.files().iter();
        self.pictures = files.map(|file| decoder?.of(&file.bytes)).collect();
    }

    /// The pictures that go with a prompt of the conversation, as far as this window sent it.
    pub(super) fn pictures_of(&self, prompt: &str) -> &[Option<Picture>] {
        if listed(prompt).next().is_none() {
            return &[];
        }
        let mut sent = self.sent_pictures.iter().rev();
        let found = sent.find(|(text, _)| text == written(prompt));
        found.map_or(&[], |(_, pictures)| pictures)
    }

    /// The session did not take a prompt. It and its files are in the input again.
    pub(crate) fn refused(&mut self, prompt: &str) {
        self.returned(prompt);
        self.tray.returned();
        self.look_at_tray();
    }

    /// As the settings say. A mode that is there stays.
    pub(crate) fn set_vim(&mut self, on: bool) {
        self.vim = on.then(|| self.vim.take().unwrap_or_default());
    }

    /// Whether the keys of the input are commands and write nothing.
    pub(super) fn is_commanding(&self) -> bool {
        self.vim.as_ref().is_some_and(Vim::is_normal)
    }

    /// Returns whether vim took the key.
    pub(super) fn vim_key(&mut self, key: VimKey) -> bool {
        let asked = self.session.question().is_some();
        let Some(vim) = &mut self.vim else {
            return false;
        };
        // While the input method composes, every key is for it.
        if self.draft.is_composing() {
            return false;
        }
        // A question is answered with its number in either mode.
        if let VimKey::Char(c) = key
            && vim.is_normal()
            && asked
            && c.is_ascii_digit()
            && self.draft.text.bytes().all(|b| b.is_ascii_digit())
        {
            return false;
        }
        let (mut text, mut cursor) = (self.draft.text.clone(), self.draft.focus);
        if !vim.key(key, &mut text, &mut cursor) {
            return false;
        }
        if text != self.draft.text {
            self.write_over(&text);
        }
        self.draft.set_caret(cursor);
        true
    }

    fn write_over(&mut self, text: &str) {
        self.draft.set_selection(0, self.draft.text.len());
        self.draft.insert(text);
    }

    /// Up and down where the input has nowhere to go: the earlier prompts. Returns whether the
    /// key was for them.
    pub(super) fn recall_key(&mut self, older: bool) -> bool {
        let (from, to) = self.draft.range();
        if self.draft.is_composing() || from != to {
            return false;
        }
        let text = &self.draft.text;
        let last = text.chars().next_back().map_or(0, char::len_utf8);
        // An earlier prompt that is as it was, with the caret at its end. Vim has it on the last
        // character.
        let browses = self.recall.goes_on() && *text == self.recalled && to + last >= text.len();
        let at_edge = if older {
            to == 0
        } else {
            self.recall.goes_on() && to == text.len()
        };
        // A menu has the arrows, unless the user is going through the prompts.
        let listed = self.open_menu().is_some() || self.naming.open().is_some();
        if !(browses || at_edge && !listed) {
            return false;
        }
        let Some(next) = self.recall.step(&self.session, &self.draft.text, older) else {
            return false;
        };
        self.write_over(&next);
        self.draft.set_caret(self.draft.text.len());
        self.recalled.clone_from(&self.draft.text);
        self.close_menu();
        self.follow_naming();
        self.naming.close();
        true
    }

    pub(crate) fn session(&self) -> &Session {
        &self.session
    }

    pub(crate) fn turn(&self) -> Turn {
        self.session.turn()
    }

    pub(crate) fn tell(&mut self, told: Text) {
        self.told = Some(told);
    }

    /// Says why a file is not in the tray, below what was said of others and still stands there.
    fn unread(&mut self, name: &str, why: &str) {
        // A name of two lines would pass for what is said of two files.
        let why = format!("{}: {why}", name.replace('\n', " "));
        let so_far = self.told.take().filter(|told| *told == self.unread);
        self.unread = match so_far {
            Some(said) if said.as_str().lines().any(|line| line == why) => said,
            Some(said) => Text::new(&format!("{}\n{why}", said.as_str())),
            None => Text::new(&why),
        };
        self.told = Some(self.unread.clone());
    }

    /// What was said has done its work.
    pub(crate) fn go_on(&mut self) {
        (self.told, self.note) = (None, None);
    }

    /// A prompt that the session did not take is in the input again, behind what is there.
    pub(crate) fn returned(&mut self, prompt: &str) {
        self.recall.end();
        // A new `TextEdit` would lose the keyboard.
        self.draft.finish_composition();
        // Behind a `!` command the words would run as part of it.
        if self.draft.text.starts_with('!') && !prompt.starts_with('!') {
            self.draft.set_caret(0);
            self.draft.insert(&format!("{prompt}\n"));
            return;
        }
        self.draft.set_caret(self.draft.text.len());
        if !self.draft.text.is_empty() {
            self.draft.insert("\n");
        }
        self.draft.insert(prompt);
    }

    /// Words of a page behind what is in the input, on a line of their own, and before a `!`
    /// command. If that would be more than can be sent, nothing changes.
    pub(crate) fn quote(&mut self, words: &str) -> Result<(), &'static str> {
        self.draft.finish_composition();
        if self.draft.text.len() + words.len() >= MAX_PROMPT {
            return Err(NO_ROOM);
        }
        self.returned(words);
        Ok(())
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
    pub(crate) fn converse(&mut self) {
        if let Some(voice) = &mut self.voice {
            voice.converse(&self.session);
        }
    }

    pub(crate) fn is_conversing(&self) -> bool {
        self.voice.as_ref().is_some_and(Dictation::is_conversing)
    }

    pub(crate) fn is_reading(&self) -> bool {
        self.voice.as_ref().is_some_and(Dictation::is_reading)
    }

    /// Reads on in the answer. Returns whether the screen changes with it.
    pub(crate) fn read_aloud(&mut self, waits: bool) -> bool {
        let voice = self.voice.as_mut();
        voice.is_some_and(|voice| voice.follow(&self.session, waits))
    }

    /// Returns whether it was reading.
    pub(crate) fn hush(&mut self) -> bool {
        self.voice.as_mut().is_some_and(Dictation::hush)
    }

    /// What the words that were just dictated send. Nothing answers a question by voice, and
    /// nothing is sent past a card or without a session.
    pub(crate) fn send_heard(&mut self, card: bool) -> Option<Request> {
        if !std::mem::take(&mut self.sends) {
            return None;
        }
        let away = self.seat.opening || self.seat.state != State::Attached;
        let held = card
            || away
            || self.log.is_some()
            || self.reader.is_reading()
            || self.session.question().is_some();
        let request = if held { None } else { self.submit(false) };
        // Words that were heard begin no goal and ask no side question: only a press does.
        if held || matches!(request, Some(Request::With(..))) {
            if let Some(voice) = &mut self.voice {
                voice.kept_back();
            }
            return None;
        }
        request
    }

    /// Ends a recording, whose words still come. Returns whether there was one.
    pub(crate) fn stop_dictating(&mut self) -> bool {
        let voice = self.voice.as_mut().filter(|voice| voice.is_recording());
        voice.map(Dictation::stop).is_some()
    }

    /// A card takes the keys: a recording ends, and its words still come.
    pub(crate) fn cut_dictation(&mut self) {
        if let Some(voice) = &mut self.voice {
            voice.cut();
        }
    }

    /// The conversation is out of sight: a recording is thrown away. Returns whether there was
    /// one.
    pub(crate) fn cover_dictation(&mut self) -> bool {
        self.voice.as_mut().is_some_and(Dictation::cover)
    }

    /// Dictated words have just come, and an Enter would send them unread.
    pub(super) fn holds_enter(&self) -> bool {
        self.voice.as_ref().is_some_and(Dictation::holds_enter)
    }

    /// The dictated words are on the screen.
    pub(crate) fn words_seen(&mut self) {
        if let Some(voice) = &mut self.voice {
            voice.seen();
        }
    }

    pub(crate) fn log_came(&mut self) {
        self.log = Some(Held::default());
    }

    /// Call it with every turn of the window, with whether the input is in sight. `of` finds this
    /// again.
    pub(crate) fn look_at_log<S: 'static>(
        &mut self,
        visible: bool,
        tx: &mut Tx,
        of: impl Fn(&mut S) -> &mut Self + 'static,
    ) {
        if self.draft.text.is_empty() {
            self.log = None;
        }
        match &mut self.log {
            Some(log) if visible => log.turn_for(HOLD, tx, move |state| of(state).log.as_mut()),
            Some(log) => log.lose(),
            None => {}
        }
    }

    /// Whether what was `pressed` then must not send the input. After one that may, all may.
    pub(super) fn holds_log(&mut self, pressed: Duration) -> bool {
        self.log.take_if(|log| log.meant_for(HOLD, pressed));
        self.log.is_some()
    }

    /// Throws away what is under way. Returns whether there was something.
    pub(crate) fn drop_dictation(&mut self) -> bool {
        let voice = self.voice.as_mut().filter(|voice| voice.is_live());
        voice.map(Dictation::cancel).is_some()
    }

    /// Puts away what voice input said went wrong.
    pub(super) fn close_voice_note(&mut self) {
        if let Some(voice) = self.voice.as_mut().filter(|voice| !voice.is_live()) {
            voice.cancel();
        }
    }

    /// Only on the user's own wish: macOS fetches its speech model.
    pub(super) fn get_voice_model(&mut self) {
        if let Some(voice) = &mut self.voice {
            voice.install();
        }
    }

    /// Takes in what voice input heard. Returns whether the screen changes with it.
    fn hear(&mut self, now: f64, tx: &mut Tx) -> bool {
        let Some(voice) = &mut self.voice else {
            return false;
        };
        let before = voice.status();
        let words = voice.poll();
        if voice.is_live() {
            tx.wake_at(now + HEARD_AGAIN);
        }
        let changed = words.is_some() || voice.status() != before;
        if let Some(words) = words {
            if voice.sends_now() {
                // Only what was said alone, and never a command.
                let alone = self.draft.text.is_empty() && !self.draft.is_composing();
                self.sends = alone && !words.starts_with(['/', '!']);
                if !self.sends {
                    voice.kept_back();
                }
            }
            // At the caret. What sends it comes after. The input can take it back in one step.
            self.mention(&words);
        }
        changed
    }

    /// The words for a file, at the caret and apart from the words around it. What is selected
    /// stays.
    pub(crate) fn mention(&mut self, file: &str) {
        self.draft.finish_composition();
        let caret = self.draft.anchor.max(self.draft.focus);
        self.draft.set_caret(caret);
        let before = self.draft.text.get(..caret).unwrap_or_default();
        let ends_word = before.ends_with(|c: char| !c.is_whitespace());
        let apart = if ends_word { " " } else { "" };
        self.draft.insert(&format!("{apart}{file} "));
    }

    pub(crate) fn workspace(&self) -> &str {
        self.workspace.as_str()
    }

    /// The first prompt names a session everywhere.
    pub(crate) fn title(&self) -> Option<String> {
        let transcript = self.session.transcript();
        let first = transcript.iter().find_map(|(_, item)| match item {
            Item::User(text) => Some(text.as_str()),
            _ => None,
        });
        let title = heading(written(first?));
        Some(
            Some(title)
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| "첨부 파일".to_owned()),
        )
    }

    #[cfg(test)]
    pub(crate) fn draft(&self) -> &str {
        &self.draft.text
    }

    /// A syllable that is still being composed counts too.
    pub(crate) fn has_draft(&self) -> bool {
        !self.draft.text.is_empty() || self.draft.is_composing()
    }

    /// Whether there is work that can be stopped.
    /// Nothing was said in it yet.
    pub(crate) fn is_fresh(&self) -> bool {
        self.seat.state == State::Attached && self.items.is_empty()
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.seat.state == State::Attached && self.session.works()
    }

    /// Whether something goes on, even if it is being stopped.
    pub(crate) fn goes_on(&self) -> bool {
        self.is_busy()
            || self.seat.state == State::Attached && self.session.turn() == Turn::Stopping
    }

    /// The effects belong to the session process, which carried them out.
    pub(crate) fn apply(&mut self, event: Event) {
        let back = self.session.queue().returned_by(&event);
        let came_back = plugins::came_back(&event);
        let had_untaken = !self.session.untaken().is_empty();
        step(&mut self.session, event);
        for message in &back {
            self.returned(message);
        }
        if !back.is_empty() {
            self.report(came_back);
        }
        if !had_untaken {
            self.take_untaken();
        }
        self.follow_question();
        self.follow();
    }

    /// Costs what is new, not what is there.
    fn follow(&mut self) {
        while self.forgotten < self.session.transcript().forgotten() {
            self.forgotten += 1;
            if let Some(gone) = self.items.pop_front() {
                self.unfolded.remove(&gone);
                self.shorten_work(gone);
            }
        }
        let transcript = self.session.transcript();
        let last = self.items.back().copied();
        let new = transcript.iter().rev().map(|(id, _)| id);
        let new: Vec<ItemId> = new.take_while(|id| Some(*id) > last).collect();
        self.items.extend(new.iter().rev());
        // The user wants to see what their own command says.
        for &id in &new {
            if let Some(item) = transcript.get(id)
                && is_shell(item)
            {
                self.unfolded.insert(id, unfold(item));
            }
        }
        self.follow_work(&new);
        let transcript = self.session.transcript();
        for (id, unfolded) in &mut self.unfolded {
            if unfolded.changes
                && let Some(item) = transcript.get(*id)
            {
                *unfolded = unfold(item);
            }
        }
    }

    /// `new` has the newest first. Work that is done is not looked at again.
    fn follow_work(&mut self, new: &[ItemId]) {
        let transcript = self.session.transcript();
        let is_work = |id| transcript.get(id).is_some_and(is_work);
        for &id in new.iter().rev() {
            let before = self.items.binary_search(&id).ok();
            let before = before.and_then(|at| self.items.get(at.checked_sub(1)?));
            match self.works.back_mut() {
                _ if !is_work(id) => {}
                Some(work) if before.is_some_and(|before| is_work(*before)) => work.steps += 1,
                _ => self.works.push_back(Work {
                    first: id,
                    steps: 1,
                    done: false,
                }),
            }
        }
        for work in self.works.iter_mut().rev().take_while(|work| !work.done) {
            let from = self.items.partition_point(|id| *id < work.first);
            let mut steps = self.items.range(from..).take(work.steps);
            let goes_on = |id: &ItemId| transcript.get(*id).is_some_and(Item::is_open);
            let more = self.items.len() > from + work.steps;
            work.done = more && !steps.any(goes_on);
            // The user reads one of its steps, so all of them stay.
            let reads = |id| self.unfolded.contains_key(id);
            if work.done && self.items.range(from..).take(work.steps).any(reads) {
                self.shown.insert(work.first);
            }
        }
    }

    /// The oldest item is gone. The work that began with it begins with the next one.
    fn shorten_work(&mut self, gone: ItemId) {
        let Some(work) = self.works.front_mut().filter(|work| work.first == gone) else {
            return;
        };
        work.steps -= 1;
        let shown = self.shown.remove(&gone);
        match self.items.front() {
            Some(next) if work.steps > 0 => {
                work.first = *next;
                if shown {
                    self.shown.insert(*next);
                }
            }
            _ => {
                self.works.pop_front();
            }
        }
    }

    /// Whether this step is one of many that are over, which take one line together.
    pub(super) fn folds(&self, id: ItemId) -> Option<Fold> {
        if !self.session.transcript().get(id).is_some_and(is_work) {
            return None;
        }
        let at = self.works.partition_point(|work| work.first <= id);
        let work = self.works.get(at.checked_sub(1)?)?;
        (work.done && work.steps > FEW_STEPS).then(|| Fold {
            work: work.first,
            open: self.shown.contains(&work.first),
            starts: id == work.first,
        })
    }

    /// The steps from the one at `row` on.
    pub(super) fn steps(&self, row: usize) -> impl Iterator<Item = &Item> {
        let items = (row..).map_while(|row| self.item(row));
        items.map(|(_, item)| item).take_while(|item| is_work(item))
    }

    pub(super) fn toggle_work(&mut self, work: ItemId) {
        if !self.shown.remove(&work) {
            self.shown.insert(work);
        }
    }

    pub(super) fn item(&self, row: usize) -> Option<(ItemId, &Item)> {
        let id = *self.items.get(row)?;
        Some((id, self.session.transcript().get(id)?))
    }

    /// What the tool gave back so far.
    pub(super) fn output(&self, id: ItemId) -> &str {
        match self.session.transcript().get(id) {
            Some(Item::Tool(tool)) => tool.output.as_str(),
            _ => "",
        }
    }

    /// The text of an argument of an unfolded tool.
    pub(super) fn argument(&self, id: ItemId, nth: usize) -> &str {
        let unfolded = self.unfolded.get(&id);
        let part = unfolded.and_then(|unfolded| unfolded.parts.get(nth));
        part.map_or("", |part| part.text.as_str())
    }

    pub(super) fn toggle(&mut self, id: ItemId) {
        if self.unfolded.remove(&id).is_none()
            && let Some(item) = self.session.transcript().get(id)
        {
            self.unfolded.insert(id, unfold(item));
        }
    }

    /// Keeps the seconds of a turn. Returns whether they changed, and wakes the window only while
    /// a turn runs.
    pub(crate) fn tick(&mut self, now: f64, tx: &mut Tx) -> bool {
        let heard = self.hear(now, tx);
        self.slash.follow(&self.draft.text);
        let before = self.seconds;
        if !self.goes_on() {
            self.since = None;
            self.seconds = 0;
        } else {
            let since = *self.since.get_or_insert(now);
            // A clock never runs for longer than this holds.
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "not negative"
            )]
            let seconds = (now - since).max(0.0) as u64;
            self.seconds = seconds;
            #[expect(clippy::cast_precision_loss, reason = "seconds of one turn")]
            tx.wake_at(since + (seconds + 1) as f64);
        }
        let copied = self.steps.copied.tick(now) | self.copied.tick(now);
        before != self.seconds || heard || copied
    }

    /// As it is on the screen, with the syllable that is being composed.
    fn written(&self) -> String {
        self.draft.display().0
    }

    /// Call it with each frame: nobody is told of a syllable that is being composed.
    pub(crate) fn asks(&mut self) -> Option<Ask> {
        self.follow_question();
        self.follow_naming();
        self.naming.ask()
    }

    fn follow_question(&mut self) {
        let asked = self.session.question().map(|asked| &asked.id);
        // Also what the input method composes counts as written, and what is being dictated.
        let dictating = self.voice.as_ref().is_some_and(Dictation::is_recording);
        if asked.is_some() && !dictating && self.draft.display().0.is_empty() {
            self.answers = asked.cloned();
        }
    }

    /// The question, if Enter answers it.
    pub(super) fn answers(&self) -> Option<&Asked> {
        let asked = self.session.question();
        asked.filter(|asked| self.answers.as_ref() == Some(&asked.id))
    }

    pub(crate) fn is_written(&self, words: &str) -> bool {
        self.draft.text == words
    }

    /// The words of the input went as an answer. The files stay.
    pub(crate) fn answered(&mut self) {
        self.draft.clear();
        self.start_over();
        self.note = None;
    }

    pub(super) fn follow_naming(&mut self) {
        let (written, composed) = self.draft.display();
        let caret = match composed {
            Some((_, end)) => end,
            None if self.draft.anchor == self.draft.focus => self.draft.focus,
            None => 0,
        };
        self.naming.follow(written.get(..caret).unwrap_or_default())
    }

    /// Whether the files that it asked for have not come.
    pub(crate) fn waits_for_files(&self) -> bool {
        self.naming.waits()
    }

    pub(crate) fn files_arrived(&mut self, files: Result<Files, Text>) {
        self.naming.arrived(files);
    }

    /// Writes the file in place of the `@` and what is typed behind it. Returns whether there was
    /// one.
    pub(super) fn name(&mut self, at: usize) -> bool {
        let Some((from, file)) = self.naming.take(at) else {
            return false;
        };
        self.draft.finish_composition();
        self.draft.set_selection(from, self.draft.focus);
        self.draft.insert(&file);
        true
    }

    /// The commands that fit what is written, and the one that Enter takes. Nothing while there
    /// are none, or after the user closed them.
    pub(super) fn open_menu(&self) -> Option<(Vec<Offer<'_, '_, Own>>, usize)> {
        if !self.draft.text.starts_with('/') {
            return None;
        }
        let written = self.written();
        let picked = self.slash.picked(&written)?;
        let offers = offers(&written, &self.own, &self.session);
        let last = offers.len().checked_sub(1)?;
        Some((offers, picked.min(last)))
    }

    pub(super) fn pick(&mut self, at: usize) {
        self.slash.pick(&self.written(), at);
    }

    pub(super) fn close_menu(&mut self) {
        self.slash.close(&self.written());
    }

    /// Enter in the menu or a click on it. Nothing if what is written is all of a prompt, which
    /// can be sent.
    pub(super) fn take(&mut self, at: usize) -> Option<Taken> {
        let (offers, _) = self.open_menu()?;
        let prompt = match offers.get(at)? {
            Offer::Own(own) => return Some(Taken::Own(own.names[1])),
            Offer::Prompt(command) => format!("/{}", command.name.as_str()),
        };
        if self.draft.text == prompt {
            return None;
        }
        // Something may have to follow it.
        self.draft.clear();
        self.draft.insert(&format!("{prompt} "));
        Some(Taken::Written)
    }

    /// Nothing opens before the harness has said what there is.
    pub(crate) fn choose_model(&mut self, tx: &mut Tx) {
        if self.session.status().model.is_some() {
            self.menus.model.open();
            harness::reveal_chosen(tx);
        } else {
            self.say("모델을 아직 모릅니다");
        }
    }

    /// Whether the run has nothing more behind this answer: `Some(true)` at the end of the
    /// conversation, where the run may still go on.
    pub(super) fn ends(&self, answer: ItemId) -> Option<bool> {
        let at = self.items.partition_point(|id| *id <= answer);
        for id in self.items.range(at..) {
            match self.session.transcript().get(*id) {
                Some(Item::User(_)) => return Some(false),
                Some(Item::Answer(..) | Item::Thinking(..) | Item::Tool(_)) => return None,
                _ => {}
            }
        }
        Some(true)
    }

    /// The last message of the user, for the button that sends it again at the problem or the
    /// answer `at`. Only at the last one, while nothing runs and no message came after it.
    pub(super) fn to_retry(&self, at: ItemId) -> Option<&str> {
        let ready = self.session.turn() == Turn::Idle
            && !self.goes_on()
            && self.seat.state == State::Attached
            && !self.seat.opening
            && self.retried != Some(at);
        if !ready {
            return None;
        }
        let mut newer = self.session.transcript().iter().rev();
        loop {
            match newer.next()? {
                (id, _) if id == at => break,
                (_, Item::User(_) | Item::Problem(_)) => return None,
                _ => {}
            }
        }
        let said = newer.find_map(|(_, item)| match item {
            Item::User(text) => Some(text),
            _ => None,
        });
        // The harness tells what the message was, with the files and the text of a template in it.
        // So only what this window has sent itself goes again, letter for letter.
        (self.said.as_deref()).filter(|words| said == Some(&Text::new(words)))
    }

    /// Whether the announcement at `at` is the newest one that says that files were put back and
    /// that there is a way back.
    pub(super) fn undoes(&self, at: ItemId) -> bool {
        let mut newest = self.session.transcript().iter().rev();
        newest
            .find_map(|(id, item)| match item {
                Item::Announcement(text) if text.as_str().ends_with(WAY_BACK) => Some(id),
                _ => None,
            })
            .is_some_and(|id| id == at)
    }

    pub(super) fn retry(&mut self, at: ItemId) -> Option<Request> {
        let message = self.to_retry(at)?.to_owned();
        self.retried = Some(at);
        Some(Request::Resend(message))
    }

    /// It could not be sent, so the button is there again.
    pub(crate) fn not_resent(&mut self) {
        self.retried = None;
    }

    /// What to send, if it can be sent now. The draft stays until the app says that it is sent.
    /// With `steers` a run that goes on gets it before its next step.
    pub(super) fn submit(&mut self, steers: bool) -> Option<Request> {
        if let Some(command) = self.draft.text.strip_prefix('!') {
            let command = command.trim().to_owned();
            self.note = self.no_shell(&command).map(problem);
            return (self.note.is_none()).then_some(Request::Send(Command::Shell(command)));
        }
        match meaning(&self.draft.text, &self.own, &self.session) {
            Meaning::Prompt => {}
            Meaning::Own(own) => return Some(Request::Run(own.names[1])),
            Meaning::With(own, words) => {
                return Some(Request::With(own.names[1], words.to_owned()));
            }
            Meaning::Unknown => {
                self.say("없는 명령이라 보내지 않았습니다. /를 쓰면 명령이 보입니다");
                return None;
            }
        }
        // Without a session the desk of the app knows better why it cannot be sent.
        let why = match self.session.turn() {
            Turn::Stopping => Some("멈추는 중입니다. 멈춘 뒤에 보낼 수 있습니다"),
            Turn::Ended => Some("끝난 세션입니다. 이어서 하기를 누르면 보낼 수 있습니다"),
            Turn::Idle if !self.session.takes_prompts() => {
                Some("앞의 대화를 요약하는 중입니다. 끝난 뒤에 보낼 수 있습니다")
            }
            Turn::Idle | Turn::Waiting | Turn::Running => None,
        };
        self.note = why.map(problem);
        let prompt = self.draft.text.as_str();
        let goes = matches!(self.session.turn(), Turn::Waiting | Turn::Running);
        // A file that is still being read counts as a file.
        let reads = self.reader.is_reading();
        let files = reads || !self.tray.files().is_empty();
        let command = if files {
            Command::Attach {
                text: prompt.into(),
                steers: steers && goes,
                files: self.tray.uploads(),
            }
        } else if steers && goes {
            Command::Steer(prompt.into())
        } else {
            Command::Submit(prompt.into())
        };
        if let Some(asked) = self.answers()
            && !steers
            && !files
            && !prompt.trim().is_empty()
        {
            let id = asked.id.clone();
            let answer = Some(prompt.into());
            return Some(Request::Send(Command::Reply { id, answer }));
        }
        if reads {
            self.told = Some(Text::new(STILL_READING));
            return None;
        }
        if let Some(why) = self.tray.held() {
            self.told = Some(Text::new(&why));
            return None;
        }
        let something = files || !prompt.trim().is_empty();
        (self.note.is_none() && something).then_some(Request::Send(command))
    }

    /// Why a command cannot run now.
    fn no_shell(&self, command: &str) -> Option<&'static str> {
        if command.is_empty() {
            Some("! 뒤에 샌드박스 안에서 실행할 명령을 쓰세요")
        } else if self.session.shell_runs() {
            Some("앞의 명령이 아직 실행 중입니다. 중단하거나 기다리세요")
        } else if !self.session.takes_shell() && self.session.turn() != Turn::Ended {
            Some("지금은 실행할 수 없습니다. 잠시 뒤에 다시 보내세요")
        } else if self.session.turn() == Turn::Ended {
            Some("끝난 세션입니다. 이어서 하기를 누르면 보낼 수 있습니다")
        } else {
            None
        }
    }

    /// Whether what is written is a command for the sandbox.
    pub(super) fn writes_shell(&self) -> bool {
        self.draft.text.starts_with('!')
    }

    pub(crate) fn sent(&mut self) {
        self.close_voice_note();
        self.said = (self.tray.files().is_empty()).then(|| self.draft.text.clone());
        if self.pictures.iter().any(Option::is_some) {
            let pictures = std::mem::take(&mut self.pictures);
            self.sent_pictures.push((self.draft.text.clone(), pictures));
            if self.sent_pictures.len() > KEPT_PICTURES {
                self.sent_pictures.remove(0);
            }
        }
        self.tray.sent();
        self.sight.lose();
        self.pictures.clear();
        self.draft.clear();
        self.start_over();
        self.note = None;
    }

    /// What is written went into a panel. The files stay with the next message.
    pub(crate) fn taken(&mut self) {
        self.close_voice_note();
        self.draft.clear();
        self.start_over();
        self.note = None;
    }

    /// The message is gone, and the next one starts to be written.
    fn start_over(&mut self) {
        self.recall.end();
        if let Some(vim) = &mut self.vim {
            vim.start_over();
        }
    }

    /// How much height the page takes beside the conversation itself, also where it has less.
    pub(crate) fn around(&self) -> f32 {
        let [[.., conversation], [_, input, _, height]] = self.laid;
        input + height - conversation
    }

    /// Whether the words of an empty conversation fit above what the input takes. They would lie
    /// over the bar otherwise.
    pub(super) fn has_room(&self) -> bool {
        let words = theme::TITLE.line_height + S2 + 2.0 * theme::NOTE.line_height + S5;
        let [[.., height], _] = self.laid;
        // Nothing is laid out yet.
        height == 0.0 || height >= words
    }

    /// Says what kept something from being done, or went wrong.
    pub(crate) fn say(&mut self, why: &'static str) {
        self.note = Some(problem(why));
    }

    /// Says what went as it was meant, which is no warning.
    pub(crate) fn report(&mut self, news: &'static str) {
        self.note = Some((news, Tone::News));
    }
}

/// How what the status line says for a moment is meant.
#[derive(Clone, Copy)]
pub(super) enum Tone {
    Problem,
    News,
}

fn problem(why: &'static str) -> (&'static str, Tone) {
    (why, Tone::Problem)
}

/// What came of a choice in the menu of the commands.
pub(super) enum Taken {
    Own(&'static str),
    /// It is in the input now.
    Written,
}

/// How a step of work that is over is shown.
pub(super) struct Fold {
    /// The first step, which stands for all of them.
    pub(super) work: ItemId,
    pub(super) open: bool,
    /// The line for all of them comes before this one.
    pub(super) starts: bool,
}

/// What the agent does on the way to an answer.
fn is_work(item: &Item) -> bool {
    matches!(item, Item::Tool(_) | Item::Thinking(..)) && !is_shell(item)
}

/// A command that the user ran.
fn is_shell(item: &Item) -> bool {
    matches!(item, Item::Tool(tool) if tool.name.as_str() == USER_SHELL)
}

fn unfold(item: &Item) -> Unfolded {
    let (parts, starts) = match item {
        Item::Tool(tool) => (parts(&tool.name, &tool.input), starts(tool.output.as_str())),
        _ => (Rc::from([]), Rc::from([])),
    };
    Unfolded {
        parts,
        starts,
        changes: item.is_open(),
    }
}
