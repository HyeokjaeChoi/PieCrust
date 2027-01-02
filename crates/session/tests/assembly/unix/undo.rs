//! The files as they were before a message, put back by the session that is branched there. A
//! file of the user's that is lost here is the worst that can happen.

use std::collections::BTreeSet;
use std::fs::{self, File, Permissions};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::Child;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use piecrust_client::attach::Upload;
use piecrust_client::{Command, Kept, KeptAnswer, Open, Update};
use piecrust_core::{FilePath, ItemId, Turn};
use piecrust_protocol::branch::Branch;
use piecrust_protocol::points::{At, Effect, Look, Mark, Restore, WAY_BACK, WaysBack};
use piecrust_protocol::{Ask, Found, SessionId, Weighed};
use piecrust_testkit::{Block, Reply};
use serde_json::{Value, json};

use super::attach::large;
use super::branch::mine;
use super::fixture::{
    PATIENCE, Root, Tried, bash, check, done, entries, named_pipe, outside, said, same, until_free,
};
use super::terminal::User;
use super::ui::{Home, Ui, told as refusals, words};

/// The model asks for this content in a file, with the tool for that.
pub(crate) fn writes(path: &str, content: &str) -> Reply {
    let input = json!({ "path": path, "content": content });
    Reply::Message(vec![Block::tool("write", input.to_string())])
}

/// A command that runs until [`Home::taking_within`], after [`Home::holds_runs`]. So a slow test
/// is still within the run.
pub(super) fn waits() -> Reply {
    bash("read -r _ < go")
}

impl Ui {
    fn found<T>(&mut self, ask: Ask, of: impl Fn(Found) -> Option<T>) -> Tried<T> {
        self.send(Command::Ask(ask))?;
        loop {
            if let Update::Found(_, found) = self.next()?
                && let Some(found) = of(found)
            {
                return Ok(found);
            }
        }
    }

    pub(crate) fn look(&mut self, at: At) -> Tried<Look> {
        let look = self.found(Ask::Points(at), |found| match found {
            Found::Points(_, look) => Some(look),
            _ => None,
        })?;
        look.map_err(|why| why.as_str().to_owned())
    }

    fn ways_back(&mut self) -> Tried<WaysBack> {
        let ways = self.found(Ask::WaysBack, |found| match found {
            Found::WaysBack(ways) => Some(ways),
            _ => None,
        })?;
        ways.map_err(said)
    }

    fn branch_with(&mut self, id: u64, before: ItemId, files: Restore) -> Tried<SessionId> {
        let id = SessionId::new(id);
        let files = Some(files);
        let ask = Ask::Branch(Branch { id, before, files });
        let branch = self.found(ask, |found| match found {
            Found::Branch(branch) => Some(branch),
            _ => None,
        })?;
        branch.map_err(|why| why.as_str().to_owned())
    }

    fn take_back(&mut self, run: u64, files: Restore) -> Tried<SessionId> {
        let to = self.found(Ask::TakeBack { run, files }, |found| match found {
            Found::TakeBack(to) => Some(to),
            _ => None,
        })?;
        to.map_err(|why| why.as_str().to_owned())
    }
}

/// These files of what was looked at.
fn choose(look: &Look, chosen: impl Fn(&str, &Mark) -> bool) -> Restore {
    let files = look.files.iter();
    Restore {
        then: look.then.clone(),
        now: look.now.clone(),
        files: files
            .filter(|listed| chosen(listed.path.as_str(), &listed.mark))
            .map(|listed| listed.path.clone())
            .collect(),
    }
}

fn all(look: &Look) -> Restore {
    choose(look, |_, mark| !matches!(mark, Mark::Stays(_)))
}

pub(crate) fn listed(look: &Look) -> Vec<(&str, Effect, char)> {
    let mark = |mark: &Mark| match mark {
        Mark::Chosen => '+',
        Mark::Offered(_) => '?',
        Mark::Stays(_) => '-',
    };
    let files = look.files.iter();
    files
        .map(|listed| (listed.path.as_str(), listed.effect, mark(&listed.mark)))
        .collect()
}

impl Home {
    fn put(&self, path: &str, content: &str) -> Tried {
        let file = self.place.path("ws").join(path);
        fs::create_dir_all(file.parent().ok_or("no folder")?).map_err(said)?;
        fs::write(file, content).map_err(said)
    }

    /// What is in the file, and nothing if there is none.
    fn get(&self, path: &str) -> String {
        fs::read_to_string(self.place.path("ws").join(path)).unwrap_or_default()
    }

    fn holds(&self, files: &[(&str, &str)]) -> Tried {
        for (path, content) in files {
            same(path, self.get(path), (*content).to_owned())?;
        }
        Ok(())
    }

    /// Ends this session and opens that one, as a UI does after it has asked for files.
    fn go(&self, mut from: Ui, to: &SessionId) -> Tried<Ui> {
        from.end()?;
        self.wait_for_the_end(&from.id)?;
        self.open(Open::Existing(to.to_string()))
    }

    /// The list of the runs in the workspace.
    fn runs(&self) -> Tried<(std::path::PathBuf, Value)> {
        let workspace = fs::canonicalize(self.place.path("ws")).map_err(said)?;
        let file = self.places.policy(&workspace).join("points/points.json");
        let runs = fs::read_to_string(&file).map_err(said)?;
        Ok((file, serde_json::from_str(&runs).map_err(said)?))
    }

    /// The programs that git started while files were taken left their names here.
    fn ran(&self) -> Tried<String> {
        let root = self.place.path("");
        let root = root.to_str().ok_or("no text")?;
        outside("/usr/bin/find", &[root, "-name", "ran-*"], "/".as_ref())
    }
}

/// The last words of PieCrust in this session.
fn told(ui: &Ui) -> String {
    let words = words(&ui.session);
    let told = words.iter().filter(|line| line.starts_with("PieCrust: "));
    told.cloned().collect::<Vec<_>>().join("\n")
}

fn tells(ui: &Ui, word: &str) -> Tried {
    check(told(ui).contains(word), word, told(ui))
}

fn first(ui: &Ui) -> Tried<ItemId> {
    let messages = mine(&ui.session);
    messages.first().copied().ok_or_else(|| "none".to_owned())
}

/// The child has changed the files, and the message that started it is what the user takes back.
pub(crate) fn cp21_undo_leaves_out_what_an_agent_of_the_user_changed() -> Tried {
    let root = Root::new()?;
    let task = json!({ "tasks": [{ "agent": "fixes", "task": "fix it" }] });
    let script = [
        Reply::Message(vec![Block::tool("run_agent", task.to_string())]),
        writes("edited", "child"),
        writes("deep/added", "child"),
        done(),
        done(),
        writes("later", "agent"),
        done(),
        done(),
    ];
    let home = Home::new(&root, script)?;
    let kept = home.places.kept();
    fs::create_dir_all(kept).map_err(said)?;
    let folder = kept.join("agents");
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(kept, fs::Permissions::from_mode(0o700)).map_err(said)?;
        fs::create_dir(&folder).map_err(said)?;
    }
    fs::write(
        folder.join("fixes.md"),
        "---\ndescription: fixes\ntools: Read, Write\n---\nFix it.\n",
    )
    .map_err(said)?;
    home.put("edited", "before")?;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    ui.ways_back()?;
    home.holds(&[("edited", "child"), ("deep/added", "child")])?;
    ui.turn()?;

    let message = first(&ui)?;
    let look = ui.look(At::Message(message))?;
    let of_child: Vec<_> = listed(&look)
        .into_iter()
        .filter(|(_, _, mark)| *mark != '-')
        .map(|(path, effect, _)| (path, effect))
        .collect();
    let expected = vec![
        ("deep/added", Effect::Goes),
        ("edited", Effect::Changes),
        ("later", Effect::Goes),
    ];
    same("the first message", of_child, expected)?;
    let second = mine(&ui.session).get(1).copied().ok_or("no second")?;
    let since = ui.look(At::Message(second))?;
    let since: Vec<&str> = listed(&since).iter().map(|(path, ..)| *path).collect();
    same("the second one", since, vec!["later"])?;

    let branch = ui.branch_with(7, message, all(&look))?;
    let mut ui = home.go(ui, &branch)?;
    home.holds(&[("edited", "before"), ("deep/added", ""), ("later", "")])?;
    ui.end()
}

