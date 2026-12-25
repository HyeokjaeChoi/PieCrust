//! The conversation by voice: what the agent answers is read aloud by a program of the system.
//!
//! Only answer text is read, sentence by sentence while it comes: no thinking, tool output, code,
//! tables or addresses, and of an approval or a question only that it waits. The words go to the
//! program on its stdin, never as an argument.

use std::collections::VecDeque;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread;

use piecrust_core::{Item, ItemId, Progress, Session, Turn};

/// Characters of one answer that are read.
const MAX_ANSWER: usize = 2000;
/// Characters of one utterance.
const MAX_SENTENCE: usize = 500;
const SKIPPED: &str = "코드 생략";
const REST: &str = "나머지는 화면에서 보세요";
const APPROVAL: &str = "승인을 기다립니다";
const QUESTION: &str = "답을 기다립니다";

/// The program of the system that reads aloud.
#[derive(Debug, Clone)]
pub enum Speak {
    Say(PathBuf),
    EspeakNg(PathBuf),
    SpdSay(PathBuf),
}

impl Speak {
    /// Only where the system puts its own programs, never from `PATH`. `Err` says what is missing.
    pub(super) fn find() -> Result<Self, String> {
        let there = |path: &str| Some(PathBuf::from(path)).filter(|path| path.is_file());
        if cfg!(target_os = "macos") {
            there("/usr/bin/say")
                .map(Self::Say)
                .ok_or_else(|| "읽어 줄 프로그램 /usr/bin/say가 없습니다".into())
        } else if cfg!(unix) {
            // Killing `espeak-ng` ends the sound. What `spd-say` asked for, a daemon speaks.
            there("/usr/bin/espeak-ng")
                .map(Self::EspeakNg)
                .or_else(|| there("/usr/bin/spd-say").map(Self::SpdSay))
                .ok_or_else(|| {
                    "읽어 줄 프로그램이 없습니다. espeak-ng나 spd-say를 설치하세요".into()
                })
        } else {
            Err("이 시스템에는 읽어 주기가 없습니다".into())
        }
    }

    /// `[[` begins a command to `say` and phonemes to `espeak-ng`, and a line that begins with
    /// `!-!` is a command to `spd-say`.
    fn input(&self, words: &str) -> String {
        let mut input = String::new();
        if matches!(self, Self::SpdSay(_)) {
            input.push(' ');
        }
        for c in words.chars() {
            if c == '[' && input.ends_with('[') {
                input.push(' ');
            }
            input.push(c);
        }
        input.push('\n');
        input
    }

    fn start(&self, words: &str) -> std::io::Result<Child> {
        let (program, args): (_, &[&str]) = match self {
            Self::Say(program) => (program, &["-f", "-"]),
            Self::EspeakNg(program) => (program, &["-v", "ko", "--stdin"]),
            Self::SpdSay(program) => (program, &["-l", "ko", "-w", "-e"]),
        };
        #[expect(
            clippy::disallowed_methods,
            reason = "a client starts the program that reads aloud"
        )]
        let mut command = Command::new(program);
        let mut child = command
            .args(args)
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        // Shorter than what a pipe holds, so this does not wait for the program. One that has
        // ended already says so with its status.
        if let Some(mut stdin) = child.stdin.take() {
            drop(stdin.write_all(self.input(words).as_bytes()));
        }
        Ok(child)
    }

    /// What a killed `spd-say` leaves speaking.
    fn cancel(&self) {
        let Self::SpdSay(program) = self else {
            return;
        };
        #[expect(
            clippy::disallowed_methods,
            reason = "a client starts the program that reads aloud"
        )]
        let mut command = Command::new(program);
        if let Ok(mut cancel) = command.arg("-C").stdin(Stdio::null()).spawn() {
            thread::spawn(move || cancel.wait());
        }
    }
}

/// The reading of one UI. It ends with it.
pub(super) struct Talk {
    speak: Result<Speak, String>,
    pub(super) on: bool,
    reader: Reader,
    queue: VecDeque<String>,
    speaking: Option<Child>,
    /// What was last said to wait, so that it is said once.
    approval: bool,
    question: Option<String>,
}

impl Talk {
    pub(super) fn new(speak: Result<Speak, String>) -> Self {
        Self {
            speak,
            on: false,
            reader: Reader::default(),
            queue: VecDeque::new(),
            speaking: None,
            approval: false,
            question: None,
        }
    }

    pub(super) fn speaks_with(&mut self, speak: Speak) {
        self.speak = Ok(speak);
    }

    /// Turns the conversation on or off. `Err` says what is missing.
    pub(super) fn toggle(&mut self, session: &Session) -> Result<(), String> {
        if self.on {
            self.stop();
            self.on = false;
        } else {
            if let Err(why) = &self.speak {
                return Err(why.clone());
            }
            self.reset(session);
            self.on = true;
        }
        Ok(())
    }

