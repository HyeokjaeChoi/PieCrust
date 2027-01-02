//! Undo and fork over the whole program, beside a model that keeps a full copy of the tree and of
//! the conversation. Random sequences of what a user and an agent do are run on both, and the two
//! are compared after every step. The model calls nothing of the product.
//!
//! `PIECRUST_MODEL_SEQUENCES=n` runs n sequences from a random seed, to search by hand.
#![cfg(unix)]
#![expect(
    clippy::disallowed_methods,
    reason = "the test is the user around the program: it reads how much to search, kills what it \
              starts, and waits for what nothing tells"
)]

use std::cell::{Cell, RefCell};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{Debug, Display};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command as Program, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use piecrust_client::points::{At, Effect, Look, Mark, Restore, WaysBack};
use piecrust_client::{Ask, Branch, Command, Found, Link, Open, SessionId, Update, connect};
use piecrust_core::status::Order;
use piecrust_core::{FilePath, Item, ItemId, Session, Text, Turn, step};
use piecrust_testkit::{Block, RealHome, Reply};
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::test_runner::{Config, RngAlgorithm, TestCaseError, TestRng, TestRunner};
use serde_json::{Value, json};

type Tried<T = ()> = Result<T, String>;
type Tree = BTreeMap<String, String>;
/// What a change does: each path with its new content, or none. What goes comes first.
type Edits = Vec<(String, Option<String>)>;
/// How often each rare case came.
type Seen = BTreeMap<&'static str, u32>;

/// No wait takes longer.
const PATIENCE: Duration = Duration::from_secs(60);
const NAMES: [&str; 5] = ["a", "b", "d/c", "d/e", "new"];
/// So many files that only a command changes at once, so that a kill can come half way.
const MANY: usize = 150;

#[derive(Debug, Clone, Copy)]
enum Change {
    Write {
        name: u8,
        again: bool,
    },
    Remove(u8),
    Rename(u8, u8),
    /// A file in place of the folder `d`, or the folder again.
    Folder,
    /// All of `many/`, which only a command does.
    Many,
}

#[derive(Debug, Clone, Copy)]
enum Choice {
    Chosen,
    All,
    Part(u32),
}

#[derive(Debug, Clone, Copy)]
struct Put {
    /// Which message or way back.
    which: u8,
    choice: Choice,
    /// By hand, after the list was shown: to one of the files that were sent, or else this.
    between: Option<(bool, Change)>,
    /// Kills the process that puts the files back when so much is done.
    kill: Option<u8>,
}

#[derive(Debug, Clone)]
enum Step {
    /// Each with whether the `write` tool does it, if it can.
    Turn(Vec<(bool, Change)>),
    Hand(Change),
    Undo(Put),
    TakeBack(Put),
    Fork(u8, bool),
    Go(u8),
    Limit,
    KillTurn(Change),
}

/// A run of the agent, or one time that files were put back.
struct Run {
    session: usize,
    before: Tree,
    /// None if the process was killed in it.
    after: Option<Tree>,
    /// By the `write` tool.
    wrote: BTreeSet<String>,
    back: Option<Back>,
}

struct Back {
    earlier: usize,
    files: BTreeSet<String>,
}

#[derive(Clone)]
struct Message {
    run: usize,
    text: String,
    answer: Option<String>,
}

struct Conversation {
    id: String,
    messages: Vec<Message>,
    limit: Option<u64>,
    /// How many branches lie between it and the first session.
    depth: usize,
    /// It has not asked the model anything.
    fresh: bool,
    /// For each turn that was killed, how many messages came before it.
    lost: Vec<usize>,
    /// How often it has been told of files that were put back, or not.
    told: usize,
}

#[derive(Default)]
struct Model {
    tree: Tree,
    sessions: Vec<Conversation>,
    current: usize,
    /// In the order of time.
    runs: Vec<Run>,
    /// Every content that each path has had, and every one that a hand has put somewhere.
    had: BTreeMap<String, BTreeSet<String>>,
    hand: BTreeSet<String>,
    number: u64,
}

impl Model {
    fn next(&mut self) -> u64 {
        self.number += 1;
        self.number
    }

    fn here(&mut self) -> &mut Conversation {
        &mut self.sessions[self.current]
    }

    fn has_folder(&self) -> bool {
        self.tree.keys().any(|path| path.starts_with("d/"))
    }

    /// Writes this path, and first takes away what stands in its way: the file `d` where the folder
    /// would be, or what is in the folder where the file would be.
    fn write(&self, path: &str, content: String) -> Edits {
        let in_the_way = self.tree.keys().filter(|other| {
            (path.starts_with("d/") && *other == "d") || (path == "d" && other.starts_with("d/"))
        });
        let mut edits: Edits = in_the_way.map(|other| (other.clone(), None)).collect();
        edits.push((path.to_owned(), Some(content)));
        edits
    }

    /// What this change does to the tree as it is.
    fn edits(&mut self, change: Change, who: &str, seen: &mut Seen) -> Edits {
        let number = self.next();
        let new = format!("{who}-{number}");
        let own = |path: &&String| *path != "README" && !path.starts_with("many/");
        let own: Vec<String> = self.tree.keys().filter(own).cloned().collect();
        let picked = |n: u8| own.get(usize::from(n) % own.len().max(1)).cloned();
        let name = |n: u8| NAMES[usize::from(n) % NAMES.len()].to_owned();
        let mut edits = Edits::new();
        match change {
            Change::Write { name: n, again } => {
                let path = name(n);
                let had = self.had.get(&path).filter(|_| again);
                let earlier = had.and_then(|had| had.iter().nth(number as usize % had.len()));
                edits = self.write(&path, earlier.cloned().unwrap_or(new));
            }
            Change::Remove(file) => edits.extend(picked(file).map(|path| (path, None))),
            Change::Rename(file, to) => {
                let to = name(to);
                if let Some(from) = picked(file).filter(|from| *from != to) {
                    let content = self.tree.get(&from).cloned().unwrap_or_default();
                    edits.push((from, None));
                    edits.extend(self.write(&to, content));
                    // Both may take `d` away.
                    edits.dedup();
                    *seen.entry("rename").or_default() += 1;
                }
            }
            Change::Folder if self.tree.contains_key("d") => {
                edits.push(("d".to_owned(), None));
                edits.push(("d/c".to_owned(), Some(new)));
            }
            Change::Folder => {
                let below = own.iter().filter(|path| path.starts_with("d/"));
                edits.extend(below.map(|path| (path.clone(), None)));
                edits.push(("d".to_owned(), Some(new)));
            }
            Change::Many => edits.extend((0..MANY).map(|at| {
                let content = format!("{who}-{number}-{at:03}");
                (format!("many/{at:03}"), Some(content))
            })),
        }
        edits
    }

