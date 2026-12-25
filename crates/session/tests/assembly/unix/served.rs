//! CP-04 where the commits and pi's record of a session leave its directory, with real UIs and
//! session processes: neither is lost, whatever ends the process, and somebody hears of it.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Child;

use piecrust_boundary::Stays;
use piecrust_client::Open;
use piecrust_core::{Session, Turn};
use piecrust_protocol::SessionId;
use piecrust_testkit::Reply;

use super::cp08::announced;
use super::fixture::{
    Root, Tried, bash, check, done, entries, hear, listen, named_pipe, on_runtime, outside, said,
    same,
};
use super::git::Machine;
use super::ui::{Home, Ui, told, words};

pub(crate) const COMMIT: &str =
    "git -c user.name=t -c user.email=t@example.com commit -q --allow-empty -m";

/// Commits, and then goes on until the session ends.
fn commits_and_stays(subject: &str) -> Reply {
    bash(&format!(
        "{COMMIT} {subject}; echo up > ready; exec sleep 1000"
    ))
}

impl Home {
    /// The workspace is a repository with one commit.
    pub(crate) fn with_git(root: &Root, script: impl IntoIterator<Item = Reply>) -> Tried<Self> {
        let home = Self::new(root, script)?;
        home.git("init -q -b main .")?;
        home.git("-c user.name=t -c user.email=t@example.com commit -q --allow-empty -m zero")?;
        named_pipe(&home.place.path("ws/ready"))?;
        Ok(home)
    }

    pub(crate) fn git(&self, arguments: &str) -> Tried<String> {
        let arguments: Vec<&str> = arguments.split(' ').collect();
        outside("/usr/bin/git", &arguments, &self.place.path("ws"))
    }

    /// The subject of the user's last commit.
    pub(crate) fn last(&self) -> Tried<String> {
        let log = self.git("log -1 --format=%s")?;
        Ok(log.trim().to_owned())
    }

    /// Returns when the command inside has made its commit.
    fn committed(&self) -> Tried {
        on_runtime(async {
            let ready = listen(self.place.path("ws/ready")).await?;
            same("ready", &*hear(ready).await?, "up\n")
        })
    }

    /// Whether the user is told of the last commit, and where it is.
    fn tells(&self, session: &Session) -> Tried<bool> {
        let commit = self.git("rev-parse --short=12 HEAD")?;
        let mut told = announced(session).into_iter();
        Ok(told.any(|line| line.contains(commit.trim()) && line.contains("\"main\"")))
    }

    pub(crate) fn directories(&self) -> Tried<Vec<PathBuf>> {
        let mut left = entries(self.places.running())?;
        left.retain(|entry| entry.is_dir());
        Ok(left)
    }

    /// How many messages of the conversation the model got with the last request.
    fn remembered(&self) -> Tried<usize> {
        let request = self.place.model.requests().pop().ok_or("no request")?;
        let messages = request.body["messages"].as_array();
        messages
            .map(Vec::len)
            .ok_or_else(|| "no messages".to_owned())
    }
}

pub(crate) fn signal(process: &mut Child, name: &str) -> Tried {
    let id = process.id().to_string();
    outside("/bin/kill", &[name, &id], "/".as_ref())?;
    process.wait().map(drop).map_err(said)
}

pub(crate) fn cp04_signal_or_a_ui_that_left_loses_commits_or_the_word_about_them() -> Tried {
    let root = Root::new()?;
    let script = [
        bash(&format!("{COMMIT} one")),
        done(),
        commits_and_stays("two"),
        commits_and_stays("three"),
    ];
    let home = Home::with_git(&root, script)?;
    let id = SessionId::new(4);
    let existing = || Open::Existing(id.to_string());

    // After a turn, without a word from the user.
    let mut process = home.serve(&id, true)?;
    let mut ui = home.open(existing())?;
    ui.turn()?;
    ui.until(|session| !announced(session).is_empty())?;
    same("after a turn", &*home.last()?, "one")?;
    check(home.tells(&ui.session)?, "after a turn", &ui.session)?;

    // In the middle of one, with a UI that looks on.
    ui.submit("go on")?;
    home.committed()?;
    signal(&mut process, "-TERM")?;
    same("after a signal", &*home.last()?, "two")?;
    ui.until_turn(Turn::Ended)?;
    check(home.tells(&ui.session)?, "after a signal", &ui.session)?;
    same("directories", home.directories()?, vec![])?;

    // And with none.
    let mut process = home.serve(&id, false)?;
    let mut next = home.open(existing())?;
    same("the next UI", words(&next.session), words(&ui.session))?;
    next.submit("go on")?;
    home.committed()?;
    drop(next);
    signal(&mut process, "-TERM")?;
    same("without a UI", &*home.last()?, "three")?;
    let mut last = home.open(existing())?;
    check(home.tells(&last.session)?, "the last UI", &last.session)?;
    last.end()
}

