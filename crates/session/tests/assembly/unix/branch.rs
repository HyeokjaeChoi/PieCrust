//! A branch begins with the conversation before a message, and takes nothing from the session
//! that it came from.

use std::fs::{self, DirBuilder};
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::Instant;

use piecrust_client::attach::Upload;
use piecrust_client::{Command, Kept, KeptAnswer, Open, Update};
use piecrust_core::status::Order;
use piecrust_core::{Item, ItemId, Session, Turn};
use piecrust_protocol::branch::Branch;
use piecrust_protocol::{Ask, Found, MAX_NAME, SessionId};
use piecrust_testkit::{Block, Reply};

use super::attach::PIXEL;
use super::fixture::{PATIENCE, Root, Tried, check, entries, said, same};
use super::kept::tree;
use super::ui::{Home, Ui, words};

impl Ui {
    /// Asks for a branch before this message and returns the answer.
    pub(crate) fn branch(&mut self, id: u64, before: ItemId) -> Tried<Result<SessionId, String>> {
        self.ask_for_branch(id, before)?;
        self.branched()
    }

    pub(crate) fn ask_for_branch(&self, id: u64, before: ItemId) -> Tried {
        self.send(Command::Ask(Ask::Branch(Branch {
            id: SessionId::new(id),
            before,
            files: None,
        })))
    }

    pub(crate) fn branched(&mut self) -> Tried<Result<SessionId, String>> {
        loop {
            if let Update::Found(_, Found::Branch(found)) = self.next()? {
                return Ok(found.map_err(|why| why.as_str().to_owned()));
            }
        }
    }

    /// One prompt of these words and everything that follows from it.
    fn say(&mut self, text: &str) -> Tried {
        self.submit(text)?;
        self.until_turn(Turn::Idle)
    }

    /// The same, with an image.
    fn show(&mut self, text: &str) -> Tried {
        let files = vec![Upload::new("shot.png".to_owned(), PIXEL)];
        self.send(Command::Attach {
            text: text.to_owned(),
            steers: false,
            files,
        })?;
        self.until(|session| session.turn() != Turn::Idle)?;
        self.until_turn(Turn::Idle)
    }
}

/// The messages of the user, in order.
pub(crate) fn mine(session: &Session) -> Vec<ItemId> {
    let items = session.transcript().iter();
    items
        .filter_map(|(id, item)| matches!(item, Item::User(_)).then_some(id))
        .collect()
}

fn image() -> String {
    Upload::new(String::new(), PIXEL).data
}

fn answer(text: &'static str) -> Reply {
    Reply::Message(vec![Block::Text(text)])
}

impl Home {
    /// The bytes of each image that is kept as one that the model of this session has.
    fn images(&self, id: &SessionId) -> Tried<Vec<usize>> {
        let file = self.folder(id).join("images");
        let images: Vec<(String, usize)> =
            serde_json::from_slice(&fs::read(file).map_err(said)?).map_err(said)?;
        Ok(images.into_iter().map(|(_, size)| size).collect())
    }

    /// Opens the branch, sends one prompt and returns all that the model is told with it.
    fn heard(&self, id: &SessionId) -> Tried<(Vec<String>, String)> {
        let mut ui = self.open(Open::Existing(id.to_string()))?;
        let shown = words(&ui.session);
        ui.say("asked in the branch")?;
        let request = self.place.model.requests().pop().ok_or("no request")?;
        ui.end()?;
        self.wait_for_the_end(&ui.id)?;
        Ok((shown, request.body["messages"].to_string()))
    }
}

/// Each of `has` is in what the model was told, and none of `lacks`.
fn hears(sent: &str, has: &[&str], lacks: &[&str]) -> Tried {
    for word in has {
        check(sent.contains(word), "not told", (word, sent))?;
    }
    for word in lacks {
        check(!sent.contains(word), "still told", (word, sent))?;
    }
    Ok(())
}

pub(crate) fn cp21_model_hears_what_was_cut_off() -> Tried {
    before_each_of_three()?;
    before_and_after_a_compaction()
}