    fn apply(&mut self, edits: &Edits, by_hand: bool, seen: &mut Seen) {
        let folder = self.has_folder();
        for (path, content) in edits {
            let Some(content) = content else {
                self.tree.remove(path);
                continue;
            };
            let had = self.had.entry(path.clone()).or_default();
            if !had.insert(content.clone()) && self.tree.get(path) != Some(content) {
                *seen.entry("a content that came back").or_default() += 1;
            }
            if by_hand {
                self.hand.insert(content.clone());
            }
            self.tree.insert(path.clone(), content.clone());
        }
        if folder && !self.has_folder() {
            *seen
                .entry("a folder gone, or a file in its place")
                .or_default() += 1;
        }
    }

    /// What the list of the files as they were before this run must say, with whether each file is
    /// chosen: only if the `write` tool wrote it, and it changed in no stretch between the whole
    /// runs of this conversation.
    fn look(&self, from: usize, wrote: &BTreeSet<String>) -> BTreeMap<String, (Effect, bool)> {
        let line: BTreeSet<usize> = self.sessions[self.current]
            .messages
            .iter()
            .map(|message| message.run)
            .collect();
        let then = &self.runs[from].before;
        let (mut others, mut last) = (BTreeSet::new(), then);
        for (at, run) in self.runs.iter().enumerate().skip(from) {
            // Putting files back is a part of what is undone only if that is what is undone.
            let ours = match run.back {
                Some(_) => at == from,
                None => line.contains(&at),
            };
            if let Some(after) = run.after.as_ref().filter(|_| ours) {
                others.extend(differ(last, &run.before));
                last = after;
            }
        }
        others.extend(differ(last, &self.tree));
        let listed = |path: String| {
            let effect = match (then.get(&path), self.tree.get(&path)) {
                (None, _) => Effect::Goes,
                (_, None) => Effect::Returns,
                _ => Effect::Changes,
            };
            let chosen = !others.contains(&path) && wrote.contains(&path);
            (path, (effect, chosen))
        };
        differ(then, &self.tree).into_iter().map(listed).collect()
    }

    /// The ways back that this session offers, the newest first.
    fn ways(&self) -> Vec<usize> {
        let offered = |at: &usize| {
            let run = &self.runs[*at];
            let back = run.back.as_ref();
            back.is_some_and(|back| run.session == self.current || back.earlier == self.current)
        };
        (0..self.runs.len()).rev().filter(offered).collect()
    }
}

/// One of `count` messages, seldom the first: a branch before that one has nothing left to undo.
fn pick(which: u8, count: usize) -> usize {
    let which = usize::from(which);
    match count {
        2.. if !which.is_multiple_of(7) => 1 + which % (count - 1),
        _ => 0,
    }
}

/// The paths that are not the same in both.
fn differ(a: &Tree, b: &Tree) -> BTreeSet<String> {
    let paths = a.keys().chain(b.keys());
    let paths = paths.filter(|path| a.get(*path) != b.get(*path));
    paths.cloned().collect()
}

/// What putting these files back makes of the tree. One whose way a file or a folder that was not
/// chosen blocks stays as it is.
fn put_back(now: &Tree, then: &Tree, sent: &BTreeSet<String>) -> Tree {
    let mut tree = now.clone();
    tree.retain(|path, _| !sent.contains(path) || then.contains_key(path));
    for path in sent {
        let Some(content) = then.get(path) else {
            continue;
        };
        let blocked = match path.as_str() {
            "d" => tree.keys().any(|path| path.starts_with("d/")),
            path => path.starts_with("d/") && tree.contains_key("d"),
        };
        if !blocked {
            tree.insert(path.clone(), content.clone());
        }
    }
    tree
}

fn said(error: impl Display) -> String {
    error.to_string()
}

fn same<T: PartialEq + Debug>(what: &str, product: T, model: T) -> Tried {
    if product == model {
        return Ok(());
    }
    Err(format!(
        "{what} differs\n  product: {product:?}\n  model:   {model:?}"
    ))
}

/// Names only the files that differ.
fn same_tree(product: &Tree, model: &Tree) -> Tried {
    let of = |tree: &Tree| -> Vec<(String, Option<String>)> {
        let paths = differ(product, model).into_iter().take(8);
        paths
            .map(|path| (path.clone(), tree.get(&path).cloned()))
            .collect()
    };
    same("the tree", of(product), of(model))
}

/// The files of the workspace, and what a writer of PieCrust has left there.
fn snapshot(workspace: &Path) -> Tried<(Tree, Vec<PathBuf>)> {
    let (mut tree, mut left) = (Tree::new(), Vec::new());
    let mut folders = vec![workspace.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).map_err(said)? {
            let entry = entry.map_err(said)?;
            let (name, path) = (entry.file_name(), entry.path());
            let name = name.to_string_lossy();
            if name == ".git" {
                continue;
            } else if entry.file_type().map_err(said)?.is_dir() {
                folders.push(path);
            } else if name.starts_with(".piecrust") {
                left.push(path);
            } else {
                let relative = path.strip_prefix(workspace).map_err(said)?;
                let content = fs::read_to_string(&path).map_err(said)?;
                tree.insert(relative.to_string_lossy().into_owned(), content);
            }
        }
    }
    Ok((tree, left))
}