pub(crate) fn cp04_nobody_hears_about_large_files_or_again_and_again() -> Tried {
    let root = Root::new()?;
    let home = Home::with_git(&root, [])?;
    let about = |ui: &Ui| {
        let told = announced(&ui.session);
        told.iter().filter(|line| line.contains("git LFS")).count()
    };
    let mut plain = home.open(home.new_session())?;
    same("without it", about(&plain), 0)?;
    plain.end()?;
    let attributes = home.place.path("ws/.gitattributes");
    fs::write(attributes, "*.bin filter=lfs\n").map_err(said)?;
    home.git("add .gitattributes")?;
    let mut first = home.open(home.new_session())?;
    same("at the start", about(&first), 1)?;
    first.end()?;
    let mut next = home.open(Open::Existing(first.id.clone()))?;
    same("when it goes on", about(&next), 1)?;
    next.end()
}

/// A session process that is killed in its second turn, which has made a commit. The user's last
/// one is still this.
pub(crate) fn killed(home: &Home, id: &SessionId, last: &str) -> Tried {
    let mut process = home.serve(id, true)?;
    let mut ui = home.open(Open::Existing(id.to_string()))?;
    ui.turn()?;
    if last != "zero" {
        // The commit of the first turn is out.
        ui.until(|session| !announced(session).is_empty())?;
    }
    ui.submit("go on")?;
    home.committed()?;
    signal(&mut process, "-KILL")?;
    same("nobody else has it", &*home.last()?, last)
}

/// Every one of them goes on, tells of the commit where it has to, and knows the conversation.
pub(crate) fn cp04_killed_session_process_takes_the_commits_or_the_record_along() -> Tried {
    let knows = |home: &Home, ui: &mut Ui| -> Tried {
        ui.turn()?;
        // The two prompts, the first answer, the commit and maybe its result, and the new prompt.
        let remembered = home.remembered()?;
        check(remembered >= 5, "the conversation", remembered)?;
        ui.end()
    };
    let script = || [done(), commits_and_stays("agent"), done()];
    let id = SessionId::new(4);
    let existing = || Open::Existing(id.to_string());

    // The same session goes on.
    let root = Root::new()?;
    let home = Home::with_git(&root, script())?;
    killed(&home, &id, "zero")?;
    let mut ui = home.open(existing())?;
    same("the same session", &*home.last()?, "agent")?;
    check(home.tells(&ui.session)?, "the same session", &ui.session)?;
    same("directories", home.directories()?.len(), 1)?;
    knows(&home, &mut ui)?;

    // Another one starts before.
    let root = Root::new()?;
    let home = Home::with_git(&root, script())?;
    killed(&home, &id, "zero")?;
    let mut other = home.open(home.new_session())?;
    same("another session", &*home.last()?, "agent")?;
    check(home.tells(&other.session)?, "another", &other.session)?;
    same("directories", home.directories()?.len(), 1)?;
    other.end()?;
    let mut ui = home.open(existing())?;
    check(!home.tells(&ui.session)?, "told once", &ui.session)?;
    knows(&home, &mut ui)?;

    // The record cannot be saved. Without it the session does not go on, and the commits are out
    // all the same.
    let root = Root::new()?;
    let home = Home::with_git(&root, script())?;
    killed(&home, &id, "zero")?;
    let lock = home.places.lock(&id);
    let kept = lock.parent().ok_or("no folder")?;
    let mode = |mode| fs::set_permissions(kept, Permissions::from_mode(mode)).map_err(said);
    mode(0o500)?;
    let refused = told(home.config.clone(), existing());
    mode(0o700)?;
    let refused = refused?.join("\n");
    same("without the record", &*home.last()?, "agent")?;
    let commit = home.git("rev-parse --short=12 HEAD")?;
    let left = home.directories()?;
    let [left] = &*left else {
        return Err(said(left));
    };
    for word in [
        "마지막 대화를 저장하지 못했습니다",
        commit.trim(),
        &left.display().to_string(),
    ] {
        check(refused.contains(word), word, &refused)?;
    }
    let mut ui = home.open(existing())?;
    check(home.directories()? != [left.clone()], "the directory", left)?;
    knows(&home, &mut ui)
}

/// Commits that cannot come out keep the directory for good, and pi's record in it grows old.
pub(crate) fn cp04_commits_that_stay_lose_the_record_or_bring_an_old_one_back() -> Tried {
    let machine = Machine::new()?;
    machine.place.private("kept")?;
    let kept = machine.place.path("kept/record.jsonl");
    let mut inputs = machine.inputs(
        "echo first > \"$HOME/../sessions/record.jsonl\"
         git update-index --add --cacheinfo 160000,$(git rev-parse HEAD),n; git commit -qm link",
    )?;
    inputs.record = Some(kept.clone());
    let started = machine.runtime.block_on(piecrust_boundary::start(inputs));
    let ran = machine.finish(started.map_err(said)?)?;
    let because = ran.brought.map_err(|left| left.because);
    check(
        matches!(because, Err(Stays::Commits(_))),
        "the commits",
        because,
    )?;
    let read = || fs::read_to_string(&kept).map_err(said);
    same("the record", &*read()?, "first\n")?;
    // The session has gone on since, in another directory.
    fs::write(&kept, "second\n").map_err(said)?;
    let left = machine.place.session_directories()?;
    machine.run("true")?;
    same("directories", machine.place.session_directories()?, left)?;
    same("the newer record", &*read()?, "second\n")
}