    /// Another session: what is read stops, and what it holds already is not read.
    pub(super) fn reset(&mut self, session: &Session) {
        self.stop();
        self.reader = Reader::after(session);
        (self.approval, self.question) = (false, None);
    }

    /// Stops at once, also the rest of the answer. Returns whether it was reading.
    pub(super) fn hush(&mut self) -> bool {
        let reading = self.is_reading();
        self.stop();
        self.reader.muted = true;
        reading
    }

    pub(super) fn is_reading(&self) -> bool {
        self.speaking.is_some() || !self.queue.is_empty()
    }

    pub(super) fn stop(&mut self) {
        self.queue.clear();
        if let Some(mut child) = self.speaking.take() {
            child.kill().ok();
            child.wait().ok();
            if let Ok(speak) = &self.speak {
                speak.cancel();
            }
        }
    }

    /// Takes in what the session holds now and reads on. Nothing new is begun while `listening`,
    /// so that it does not hear itself. Returns what went wrong.
    pub(super) fn follow(
        &mut self,
        session: &Session,
        waits: bool,
        listening: bool,
    ) -> Option<String> {
        if !self.on {
            return None;
        }
        if session.turn() == Turn::Stopping {
            self.hush();
        }
        let question = session.question().map(|asked| asked.id.as_str());
        let approval = waits && !self.approval;
        let asked = question.is_some() && self.question.as_deref() != question;
        // What the user is wanted for goes before what was being read.
        if approval || asked {
            self.stop();
        }
        self.queue.extend(approval.then(|| APPROVAL.to_owned()));
        self.queue.extend(asked.then(|| QUESTION.to_owned()));
        (self.approval, self.question) = (waits, question.map(str::to_owned));
        self.reader.read(session, &mut self.queue);
        if let Some(child) = &mut self.speaking {
            match child.try_wait() {
                Ok(None) => return None,
                Ok(Some(status)) if !status.success() => return Some(self.failed()),
                _ => self.speaking = None,
            }
        }
        if listening {
            return None;
        }
        let words = self.queue.pop_front()?;
        let started = self.speak.as_ref().ok().map(|speak| speak.start(&words));
        match started {
            Some(Ok(child)) => self.speaking = Some(child),
            _ => return Some(self.failed()),
        }
        None
    }

    fn failed(&mut self) -> String {
        (self.speaking, self.queue) = (None, VecDeque::new());
        self.reader.muted = true;
        "읽어 주지 못했습니다".into()
    }
}

impl Drop for Talk {
    fn drop(&mut self) {
        self.stop();
    }
}

/// How far the answers are read.
#[derive(Debug, Default)]
struct Reader {
    /// The last item that is dealt with.
    read: Option<ItemId>,
    /// The answer that still grows, and how many of its bytes are done.
    answer: Option<(ItemId, usize)>,
    /// Between the two fences of a code block.
    code: bool,
    /// A sentence of the line has been taken, and the line goes on.
    mid_line: bool,
    /// Since the last prompt: whether something was said to be left out, and how much was read.
    omitted: bool,
    said: usize,
    /// Until the next prompt.
    muted: bool,
}

impl Reader {
    /// What is there already is not read.
    fn after(session: &Session) -> Self {
        let read = session.transcript().iter().next_back().map(|(id, _)| id);
        Self {
            read,
            ..Self::default()
        }
    }

    fn read(&mut self, session: &Session, out: &mut VecDeque<String>) {
        // The newest first, so that `later` is the number of items behind one.
        let newer: Vec<_> = session
            .transcript()
            .iter()
            .rev()
            .take_while(|(id, _)| self.read.is_none_or(|read| *id > read))
            .collect();
        for (later, (id, item)) in newer.into_iter().enumerate().rev() {
            match item {
                Item::User(_) => (self.omitted, self.said, self.muted) = (false, 0, false),
                Item::Answer(text, progress) => {
                    let from = match self.answer.take() {
                        Some((of, from)) if of == id => from,
                        _ => {
                            (self.code, self.mid_line) = (false, false);
                            0
                        }
                    };
                    // A block counts as streaming until its message ends, so what comes behind
                    // it tells too that it is whole.
                    let whole = *progress != Progress::Streaming || later > 0;
                    let rest = text.as_str().get(from..).unwrap_or_default();
                    let taken = self.take(rest, whole, out);
                    if !whole {
                        self.answer = Some((id, from + taken));
                        return;
                    }
                }
                _ => {}
            }
            self.read = Some(id);
        }
    }