fn until(what: &str, mut holds: impl FnMut() -> bool) -> Tried {
    let until = Instant::now() + PATIENCE;
    while !holds() {
        if Instant::now() > until {
            return Err(format!("never: {what}"));
        }
        thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}

/// What a real UI holds: the link, and its own copy of the session.
struct Ui {
    session: Session,
    link: Link,
}

impl Ui {
    fn open(home: &RealHome, open: Open) -> Tried<(Self, String)> {
        let mut ui = Self {
            session: Session::default(),
            link: connect(home.config(), Some(open)),
        };
        match ui.next()? {
            Update::Attached { id, .. } => Ok((ui, id)),
            other => Err(format!("not attached: {other:?}")),
        }
    }

    fn next(&mut self) -> Tried<Update> {
        let update = self.link.updates.recv_timeout(PATIENCE).map_err(said)?;
        match &update {
            Update::Attached { session, .. } => self.session = (**session).clone(),
            Update::Event(event) => drop(step(&mut self.session, event.clone())),
            Update::Problem(problem) => return Err(problem.as_str().to_owned()),
            _ => {}
        }
        Ok(update)
    }

    fn until(&mut self, holds: impl Fn(&Session) -> bool) -> Tried {
        while !holds(&self.session) {
            self.next()?;
        }
        Ok(())
    }

    fn send(&self, command: Command) -> Tried {
        self.link.commands.try_send(command).map_err(said)
    }

    /// Asks, and waits for the answer that `of` knows.
    fn ask<T>(&mut self, ask: Ask, of: fn(Found) -> Option<Result<T, Text>>) -> Tried<T> {
        self.send(Command::Ask(ask))?;
        loop {
            if let Update::Found(_, found) = self.next()?
                && let Some(found) = of(found)
            {
                return found.map_err(|why| why.as_str().to_owned());
            }
        }
    }

    fn ways_back(&mut self) -> Tried<WaysBack> {
        self.ask(Ask::WaysBack, |found| match found {
            Found::WaysBack(ways) => Some(ways),
            _ => None,
        })
    }

    /// The messages of the user with the answers, without what PieCrust says.
    fn conversation(&self) -> Vec<(String, Option<String>)> {
        let mut said: Vec<(String, Option<String>)> = Vec::new();
        for (_, item) in self.session.transcript().iter() {
            match item {
                Item::User(text) => said.push((text.as_str().to_owned(), None)),
                Item::Answer(text, _) => {
                    if let Some((_, answer)) = said.last_mut() {
                        answer.get_or_insert_default().push_str(text.as_str());
                    }
                }
                _ => {}
            }
        }
        said
    }

    fn message_id(&self, at: usize) -> Tried<ItemId> {
        let items = self.session.transcript().iter();
        let mut ids = items.filter_map(|(id, item)| matches!(item, Item::User(_)).then_some(id));
        ids.nth(at).ok_or_else(|| "no such message".to_owned())
    }

    fn announced(&self, before: Option<ItemId>) -> impl Iterator<Item = &str> {
        let items = self.session.transcript().iter();
        items.filter_map(move |(id, item)| match item {
            Item::Announcement(text) if before.is_none_or(|end| id < end) => Some(text.as_str()),
            _ => None,
        })
    }

    /// What was told of files that were put back, or not.
    fn of_files(&self, before: Option<ItemId>) -> Vec<&str> {
        let told =
            |said: &&str| said.contains("되돌렸습니다") || said.contains("되돌리지 않았습니다");
        self.announced(before).filter(told).collect()
    }
}

/// The real program in a made-up home, and the model beside it.
struct World<'a> {
    home: RealHome,
    /// None while no session is open.
    ui: Option<Ui>,
    model: Model,
    seen: &'a mut Seen,
    /// What was done, to be read after a failure.
    log: Vec<String>,
}

