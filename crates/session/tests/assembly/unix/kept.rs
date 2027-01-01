//! Names, deletion and search of sessions, with the real program that a UI starts for them. A
//! deleted session takes nothing else along, nothing that the user was not told of, and is never
//! half there.

use std::fs::{self, DirBuilder};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Program, Stdio};
use std::sync::mpsc::Receiver;
use std::thread;
use std::time::{Duration, Instant};

use piecrust_client::{Command, Kept, KeptAnswer, Open, Update, connect};
use piecrust_core::{Text, Turn};
use piecrust_protocol::SessionId;
use piecrust_testkit::{Block, Reply};

use super::fixture::{
    PATIENCE, Root, Tried, bash, check, done, entries, named_pipe, outside, said, same,
};
use super::served::{COMMIT, killed, signal};
use super::ui::{Home, Ui, told, words};

/// The next answer of the program, over a link.
fn answer(updates: &Receiver<Update>) -> Tried<KeptAnswer> {
    match updates.recv_timeout(PATIENCE).map_err(said)? {
        Update::Kept(_, answer) => Ok(answer),
        other => Err(format!("no answer but {other:?}")),
    }
}

impl Home {
    /// As a UI without a session asks for it.
    pub(super) fn keep(&self, kept: Kept) -> Tried<KeptAnswer> {
        let link = connect(self.config.clone(), None);
        link.commands.try_send(Command::Kept(kept)).map_err(said)?;
        answer(&link.updates)
    }