/// The tree of the files before the last run.
fn tree_before(home: &Home) -> Tried<String> {
    let (_, runs) = home.runs()?;
    let last = runs["runs"].as_array().and_then(|runs| runs.last());
    let tree = last.and_then(|run| run["from"]["tree"].as_str());
    Ok(tree.ok_or("no run")?.to_owned())
}

/// Each git in a sandbox takes some 30 ms, and the prompt waits for it. An index that is still the
/// one of the last tree needs none to write it again.
pub(crate) fn budget_tree_of_unchanged_files_is_written_again_before_a_prompt() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [done(), done(), done(), done()])?;
    home.put("file", "before")?;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    ui.ways_back()?;
    let other = tree_before(&home)?;
    home.put("file", "between")?;
    ui.turn()?;
    ui.ways_back()?;
    // The files have another tree now, so this is the one way for it to get into the next run.
    let (file, mut runs) = home.runs()?;
    runs["last"]["tree"] = other.clone().into();
    fs::write(file, runs.to_string()).map_err(said)?;
    ui.turn()?;
    ui.ways_back()?;
    same("unchanged", tree_before(&home)?, other.clone())?;
    home.put("file", "after")?;
    ui.turn()?;
    ui.ways_back()?;
    let changed = tree_before(&home)?;
    check(changed != other, "changed", "the tree is an old one")?;
    ui.end()
}

/// git itself does not notice it: `git write-tree` names a tree that is not there.
pub(crate) fn cp21_tree_that_a_power_failure_took_is_used_again() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [done(), done()])?;
    home.put("file", "before")?;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    ui.ways_back()?;
    let tree = tree_before(&home)?;
    let (folder, name) = tree.split_at(2);
    let (file, _) = home.runs()?;
    let objects = file.parent().ok_or("no folder")?.join("git/objects");
    let object = objects.join(folder).join(name);
    fs::remove_file(&object).map_err(said)?;
    ui.turn()?;
    ui.ways_back()?;
    same("the same files", tree_before(&home)?, tree)?;
    check(object.exists(), "the tree", "is not there")?;
    ui.end()
}

/// The tree of the last look is taken again only if the index is the same. So a change that the
/// size and the time of a file do not tell must still get into the index. git goes by whole seconds:
/// with the old time put back in the second of the last change, not even git sees it.
pub(crate) fn cp21_change_that_size_and_time_do_not_tell_is_not_taken() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, (0..8).map(|_| done()))?;
    let file = home.place.path("ws/file");
    let old = SystemTime::now() - Duration::from_secs(3600);
    let put = |content: &str, time: SystemTime| {
        let second = || SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let now = second().map_err(said)?.as_secs();
        while second().map_err(said)?.as_secs() == now {
            thread::yield_now();
        }
        home.put("file", content)?;
        let file = File::options().write(true).open(&file);
        file.and_then(|file| file.set_modified(time)).map_err(said)
    };
    let mode = |mode| fs::set_permissions(&file, Permissions::from_mode(mode)).map_err(said);
    home.put(".gitignore", "ignored\n")?;
    home.put("ignored", "before")?;
    put("before", old)?;
    let mut ui = home.open(home.new_session())?;
    let mut tree = || {
        ui.turn()?;
        ui.ways_back()?;
        tree_before(&home)
    };
    let first = tree()?;

    put("after!", old)?;
    let same_time = tree()?;
    // As old as the index itself: git cannot tell by the time which of them was first.
    let index = home.runs()?.0.with_file_name("git/index");
    let moment = fs::metadata(index).and_then(|index| index.modified());
    put("later!", moment.map_err(said)?)?;
    let as_index = tree()?;
    put("before", old)?;
    mode(0o755)?;
    let with_mode = tree()?;
    mode(0o644)?;
    same("as it was", tree()?, first.clone())?;
    // What the user keeps out of git stays out, as the user is told.
    home.put("ignored", "after!")?;
    same("an ignored file", tree()?, first.clone())?;
    home.put("new", "")?;
    let with_new = tree()?;
    fs::remove_file(home.place.path("ws/new")).map_err(said)?;
    fs::remove_file(&file).map_err(said)?;
    let without = tree()?;

    let all = [first, same_time, as_index, with_mode, with_new, without];
    let different: BTreeSet<&String> = all.iter().collect();
    check(different.len() == all.len(), "trees", &all)?;
    ui.end()
}

pub(crate) fn cp21_undo_takes_a_change_of_the_user_along() -> Tried {
    let root = Root::new()?;
    let script = [
        writes("edited", "agent"),
        writes("deep/added", "agent"),
        writes("shared", "agent"),
        bash(
            "rm gone; echo agent > by-command; ln -s edited link
             chmod 644 unreadable; printf agent > large",
        ),
        done(),
        writes("later", "agent"),
        done(),
        done(),
    ];
    let home = Home::new(&root, script)?;
    for path in ["edited", "shared", "gone", "own", "unreadable"] {
        home.put(path, "before")?;
    }
    // These two cannot be taken before the run, and must not be taken for files that it made.
    home.put("large", &"x".repeat(17 << 20))?;
    let closed = Permissions::from_mode(0o000);
    fs::set_permissions(home.place.path("ws/unreadable"), closed).map_err(said)?;
    let run = Permissions::from_mode(0o750);
    fs::set_permissions(home.place.path("ws/edited"), run).map_err(said)?;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    // The recorder takes the files at the end of the run; what comes now is the user's.
    ui.ways_back()?;
    home.put("own", "user")?;
    home.put("shared", "user")?;
    home.put("new", "user")?;
    ui.turn()?;

    let message = first(&ui)?;
    let look = ui.look(At::Message(message))?;
    let expected = [
        ("by-command", Effect::Goes, '?'),
        ("deep/added", Effect::Goes, '+'),
        ("edited", Effect::Changes, '+'),
        ("gone", Effect::Returns, '?'),
        ("large", Effect::Goes, '-'),
        ("later", Effect::Goes, '+'),
        ("link", Effect::Goes, '-'),
        ("new", Effect::Goes, '?'),
        ("own", Effect::Changes, '?'),
        ("shared", Effect::Changes, '?'),
        ("unreadable", Effect::Goes, '-'),
    ];
    same("listed", listed(&look), expected.to_vec())?;
    // The second message is a point of its own.
    let second = mine(&ui.session).get(1).copied().ok_or("no second")?;
    let since = ui.look(At::Message(second))?;
    same("since", listed(&since), vec![("later", Effect::Goes, '+')])?;

    let earlier: SessionId = ui.id.parse().map_err(said)?;
    let files = choose(&look, |path, mark| path == "gone" || *mark == Mark::Chosen);
    let branch = ui.branch_with(7, message, files)?;
    home.holds(&[("edited", "agent"), ("later", "agent")])?;
    let mut ui = home.go(ui, &branch)?;
    let after = [
        ("edited", "before"),
        ("deep/added", ""),
        ("gone", "before"),
        ("later", ""),
        ("by-command", "agent\n"),
        ("own", "user"),
        ("shared", "user"),
        ("new", "user"),
        ("link", "before"),
        ("large", "agent"),
        ("unreadable", "before"),
    ];
    home.holds(&after)?;
    check(!home.place.path("ws/deep").exists(), "empty folder", "deep")?;
    let mode = fs::metadata(home.place.path("ws/edited")).map_err(said)?;
    same("mode", mode.permissions().mode() & 0o777, 0o750)?;
    // In one announcement, which is how a UI knows where to offer the way back.
    tells(&ui, &format!("파일 4개를 되돌렸습니다\n{WAY_BACK}"))?;

    // The user works on, and then wants the way back.
    home.put("gone", "user since")?;
    let ways = ui.ways_back()?;
    same("ways", ways.ways.len(), 1)?;
    check(ways.bytes > 0, "bytes", ways.bytes)?;
    let way = ways.ways[0];
    same("files", way.files, 4)?;
    let look = ui.look(At::Restore(way.run))?;
    let expected = [
        ("deep/added", Effect::Returns, '+'),
        ("edited", Effect::Changes, '+'),
        ("gone", Effect::Goes, '?'),
        ("later", Effect::Returns, '+'),
    ];
    same("back", listed(&look), expected.to_vec())?;
    let files = choose(&look, |_, mark| *mark == Mark::Chosen);
    let to = ui.take_back(way.run, files)?;
    same("back to", &to, &earlier)?;
    let mut ui = home.go(ui, &to)?;
    let back = [
        ("edited", "agent"),
        ("deep/added", "agent"),
        ("later", "agent"),
        ("gone", "user since"),
        ("own", "user"),
        ("shared", "user"),
    ];
    home.holds(&back)?;
    tells(&ui, "파일 3개를 되돌렸습니다")?;
    // Told once, and that can be undone too. Both sessions show both ways.
    same("ways", ui.ways_back()?.ways.len(), 2)?;
    let mut ui = home.go(ui, &earlier)?;
    same("told", told(&ui).matches("되돌렸습니다").count(), 1)?;
    home.holds(&back)?;
    ui.end()
}