impl World<'_> {
    fn count(&mut self, what: &'static str) {
        *self.seen.entry(what).or_default() += 1;
    }

    fn ui(&mut self) -> Tried<&mut Ui> {
        self.ui.as_mut().ok_or_else(|| "no UI".to_owned())
    }

    /// The folder of the points of the only workspace.
    fn points(&self) -> Tried<PathBuf> {
        let mut folders = fs::read_dir(self.home.kept().join("workspaces")).map_err(said)?;
        let points = |entry: std::io::Result<fs::DirEntry>| {
            let points = entry.ok()?.path().join("points");
            points.is_dir().then_some(points)
        };
        folders
            .find_map(points)
            .ok_or_else(|| "no points".to_owned())
    }

    /// The runs as PieCrust has noted them.
    fn journal(&self) -> Tried<Vec<Value>> {
        let file = self.points()?.join("points.json");
        let noted = fs::read_to_string(file).map_err(said)?;
        let mut noted: Value = serde_json::from_str(&noted).map_err(said)?;
        match noted["runs"].take() {
            Value::Array(runs) => Ok(runs),
            other => Err(format!("no runs: {other}")),
        }
    }

    #[expect(
        clippy::disallowed_types,
        reason = "the lock of the session is held until its process has ended"
    )]
    fn wait_for_the_end(&self, session: usize) -> Tried {
        let id = &self.model.sessions[session].id;
        let lock = self.home.kept().join("sessions").join(id).join("lock");
        fs::File::open(lock)
            .and_then(|lock| lock.lock_shared())
            .map_err(said)
    }

    fn end(&mut self) -> Tried {
        let ui = self.ui()?;
        ui.send(Command::End)?;
        ui.until(|session| session.turn() == Turn::Ended)?;
        self.ui = None;
        self.wait_for_the_end(self.model.current)
    }

    fn start(&mut self, session: usize) -> Tried {
        let id = self.model.sessions[session].id.clone();
        let (mut ui, attached) = Ui::open(&self.home, Open::Existing(id.clone()))?;
        same("the session that was opened", attached, id)?;
        // Waits until the files are taken, so that what a hand does next is the user's.
        ui.ways_back()?;
        if self.model.sessions[session].fresh {
            same("spent in a new branch", ui.session.cost().spent, 0)?;
        }
        self.model.current = session;
        self.ui = Some(ui);
        Ok(())
    }

    fn go(&mut self, session: usize) -> Tried {
        self.end()?;
        self.start(session)
    }

    fn compare(&mut self) -> Tried {
        // This comes first: it waits until the end of the last run is noted.
        let ways = self.ui()?.ways_back()?;
        let (tree, left) = snapshot(&self.home.workspace())?;
        same_tree(&tree, &self.model.tree)?;
        same("left beside the files", left, Vec::new())?;

        let ui = self.ui.as_ref().ok_or("no UI")?;
        let here = &self.model.sessions[self.model.current];
        let messages = here.messages.iter();
        let messages = messages.map(|message| (message.text.clone(), message.answer.clone()));
        same("the conversation", ui.conversation(), messages.collect())?;
        same("the limit", ui.session.cost().limit, here.limit)?;

        let journal = self.journal()?;
        let noted = journal.iter().map(|run| {
            let files = run["back"]["files"].as_array().map(|files| {
                let names = files.iter().filter_map(Value::as_str).map(str::to_owned);
                names.collect::<BTreeSet<String>>()
            });
            let session = run["session"].as_str().unwrap_or_default().to_owned();
            let has = |key: &str| !run[key].is_null();
            (session, has("from"), has("to"), files)
        });
        let expected = self.model.runs.iter().map(|run| {
            let files = run.back.as_ref().map(|back| back.files.clone());
            let session = self.model.sessions[run.session].id.clone();
            (session, true, run.after.is_some(), files)
        });
        same("the journal", noted.collect::<Vec<_>>(), expected.collect())?;

        let offered = ways.ways.iter();
        let offered = offered.map(|way| (way.run, way.files as usize));
        let expected = self.model.ways().into_iter().map(|at| {
            let files = self.model.runs[at].back.as_ref();
            let id = journal[at]["id"].as_u64().unwrap_or_default();
            (id, files.map_or(0, |back| back.files.len()))
        });
        same(
            "the ways back",
            offered.collect::<Vec<_>>(),
            expected.collect(),
        )
    }

    fn hand(&mut self, change: Change) -> Tried {
        let edits = self.model.edits(change, "hand", self.seen);
        self.by_hand(edits)
    }

    fn by_hand(&mut self, edits: Edits) -> Tried {
        self.log.push(format!("  by hand: {edits:?}"));
        let workspace = self.home.workspace();
        for (path, content) in &edits {
            let file = workspace.join(path);
            match content {
                None => {
                    fs::remove_file(file).map_err(said)?;
                    // Only if it is empty now.
                    drop(fs::remove_dir(workspace.join("d")));
                }
                Some(content) => {
                    fs::create_dir_all(file.parent().ok_or("no folder")?).map_err(said)?;
                    fs::write(file, content).map_err(said)?;
                }
            }
        }
        self.model.apply(&edits, true, self.seen);
        Ok(())
    }

    /// The call of `bash` that does these edits.
    fn command(change: Change, edits: &Edits) -> Reply {
        let command = match (change, edits.first()) {
            (Change::Many, Some((_, Some(first)))) => {
                let content = first.trim_end_matches("000");
                format!("for f in many/*; do printf %s {content}${{f#many/}} > $f; done")
            }
            _ => {
                let edit = |(path, content): &(String, Option<String>)| match content {
                    None => format!("rm {path}; rmdir d 2>/dev/null"),
                    Some(content) => {
                        format!("mkdir -p $(dirname {path}); printf %s {content} > {path}")
                    }
                };
                let edits: Vec<String> = edits.iter().map(edit).collect();
                format!("{}; true", edits.join("; "))
            }
        };
        let input = json!({ "command": command }).to_string();
        Reply::Message(vec![Block::tool("bash", input)])
    }

    fn turn(&mut self, acts: &[(bool, Change)]) -> Tried {
        let number = self.model.next();
        let text = format!("ask-{number}");
        // The script holds texts that live as long as the test program.
        let answer: &'static str = format!("answer-{number}").leak();
        let before = self.model.tree.clone();
        let (mut replies, mut wrote) = (Vec::new(), BTreeSet::new());
        for &(tool, change) in acts {
            let edits = self.model.edits(change, "agent", self.seen);
            // The tool writes one file, and takes nothing away.
            let reply = match (change, &edits[..]) {
                (Change::Write { .. }, [(path, Some(content))]) if tool => {
                    wrote.insert(path.clone());
                    let input = json!({ "path": path, "content": content }).to_string();
                    self.log.push(format!("  {text}: write {path}={content}"));
                    Reply::Message(vec![Block::tool("write", input)])
                }
                _ => {
                    self.log.push(format!("  {text}: bash {:?}", short(&edits)));
                    Self::command(change, &edits)
                }
            };
            replies.push(reply);
            self.model.apply(&edits, false, self.seen);
        }
        replies.push(Reply::Message(vec![Block::Text(answer)]));
        self.home.model.answer_with(replies);
        let ui = self.ui()?;
        ui.send(Command::Submit(text.clone()))?;
        ui.until(|session| session.turn() != Turn::Idle)?;
        ui.until(|session| session.turn() == Turn::Idle)?;

        let run = self.model.runs.len();
        self.model.runs.push(Run {
            session: self.model.current,
            before,
            after: Some(self.model.tree.clone()),
            wrote,
            back: None,
        });
        let here = self.model.here();
        here.fresh = false;
        here.messages.push(Message {
            run,
            text,
            answer: Some(answer.to_owned()),
        });
        Ok(())
    }

    /// The process dies while the model is silent after a command.
    fn kill_turn(&mut self, change: Change) -> Tried {
        let text = format!("ask-{}", self.model.next());
        let before = self.model.tree.clone();
        let edits = self.model.edits(change, "agent", self.seen);
        self.log
            .push(format!("  {text}, killed: bash {:?}", short(&edits)));
        let replies = [Self::command(change, &edits), Reply::Hang(Vec::new())];
        self.home.model.answer_with(replies);
        self.model.apply(&edits, false, self.seen);
        let ui = self.ui()?;
        ui.send(Command::Submit(text.clone()))?;
        ui.until(|session| session.turn() != Turn::Idle)?;
        let workspace = self.home.workspace();
        until("the command", || {
            snapshot(&workspace).is_ok_and(|(tree, _)| tree == self.model.tree)
        })?;
        // First: a UI that sees its session die starts it again.
        self.ui = None;
        // The conversation is kept when the session rests, so the message of this turn is lost
        // with it. The kill waits until what was before is written.
        let messages = &self.model.sessions[self.model.current].messages;
        let kept = messages
            .iter()
            .rev()
            .find_map(|message| message.answer.clone());
        self.home
            .kill_sessions(&kept.unwrap_or_default())
            .map_err(said)?;
        self.wait_for_the_end(self.model.current)?;
        // The command may have been stopped before it took the empty folder away.
        drop(fs::remove_dir(workspace.join("d")));

        let run = self.model.runs.len();
        self.model.runs.push(Run {
            session: self.model.current,
            before,
            after: None,
            wrote: BTreeSet::new(),
            back: None,
        });
        let here = self.model.here();
        here.fresh = false;
        self.count("kill in a turn");
        self.start(self.model.current)?;
        // A kill after pi reported the user's message may keep it without an answer.
        let kept_turn = self
            .ui
            .as_ref()
            .is_some_and(|ui| ui.conversation().last() == Some(&(text.clone(), None)));
        let here = self.model.here();
        if kept_turn {
            here.messages.push(Message {
                run,
                text,
                answer: None,
            });
        } else {
            here.lost.push(here.messages.len());
        }
        Ok(())
    }

    /// None if it is refused.
    fn branch(&mut self, at: usize, files: Option<Restore>) -> Tried<Option<usize>> {
        let number = self.model.next();
        let here = &self.model.sessions[self.model.current];
        // A killed turn is in the agent's record and not on the screen. So a message is found
        // there by counting from the start or from the end, and with a killed turn on each side
        // of it neither count fits.
        let lost = here.lost.iter().any(|&before| before <= at)
            && here.lost.iter().any(|&before| before > at);
        let ui = self.ui()?;
        let before = ui.message_id(at)?;
        let told = ui.of_files(Some(before)).len();
        let id = SessionId::new(number);
        let asked = Ask::Branch(Branch { id, before, files });
        let made = ui.ask(asked, |found| match found {
            Found::Branch(made) => Some(made),
            _ => None,
        });
        if lost {
            let why = made.err().ok_or("a message with no sure place was taken")?;
            if !why.contains("이 메시지의 자리를 확인하지 못했습니다") {
                return Err(why);
            }
            self.count("branch refused between two killed turns");
            return Ok(None);
        }
        let id = String::from(made?);
        same("the new session", &*id, SessionId::new(number).as_str())?;
        let here = self.model.here();
        let branched = Conversation {
            id,
            messages: here.messages[..at].to_vec(),
            limit: here.limit,
            depth: here.depth + 1,
            fresh: true,
            lost: here.lost.iter().copied().filter(|&l| l <= at).collect(),
            told,
        };
        self.model.sessions.push(branched);
        Ok(Some(self.model.sessions.len() - 1))
    }

    /// A session with nothing to fork or undo is left for the one with the most.
    fn messages(&mut self) -> Tried<usize> {
        if self.model.sessions[self.model.current].messages.is_empty() {
            let sessions = 0..self.model.sessions.len();
            let most = sessions.max_by_key(|&at| self.model.sessions[at].messages.len());
            let most = most.ok_or("no session")?;
            self.log
                .push(format!("  nothing here, go to session {most}"));
            self.go(most)?;
        }
        Ok(self.model.sessions[self.model.current].messages.len())
    }

    fn fork(&mut self, which: u8, go: bool) -> Tried {
        let at = pick(which, self.messages()?);
        let messages = &self.model.sessions[self.model.current].messages;
        let changed = self.model.runs[messages[at].run].before != self.model.tree;
        self.log
            .push(format!("  fork before {}", messages[at].text));
        if changed {
            self.count("fork with files changed since");
        }
        if let Some(branched) = self.branch(at, None)?
            && go
        {
            self.go(branched)?;
        }
        Ok(())
    }

    /// The list of the files as they were before this run, as the product shows it and as the
    /// model has it.
    fn look(&mut self, at: At, from: usize, wrote: &BTreeSet<String>) -> Tried<Look> {
        let look = self.ui()?.ask(Ask::Points(at), |found| match found {
            Found::Points(_, look) => Some(look),
            _ => None,
        })?;
        let shown = look.files.iter().map(|listed| {
            let chosen = match listed.mark {
                Mark::Chosen => Some(true),
                Mark::Offered(_) => Some(false),
                Mark::Stays(_) => None,
            };
            (listed.path.as_str().to_owned(), (listed.effect, chosen))
        });
        let expected = self.model.look(from, wrote).into_iter();
        let expected = expected.map(|(path, (effect, chosen))| (path, (effect, Some(chosen))));
        let shown: BTreeMap<_, _> = shown.collect();
        let expected: BTreeMap<_, _> = expected.collect();
        let keys = shown.keys().chain(expected.keys());
        let wrong = keys.filter(|path| shown.get(*path) != expected.get(*path));
        if let Some(path) = wrong.take(1).next() {
            let what = format!("the list of {at:?}, at {path},");
            same(&what, shown.get(path), expected.get(path))?;
        }
        same("files without a name", look.nameless, 0)?;
        Ok(look)
    }

    /// The files that the user picks from the list.
    fn choose(look: &Look, put: Put) -> (Restore, BTreeSet<String>) {
        let chosen = look.files.iter().any(|listed| listed.mark == Mark::Chosen);
        let choice = match put.choice {
            // A kill needs much to interrupt.
            _ if put.kill.is_some() => Choice::All,
            // Nothing would happen.
            Choice::Chosen if !chosen => Choice::All,
            choice => choice,
        };
        let files = look.files.iter().enumerate();
        let files: Vec<FilePath> = files
            .filter(|(at, listed)| match choice {
                Choice::Chosen => listed.mark == Mark::Chosen,
                Choice::All => true,
                Choice::Part(bits) => bits.rotate_right((*at % 32) as u32) & 1 == 1,
            })
            .map(|(_, listed)| listed.path.clone())
            .collect();
        let names = files.iter().map(|path| path.as_str().to_owned()).collect();
        let restore = Restore {
            then: look.then.clone(),
            now: look.now.clone(),
            files,
        };
        (restore, names)
    }

    fn undo(&mut self, put: Put) -> Tried {
        // A kill needs much to interrupt.
        if put.kill.is_some() {
            self.turn(&[(false, Change::Many)])?;
        }
        let at = pick(put.which, self.messages()?);
        let here = &self.model.sessions[self.model.current];
        let depth = here.depth;
        let run = here.messages[at].run;
        self.log
            .push(format!("  undo to {}", here.messages[at].text));
        let since = here.messages[at..].iter();
        let wrote: BTreeSet<String> = since
            .flat_map(|message| self.model.runs[message.run].wrote.clone())
            .collect();
        let message = self.ui()?.message_id(at)?;
        let look = self.look(At::Message(message), run, &wrote)?;
        let (files, sent) = Self::choose(&look, put);
        if sent.is_empty() {
            return Ok(());
        }
        let Some(to) = self.branch(at, Some(files))? else {
            return Ok(());
        };
        let then = self.model.runs[run].before.clone();
        if self.put(put, then, sent, to)? && depth >= 2 {
            self.count("undo in a branch of a branch");
        }
        Ok(())
    }

    fn take_back(&mut self, put: Put) -> Tried {
        let ways = self.model.ways();
        let Some(at) = usize::from(put.which).checked_rem(ways.len()) else {
            return Ok(());
        };
        let run = ways[at];
        let Some(back) = &self.model.runs[run].back else {
            return Err("no way back".to_owned());
        };
        let (to, wrote) = (back.earlier, back.files.clone());
        self.log.push(format!("  take back run {run}"));
        let id = self.journal()?[run]["id"].as_u64().ok_or("no id")?;
        let look = self.look(At::Restore(id), run, &wrote)?;
        let (files, sent) = Self::choose(&look, put);
        if sent.is_empty() {
            return Ok(());
        }
        let asked = Ask::TakeBack { run: id, files };
        let target = self.ui()?.ask(asked, |found| match found {
            Found::TakeBack(to) => Some(to),
            _ => None,
        })?;
        let expected = self.model.sessions[to].id.clone();
        same("where the way back leads", String::from(target), expected)?;
        let then = self.model.runs[run].before.clone();
        if self.put(put, then, sent, to)? {
            self.count("undo of an undo");
        }
        Ok(())
    }

    /// Starts the session that has the order, which puts the files back. `false` if it refuses
    /// because a hand has changed one of them since the list.
    fn put(&mut self, put: Put, then: Tree, sent: BTreeSet<String>, to: usize) -> Tried<bool> {
        let shown = self.model.tree.clone();
        match put.between {
            Some((true, _)) => {
                let at = usize::from(put.which) % sent.len();
                let path = sent.iter().nth(at).ok_or("nothing was sent")?;
                let content = format!("hand-{}", self.model.next());
                let edits = self.model.write(path, content);
                self.by_hand(edits)?;
            }
            Some((false, change)) => self.hand(change)?,
            None => {}
        }
        let before = self.model.tree.clone();
        let refused = sent.iter().any(|path| shown.get(path) != before.get(path));
        // Not after a hand: what it put in the way of a file stays there, and the kill would wait
        // for a count that does not come.
        let kill = put.kill.filter(|_| put.between.is_none());
        let earlier = self.model.current;
        self.log.push(format!(
            "  {} files from session {earlier} in session {to}, kill {kill:?}",
            sent.len()
        ));
        self.end()?;
        let noted = match kill {
            Some(how) => self.kill_putting(to, &then, &sent, how)?,
            None => true,
        };
        self.start(to)?;
        let workspace = self.home.workspace();
        let (after, left) = snapshot(&workspace)?;
        // Its own law, before anything is compared: what a hand had written and is gone now
        // was in what was sent, and the copy that the way back leads to has it.
        let gone = |(path, content): &(&String, &String)| {
            self.model.hand.contains(*content) && after.get(*path) != Some(*content)
        };
        let gone: Vec<(&String, &String)> = before.iter().filter(gone).collect();
        for (path, content) in gone {
            if refused || !sent.contains(path) {
                return Err(format!("{path} of a hand is gone, and was not chosen"));
            }
            let journal = self.journal()?;
            let way = journal.get(self.model.runs.len()).ok_or("no new run")?;
            let tree = way["from"]["tree"].as_str().ok_or("no copy")?;
            let git = self.points()?.join("git");
            let git = git.to_str().ok_or("no text")?;
            let name = format!("{tree}:{path}");
            let kept = self
                .home
                .git(&["--git-dir", git, "cat-file", "blob", &name]);
            same("the copy for the way back", &kept.map_err(said)?, content)?;
        }

        let ui = self.ui.as_ref().ok_or("no UI")?;
        let announced: Vec<&str> = ui.announced(None).collect();
        let told = ui.of_files(None);
        if told.len() <= self.model.sessions[to].told {
            return Err(format!("nothing new is told of the files: {told:?}"));
        }
        let (count, last) = (
            told.len(),
            told.last().copied().unwrap_or_default().to_owned(),
        );
        self.model.sessions[to].told = count;
        let tells = |words: &str| match last.contains(words) {
            true => Ok(()),
            false => Err(format!("not told {words:?} but {last:?}")),
        };
        if refused {
            same_tree(&after, &before)?;
            tells("그 사이 파일이 바뀌어")?;
            self.count("undo refused for a change in between");
            return Ok(false);
        }
        // What a killed writer has left is named, and the user removes it.
        if !left.is_empty() {
            let named = |file: &PathBuf| {
                let name = file.file_name().and_then(|name| name.to_str());
                name.is_some_and(|name| announced.iter().any(|said| said.contains(name)))
            };
            if kill.is_none() || !left.iter().all(named) {
                return Err(format!("left beside the files and not told: {left:?}"));
            }
            for file in left {
                fs::remove_file(file).map_err(said)?;
            }
        }
        let restored = |tree: &Tree| {
            let restored = |path: &&String| tree.get(*path) == then.get(*path);
            sent.iter().filter(restored).count()
        };
        if kill.is_none() {
            same_tree(&after, &put_back(&before, &then, &sent))?;
        } else {
            // Each chosen file is the old or the new one, and nothing else has changed.
            for path in differ(&after, &before) {
                if !sent.contains(&path) || after.get(&path) != then.get(&path) {
                    let now = after.get(&path);
                    return Err(format!("after the kill {path} is {now:?}"));
                }
            }
            let count = restored(&after);
            self.count("kill while files are put back");
            if !noted {
                same("done after a kill before it was noted", count, sent.len())?;
                self.count("kill before the restore was noted");
            }
            if 0 < count && count < sent.len() {
                self.count("kill that left a half state");
            }
        }
        tells(&format!(" {}개를 되돌렸습니다", restored(&after)))?;

        if sent.iter().any(|path| {
            let now = before.get(path);
            now.is_some_and(|content| self.model.hand.contains(content))
        }) {
            self.count("chosen file that a hand had changed");
        }
        let journal = self.journal()?;
        let way = journal.get(self.model.runs.len()).ok_or("no new run")?;
        let id = way["id"].as_u64().ok_or("no id")?;
        self.model.tree = after.clone();
        let run = self.model.runs.len();
        self.model.runs.push(Run {
            session: to,
            before,
            after: Some(after),
            wrote: BTreeSet::new(),
            back: Some(Back {
                earlier,
                files: sent.clone(),
            }),
        });
        // Its list is exactly what was put back.
        self.look(At::Restore(id), run, &sent)?;
        Ok(true)
    }

    /// Starts the session that is to put the files back, and kills it when so many of them are
    /// new. Whether it had noted the run by then.
    fn kill_putting(
        &mut self,
        session: usize,
        then: &Tree,
        sent: &BTreeSet<String>,
        how: u8,
    ) -> Tried<bool> {
        let count = sent.len();
        // The one that the first sequence draws is early: the writer does not wait for the kill.
        let parts = [0, 1, count * 3 / 4, count / 2, count / 4, count];
        let wanted = parts[usize::from(how) % parts.len()];
        // As the writer takes them. Only the last one is looked at, as a look at all of them takes as
        // long as the writer needs for some.
        let mut files: Vec<&String> = sent.iter().collect();
        files.sort_by_key(|path| (then.contains_key(*path), Reverse(*path)));
        let last = wanted.checked_sub(1).and_then(|at| files.get(at));
        let (config, workspace) = (self.home.config(), self.home.workspace());
        let id = &self.model.sessions[session].id;
        let mut process = Program::new(&config.program)
            .args(["serve", id])
            .env("HOME", &config.home)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(said)?;
        let until = Instant::now() + PATIENCE;
        let is_old = |path: &&String| {
            let now = fs::read_to_string(workspace.join(path.as_str())).ok();
            now.as_ref() != then.get(*path)
        };
        while last.is_some_and(is_old)
            && process.try_wait().map_err(said)?.is_none()
            && Instant::now() < until
        {}
        process.kill().map_err(said)?;
        process.wait().map_err(said)?;
        self.log.push(format!("  killed at {wanted} of {count}"));
        Ok(self.journal()?.len() > self.model.runs.len())
    }

    fn step(&mut self, step: &Step) -> Tried {
        match step {
            Step::Turn(acts) => self.turn(acts),
            Step::Hand(change) => self.hand(*change),
            Step::Undo(put) => self.undo(*put),
            Step::TakeBack(put) => self.take_back(*put),
            Step::Fork(which, go) => self.fork(*which, *go),
            Step::Go(which) => {
                let session = usize::from(*which) % self.model.sessions.len();
                self.log.push(format!("  go to session {session}"));
                self.go(session)
            }
            Step::Limit => {
                let limit = Some((1000 + self.model.next()) * 1_000_000);
                let ui = self.ui()?;
                ui.send(Command::Order(Order::Limit(limit)))?;
                ui.until(|session| session.cost().limit == limit)?;
                self.model.here().limit = limit;
                Ok(())
            }
            Step::KillTurn(change) => self.kill_turn(*change),
        }
    }

    fn run(&mut self, steps: &[Step]) -> Tried {
        for (number, next) in steps.iter().enumerate() {
            self.log.push(format!(
                "{number} in session {}: {next:?}",
                self.model.current
            ));
            self.step(next)?;
            self.compare()?;
        }
        // Every session is still readable.
        for session in 0..self.model.sessions.len() {
            self.log.push(format!("at the end: session {session}"));
            self.go(session)?;
            self.compare()?;
        }
        self.end()
    }
}