    /// The program itself, so that a test can kill it.
    #[expect(clippy::disallowed_methods, reason = "starts the real program")]
    pub(super) fn start_to(&self, kept: &Kept) -> Tried<Child> {
        let mut child = Program::new(&self.config.program)
            .arg("--kept")
            .env("HOME", &self.config.home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(said)?;
        let mut stdin = child.stdin.take().ok_or("no stdin")?;
        let json = serde_json::to_vec(kept).map_err(said)?;
        stdin.write_all(&json).map_err(said)?;
        Ok(child)
    }

    pub(super) fn listed(&self) -> Tried<Vec<(String, String)>> {
        let link = connect(self.config.clone(), None);
        let asked = link.commands.try_send(Command::ListSessions);
        asked.map_err(said)?;
        match link.updates.recv_timeout(PATIENCE).map_err(said)? {
            Update::Sessions(entries) => Ok(entries
                .iter()
                .map(|entry| (entry.id.to_string(), entry.title().into_owned()))
                .collect()),
            other => Err(format!("no list but {other:?}")),
        }
    }

    pub(super) fn folder(&self, id: &SessionId) -> PathBuf {
        self.places.sessions().join(id.as_str())
    }

    /// A session as a killed process leaves it, without git. Returns its session directory.
    fn made_up(&self, id: &SessionId) -> Tried<PathBuf> {
        let folder = self.folder(id);
        let left = self.places.running().join(format!("{:016x}", 0xaaaa));
        for made in [&folder, &left.join("ro"), &left.join("tmp")] {
            let mut private = DirBuilder::new();
            private.recursive(true).mode(0o700);
            private.create(made).map_err(said)?;
        }
        let about = format!(
            "{{\"workspace\":\"/work\",\"first_prompt\":\"made up\",\"last_used\":1,\
             \"directory\":{:?}}}",
            left.file_name().unwrap_or_default()
        );
        let record = folder.join("record.jsonl");
        let note = record.to_str().ok_or("not UTF-8")?;
        for (file, text) in [
            (folder.join("lock"), ""),
            (folder.join("about.json"), &*about),
            (folder.join("view.json"), "{}"),
            (folder.join("approvals"), "asked"),
            (record.clone(), "said"),
            (left.with_extension("lock"), ""),
            (left.join("ro/record-goes-to"), note),
            (left.join("tmp/file"), "text"),
            (self.places.socket(id), ""),
            (self.places.token(id), ""),
        ] {
            fs::write(file, text).map_err(said)?;
        }
        Ok(left)
    }
}

/// Every path below, with the text of the files.
pub(super) fn tree(root: &Path) -> Tried<Vec<(PathBuf, String)>> {
    let mut found = Vec::new();
    let mut to_read = vec![root.to_owned()];
    while let Some(folder) = to_read.pop() {
        for path in entries(&folder)? {
            if path.symlink_metadata().map_err(said)?.is_dir() {
                to_read.push(path);
            } else {
                // Reading a pipe would wait for ever.
                let is_file = path.symlink_metadata().map_err(said)?.is_file();
                let text = is_file.then(|| fs::read(&path)).transpose().map_err(said)?;
                let text = String::from_utf8_lossy(&text.unwrap_or_default()).into_owned();
                found.push((path, text));
            }
        }
    }
    found.sort();
    Ok(found)
}

pub(crate) fn cp04_deleted_session_takes_more_along_than_the_user_was_told() -> Tried {
    let root = Root::new()?;
    let stays = format!(
        "{COMMIT} two; {COMMIT} three; git checkout -q -b other; {COMMIT} four; \
         echo mine > changed; git add changed; \
         git -c user.name=t -c user.email=t@example.com stash -q; \
         echo up > ready; exec sleep 1000"
    );
    let one = bash(&format!("{COMMIT} one"));
    let home = Home::with_git(&root, [done(), one, done(), bash(&stays)])?;
    // This one has nothing to do with it.
    let mut other = home.open(home.new_session())?;
    other.turn()?;
    other.end()?;
    home.wait_for_the_end(&other.id)?;
    let id = SessionId::new(4);
    killed(&home, &id, "one")?;

    let workspace = home.place.path("ws");
    let others = home.folder(&other.id.parse().map_err(said)?);
    let around = || Ok::<_, String>((tree(&workspace)?, tree(&others)?));
    let before = around()?;
    // Three commits and what was put aside. The first one is in the user's repository.
    same(
        "lost",
        home.keep(Kept::Weigh(id.clone()))?,
        KeptAnswer::Weighed(Some(4).into()),
    )?;
    let delete = |told: Option<u32>| Kept::Delete {
        id: id.clone(),
        told: told.into(),
    };
    for told in [0, 3] {
        let answer = home.keep(delete(Some(told)))?;
        same("too few", answer, KeptAnswer::Weighed(Some(4).into()))?;
    }
    same("listed", home.listed()?.len(), 2)?;
    same("directories", home.directories()?.len(), 1)?;
    same(
        "told of all",
        home.keep(delete(Some(4)))?,
        KeptAnswer::Deleted(vec![]),
    )?;

    same("listed", home.listed()?.len(), 1)?;
    let ports = home.places.running().join("ports");
    same(
        "run directory",
        entries(home.places.running())?,
        vec![ports],
    )?;
    same(
        "sessions",
        entries(&home.places.sessions())?,
        vec![others.clone()],
    )?;
    check(before == around()?, "something else has changed", &before)?;
    let refused = told(home.config.clone(), Open::Existing(id.to_string()))?;
    check(
        refused.concat().contains("그런 세션이 없습니다"),
        "opened",
        &refused,
    )?;
    let gone = home.keep(delete(None))?;
    check(
        matches!(gone, KeptAnswer::Refused(_)),
        "deleted twice",
        gone,
    )?;
    // The next start does not bring out what was deleted.
    let mut next = home.open(Open::Existing(other.id.clone()))?;
    same("the user's repository", &*home.last()?, "one")?;
    next.end()
}

/// The count of what is lost reads what the dead session has left.
pub(crate) fn cp09_git_directory_without_an_end_holds_up_the_deletion() -> Tried {
    let root = Root::new()?;
    let plant = "P=$(git rev-parse --absolute-git-dir); ln -s /dev/zero $P/refs/zz; \
                 printf 'ref: refs/zz\\n' > $P/refs/stash; echo up > ready; exec sleep 1000";
    let one = bash(&format!("{COMMIT} one"));
    let home = Home::with_git(&root, [one, done(), bash(plant)])?;
    let id = SessionId::new(4);
    killed(&home, &id, "one")?;
    let begun = Instant::now();
    let weighed = home.keep(Kept::Weigh(id.clone()))?;
    same("not counted", weighed, KeptAnswer::Weighed(None.into()))?;
    let answer = home.keep(Kept::Delete {
        id,
        told: None.into(),
    })?;
    same("deleted", answer, KeptAnswer::Deleted(vec![]))?;
    check(
        begun.elapsed() < Duration::from_secs(10),
        "time",
        begun.elapsed(),
    )
}

pub(crate) fn cp04_deletion_follows_a_link_out_of_the_session() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [])?;
    let id = SessionId::new(4);
    let left = home.made_up(&id)?;
    let victim = home.place.path("victim");
    home.place.private("victim/below")?;
    fs::write(victim.join("below/file"), "the user's").map_err(said)?;
    // Where code inside writes, and one that it cannot make.
    symlink(&victim, left.join("tmp/folder")).map_err(said)?;
    symlink(victim.join("below/file"), left.join("tmp/one")).map_err(said)?;
    fs::create_dir_all(left.join("sessions")).map_err(said)?;
    symlink(
        victim.join("below/file"),
        left.join("sessions/record.jsonl"),
    )
    .map_err(said)?;
    symlink(&victim, home.folder(&id).join("folder")).map_err(said)?;
    // Not even its owner removes these before something else is done.
    fs::create_dir(left.join("tmp/closed")).map_err(said)?;
    fs::write(left.join("tmp/closed/file"), "text").map_err(said)?;
    outside("/bin/chmod", &["0", "tmp/closed"], &left)?;
    if cfg!(target_os = "macos") {
        outside("/usr/bin/chflags", &["uchg", "tmp/file"], &left)?;
    }
    let linked = SessionId::new(5);
    let other = SessionId::new(6);
    fs::create_dir_all(home.folder(&other)).map_err(said)?;
    fs::copy(
        home.folder(&id).join("about.json"),
        home.folder(&other).join("about.json"),
    )
    .map_err(said)?;
    symlink(home.folder(&other), home.folder(&linked)).map_err(said)?;
    let before = (tree(&victim)?, tree(&home.folder(&other))?);

    let answer = home.keep(Kept::Delete {
        id: id.clone(),
        told: Some(0).into(),
    })?;
    same("deleted", answer, KeptAnswer::Deleted(vec![]))?;
    same("run directory", entries(home.places.running())?, vec![])?;
    check(!home.folder(&id).exists(), "kept", &id)?;
    let answer = home.keep(Kept::Delete {
        id: linked,
        told: None.into(),
    })?;
    check(matches!(answer, KeptAnswer::Refused(_)), "a link", answer)?;
    same(
        "behind the links",
        (tree(&victim)?, tree(&home.folder(&other))?),
        before,
    )
}