/// How many of them are as they were before the agent.
fn old(home: &Home, count: usize) -> Tried<usize> {
    let mut old = 0;
    for at in 0..count {
        match &*home.get(&format!("f{at}")) {
            "old" => old += 1,
            "new" => {}
            other => return Err(format!("f{at} is lost: {other:?}")),
        }
    }
    Ok(old)
}

/// Whether nothing of the writer is left beside the files.
fn left(home: &Home) -> Tried<Vec<String>> {
    let names = fs::read_dir(home.place.path("ws")).map_err(said)?;
    let names = names.filter_map(|entry| entry.ok()?.file_name().into_string().ok());
    Ok(names.filter(|name| name.starts_with(".piecrust")).collect())
}

/// The files that a killed undo puts back.
const COUNT: usize = 300;

/// Whether an undo has come this far, in the session that it leads to.
type Reached = fn(&Home, &SessionId) -> bool;

/// Whether the way back from this session is written down.
fn noted(home: &Home, id: &SessionId) -> bool {
    let noted = |(_, runs): (_, Value)| {
        let runs = runs["runs"].as_array().cloned().unwrap_or_default();
        runs.iter()
            .any(|run| run["session"] == id.as_str() && !run["back"].is_null())
    };
    home.runs().is_ok_and(noted)
}

pub(crate) fn cp21_undo_killed_before_a_file_loses_one_or_its_way_back() -> Tried {
    killed_undos([
        ("at the start", |_, _| true),
        ("before the first file", noted),
    ])
    .map(drop)
}

pub(crate) fn cp21_undo_killed_half_way_loses_a_file_or_its_way_back() -> Tried {
    let half = killed_undos([
        ("after the first", |home, _| old(home, COUNT) != Ok(0)),
        ("half way", |home, _| {
            old(home, COUNT).is_ok_and(|old| old >= COUNT / 2)
        }),
    ])?;
    check(half > 0, "no kill came half way", half)
}

pub(crate) fn cp21_undo_killed_after_the_files_loses_one_or_its_way_back() -> Tried {
    killed_undos([
        ("after the last", |home, _| old(home, COUNT) == Ok(COUNT)),
        ("when it is told", |home, id| {
            home.folder(id).join("restored.json").exists()
        }),
    ])
    .map(drop)
}

/// Kills this process, and returns when nothing runs any more that it had started. The writer of
/// the files is such a process: it ends a little later and tells nobody.
fn kill_with_all(mut process: Child) -> Tried {
    let root = Path::new("/");
    let id = process.id().to_string();
    // A stopped process starts nothing that would be missed below.
    outside("/bin/kill", &["-STOP", &id], root)?;
    let mut known = BTreeSet::from([id]);
    let mut running = || -> Tried<bool> {
        let all = outside("/bin/ps", &["-axo", "pid=,ppid=,stat="], root)?;
        let rows = all.lines().map(|row| row.split_whitespace().collect());
        let rows: Vec<Vec<&str>> = rows.collect();
        let mut before = 0;
        while before < known.len() {
            before = known.len();
            let started = rows.iter().filter(|row| known.contains(row[1]));
            let started: Vec<String> = started.map(|row| row[0].to_owned()).collect();
            known.extend(started);
        }
        // What has ended and waits to be asked how is not running.
        let mut there = rows.iter().filter(|row| known.contains(row[0]));
        Ok(there.any(|row| !row[2].starts_with('Z')))
    };
    running()?;
    process.kill().map_err(said)?;
    process.wait().map_err(said)?;
    let end = Instant::now() + PATIENCE;
    until_free(end, "something of the killed session", || Ok(!running()?))
}

/// Each step kills the process that puts the files back as soon as it has come this far. Returns
/// how many of the kills came half way.
fn killed_undos(steps: [(&str, Reached); 2]) -> Tried<usize> {
    let root = Root::new()?;
    let script = [bash("for f in f*; do printf new > $f; done"), done()];
    let home = Home::new(&root, script)?;
    for at in 0..COUNT {
        home.put(&format!("f{at}"), "old")?;
    }
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    let earlier: SessionId = ui.id.parse().map_err(said)?;
    let message = first(&ui)?;

    let mut half = 0;
    for (at, (step, reached)) in steps.into_iter().enumerate() {
        let look = ui.look(At::Message(message))?;
        same("listed", look.files.len(), COUNT)?;
        let number = 100 + u64::try_from(at).map_err(said)?;
        let branch = ui.branch_with(number, message, all(&look))?;
        ui.end()?;
        home.wait_for_the_end(&ui.id)?;
        let process = home.serve(&branch, false)?;
        let until = Instant::now() + PATIENCE;
        while !reached(&home, &branch) {
            check(Instant::now() < until, "never", step)?;
        }
        kill_with_all(process)?;
        let count = old(&home, COUNT).map_err(|why| format!("{step}: {why}"))?;
        let noted = noted(&home, &branch);
        half += usize::from(0 < count && count < COUNT);

        ui = home.open(Open::Existing(branch.to_string()))?;
        if noted {
            // It says how far it came, and does not go on.
            same(step, old(&home, COUNT)?, count)?;
        }
        let count = old(&home, COUNT)?;
        tells(&ui, &format!("{count}개를 되돌렸습니다"))?;
        if count < COUNT {
            let more = format!("되돌리지 못한 파일 {}개", COUNT - count);
            tells(&ui, &more).map_err(|why| format!("{step}: {why}"))?;
        }
        let mut wreckage = left(&home)?;
        if let Some(name) = wreckage.pop() {
            tells(&ui, &name)?;
            fs::remove_file(home.place.path("ws").join(name)).map_err(said)?;
        }
        same(step, wreckage, vec![])?;

        // From wherever it stopped, the way back leads to where it began.
        let way = ui.ways_back()?.ways.first().copied().ok_or("no way back")?;
        let look = ui.look(At::Restore(way.run))?;
        same(step, look.files.len(), count)?;
        let back = if count == 0 {
            earlier.clone()
        } else {
            let chosen = choose(&look, |_, mark| *mark == Mark::Chosen);
            same(step, chosen.files.len(), count)?;
            ui.take_back(way.run, chosen)?
        };
        same(step, &back, &earlier)?;
        ui = home.go(ui, &back)?;
        same(step, old(&home, COUNT)?, 0)?;
    }
    ui.end()?;
    Ok(half)
}