/// Of `many/` one file says it all.
fn short(edits: &Edits) -> &[(String, Option<String>)] {
    &edits[..edits.len().min(3)]
}

/// One sequence in a home of its own. Nothing is done where no sandbox can be started.
fn sequence(steps: &[Step], seen: &mut Seen) -> Tried {
    let Some(home) = RealHome::new([]).map_err(said)? else {
        return Ok(());
    };
    let mut model = Model::default();
    let workspace = home.workspace();
    fs::create_dir_all(workspace.join("many")).map_err(said)?;
    fs::create_dir(workspace.join("d")).map_err(said)?;
    let many = (0..MANY).map(|at| format!("many/{at:03}"));
    for path in NAMES.into_iter().take(4).map(str::to_owned).chain(many) {
        fs::write(workspace.join(&path), format!("start-{path}")).map_err(said)?;
    }
    model.tree = snapshot(&workspace)?.0;
    for (path, content) in &model.tree {
        let had = BTreeSet::from([content.clone()]);
        model.had.insert(path.clone(), had);
    }
    let (mut ui, id) = Ui::open(&home, Open::New(workspace))?;
    ui.ways_back()?;
    model.sessions.push(Conversation {
        id,
        messages: Vec::new(),
        limit: ui.session.cost().limit,
        depth: 0,
        fresh: true,
        lost: Vec::new(),
        told: 0,
    });
    let mut world = World {
        home,
        ui: Some(ui),
        model,
        seen,
        log: Vec::new(),
    };
    world.run(steps).map_err(|why| {
        let log = world.log.join("\n");
        let why = format!("{why}\nwhat was done, the last is the step that differs:\n{log}\n");
        // At once: a long search for a shorter sequence may be killed before it says anything.
        drop(writeln!(std::io::stderr(), "{why}"));
        why
    })
}