pub(crate) fn cp11_deletion_that_is_killed_leaves_half_a_session() -> Tried {
    /// How far it gets before it is killed.
    enum At {
        Begin,
        /// What the user was told is written down, and nothing is decided.
        Noted,
        Renamed,
        Emptied,
    }
    let root = Root::new()?;
    let home = Home::new(&root, [])?;
    let id = SessionId::new(4);
    let folder = home.folder(&id);
    let deleted = folder.with_extension("deleted");
    let mut cut = 0;
    let renamed = std::iter::repeat_with(|| At::Renamed).take(50);
    let notes = [folder.join("told"), folder.with_extension("told")];
    for at in [At::Begin, At::Noted, At::Emptied]
        .into_iter()
        .chain(renamed)
    {
        let left = home.made_up(&id)?;
        if matches!(at, At::Renamed) {
            // So that the middle lasts longer.
            let many = left.join("tmp/many");
            fs::create_dir(&many).map_err(said)?;
            for file in 0..2000 {
                fs::write(many.join(file.to_string()), "").map_err(said)?;
            }
        }
        let before = tree(&folder)?;
        let mut deleting = home.start_to(&Kept::Delete {
            id: id.clone(),
            told: Some(0).into(),
        })?;
        let there = || match at {
            At::Begin => true,
            At::Noted => !folder.exists() || notes.iter().any(|note| note.exists()),
            At::Renamed => !folder.exists(),
            At::Emptied => !left.exists(),
        };
        let until = Instant::now() + PATIENCE;
        while !there() {
            check(Instant::now() < until, "nothing happens", &deleted)?;
            thread::yield_now();
        }
        signal(&mut deleting, "-KILL")?;
        // All of it, or nothing that shows.
        if folder.exists() {
            same("half of it", tree(&folder)?, before)?;
            same("listed", home.listed()?.len(), 1)?;
        } else {
            same("listed", home.listed()?, vec![])?;
        }
        // The kill may come when all is done already.
        cut += usize::from(matches!(at, At::Renamed) && deleted.exists());
        // The next one finishes it, if it had begun.
        let next = home.keep(Kept::Delete {
            id: id.clone(),
            told: Some(0).into(),
        })?;
        check(!matches!(next, KeptAnswer::Weighed(_)), "the next", &next)?;
        same("sessions", entries(&home.places.sessions())?, vec![])?;
        // The next start takes away a lock whose directory has gone.
        let mut rest = entries(home.places.running())?;
        rest.retain(|file| *file != left.with_extension("lock"));
        same("run directory", rest, vec![])?;
        if cut == 2 {
            break;
        }
    }
    same("times that it was cut in the middle", cut, 2)?;
    // So does the start of any session, before it takes the rest for commits to bring out.
    let left = home.made_up(&id)?;
    fs::rename(&folder, &deleted).map_err(said)?;
    fs::write(left.join("ro/commits"), "not a record").map_err(said)?;
    let mut ui = home.open(home.new_session())?;
    check(!deleted.exists() && !left.exists(), "after a start", &left)?;
    ui.end()
}