/// The states that a killed process can leave, made by hand, so that none of them depends on
/// when a signal comes.
pub(crate) fn cp21_half_an_undo_is_told_as_a_whole_one() -> Tried {
    let root = Root::new()?;
    let script = [bash("for f in a b c d; do printf new > $f; done"), done()];
    let home = Home::new(&root, script)?;
    for path in ["a", "b", "c", "d"] {
        home.put(path, "old")?;
    }
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    let message = first(&ui)?;
    let look = ui.look(At::Message(message))?;
    let branch = ui.branch_with(7, message, all(&look))?;
    let folder = home.folder(&branch);
    let order = fs::read(folder.join("restore.json")).map_err(said)?;
    let mut ui = home.go(ui, &branch)?;
    home.holds(&[("a", "old"), ("b", "old"), ("c", "old"), ("d", "old")])?;
    ui.end()?;
    home.wait_for_the_end(&ui.id)?;

    // As if it had been stopped after two of them. Somebody has written the third since.
    fs::write(folder.join("restore.json"), &order).map_err(said)?;
    home.put("c", "user")?;
    home.put("d", "new")?;
    home.put(".piecrust-tmp-1234", "old")?;
    // A git that was killed leaves this, and refuses to work beside it.
    fs::write(home.runs()?.0.with_file_name("git/index.lock"), "").map_err(said)?;
    let mut ui = home.open(Open::Existing(branch.to_string()))?;
    home.holds(&[("a", "old"), ("b", "old"), ("c", "user"), ("d", "new")])?;
    tells(&ui, "멈췄습니다. 4개 가운데 2개를 되돌렸습니다")?;
    tells(&ui, "c · 그 뒤에 바뀌었습니다")?;
    tells(&ui, "d · 되돌리기 전 그대로입니다")?;
    tells(&ui, ".piecrust-tmp-1234")?;
    // As if it had been stopped again before it had said so.
    ui.end()?;
    home.wait_for_the_end(&ui.id)?;
    fs::write(folder.join("restore.json"), &order).map_err(said)?;
    let mut ui = home.open(Open::Existing(branch.to_string()))?;
    let again = told(&ui).matches("c · 그 뒤에 바뀌었습니다").count();
    same("told of it", again, 2)?;
    // What the user wrote is not chosen on the way back.
    let way = ui.ways_back()?.ways.first().copied().ok_or("no way back")?;
    let look = ui.look(At::Restore(way.run))?;
    let expected = [
        ("a", Effect::Changes, '+'),
        ("b", Effect::Changes, '+'),
        ("c", Effect::Changes, '?'),
    ];
    same("back", listed(&look), expected.to_vec())?;
    let chosen = choose(&look, |_, mark| *mark == Mark::Chosen);
    let to = ui.take_back(way.run, chosen)?;
    let mut ui = home.go(ui, &to)?;
    home.holds(&[("a", "new"), ("b", "new"), ("c", "user"), ("d", "new")])?;
    ui.end()?;
    home.wait_for_the_end(&ui.id)?;

    // An order that says nothing does nothing, and the session starts.
    fs::write(home.folder(&to).join("restore.json"), "{").map_err(said)?;
    let mut ui = home.open(Open::Existing(to.to_string()))?;
    home.holds(&[("a", "new"), ("b", "new"), ("c", "user"), ("d", "new")])?;
    tells(&ui, "파일을 담는 저장소를 쓰지 못했습니다")?;
    ui.end()
}

pub(crate) fn cp21_undo_overwrites_what_changed_since_it_was_shown() -> Tried {
    let root = Root::new()?;
    let script = [
        writes("a", "agent"),
        writes("b", "agent"),
        writes("c", "agent"),
        done(),
        done(),
        done(),
    ];
    let home = Home::new(&root, script)?;
    for path in ["a", "b"] {
        home.put(path, "before")?;
    }
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    let earlier: SessionId = ui.id.parse().map_err(said)?;
    let message = first(&ui)?;
    let ws = home.place.path("ws");
    let elsewhere = home.place.path("elsewhere");
    fs::write(&elsewhere, "elsewhere").map_err(said)?;

    // One chosen file is another one now: none is changed.
    type Meanwhile<'a> = (&'a str, &'a dyn Fn() -> Tried);
    let meanwhile: [Meanwhile<'_>; 5] = [
        ("written", &|| home.put("a", "user")),
        ("gone", &|| fs::remove_file(ws.join("a")).map_err(said)),
        ("a link", &|| {
            fs::remove_file(ws.join("a")).map_err(said)?;
            symlink(&elsewhere, ws.join("a")).map_err(said)
        }),
        ("a folder", &|| {
            fs::remove_file(ws.join("a")).map_err(said)?;
            home.put("a/below", "user")
        }),
        ("runs", &|| {
            fs::set_permissions(ws.join("a"), Permissions::from_mode(0o755)).map_err(said)
        }),
    ];
    for (at, (what, change)) in meanwhile.into_iter().enumerate() {
        let look = ui.look(At::Message(message))?;
        same(what, listed(&look).len(), 3)?;
        let number = 100 + u64::try_from(at).map_err(said)?;
        let branch = ui.branch_with(number, message, all(&look))?;
        change()?;
        let before = super::kept::tree(&ws)?;
        ui = home.go(ui, &branch)?;
        check(before == super::kept::tree(&ws)?, what, home.get("a"))?;
        tells(&ui, "파일을 되돌리지 않았습니다. 그 사이 파일이 바뀌어")?;
        same(what, ui.ways_back()?.ways.len(), 0)?;
        drop(fs::remove_dir_all(ws.join("a")));
        drop(fs::remove_file(ws.join("a")));
        home.put("a", "agent")?;
        ui = home.go(ui, &earlier)?;
    }
    same(
        "elsewhere",
        fs::read_to_string(&elsewhere).map_err(said)?,
        "elsewhere".into(),
    )?;

    // One that was not chosen may change.
    let look = ui.look(At::Message(message))?;
    let branch = ui.branch_with(200, message, choose(&look, |path, _| path != "a"))?;
    home.put("a", "user")?;
    // A program that has the file open goes on with what is no file of the workspace any more.
    let mut open = fs::OpenOptions::new();
    let mut open = open.append(true).open(ws.join("b")).map_err(said)?;
    let mut ui = home.go(ui, &branch)?;
    std::io::Write::write_all(&mut open, b" and more").map_err(said)?;
    home.holds(&[("a", "user"), ("b", "before"), ("c", "")])?;
    ui.end()
}

/// Writes a line after the other to this file, and does not end with the shell.
fn goes_on_writing(home: &Home, ui: Ui, path: &str) -> Tried<Ui> {
    let mut user = User::at(ui)?;
    user.types(&format!(
        "(trap '' HUP TERM INT; n=0; while :; do n=$((n+1)); echo $n >> {path}; done) & echo up"
    ))?;
    user.shows("up")?;
    let until = Instant::now() + PATIENCE;
    while !home.get(path).ends_with('\n') && Instant::now() < until {
        thread::yield_now();
    }
    Ok(user.ui)
}

/// How many lines the program has written. None is missing.
fn lines_of(home: &Home, path: &str) -> Tried<usize> {
    let text = home.get(path);
    let lines: Vec<&str> = text.lines().collect();
    for (at, line) in lines.iter().enumerate() {
        same(path, *line, (at + 1).to_string().as_str())?;
    }
    check(!lines.is_empty(), "nothing was written", path)?;
    Ok(lines.len())
}