fn change() -> impl Strategy<Value = Change> {
    let write = (any::<u8>(), proptest::bool::weighted(0.3));
    prop_oneof![
        5 => write.prop_map(|(name, again)| Change::Write { name, again }),
        1 => any::<u8>().prop_map(Change::Remove),
        1 => any::<(u8, u8)>().prop_map(|(file, to)| Change::Rename(file, to)),
        1 => Just(Change::Folder),
    ]
}

/// A turn, and then anything. Kills come only with `kills`.
fn steps(kills: bool) -> impl Strategy<Value = Vec<Step>> {
    let act = (
        any::<bool>(),
        prop_oneof![4 => change(), 1 => Just(Change::Many)],
    );
    let turn = vec(act, 1..3).prop_map(Step::Turn);
    let choice = prop_oneof![
        Just(Choice::Chosen),
        Just(Choice::All),
        any::<u32>().prop_map(Choice::Part),
    ];
    let kill = if kills {
        proptest::option::weighted(0.8, any::<u8>()).boxed()
    } else {
        Just(None).boxed()
    };
    let between = proptest::option::weighted(0.35, (any::<bool>(), change()));
    let put = (any::<u8>(), choice, between, kill);
    let put = put.prop_map(|(which, choice, between, kill)| Put {
        which,
        choice,
        between,
        kill,
    });
    let put = put.boxed();
    let step = prop_oneof![
        3 => turn.clone(),
        3 => change().prop_map(Step::Hand),
        5 => put.clone().prop_map(Step::Undo),
        4 => put.prop_map(Step::TakeBack),
        2 => (any::<u8>(), proptest::bool::weighted(0.75)).prop_map(|(which, go)| Step::Fork(which, go)),
        1 => any::<u8>().prop_map(Step::Go),
        1 => Just(Step::Limit),
        2 => change().prop_map(move |change| match kills {
            true => Step::KillTurn(change),
            false => Step::Hand(change),
        }),
    ];
    // Three turns first, so that there is something to undo. A kill costs more time.
    let first = vec(turn, 3);
    let more = if kills { 8..11 } else { 10..13 };
    (first, vec(step, more)).prop_map(|(mut steps, rest)| {
        steps.extend(rest);
        steps
    })
}