fn before_each_of_three() -> Tried {
    let root = Root::new()?;
    let replies = ["1-answer", "2-answer", "3-answer", "ok", "ok", "ok"];
    let home = Home::new(&root, replies.map(answer))?;
    let mut ui = home.open(home.new_session())?;
    ui.say("1-question")?;
    ui.show("2-question")?;
    ui.say("3-question")?;
    let messages = mine(&ui.session);
    let [first, second, third] = messages[..] else {
        return Err(format!("not three messages: {messages:?}"));
    };

    let branched = |id, before, ui: &mut Ui| ui.branch(id, before)?;
    let third = branched(3, third, &mut ui)?;
    let second = branched(2, second, &mut ui)?;
    let first = branched(1, first, &mut ui)?;
    same("chosen by the UI", &third, &SessionId::new(3))?;
    same("images", home.images(&third)?, vec![image().len()])?;
    same("images", home.images(&second)?, vec![])?;
    let image = image();

    let (shown, sent) = home.heard(&third)?;
    hears(
        &sent,
        &["1-question", "1-answer", "2-question", "2-answer", &image],
        &["3-question", "3-answer"],
    )?;
    let shown = shown.concat();
    check(shown.contains("앞 대화로 연 새 세션입니다"), "told", &shown)?;
    check(!shown.contains("3-"), "shown", &shown)?;

    let (_, sent) = home.heard(&second)?;
    hears(
        &sent,
        &["1-question", "1-answer"],
        &["2-question", "2-answer", "3-", &image],
    )?;

    let (shown, sent) = home.heard(&first)?;
    hears(&sent, &["asked in the branch"], &["1-", "2-", "3-"])?;
    check(!shown.concat().contains("> "), "shown", &shown)?;
    ui.end()
}

fn before_and_after_a_compaction() -> Tried {
    let root = Root::new()?;
    let replies = [
        "1-answer",
        "2-answer",
        "THE-SUMMARY",
        "3-answer",
        "4-answer",
        "ok",
        "ok",
    ];
    let home = Home::new(&root, replies.map(answer))?;
    let mut ui = home.open(home.new_session())?;
    // pi keeps only the newest messages, about 20,000 tokens of them, so the first one goes.
    ui.show(&format!("1-question {}", "old ".repeat(30_000)))?;
    ui.say(&format!("2-question {}", "new ".repeat(30_000)))?;
    ui.send(Command::Order(Order::Compact))?;
    ui.until(|session| session.status().compacting.is_some())?;
    ui.until(|session| session.status().compacting.is_none())?;
    ui.say("3-question")?;
    ui.say("4-question")?;
    let messages = mine(&ui.session);
    let [_, second, _, fourth] = messages[..] else {
        return Err(format!("not four messages: {messages:?}"));
    };
    let before = ui.branch(2, second)??;
    let after = ui.branch(4, fourth)??;
    let image = image();
    same("images", home.images(&before)?, vec![image.len()])?;
    same("images", home.images(&after)?, vec![])?;

    // The conversation as it was is back.
    let (_, sent) = home.heard(&before)?;
    hears(
        &sent,
        &["1-question old old", "1-answer", &image],
        &["THE-SUMMARY", "2-question", "3-", "4-"],
    )?;
    let (_, sent) = home.heard(&after)?;
    hears(
        &sent,
        &["THE-SUMMARY", "2-question", "3-question", "3-answer"],
        &["1-question old old", &image, "4-"],
    )?;
    ui.end()
}