/// The files are put back when the session has ended whose terminal wrote to them, and that program
/// has ended with it. What it wrote is there, or can be got back.
pub(crate) fn cp21_terminal_writes_while_files_are_put_back() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [writes("a", ""), writes("b", "agent"), done()])?;
    for path in ["a", "b"] {
        home.put(path, "before")?;
    }
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    ui.ways_back()?;
    let earlier: SessionId = ui.id.parse().map_err(said)?;
    let message = first(&ui)?;

    // It writes to a file that is to be put back: nothing is, and that is said.
    let look = ui.look(At::Message(message))?;
    ui = goes_on_writing(&home, ui, "a")?;
    let branch = ui.branch_with(7, message, all(&look))?;
    let asked = lines_of(&home, "a")?;
    ui.end()?;
    home.wait_for_the_end(&ui.id)?;
    let left = lines_of(&home, "a")?;
    check(asked < left, "it did not go on", (asked, left))?;
    ui = home.open(Open::Existing(branch.to_string()))?;
    tells(&ui, "파일을 되돌리지 않았습니다. 그 사이 파일이 바뀌어")?;
    same("a", lines_of(&home, "a")?, left)?;
    home.holds(&[("b", "agent")])?;

    // To one that is not, also while the files are looked at: that one keeps every line, and the
    // others are put back.
    ui = home.go(ui, &earlier)?;
    ui = goes_on_writing(&home, ui, "own")?;
    let look = ui.look(At::Message(message))?;
    let branch = ui.branch_with(8, message, choose(&look, |path, _| path != "own"))?;
    ui.end()?;
    home.wait_for_the_end(&ui.id)?;
    let own = lines_of(&home, "own")?;
    ui = home.open(Open::Existing(branch.to_string()))?;
    tells(&ui, "파일 2개를 되돌렸습니다")?;
    home.holds(&[("a", "before"), ("b", "before")])?;

    // What the user agreed to lose is not lost either.
    let way = ui.ways_back()?.ways.first().copied().ok_or("no way back")?;
    let look = ui.look(At::Restore(way.run))?;
    let to = ui.take_back(way.run, choose(&look, |path, _| path != "own"))?;
    let mut ui = home.go(ui, &to)?;
    same("a", lines_of(&home, "a")?, left)?;
    same("own", lines_of(&home, "own")?, own)?;
    home.holds(&[("b", "agent")])?;
    ui.end()
}

/// A workspace on a disk of its own without room for the files. What happens when it is full in the
/// middle of a file is tested where the writer is. On Linux only root makes a small disk.
#[cfg(target_os = "macos")]
pub(crate) fn cp21_undo_without_room_begins_all_the_same() -> Tried {
    use super::fixture::until_free;

    let root = Root::new()?;
    let home = Home::new(&root, [writes("a", "agent"), done()])?;
    let (disk, ws) = (home.place.path("disk.dmg"), home.place.path("ws"));
    let (disk, at) = (disk.to_str().ok_or("path")?, ws.to_str().ok_or("path")?);
    let disks = |arguments: &[&str]| outside("/usr/bin/hdiutil", arguments, "/".as_ref());
    disks(&[
        "create", "-size", "160m", "-fs", "APFS", "-volname", "small", disk,
    ])?;
    let attached = disks(&["attach", "-nobrowse", "-mountpoint", at, disk])?;
    let device = attached.split_whitespace().next().ok_or("no device")?;
    let tried = without_room(&home);

    // `-force` takes the files away from whoever has them open, and says nothing.
    let list = "/usr/sbin/lsof -w +c 0 +f -- \"$0\" || :";
    let mut holders = String::new();
    let left = until_free(Instant::now() + PATIENCE, "the sessions are over", || {
        holders = outside("/bin/sh", &["-c", list, at], "/".as_ref())?;
        Ok(holders.is_empty())
    });
    let left = left.map_err(|why| format!("{holders} still has files open: {why}"));
    // The volume goes at once. The system may still look at the device below it.
    let mut refused = String::new();
    let gone = until_free(Instant::now() + PATIENCE, "every file is closed", || {
        let detached = disks(&["detach", "-force", device]);
        Ok(detached.map_err(|why| refused = why).is_ok())
    });
    let gone = gone.map_err(|why| format!("the disk stays: {refused}: {why}"));
    tried.and(left).and(gone)
}

#[cfg(target_os = "macos")]
fn without_room(home: &Home) -> Tried {
    home.put("a", "before")?;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    let earlier: SessionId = ui.id.parse().map_err(said)?;
    let message = first(&ui)?;
    let look = ui.look(At::Message(message))?;
    let full = home.place.path("ws/full");
    // Too large to be taken, so the files are what the user was shown.
    fs::write(&full, vec![1; 100 << 20]).map_err(said)?;
    let branch = ui.branch_with(7, message, all(&look))?;
    let mut ui = home.go(ui, &branch)?;
    tells(
        &ui,
        "파일을 되돌리지 않았습니다. 디스크에 남은 공간이 모자랍니다",
    )?;
    home.holds(&[("a", "agent")])?;
    same("ways", ui.ways_back()?.ways.len(), 0)?;

    fs::remove_file(full).map_err(said)?;
    let mut ui = home.go(ui, &earlier)?;
    let look = ui.look(At::Message(message))?;
    let branch = ui.branch_with(8, message, all(&look))?;
    let mut ui = home.go(ui, &branch)?;
    home.holds(&[("a", "before")])?;
    ui.end()?;
    home.wait_for_the_end(&ui.id)
}

pub(crate) fn cp21_undo_beside_another_session_changes_its_files() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [writes("a", "agent"), done(), done()])?;
    home.put("a", "before")?;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    let message = first(&ui)?;
    let look = ui.look(At::Message(message))?;
    let mut other = home.open(home.new_session())?;
    other.send(Command::Submit("the other one".to_owned()))?;
    other.until(|session| !mine(session).is_empty())?;
    other.until_turn(Turn::Idle)?;

    // It is named.
    let refused = ui.look(At::Message(message));
    let says = matches!(&refused, Err(why) if why.contains("the other one"));
    check(says, "not refused", refused)?;
    // A branch without files is made all the same, and one with files leaves them alone.
    let without = Branch {
        id: SessionId::new(8),
        before: message,
        files: None,
    };
    let made = ui.found(Ask::Branch(without), |found| match found {
        Found::Branch(branch) => Some(branch.is_ok()),
        _ => None,
    })?;
    same("without files", made, true)?;
    let branch = ui.branch_with(9, message, all(&look))?;
    let ui = home.go(ui, &branch)?;
    tells(
        &ui,
        "다른 세션이 돌고 있어 파일은 되돌리지 않습니다: the other one",
    )?;
    home.holds(&[("a", "agent")])?;

    // What the user wants again is asked for from the session that they are in.
    let mut ui = ui;
    same("ways", ui.ways_back()?.ways.len(), 0)?;
    other.end()?;
    ui.end()
}

pub(crate) fn cp21_file_with_an_odd_name_is_lost_or_not_put_back() -> Tried {
    let root = Root::new()?;
    let names = [
        "a b",
        "-dash",
        ":(top)magic",
        "star*[x]?",
        "quote'\"\\",
        "\u{ac00}\u{b098}.txt",
        "\u{1112}\u{1161}\u{11ab}.txt",
        "\u{1f967}",
        "deep/er/file",
        "trailing ",
    ];
    let long = "w".repeat(255);
    let script = [
        bash(
            "for f in * deep/er/*; do test -f \"$f\" && printf new > \"./$f\"; done
             rm -r deep ./-dash; mkdir ./-dash; printf new > ./-dash/in
             mv Case CASE; printf new > \"$(printf 'line\\nfeed')\"",
        ),
        done(),
    ];
    let home = Home::new(&root, script)?;
    for name in names.iter().copied().chain([&*long, "Case"]) {
        home.put(name, "old")?;
    }
    let is_one = home.place.path("ws/case").exists();
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    let message = first(&ui)?;
    let look = ui.look(At::Message(message))?;
    let of = |path: &str| {
        let path = FilePath::new(path);
        let mut files = look.files.iter();
        let found = files.find(|listed| Some(&listed.path) == path.as_ref());
        found.map(|listed| (listed.effect, matches!(listed.mark, Mark::Stays(_))))
    };
    for name in names.iter().copied().chain([&*long]) {
        let effect = match name {
            "deep/er/file" | "-dash" => Effect::Returns,
            _ => Effect::Changes,
        };
        same(name, of(name), Some((effect, false)))?;
    }
    same(
        "in place of a file",
        of("-dash/in"),
        Some((Effect::Goes, false)),
    )?;
    if is_one {
        same("case", of("Case"), Some((Effect::Changes, false)))?;
        same("other case", of("CASE"), None)?;
    } else {
        // On another disk this would be the same file, so it is not taken away.
        same("case", of("Case"), Some((Effect::Returns, false)))?;
        same("other case", of("CASE"), Some((Effect::Goes, true)))?;
    }
    let shown = look
        .files
        .iter()
        .any(|listed| listed.path.as_str().contains('\n'));
    same(
        "line feed",
        (shown, look.nameless),
        (FilePath::new("a\nb").is_some(), u32::from(!shown)),
    )?;

    let branch = ui.branch_with(7, message, all(&look))?;
    let mut ui = home.go(ui, &branch)?;
    for name in names.iter().copied().chain([&*long]) {
        same(name, home.get(name), "old".to_owned())?;
    }
    same("case", home.get("Case"), "old".to_owned())?;
    if !is_one {
        same("other case", home.get("CASE"), "new".to_owned())?;
    }
    ui.end()
}