/// Runs one of the sequences, the same ones each time, and demands that its rare cases came. Each
/// has a test of its own, so that they run at the same time.
fn search(kills: bool, number: u32, rare: &[&str]) -> Tried {
    let asked = std::env::var("PIECRUST_MODEL_SEQUENCES").ok();
    let asked: Option<u32> = asked.map(|n| n.parse()).transpose().map_err(said)?;
    let config = Config {
        cases: asked.unwrap_or(number),
        max_shrink_iters: 30,
        max_shrink_time: 30_000,
        failure_persistence: None,
        ..Config::default()
    };
    let mut runner = match asked {
        Some(_) => TestRunner::new(config),
        None => {
            let rng = TestRng::deterministic_rng(RngAlgorithm::ChaCha);
            TestRunner::new_with_rng(config, rng)
        }
    };
    // Those before it are drawn and not run.
    let others = Cell::new(asked.map_or(number - 1, |_| 0));
    let seen = RefCell::new(Seen::new());
    let ran = runner.run(&steps(kills), |steps| {
        if let Some(left) = others.get().checked_sub(1) {
            others.set(left);
            return Ok(());
        }
        sequence(&steps, &mut seen.borrow_mut()).map_err(TestCaseError::fail)
    });
    let seen = seen.into_inner();
    writeln!(std::io::stderr(), "came: {seen:#?}").map_err(said)?;
    ran.map_err(said)?;
    let missing = rare.iter().filter(|case| !seen.contains_key(*case));
    let missing: Vec<_> = missing.collect();
    // Nothing came where nothing could be run.
    if asked.is_none() && !seen.is_empty() && !missing.is_empty() {
        return Err(format!("never came: {missing:?}"));
    }
    Ok(())
}