pub(crate) fn cp21_branch_changes_the_earlier_session() -> Tried {
    let root = Root::new()?;
    let replies = ["1-answer", "2-answer", "3-answer", "ok"];
    let home = Home::new(&root, replies.map(answer))?;
    let mut ui = home.open(home.new_session())?;
    ui.say("1-question")?;
    ui.say("2-question")?;
    let id: SessionId = ui.id.parse().map_err(said)?;
    let folder = home.folder(&id);
    // The view is written beside the loop at the end of a turn.
    let kept = || fs::read_to_string(folder.join("view.json")).unwrap_or_default();
    let until = Instant::now() + PATIENCE;
    while !kept().contains("2-answer") {
        check(Instant::now() < until, "not kept", kept())?;
        thread::yield_now();
    }
    let about = fs::read(folder.join("about.json")).map_err(said)?;
    let about: serde_json::Value = serde_json::from_slice(&about).map_err(said)?;
    let directory = about["directory"].as_str().ok_or("no directory")?;
    let directory = home.places.running().join(directory);
    let record = directory.join("sessions/record.jsonl");
    // Nothing is left out: a session that rests writes nothing.
    let all = || Ok::<_, String>((tree(&folder)?, fs::read(&record).map_err(said)?));
    let before = all()?;

    let branch = ui.branch(5, mine(&ui.session)[1])??;
    check(before == all()?, "the earlier session changed", &before)?;
    let listed = home.listed()?;
    let named = (branch.to_string(), "1-question (갈라냄)".to_owned());
    check(listed.contains(&named), "the branch", &listed)?;
    let earlier = (ui.id.clone(), "1-question".to_owned());
    check(listed.contains(&earlier), "the earlier one", &listed)?;
    ui.say("3-question")?;
    check(
        words(&ui.session).contains(&"3-answer".to_owned()),
        "no answer",
        &ui.session,
    )?;

    // The name of a branch of a branch says it once, also after a long title.
    let name = "긴".repeat(MAX_NAME);
    let rename = Kept::Rename {
        id: branch.clone(),
        name,
    };
    same("named", home.keep(rename)?, KeptAnswer::Renamed)?;
    let mut branched = home.open(Open::Existing(branch.to_string()))?;
    branched.say("again")?;
    let again = branched.branch(6, mine(&branched.session)[1])??;
    let again_again = branched.branch(7, mine(&branched.session)[0])??;
    let listed = home.listed()?;
    let title = |id: &SessionId| {
        let entry = listed.iter().find(|(listed, _)| listed == id.as_str());
        entry.map(|(_, title)| title.clone())
    };
    // The space before the suffix is one of the characters.
    let expected = format!(
        "{} (갈라냄)",
        "긴".repeat(MAX_NAME - "(갈라냄)".chars().count() - 1)
    );
    same("name", title(&again), Some(expected.clone()))?;
    same("name", title(&again_again), Some(expected))?;
    branched.end()?;
    let mut branched = home.open(Open::Existing(again.to_string()))?;
    branched.end()?;
    ui.end()
}

/// What another tool wrote down, made up.
const FOREIGN: &str = concat!(
    r#"{"type":"user","message":{"role":"user","content":"from elsewhere"}}"#,
    "\n",
    r#"{"type":"assistant","message":{"role":"assistant","content":"made"}}"#,
    "\n",
);

pub(crate) fn cp21_branch_is_made_twice_or_half() -> Tried {
    let root = Root::new()?;
    let hang = Reply::Hang(vec![Block::Text("on the way")]);
    let home = Home::new(
        &root,
        [answer("1-answer"), answer("2-answer"), hang, answer("ok")],
    )?;
    let mut ui = home.open(home.new_session())?;
    ui.say("1-question")?;
    ui.say("2-question")?;
    let [first, second] = mine(&ui.session)[..] else {
        return Err("not two messages".to_owned());
    };

    // Twice: one session.
    let id = ui.branch(5, second)??;
    let made = tree(&home.folder(&id))?;
    same("again", ui.branch(5, second)?, Ok(id.clone()))?;
    same("listed", home.listed()?.len(), 2)?;
    check(made == tree(&home.folder(&id))?, "written again", &made)?;

    // An id that another session has.
    let taken = |answer: Result<SessionId, String>| {
        let said = matches!(&answer, Err(why) if why.contains("다른 세션이 쓰고"));
        check(said, "not refused", answer)
    };
    taken(ui.branch(5, first)?)?;
    check(made == tree(&home.folder(&id))?, "changed", &made)?;
    let own: SessionId = ui.id.parse().map_err(said)?;
    let number = u64::from_str_radix(own.as_str(), 16).map_err(said)?;
    let about = || fs::read(home.folder(&own).join("about.json")).map_err(said);
    let before = about()?;
    taken(ui.branch(number, first)?)?;
    check(before == about()?, "changed", &ui.id)?;

    // A failure half way. What stands in the way was there before.
    for (number, in_the_way) in [(8, "view.json"), (9, "about.json")] {
        let folder = home.folder(&SessionId::new(number));
        let mut private = DirBuilder::new();
        private.recursive(true).mode(0o700);
        private.create(folder.join(in_the_way)).map_err(said)?;
        let answer = ui.branch(number, second)?;
        let why = matches!(&answer, Err(why) if why.contains("저장하지 못했습니다"));
        check(why, "not told", answer)?;
        let mut left = entries(&folder)?;
        left.sort();
        let mut expected = vec![folder.join("lock"), folder.join(in_the_way)];
        expected.sort();
        same("left behind", left, expected)?;
        same("listed", home.listed()?.len(), 2)?;
    }

    // While the agent works.
    ui.submit("3-question")?;
    ui.until(|session| words(session).contains(&"on the way".to_owned()))?;
    let answered = ui.branch(10, second)?;
    let works = matches!(&answered, Err(why) if why.contains("일하는 중"));
    check(works, "not refused", answered)?;
    check(!home.folder(&SessionId::new(10)).exists(), "made", "10")?;
    // What is made already is still there to be asked for.
    same("again", ui.branch(5, second)?, Ok(id.clone()))?;
    ui.end()?;
    home.wait_for_the_end(&ui.id)?;

    imported(&home)
}