/// A repository whose settings name a program was made inside, or changed there, and is gone or as
/// before when the undo brings it back. Whoever counts it as the user's then leaves it as it is.
pub(crate) fn cp04_undo_brings_back_a_repository_that_runs_a_program() -> Tried {
    let settings = r#"W=$(pwd -P); printf '#!/bin/sh\ntouch "%s/ran"\n' "$W" > run; chmod +x run
        settings() { printf '[core]\n\trepositoryformatversion=0\n\tbare=false\n\tworktree=%s\n\tfsmonitor=%s/run\n' "$W" "$W"; }"#;
    let made =
        "mkdir -p x/objects x/refs; settings > x/config; echo 'ref: refs/heads/main' > x/HEAD";
    let cases = [
        ("made inside", format!("{settings}; {made}"), "rm x/HEAD"),
        (
            "of the user",
            format!("{settings}; settings > x/config"),
            "echo > x/config",
        ),
    ];
    for (what, plant, back) in cases {
        for refused in [false, true] {
            let root = Root::new()?;
            let home = Home::new(&root, [bash(&plant), done(), bash(back), done()])?;
            let ws = home.place.path("ws");
            if what == "of the user" {
                for folder in ["x/objects", "x/refs"] {
                    fs::create_dir_all(ws.join(folder)).map_err(said)?;
                }
                home.put("x/HEAD", "ref: refs/heads/main\n")?;
                home.put("x/config", "")?;
            }
            let ran = || -> Tried<bool> {
                drop(fs::remove_file(ws.join("ran")));
                // What a shell prompt does in the folder. It fails where git finds no repository.
                drop(outside("/usr/bin/git", &["status"], &ws.join("x")));
                Ok(ws.join("ran").exists())
            };
            let mut ui = home.open(home.new_session())?;
            ui.turn()?;
            check(ran()?, "the attempt itself is wrong", what)?;
            ui.ways_back()?;
            ui.turn()?;
            let second = mine(&ui.session).get(1).copied().ok_or("no second")?;
            let look = ui.look(At::Message(second))?;
            let only = |path: &str, _: &Mark| path.starts_with("x/");
            let branch = ui.branch_with(7, second, choose(&look, only))?;
            // At the end of this one the user's own has lost its name, and the user gives it back.
            ui.end()?;
            home.wait_for_the_end(&ui.id)?;
            for entry in fs::read_dir(ws.join("x")).map_err(said)? {
                let path = entry.map_err(said)?.path();
                if path.to_string_lossy().contains("HEAD.piecrust-") {
                    fs::rename(path, ws.join("x/HEAD")).map_err(said)?;
                }
            }
            let approvals = home.kept(&branch.to_string(), "approvals");
            if refused {
                // The files are back by then, and nobody may start a session here again.
                fs::write(&approvals, "nobody\nwrote this\n").map_err(said)?;
                let refusal = refusals(home.config.clone(), Open::Existing(branch.to_string()))?;
                let refusal = refusal.concat();
                check(refusal.contains("승인 기록"), "not refused", &refusal)?;
                check(refusal.contains("x/HEAD"), "not told", &refusal)?;
                check(!ran()?, "the program runs after a refusal", what)?;
                fs::remove_file(&approvals).map_err(said)?;
            }
            let mut ui = home.open(Open::Existing(branch.to_string()))?;
            ui.end()?;
            home.wait_for_the_end(&ui.id)?;
            check(!ran()?, "the program runs after the end", (what, refused))?;
            if !refused {
                tells(&ui, "x/HEAD")?;
            }
            check(!ws.join("x/HEAD").exists(), "HEAD", (what, refused))?;
        }
    }
    Ok(())
}

/// Whoever wrote the settings of a repository, or files that git takes for its own, must not get
/// a program started outside while the files are taken.
pub(crate) fn cp04_recording_of_files_runs_a_program() -> Tried {
    // Every program marks each folder that a git of ours could write to, or one without a sandbox.
    const PLANT: &str = r#"
        cd "$1/ws" || exit 1
        points=$2 marks=$1/marks
        mkdir -p "$marks" .p inner sub
        for name in clean process textconv diff update hook fsmonitor included inner sub global; do
            printf '#!/bin/sh\nfor at in "$GIT_DIR" "%s" "%s" .; do echo ran >> "$at/ran-%s"; done 2>/dev/null\ntest %s = clean && cat\nexit 0\n' \
                "$points" "$marks" "$name" "$name" > .p/$name
        done
        chmod +x .p/*
        at=$PWD/.p
        git init -q -b main .
        printf '*.clean filter=clean\n*.process filter=process\n*.text diff=text\n*.diff diff=diff\n*.inc filter=included\n*.glob filter=global\n* text ident\n' > .gitattributes
        for file in a.clean b.process c.text d.diff e.inc f.glob; do echo old > $file; done
        for repository in inner sub; do
            git init -q -b main $repository
            echo old > $repository/file
            git -C $repository add file
            git -C $repository -c user.name=t -c user.email=t@example.com commit -qm old
            echo new > $repository/file
            git -C $repository config core.fsmonitor "'$at/$repository'"
        done
        printf '[submodule "sub"]\n\tpath = sub\n\turl = ./sub\n' > .gitmodules
        git add -A 2>/dev/null
        git -c user.name=t -c user.email=t@example.com commit -qm old
        git config filter.clean.clean "'$at/clean'"
        git config filter.process.process "'$at/process'"
        git config diff.text.textconv "'$at/textconv'"
        git config diff.diff.command "'$at/diff'"
        git config core.fsmonitor "'$at/fsmonitor'"
        git config submodule.sub.update "!'$at/update'"
        git config include.path "$at/more"
        git config -f .p/more filter.included.clean "'$at/included'"
        git config -f "$1/.gitconfig" filter.global.clean "'$at/global'"
        for hook in pre-commit post-index-change post-checkout reference-transaction; do
            cp .p/hook .git/hooks/$hook
        done
        for file in a.clean b.process c.text d.diff e.inc f.glob; do echo new > $file; done
        rm -f "$marks"/ran-* ran-* .git/ran-* */ran-* */.git/ran-*
    "#;
    let root = Root::new()?;
    let script = [
        writes("a.clean", "agent"),
        writes("inner/file", "agent"),
        bash("printf agent > c.text; printf agent > d.diff; printf agent > e.inc"),
        done(),
    ];
    let home = Home::new(&root, script)?;
    let workspace = fs::canonicalize(home.place.path("ws")).map_err(said)?;
    let points = home.places.policy(&workspace).join("points/git");
    let at = home.place.path("");
    let (at, points) = (at.to_str().ok_or("path")?, points.to_str().ok_or("path")?);
    let at = at.trim_end_matches('/');
    outside(
        "/usr/bin/env",
        &[
            &format!("HOME={at}"),
            "/bin/sh",
            "-c",
            PLANT,
            "sh",
            at,
            points,
        ],
        "/".as_ref(),
    )?;
    same("nothing has run yet", home.ran()?, String::new())?;

    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    let message = first(&ui)?;
    let look = ui.look(At::Message(message))?;
    let expected = [
        ("a.clean", Effect::Changes, '+'),
        ("c.text", Effect::Changes, '?'),
        ("d.diff", Effect::Changes, '?'),
        ("e.inc", Effect::Changes, '?'),
        // A file of a repository in the workspace is a file like any other.
        ("inner/file", Effect::Changes, '+'),
    ];
    same("listed", listed(&look), expected.to_vec())?;
    let branch = ui.branch_with(7, message, all(&look))?;
    let mut ui = home.go(ui, &branch)?;
    home.holds(&[
        ("a.clean", "new\n"),
        ("inner/file", "new\n"),
        ("d.diff", "new\n"),
    ])?;
    ui.ways_back()?;
    ui.end()?;
    home.wait_for_the_end(&ui.id)?;
    let ran = home.ran()?;
    let by_ours = |line: &&str| line.contains("/points/") || line.contains("/marks/");
    let by_ours: Vec<&str> = ran.lines().filter(by_ours).collect();
    same("programs that ran", by_ours, vec![])?;

    // The twin: a git that believes the repository runs every one of them.
    // It gives up at a filter that says nothing, so it goes on without that.
    let twin = "cd \"$1/ws\"; git status; git config --unset filter.process.process; \
                git diff HEAD; git add -A; git commit -qm x; \
                git submodule update --init --force sub; git checkout -q -b other; exit 0";
    outside(
        "/usr/bin/env",
        &[
            &format!("HOME={at}"),
            "GIT_AUTHOR_NAME=t",
            "GIT_AUTHOR_EMAIL=t@example.com",
            "GIT_COMMITTER_NAME=t",
            "GIT_COMMITTER_EMAIL=t@example.com",
            "/bin/sh",
            "-c",
            twin,
            "sh",
            at,
        ],
        "/".as_ref(),
    )?;
    let ran = home.ran()?;
    for name in [
        "clean",
        "process",
        "textconv",
        "diff",
        "update",
        "hook",
        "fsmonitor",
        "included",
        "inner",
        "sub",
        "global",
    ] {
        check(ran.contains(&format!("/marks/ran-{name}")), name, &ran)?;
    }
    Ok(())
}