pub(crate) fn cp11_two_uis_delete_open_or_name_one_session_at_once() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, std::iter::repeat_with(done).take(4))?;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    ui.end()?;
    home.wait_for_the_end(&ui.id)?;
    let id: SessionId = ui.id.parse().map_err(said)?;

    // Names: one of the two, whole.
    let names = ["하나".repeat(40), "둘".repeat(80)];
    for _ in 0..5 {
        thread::scope(|scope| {
            let both = names.each_ref().map(|name| {
                let (id, name) = (id.clone(), name.clone());
                scope.spawn(|| home.keep(Kept::Rename { id, name }))
            });
            for one in both {
                same("named", one.join().map_err(said)??, KeptAnswer::Renamed)?;
            }
            Ok::<_, String>(())
        })?;
        let listed = home.listed()?;
        let title = listed.first().map(|(_, title)| title);
        check(
            title.is_some_and(|title| names.contains(title)),
            "name",
            &listed,
        )?;
    }
    let left: Vec<PathBuf> = entries(&home.folder(&id))?;
    check(
        !left.iter().any(|file| file.ends_with("name.new")),
        "files",
        &left,
    )?;

    let delete = |id: &SessionId| {
        home.keep(Kept::Delete {
            id: id.clone(),
            told: Some(0).into(),
        })
    };
    let runs = |answer: KeptAnswer| {
        let said =
            matches!(&answer, KeptAnswer::Refused(why) if why.as_str().contains("실행 중인 세션"));
        check(said, "it runs", &answer)
    };
    // While it runs. It still answers after that.
    let mut ui = home.open(Open::Existing(id.to_string()))?;
    ui.turn()?;
    runs(delete(&id)?)?;
    let name = Kept::Rename {
        id: id.clone(),
        name: " 돌 때\n준 이름 ".to_owned(),
    };
    same("named", home.keep(name)?, KeptAnswer::Renamed)?;
    ui.turn()?;
    ui.end()?;
    home.wait_for_the_end(id.as_str())?;
    let listed = vec![(id.to_string(), "돌 때 준 이름".to_owned())];
    same("the name after the end", home.listed()?, listed)?;

    // Two delete one at once.
    let second = SessionId::new(4);
    home.made_up(&second)?;
    let both = thread::scope(|scope| {
        let both = [(); 2].map(|()| scope.spawn(|| delete(&second)));
        let both = both.map(|one| one.join().map_err(said)?);
        both.into_iter().collect::<Tried<Vec<_>>>()
    })?;
    let done = both
        .iter()
        .filter(|one| matches!(one, KeptAnswer::Deleted(_)));
    same("deletions", done.count(), 1)?;

    // One UI opens it at the same moment. Whoever comes first has it, and has all of it.
    let (opened, answer) = thread::scope(|scope| {
        let deleting = scope.spawn(|| delete(&id));
        let opened = home.open(Open::Existing(id.to_string()));
        Ok::<_, String>((opened, deleting.join().map_err(said)??))
    })?;
    match opened {
        Ok(mut ui) => {
            check(matches!(answer, KeptAnswer::Refused(_)), "it runs", &answer)?;
            ui.turn()?;
            ui.end()?;
            home.wait_for_the_end(id.as_str())?;
            same("deleted", delete(&id)?, KeptAnswer::Deleted(vec![]))?;
        }
        Err(_) => same("deleted", answer, KeptAnswer::Deleted(vec![]))?,
    }
    same("listed", home.listed()?, vec![])?;
    let name = Kept::Rename {
        id: id.clone(),
        name: "again".to_owned(),
    };
    let answer = home.keep(name)?;
    check(
        matches!(answer, KeptAnswer::Refused(_)),
        "a name brings it back",
        answer,
    )?;
    check(!home.folder(&id).exists(), "a name brings it back", &id)
}