/// Every UI that shows the list asks whether each session runs, and whoever began one in that moment
/// was told that somebody else has it.
pub(crate) fn cp21_list_that_is_read_meanwhile_keeps_a_branch_or_an_import_from_its_session()
-> Tried {
    const ROUNDS: u64 = 10;
    let root = Root::new()?;
    let home = Home::new(&root, [answer("1-answer")])?;
    let mut ui = home.open(home.new_session())?;
    ui.say("1-question")?;
    let [message] = mine(&ui.session)[..] else {
        return Err("not one message".to_owned());
    };
    let mut private = DirBuilder::new();
    private.mode(0o700);
    for id in (100..100 + ROUNDS).map(SessionId::new) {
        let lock = home.places.lock(&id);
        private
            .create(lock.parent().ok_or("no folder")?)
            .map_err(said)?;
        fs::write(lock, "").map_err(said)?;
    }
    let file = home.place.path("talk.jsonl");
    fs::write(&file, FOREIGN).map_err(said)?;
    let path = |path: PathBuf| path.to_str().map(str::to_owned).ok_or("not UTF-8");
    let import = Kept::Import {
        workspace: path(home.place.path("ws"))?,
        file: path(file)?,
    };
    let sessions = home.places.sessions();
    let (over, next) = (AtomicBool::new(false), AtomicU64::new(100));
    // Each session in turn, as a list does, and the one that begins now without a pause.
    let lists = || {
        while !over.load(Ordering::Relaxed) {
            for session in fs::read_dir(&sessions).into_iter().flatten().flatten() {
                let lock = fs::File::open(session.path().join("lock"));
                drop(lock.map(|lock| lock.try_lock_shared()));
            }
        }
    };
    let asks = || {
        while !over.load(Ordering::Relaxed) {
            let id = next.load(Ordering::Relaxed);
            let lock = fs::File::open(home.places.lock(&SessionId::new(id)));
            while let Ok(lock) = &lock
                && lock.try_lock_shared().is_ok()
                && next.load(Ordering::Relaxed) == id
                && !over.load(Ordering::Relaxed)
            {
                drop(lock.unlock());
            }
        }
    };
    thread::scope(|scope| {
        scope.spawn(lists);
        scope.spawn(asks);
        scope.spawn(asks);
        let mut begins = || {
            for id in 100..100 + ROUNDS {
                next.store(id, Ordering::Relaxed);
                ui.branch(id, message)??;
                let imported = home.keep(import.clone())?;
                let imported = matches!(imported, KeptAnswer::Imported(_));
                check(imported, "not imported", id)?;
            }
            home.open(Open::Existing(SessionId::new(100).to_string()))?
                .end()
        };
        let begun = begins();
        over.store(true, Ordering::Relaxed);
        begun
    })?;
    ui.end()
}

/// A message of another tool has no place in pi's record.
fn imported(home: &Home) -> Tried {
    let file = home.place.path("talk.jsonl");
    fs::write(&file, FOREIGN).map_err(said)?;
    let path = |path: PathBuf| path.to_str().map(str::to_owned).ok_or("not UTF-8");
    let import = Kept::Import {
        workspace: path(home.place.path("ws"))?,
        file: path(file)?,
    };
    let KeptAnswer::Imported(id) = home.keep(import)? else {
        return Err("not imported".to_owned());
    };
    let mut ui = home.open(Open::Existing(id.to_string()))?;
    ui.say("own question")?;
    let [theirs, own] = mine(&ui.session)[..] else {
        return Err("not two messages".to_owned());
    };
    let refused = ui.branch(11, theirs)?;
    let why = matches!(&refused, Err(why) if why.starts_with("다른 도구에서 가져온"));
    check(why, "not refused", refused)?;
    let branch = ui.branch(12, own)??;
    let branched = home.open(Open::Existing(branch.to_string()))?;
    let shown = words(&branched.session).concat();
    check(shown.contains("from elsewhere"), "shown", &shown)?;
    check(!shown.contains("own question"), "shown", &shown)?;
    drop(branched);
    ui.end()
}