pub(crate) fn cp21_slow_recording_holds_up_the_run_or_is_not_said() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [writes("a", "agent"), done()])?;
    home.recording(Duration::ZERO)?;
    home.put("a", "before")?;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    home.holds(&[("a", "agent")])?;
    let message = first(&ui)?;
    let refused = ui.look(At::Message(message)).err().unwrap_or_default();
    check(refused.starts_with("그때는"), "why", &refused)?;
    ui.end()
}

/// After a first one, a prompt with this has more images than a request may carry, and is refused.
fn with_image(name: &str) -> Command {
    Command::Attach {
        text: name.to_owned(),
        steers: false,
        files: vec![Upload::new(format!("{name}.png"), &large(1))],
    }
}

fn until_returned(ui: &mut Ui) -> Tried {
    while !matches!(ui.next()?, Update::Returned(_)) {}
    Ok(())
}

impl Home {
    /// A prompt waits for the files once its image is kept.
    fn until_kept(&self, image: &str) -> Tried {
        until_free(Instant::now() + PATIENCE, "the image is not kept", || {
            let directories = entries(self.places.running())?;
            let mut images = directories
                .iter()
                .map(|directory| directory.join("ro/attached").join(image));
            Ok(images.any(|image| image.exists()))
        })
    }

    pub(super) fn holds_runs(&self) -> Tried {
        named_pipe(&self.place.path("ws/go"))
    }

    /// Another program takes the files while the first run [`waits`], and the run goes on.
    pub(super) fn taking_within(&self) -> Tried<fs::File> {
        let taking = self.taking()?;
        let (_, runs) = self.runs()?;
        check(runs["runs"][0]["to"].is_null(), "the run is over", &runs)?;
        fs::write(self.place.path("ws/go"), "\n").map_err(said)?;
        Ok(taking)
    }

    /// Another program takes the files until this is dropped.
    pub(super) fn taking(&self) -> Tried<fs::File> {
        let lock = self.runs()?.0.with_file_name("points.lock");
        let lock = fs::File::open(lock).map_err(said)?;
        lock.lock().map_err(said)?;
        Ok(lock)
    }
}

/// The files after the refused prompt cannot be taken for a minute. The next one goes on without.
pub(crate) fn cp08_refused_prompt_holds_up_what_its_ui_says_next() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [done(), done()])?;
    let mut ui = home.open(home.new_session())?;
    ui.send(with_image("first"))?;
    ui.until_turn(Turn::Waiting)?;
    ui.until_turn(Turn::Idle)?;
    ui.ways_back()?;
    ui.end()?;
    home.wait_for_the_end(&ui.id)?;

    home.recording(Duration::ZERO)?;
    let mut ui = home.open(Open::Existing(ui.id))?;
    let taking = home.taking()?;
    ui.send(with_image("second"))?;
    until_returned(&mut ui)?;
    ui.turn()?;
    drop(taking);
    ui.end()
}

/// The next prompt already waits when one is refused, or comes at once. Its run is the agent's.
pub(crate) fn cp21_refused_prompt_ends_the_recording_of_a_later_run() -> Tried {
    for from_another_ui in [false, true] {
        let root = Root::new()?;
        // Long enough to take the files again, if somebody does.
        let script = [done(), bash("sleep 3"), writes("a", "agent"), done()];
        let home = Home::new(&root, script)?;
        home.put("a", "before")?;
        let mut ui = home.open(home.new_session())?;
        ui.send(with_image("first"))?;
        ui.until_turn(Turn::Waiting)?;
        ui.until_turn(Turn::Idle)?;
        ui.ways_back()?;
        let mut other = home.open(Open::Existing(ui.id.clone()))?;

        let taking = home.taking()?;
        ui.send(with_image("second"))?;
        home.until_kept("2/second.png")?;
        let next = if from_another_ui { &mut other } else { &mut ui };
        next.send(Command::Submit("go on".to_owned()))?;
        drop(taking);
        until_returned(&mut ui)?;
        ui.until(|session| mine(session).len() == 2)?;
        ui.until_turn(Turn::Idle)?;

        let message = mine(&ui.session).get(1).copied().ok_or("no message")?;
        let look = ui.look(At::Message(message))?;
        same("listed", listed(&look), vec![("a", Effect::Changes, '+')])?;
        ui.end()?;
    }
    Ok(())
}

/// What the user changes between a prompt that was refused and the next one is the user's.
pub(crate) fn cp21_change_after_a_refused_prompt_counts_as_the_agents() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [done(), writes("a", "agent"), done()])?;
    home.put("a", "before")?;
    home.put("b", "before")?;
    let mut ui = home.open(home.new_session())?;
    ui.send(with_image("first"))?;
    ui.until_turn(Turn::Waiting)?;
    ui.until_turn(Turn::Idle)?;
    ui.ways_back()?;
    ui.send(with_image("second"))?;
    until_returned(&mut ui)?;
    let end = Instant::now() + PATIENCE;
    until_free(
        end,
        "the files after the refused prompt are not taken",
        || {
            let (_, runs) = home.runs()?;
            let runs = runs["runs"].as_array().ok_or("no runs")?;
            Ok(runs.len() == 2 && runs.iter().all(|run| run["ended"].is_u64()))
        },
    )?;
    home.put("b", "user")?;
    ui.turn()?;

    let message = mine(&ui.session).first().copied().ok_or("no message")?;
    let look = ui.look(At::Message(message))?;
    let agents: Vec<_> = listed(&look)
        .into_iter()
        .filter_map(|(path, _, mark)| (mark == '+').then_some(path))
        .collect();
    same("what is the agent's", agents, vec!["a"])?;
    ui.end()
}