    /// Takes the whole sentences of `text`, all of it if it is `whole`. Returns the bytes taken.
    fn take(&mut self, text: &str, whole: bool, out: &mut VecDeque<String>) -> usize {
        let mut taken = 0;
        while let Some(rest) = text.get(taken..).filter(|rest| !rest.is_empty()) {
            let (line, broken) = match rest.split_once('\n') {
                Some((line, _)) => (line, true),
                None => (rest, false),
            };
            let ends_here = broken || whole;
            let start = line.trim_start();
            let fence = !self.mid_line && (start.starts_with("```") || start.starts_with("~~~"));
            if fence || self.code {
                if !ends_here {
                    break;
                }
                if fence {
                    self.code = !self.code;
                    if self.code {
                        self.omit(out);
                    }
                }
            } else if !self.mid_line && !ends_here && may_be_block(line) {
                break;
            } else if !self.mid_line && is_block(line) {
                if !ends_here {
                    break;
                }
                self.omit(out);
            } else {
                let body = if self.mid_line { line } else { unmarked(line) };
                let mut from = 0;
                for end in sentence_ends(body) {
                    self.say(body.get(from..end).unwrap_or_default(), out);
                    from = end;
                }
                let left = body.get(from..).unwrap_or_default();
                if !ends_here && left.len() <= MAX_SENTENCE * 3 {
                    if from > 0 {
                        taken += line.len() - body.len() + from;
                        self.mid_line = true;
                    }
                    break;
                }
                self.say(left, out);
                // Also a line without an end does not wait for ever.
                if !ends_here {
                    self.mid_line = true;
                    taken += line.len();
                    break;
                }
            }
            self.mid_line = false;
            taken += line.len() + usize::from(broken);
        }
        taken
    }

    fn omit(&mut self, out: &mut VecDeque<String>) {
        if !self.muted && !self.omitted {
            self.omitted = true;
            out.push_back(SKIPPED.to_owned());
        }
    }

    fn say(&mut self, sentence: &str, out: &mut VecDeque<String>) {
        if self.muted {
            return;
        }
        let (words, address) = spoken(sentence);
        let letters: Vec<char> = words.chars().collect();
        for part in letters.chunks(MAX_SENTENCE) {
            self.said += part.len();
            if self.said > MAX_ANSWER {
                self.muted = true;
                out.push_back(REST.to_owned());
                return;
            }
            out.push_back(part.iter().collect());
        }
        if address {
            self.omit(out);
        }
    }
}

/// The line may still turn out to be a fence, a table or indented code.
fn may_be_block(line: &str) -> bool {
    let start = line.trim_start();
    "```".starts_with(start)
        || "~~~".starts_with(start)
        || start.starts_with('|')
        || line.starts_with("    ")
        || line.starts_with('\t')
}

/// A row of a table, or a line of indented code.
fn is_block(line: &str) -> bool {
    let start = line.trim_start();
    let table = start.starts_with('|') || start.matches('|').count() >= 2;
    let indented = line.starts_with("    ") || line.starts_with('\t');
    table || indented && listed(start).is_none()
}

/// What stands behind the mark of a list.
fn listed(start: &str) -> Option<&str> {
    let number = start.trim_start_matches(|c: char| c.is_ascii_digit());
    let numbered = (number.len() < start.len())
        .then(|| {
            number
                .strip_prefix(". ")
                .or_else(|| number.strip_prefix(") "))
        })
        .flatten();
    numbered.or_else(|| {
        ["- ", "* ", "+ "]
            .iter()
            .find_map(|m| start.strip_prefix(m))
    })
}

/// The line without the marks of a heading, a quote or a list.
fn unmarked(line: &str) -> &str {
    let start = line.trim_start_matches(|c: char| c.is_whitespace() || c == '>' || c == '#');
    listed(start).unwrap_or(start)
}

/// Where sentences end inside a line.
fn sentence_ends(line: &str) -> impl Iterator<Item = usize> {
    line.char_indices().filter_map(|(at, c)| {
        let end = at + c.len_utf8();
        let next = line.get(end..)?.chars().next()?;
        (matches!(c, '.' | '!' | '?') && next.is_whitespace()).then_some(end)
    })
}

/// The words of a sentence without the marks of Markdown and without addresses, and whether an
/// address was left out.
fn spoken(sentence: &str) -> (String, bool) {
    let mut labels = String::new();
    let mut rest = sentence;
    // `[label](address)` is read as its label.
    while let Some((before, after)) = rest.split_once("](")
        && let Some((_, after)) = after.split_once(')')
        && let Some((head, label)) = before.rsplit_once('[')
    {
        labels.push_str(head.strip_suffix('!').unwrap_or(head));
        labels.push_str(label);
        rest = after;
    }
    labels.push_str(rest);
    let mut address = false;
    let kept: Vec<&str> = labels
        .split_whitespace()
        .filter(|word| {
            let word = word.trim_start_matches(['(', '<', '[', '`', '*', '"', '\'']);
            let is = word.contains("://")
                || word.starts_with("www.")
                || word.starts_with("mailto:")
                || word
                    .split_once('@')
                    .is_some_and(|(_, host)| host.contains('.'));
            address |= is;
            !is
        })
        .collect();
    let mut words = kept.join(" ");
    words.retain(|c| !matches!(c, '`' | '*' | '#' | '~'));
    if !words.chars().any(char::is_alphanumeric) {
        words.clear();
    }
    (words, address)
}

#[cfg(test)]
mod tests;