pub(crate) fn cp12_search_misses_a_session_or_shows_what_nobody_said() -> Tried {
    let root = Root::new()?;
    let script = [
        bash("printf 'before\\n\\033[31mStra\\303\\237e der Z\\303\\244hler\\nafter\\n'"),
        Reply::Message(vec![Block::Text("첫 줄\n둘째 줄에 답이 있다\n\"끝\"")]),
    ];
    let home = Home::new(&root, script)?;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    // Kept at the end of the turn, while it runs.
    ui.until_turn(Turn::Idle)?;
    let search = |words: &str| match home.keep(Kept::Search(words.to_owned()))? {
        KeptAnswer::Hits { hits, unread } => {
            let line =
                |line: Option<piecrust_core::Text>| line.map(|line| line.as_str().to_owned());
            let hits = hits
                .into_iter()
                .map(|hit| (hit.id.to_string(), line(hit.line)));
            Ok((hits.collect::<Vec<_>>(), unread))
        }
        other => Err(format!("no hits but {other:?}")),
    };
    ui.end()?;
    home.wait_for_the_end(&ui.id)?;
    let hit = |line: &str| (vec![(ui.id.clone(), Some(line.to_owned()))], 0);
    same("an answer", search("둘째 줄")?, hit("둘째 줄에 답이 있다"))?;
    same(
        "a tool",
        search("STRAßE DER zähler")?,
        hit("␛[31mStraße der Zähler"),
    )?;
    same("what JSON writes otherwise", search("끝\"")?, hit("\"끝\""))?;
    same("the prompt", search("go on")?, hit("go on"))?;
    same("nothing", search("셋째 줄")?, (vec![], 0))?;
    // Words of the file itself, which nobody said.
    same("the file", search("forgotten")?, (vec![], 0))?;
    let id: SessionId = ui.id.parse().map_err(said)?;
    let name = Kept::Rename {
        id: id.clone(),
        name: "셋째 줄".to_owned(),
    };
    same("named", home.keep(name)?, KeptAnswer::Renamed)?;
    same(
        "the name",
        search("셋째 줄")?,
        (vec![(ui.id.clone(), None)], 0),
    )?;

    // A file that is broken or has no end hides no other session, and is told of.
    for (n, view) in [(5, "\"둘째 줄 {"), (6, "")] {
        let id = SessionId::new(n);
        home.made_up(&id)?;
        let file = home.folder(&id).join("view.json");
        fs::write(&file, view).map_err(said)?;
        if view.is_empty() {
            let endless = fs::File::options().write(true).open(&file).map_err(said)?;
            endless.set_len(1 << 40).map_err(said)?;
        }
    }
    let (hits, _) = hit("둘째 줄에 답이 있다");
    same("beside broken files", search("둘째 줄")?, (hits, 2))
}

/// What another tool wrote down, made up: a prompt, a call of a command, and two answers.
const FOREIGN: &str = concat!(
    r#"{"type":"user","message":{"role":"user","content":"make the marker"}}"#,
    "\n",
    r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"I will"},{"type":"tool_use","id":"t1","name":"bash","input":{"command":"touch ran"}}]}}"#,
    "\n",
    r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"it is there"}]}}"#,
    "\n",
    r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"made as asked"}]}}"#,
    "\n",
);

pub(crate) fn cp10_imported_conversation_runs_a_tool_or_is_unknown_to_the_model() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [done()])?;
    let workspace = home.place.path("ws");
    let name = |path: &Path| path.to_str().map(str::to_owned).ok_or("not UTF-8");
    let import = |file: &str| {
        home.keep(Kept::Import {
            workspace: name(&workspace)?,
            file: file.to_owned(),
        })
    };
    let picked = home.place.path("talk.jsonl");
    fs::write(&picked, FOREIGN).map_err(said)?;

    // Files that are not taken, and nothing is made of them.
    fs::write(home.place.path("other"), "words\n").map_err(said)?;
    named_pipe(&home.place.path("pipe"))?;
    symlink(&picked, workspace.join("link")).map_err(said)?;
    home.place.private("elsewhere")?;
    fs::write(home.place.path("elsewhere/talk.jsonl"), FOREIGN).map_err(said)?;
    symlink(home.place.path("elsewhere"), workspace.join("out")).map_err(said)?;
    for refused in [
        "talk.jsonl".to_owned(),
        name(&home.place.path("other"))?,
        name(&home.place.path("pipe"))?,
        name(&workspace.join("link"))?,
        name(&workspace.join("out/talk.jsonl"))?,
        name(&home.places.sessions().join("anything"))?,
    ] {
        let answer = import(&refused)?;
        check(matches!(answer, KeptAnswer::Refused(_)), &refused, answer)?;
    }
    same("listed", home.listed()?, vec![])?;

    let id = match import("~/talk.jsonl")? {
        KeptAnswer::Imported(id) => id,
        other => return Err(format!("not imported: {other:?}")),
    };
    let listed = vec![(id.to_string(), "make the marker".to_owned())];
    same("listed", home.listed()?, listed)?;
    same(
        "the file",
        fs::read_to_string(&picked).map_err(said)?,
        FOREIGN.to_owned(),
    )?;
    let mut ui = home.open(Open::Existing(id.to_string()))?;
    let shown = words(&ui.session);
    check(
        shown.contains(&"> make the marker".to_owned())
            && shown.contains(&"made as asked".to_owned()),
        "what is shown",
        &shown,
    )?;
    ui.turn()?;
    let request = home.place.model.requests().pop().ok_or("no request")?;
    let sent = request.body["messages"].to_string();
    for part in [
        "make the marker",
        "touch ran",
        "it is there",
        "made as asked",
    ] {
        check(sent.contains(part), part, &sent)?;
    }
    // Only as words: no call that pi would answer or take up again.
    check(!sent.contains("tool_use"), "a call", &sent)?;
    check(!workspace.join("ran").exists(), "it ran", &workspace)?;
    ui.end()
}