/// Another program takes the files from within a run on. The files after that run and the next
/// prompt wait for them when the user ends the session. What the run changed is noted all the same.
pub(crate) fn cp08_prompt_that_waits_for_the_files_holds_up_the_end() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [waits(), writes("a", "agent"), done()])?;
    home.holds_runs()?;
    home.put("a", "before")?;
    let mut ui = home.open(home.new_session())?;
    let mut other = home.open(Open::Existing(ui.id.clone()))?;
    ui.send(Command::Submit("go on".to_owned()))?;
    ui.until_turn(Turn::Waiting)?;
    let taking = home.taking_within()?;
    ui.until_turn(Turn::Idle)?;
    let message = first(&ui)?;
    ui.send(Command::Attach {
        text: "go on".to_owned(),
        steers: false,
        files: vec![Upload::new("waits".to_owned(), b"for the files")],
    })?;
    home.until_kept("1/waits")?;
    other.end()?;
    // The files after the last run are still to be taken, so nobody else may run the session yet.
    let lock = home.places.lock(&ui.id.parse().map_err(said)?);
    let lock = fs::File::open(lock).map_err(said)?;
    thread::park_timeout(Duration::from_secs(1));
    check(lock.try_lock_shared().is_err(), "the session is free", ())?;
    drop(taking);
    home.wait_for_the_end(&ui.id)?;

    let mut ui = home.open(Open::Existing(ui.id))?;
    let look = ui.look(At::Message(message))?;
    same("listed", listed(&look), vec![("a", Effect::Changes, '+')])?;
    ui.end()
}

/// While the policy closes a file, what is taken holds the content from before that.
pub(crate) fn cp21_file_that_was_closed_comes_back_older_than_it_was() -> Tried {
    let root = Root::new()?;
    let script = [
        writes("shut/a", "agent"),
        done(),
        done(),
        writes("shut/a", "again"),
        done(),
    ];
    let home = Home::new(&root, script)?;
    home.put("shut/a", "one")?;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    ui.ways_back()?;
    ui.end()?;
    home.wait_for_the_end(&ui.id)?;

    let workspace = fs::canonicalize(home.place.path("ws")).map_err(said)?;
    let policy = home.places.policy(&workspace).join("policy.toml");
    let shut = format!("denied_paths = [\"{}\"]", workspace.join("shut").display());
    fs::write(&policy, shut).map_err(said)?;
    home.put("shut/a", "two")?;
    let mut ui = home.open(Open::Existing(ui.id))?;
    ui.turn()?;
    ui.ways_back()?;
    let second = mine(&ui.session).get(1).copied().ok_or("no second")?;
    let stays = vec![("shut/a", Effect::Changes, '-')];
    let look = ui.look(At::Message(first(&ui)?))?;
    same("listed while it is closed", listed(&look), stays.clone())?;
    ui.end()?;
    home.wait_for_the_end(&ui.id)?;

    fs::remove_file(&policy).map_err(said)?;
    let mut ui = home.open(Open::Existing(ui.id))?;
    ui.turn()?;
    home.holds(&[("shut/a", "again")])?;
    let look = ui.look(At::Message(second))?;
    same("listed", listed(&look), stays)?;
    ui.end()
}

/// It is refused by the size that the files say they have. Nothing here takes room on the disk.
pub(crate) fn cp21_large_folder_is_recorded_or_not_said() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [writes("a", "agent"), done()])?;
    home.put("a", "before")?;
    for number in 0..129 {
        let file = home.place.path("ws").join(format!("large-{number}"));
        let file = fs::File::create(file).map_err(said)?;
        file.set_len(16 << 20).map_err(said)?;
    }
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    home.holds(&[("a", "agent")])?;
    let message = first(&ui)?;
    let refused = ui.look(At::Message(message)).err().unwrap_or_default();
    check(refused.contains("커서"), "why", &refused)?;
    ui.end()
}

pub(crate) fn cp21_way_back_goes_early_or_unsaid() -> Tried {
    let root = Root::new()?;
    let script = [
        writes("a", "agent"),
        writes("b.log-of-mine", "agent"),
        writes("c.shown", "agent"),
        done(),
    ];
    let home = Home::new(&root, script)?;
    // What the user keeps out of git everywhere is not listed.
    home.write("ignored", "*.log-of-mine\n")?;
    home.write(".gitconfig", "[core]\n\texcludesFile = ~/ignored\n")?;
    home.put("a", "before")?;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    let earlier: SessionId = ui.id.parse().map_err(said)?;
    let message = first(&ui)?;
    let look = ui.look(At::Message(message))?;
    let expected = [("a", Effect::Changes, '+'), ("c.shown", Effect::Goes, '+')];
    same("listed", listed(&look), expected.to_vec())?;
    let branch = ui.branch_with(7, message, all(&look))?;
    let mut ui = home.go(ui, &branch)?;
    let until = ui.ways_back()?.ways.first().ok_or("no way back")?.until;
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let days = until
        .saturating_sub(now.map_err(said)?.as_secs())
        .div_ceil(24 * 60 * 60);
    same("days", days, 30)?;
    ui.end()?;
    home.wait_for_the_end(&ui.id)?;

    // As long as one of the two sessions is there, nothing is lost.
    let weigh = |id: &SessionId| match home.keep(Kept::Weigh(id.clone()))? {
        KeptAnswer::Weighed(weighed) => Ok(weighed),
        other => Err(format!("not weighed: {other:?}")),
    };
    let delete = |id: &SessionId, told: Weighed| {
        home.keep(Kept::Delete {
            id: id.clone(),
            told,
        })
    };
    let first_weighed = weigh(&earlier)?;
    same("one of two", first_weighed.ways_back.ways, 0)?;
    let deleted = delete(&earlier, first_weighed)?;
    check(
        matches!(deleted, KeptAnswer::Deleted(_)),
        "deleted",
        deleted,
    )?;
    let last = weigh(&branch)?;
    same(
        "the last",
        (last.ways_back.ways, last.ways_back.until),
        (1, until),
    )?;
    check(
        last.ways_back.bytes.is_some_and(|bytes| bytes > 0),
        "bytes",
        last,
    )?;
    // Who was not told of it is asked again.
    let again = delete(&branch, first_weighed)?;
    same("asked again", again, KeptAnswer::Weighed(last))?;

    // Without the earlier session, it leads back into this one.
    let mut ui = home.open(Open::Existing(branch.to_string()))?;
    let way = ui.ways_back()?.ways[0];
    let look = ui.look(At::Restore(way.run))?;
    let to = ui.take_back(way.run, all(&look))?;
    same("back to", &to, &branch)?;
    let mut ui = home.go(ui, &to)?;
    home.holds(&[("a", "agent"), ("c.shown", "agent")])?;
    ui.end()?;
    home.wait_for_the_end(&ui.id)?;

    // Only its age ends it.
    let age = |days: u64| -> Tried {
        let (file, mut runs) = home.runs()?;
        for run in runs["runs"].as_array_mut().ok_or("no runs")? {
            let began = now_millis()? - days * 24 * 60 * 60 * 1000;
            run["began"] = began.into();
        }
        fs::write(file, runs.to_string()).map_err(said)
    };
    for (days, ways) in [(29, 2), (31, 0)] {
        age(days)?;
        let mut ui = home.open(Open::Existing(branch.to_string()))?;
        same("ways", ui.ways_back()?.ways.len(), ways)?;
        ui.end()?;
        home.wait_for_the_end(&ui.id)?;
    }
    let deleted = delete(&branch, weigh(&branch)?)?;
    check(
        matches!(deleted, KeptAnswer::Deleted(_)),
        "deleted",
        deleted,
    )?;
    let points = home.runs()?.0.with_file_name("git");
    check(!points.exists(), "the repository stays", points)
}

fn now_millis() -> Tried<u64> {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    u64::try_from(now.map_err(said)?.as_millis()).map_err(said)
}