#[test]
fn cp21_first_undos_differ_from_a_model_that_keeps_every_copy() {
    let rare = [
        "chosen file that a hand had changed",
        "undo refused for a change in between",
        "a folder gone, or a file in its place",
        "rename",
        "a content that came back",
        "fork with files changed since",
    ];
    let why = search(false, 1, &rare).err();
    assert!(why.is_none(), "{}", why.unwrap_or_default());
}

#[test]
fn cp21_second_undos_differ_from_a_model_that_keeps_every_copy() {
    let rare = [
        "chosen file that a hand had changed",
        "rename",
        "a content that came back",
    ];
    let why = search(false, 2, &rare).err();
    assert!(why.is_none(), "{}", why.unwrap_or_default());
}

#[test]
fn cp21_third_undos_differ_from_a_model_that_keeps_every_copy() {
    let rare = [
        "undo in a branch of a branch",
        "chosen file that a hand had changed",
        "undo refused for a change in between",
        "a folder gone, or a file in its place",
        "a content that came back",
        "fork with files changed since",
    ];
    let why = search(false, 3, &rare).err();
    assert!(why.is_none(), "{}", why.unwrap_or_default());
}

#[test]
fn cp21_first_kills_leave_what_a_model_that_keeps_every_copy_does_not_have() {
    let rare = [
        "undo of an undo",
        "kill that left a half state",
        "kill in a turn",
    ];
    let why = search(true, 1, &rare).err();
    assert!(why.is_none(), "{}", why.unwrap_or_default());
}

#[test]
fn cp21_second_kills_leave_what_a_model_that_keeps_every_copy_does_not_have() {
    let rare = ["undo of an undo"];
    let why = search(true, 2, &rare).err();
    assert!(why.is_none(), "{}", why.unwrap_or_default());
}