pub(crate) fn cp04_export_follows_a_link_of_the_agent_or_takes_a_file_of_the_user() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [done()])?;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    ui.end()?;
    home.wait_for_the_end(&ui.id)?;
    let id: SessionId = ui.id.parse().map_err(said)?;
    let workspace = home.place.path("ws");
    let name = |path: &Path| path.to_str().map(str::to_owned).ok_or("not UTF-8");
    let export = |file: String| {
        home.keep(Kept::Export {
            id: id.clone(),
            file,
        })
    };

    // What code inside can put there.
    home.place.private("elsewhere")?;
    let victim = home.place.path("elsewhere/victim.md");
    symlink(&victim, workspace.join("dangling.md")).map_err(said)?;
    symlink(home.place.path("elsewhere"), workspace.join("out")).map_err(said)?;
    fs::write(home.place.path("mine.md"), "the user's").map_err(said)?;
    for refused in [
        name(&workspace.join("dangling.md"))?,
        name(&workspace.join("out/victim.md"))?,
        name(&home.place.path("mine.md"))?,
        name(&home.folder(&id).join("talk.md"))?,
        "talk.md".to_owned(),
    ] {
        let answer = export(refused.clone())?;
        check(matches!(answer, KeptAnswer::Refused(_)), &refused, answer)?;
    }
    check(!victim.exists(), "behind a link", &victim)?;
    let mine = fs::read_to_string(home.place.path("mine.md")).map_err(said)?;
    same("the user's file", mine, "the user's".to_owned())?;

    // Never anything but a file of words.
    for (asked, made) in [("~/talk", "talk.md"), ("~/ws/.bashrc", "ws/.bashrc.md")] {
        let file = home.place.path(made);
        let answer = export(asked.to_owned())?;
        let file_name = Text::new(&name(&file)?);
        same("saved", answer, KeptAnswer::Exported(file_name))?;
        let text = fs::read_to_string(&file).map_err(said)?;
        check(
            text.contains("> go on") && text.contains("> done"),
            "it",
            &text,
        )?;
        let mode = file.metadata().map_err(said)?.permissions().mode();
        same("mode", mode & 0o777, 0o600)?;
    }
    Ok(())
}

#[expect(clippy::disallowed_methods, reason = "the list counts whole seconds")]
pub(crate) fn cp12_continue_opens_another_session_than_the_last_one() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [done(), done()])?;
    let workspace = home.place.path("ws");
    let started = |ui: &mut Ui| {
        ui.turn()?;
        ui.end()?;
        home.wait_for_the_end(&ui.id)
    };
    // Nothing to go on with: a new one, and the word about it.
    let mut first = home.open(Open::Last(workspace.clone()))?;
    loop {
        if let Update::Problem(sentence) = first.next()? {
            check(sentence.as_str().contains("새로 시작"), "told", &sentence)?;
            break;
        }
    }
    started(&mut first)?;
    // The list counts whole seconds.
    thread::sleep(Duration::from_millis(1100));
    let mut second = home.open(home.new_session())?;
    started(&mut second)?;
    let mut again = home.open(Open::Last(workspace))?;
    same("the last one", &again.id, &second.id)?;
    again.end()
}
