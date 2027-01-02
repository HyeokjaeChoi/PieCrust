//! A session in a folder of its own: a worktree of the user's repository that PieCrust makes and
//! removes. Making it runs nothing of the repository, the session reaches neither the user's folder
//! nor another branch, and nothing that somebody has done goes away unsaid.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Instant;

use piecrust_client::{Kept, KeptAnswer, Open, Update};
use piecrust_core::{Item, Text};
use piecrust_protocol::instructions::Trust;
use piecrust_protocol::{Ask, Found, LostFolder, SessionId, Weighed};
use piecrust_testkit::Reply;

use super::branch::mine;
use super::cp08::announced;
use super::fixture::{
    PATIENCE, Root, Tried, bash, check, done, entries, outside, processes, said, same, until_free,
};
use super::served::signal;
use super::ui::{Home, Ui, told, words};

pub(super) const GIT: &str = "git -c user.name=t -c user.email=t@example.com";

impl Home {
    /// Runs a script of the user in the workspace. `$ROOT` is the home.
    pub(super) fn host(&self, script: &str) -> Tried<String> {
        self.host_in(&self.place.path("ws"), script)
    }

    pub(super) fn host_in(&self, folder: &Path, script: &str) -> Tried<String> {
        let script = format!("ROOT='{}'\nset -e\n{script}", self.place.root.display());
        let said = outside("/bin/sh", &["-c", &script], folder)?;
        Ok(said.trim().to_owned())
    }

    fn apart(&self) -> Open {
        Open::Apart(self.place.path("ws"))
    }

    /// The folders that sessions have to themselves.
    pub(super) fn folders(&self) -> Tried<Vec<PathBuf>> {
        match self.places.folders().exists() {
            true => entries(self.places.folders()),
            false => Ok(Vec::new()),
        }
    }

    /// With this policy for the workspace. `$WS` is its path.
    fn policy_of_the_workspace(&self, text: &str) -> Tried {
        let ws = fs::canonicalize(self.place.path("ws")).map_err(said)?;
        let folder = self.places.policy(&ws);
        let folder = folder.strip_prefix(&self.place.root).map_err(said)?;
        self.place.private(folder.to_str().ok_or("not UTF-8")?)?;
        let text = text.replace("$WS", ws.to_str().ok_or("not UTF-8")?);
        fs::write(self.place.path("").join(folder).join("policy.toml"), text).map_err(said)
    }

    /// Whether the start has got to its end: then the folder stays until the session goes.
    fn is_made(&self, id: &SessionId) -> bool {
        let about = fs::read_to_string(self.folder(id).join("about.json"));
        about.is_ok_and(|about| about.contains("\"made\":true"))
    }

    pub(super) fn end(&self, ui: &mut Ui) -> Tried<SessionId> {
        ui.end()?;
        self.wait_for_the_end(&ui.id)?;
        ui.id.parse().map_err(said)
    }

    fn weigh(&self, id: &SessionId) -> Tried<Weighed> {
        match self.keep(Kept::Weigh(id.clone()))? {
            KeptAnswer::Weighed(weighed) => Ok(weighed),
            other => Err(said(other)),
        }
    }

    fn delete(&self, id: &SessionId, told: Weighed) -> Tried<KeptAnswer> {
        let id = id.clone();
        self.keep(Kept::Delete { id, told })
    }
}

/// The folder and the branch of this session.
pub(super) fn of(home: &Home, id: &str) -> Tried<(PathBuf, String)> {
    let short = id.get(..8).ok_or("a short id")?;
    let name = format!("ws-{short}");
    let folder = home.folders()?;
    let folder = folder.into_iter().find(|path| path.ends_with(&name));
    Ok((folder.ok_or("no folder")?, format!("piecrust/{short}")))
}

fn output(ui: &Ui) -> Tried<String> {
    super::fixture::outputs(&ui.session)
        .pop()
        .ok_or_else(|| "no command ran".to_owned())
}

/// What the user is told of a folder with so many changed files and nothing else.
fn files(count: u32) -> Option<LostFolder> {
    Some(LostFolder {
        changes: Some(count),
        ..LostFolder::default()
    })
}

/// A commit is on the branch of the user's repository a little after the turn.
pub(super) fn comes_out(ui: &mut Ui, branch: &str) -> Tried {
    let moved = format!("브랜치 \"{branch}\"를 세션의 커밋");
    ui.until(|session| announced(session).concat().contains(&moved))
}

/// A repository with one commit in the workspace.
pub(super) fn repository(script: impl IntoIterator<Item = Reply>) -> Tried<(Root, Home)> {
    let root = Root::new()?;
    let home = Home::new(&root, script)?;
    home.host(&format!(
        "git init -q -b main .
         mkdir keys; echo secret > keys/id; echo secret > .env; echo 1 > plain; ln -s plain link
         echo '#!/bin/sh' > run; chmod +x run; echo build > .gitignore
         git add -A; {GIT} commit -qm zero"
    ))?;
    Ok((root, home))
}

pub(crate) fn cp04_folder_of_its_own_runs_what_the_repository_names() -> Tried {
    let script = [bash("echo 2 > plain; cat plain; ls -F link run"), done()];
    let (_root, home) = repository(script)?;
    home.host(
        r#"mark() { printf '#!/bin/sh\necho %s >> "%s/marks"\n%s\n' "$1" "$ROOT" "$2"; }
        for hook in post-checkout post-index-change reference-transaction pre-commit; do
            mark $hook > .git/hooks/$hook
        done
        mark fsmonitor 'printf /' > "$ROOT/monitor"; mark filter cat > "$ROOT/filter"
        chmod +x .git/hooks/* "$ROOT/monitor" "$ROOT/filter"
        git config core.fsmonitor "$ROOT/monitor"
        git config filter.f.smudge "$ROOT/filter"; git config filter.f.clean "$ROOT/filter"
        git config filter.f.process "$ROOT/filter"
        echo '* filter=f' > .git/info/attributes"#,
    )?;
    // This is what they do to a folder that git makes by itself.
    let ran = home.host(
        r#"git worktree add -q -b other "$ROOT/other" >/dev/null 2>&1 || true
        git worktree remove --force "$ROOT/other" || true; git branch -qD other || true
        sort -u "$ROOT/marks"; rm "$ROOT/marks""#,
    )?;
    check(ran.contains("filter"), "the filter does not work", &ran)?;
    check(ran.contains("post-checkout"), "the hook", &ran)?;

    let mut ui = home.open(home.apart())?;
    ui.turn()?;
    let seen = output(&ui)?;
    check(
        seen.contains("link@") && seen.contains("run*"),
        "files",
        &seen,
    )?;
    let id = home.end(&mut ui)?;
    let weighed = home.weigh(&id)?;
    same("lost", weighed.folder, files(1))?;
    let gone = home.delete(&id, weighed)?;
    same("gone", gone, KeptAnswer::Deleted(vec![]))?;
    same("folders", home.folders()?, vec![])?;
    // One that was never used is git's to remove, which looks at every file.
    unused(&home, "")?;
    let mut ui = home.open(home.new_session())?;
    nothing_left(&home)?;
    ui.end()?;
    let marks = home.place.path("marks");
    check(!marks.exists(), "ran", fs::read_to_string(&marks))
}

pub(crate) fn cp04_session_in_a_folder_of_its_own_changes_the_users_or_another_branch() -> Tried {
    let commit = bash(&format!(
        "until [ -e build ]; do sleep 0.02; done
         echo mine >> plain; {GIT} commit -qam mine; pwd"
    ));
    let (_root, home) = repository([commit.clone(), commit, done(), done()])?;
    // What the user has not committed stays out of it, and where it is.
    home.host("git branch spare; echo users >> plain; echo new > untracked; echo staged > two; git add two")?;
    let state = "git rev-parse HEAD; git status --porcelain; cat plain; git symbolic-ref HEAD";
    let before = home.host(state)?;

    let mut one = home.open(home.apart())?;
    let mut other = home.open(home.apart())?;
    let works = |item: &Item| matches!(item, Item::Tool(_));
    for ui in [&mut one, &mut other] {
        ui.submit("go on")?;
        ui.until(|session| session.transcript().iter().any(|(_, item)| works(item)))?;
    }
    // Both at once.
    for ui in [&one, &other] {
        fs::write(of(&home, &ui.id)?.0.join("build"), "").map_err(said)?;
    }
    for ui in [&mut one, &mut other] {
        let (folder, branch) = of(&home, &ui.id)?;
        comes_out(ui, &branch)?;
        let folder = fs::canonicalize(folder).map_err(said)?;
        same("where", output(ui)?, folder.display().to_string())?;
        let log = home.host(&format!("git log --format=%s {branch}"))?;
        same("the branch", &*log, "mine\nzero")?;
        same(
            "clean",
            &*home.host_in(&folder, "git status --porcelain")?,
            "",
        )?;
    }
    same("the user's folder", home.host(state)?, before.clone())?;

    let (_, theirs) = of(&home, &other.id)?;
    let ws = fs::canonicalize(home.place.path("ws")).map_err(said)?;
    let ws = ws.display();
    let refs = "git for-each-ref --format='%(refname) %(objectname)' refs/heads";
    let branches = home.host(refs)?;
    home.place.model.answer_with([
        bash(&format!(
            "git update-ref refs/heads/{theirs} HEAD; git update-ref refs/heads/main HEAD
             git update-ref refs/heads/spare HEAD; git -C '{ws}' update-ref refs/heads/main HEAD
             echo x >> '{ws}/plain'; echo x > '{ws}/.git/refs/heads/planted'
             cat '{ws}/untracked'; echo tried"
        )),
        done(),
    ]);
    one.turn()?;
    let seen = output(&one)?;
    check(
        seen.ends_with("tried") && !seen.contains("new"),
        "tried",
        &seen,
    )?;
    home.end(&mut one)?;
    home.end(&mut other)?;
    same("the branches", home.host(refs)?, branches)?;
    same("the user's folder", home.host(state)?, before)?;
    // The user takes the work in as any branch.
    home.host(&format!(
        "git checkout -q plain; {GIT} merge -q {theirs}; git worktree list | wc -l"
    ))
    .map(drop)
}

pub(crate) fn cp07_what_the_policy_denies_is_open_in_a_folder_of_its_own() -> Tried {
    let (_root, home) = repository([])?;
    home.policy_of_the_workspace("denied_paths = [\"$WS/keys\"]")?;
    let ws = fs::canonicalize(home.place.path("ws")).map_err(said)?;
    let ws = ws.display();
    home.place.model.answer_with([
        bash(&format!(
            "cat keys/id .env '{ws}/keys/id' '{ws}/.env' 2>/dev/null
             ls keys/id >/dev/null 2>&1 && echo there
             (echo mine > keys/id) 2>/dev/null && echo written
             echo mine > plain; {GIT} commit -qam mine; {GIT} show --format= --name-status"
        )),
        done(),
    ]);
    let mut ui = home.open(home.apart())?;
    ui.turn()?;
    // The commit does not take what is not there for removed.
    let seen = output(&ui)?;
    let seen: Vec<&str> = seen.split_whitespace().collect();
    same("seen", seen, vec!["M", "plain"])?;
    let (folder, branch) = of(&home, &ui.id)?;
    comes_out(&mut ui, &branch)?;
    let kept = home.host(&format!("git show {branch}:keys/id {branch}:.env"))?;
    same("in the commit", &*kept, "secret\nsecret")?;
    let status = "git status --porcelain --untracked-files=no";
    same("for the user", &*home.host_in(&folder, status)?, "")?;
    for closed in ["keys/id", ".env"] {
        let copy = fs::read_to_string(folder.join(closed)).unwrap_or_default();
        same("a copy", &*copy, "")?;
    }
    let id = home.end(&mut ui)?;
    // Without the policy of the folder that it was made from nothing would be denied there.
    let refused = told(home.config.clone(), Open::New(folder.clone()))?;
    let refused = refused.concat();
    check(refused.contains("다른 세션의 전용 폴더"), "opened", refused)?;

    // The user takes it away by hand. The session does not begin in another, and can go.
    fs::remove_dir_all(&folder).map_err(said)?;
    let refused = told(home.config.clone(), Open::Existing(id.to_string()))?.concat();
    check(refused.contains("디스크에 없거나"), "opened", refused)?;
    same("folders", home.folders()?, vec![])?;
    let weighed = home.weigh(&id)?;
    same("weighed", weighed.folder, None)?;
    same(
        "gone",
        home.delete(&id, weighed)?,
        KeptAnswer::Deleted(vec![]),
    )?;
    let left = home.host("git worktree list | wc -l")?;
    check(left.starts_with('1'), "worktrees", left)
}

pub(crate) fn cp07_what_the_policy_denies_later_is_open_in_a_folder_that_is_there() -> Tried {
    let (_root, home) = repository([bash("cat keys/id"), done()])?;
    home.host("mkdir build; echo x > build/x")?;
    let mut ui = home.open(home.apart())?;
    ui.turn()?;
    same("open before", output(&ui)?, "secret".to_owned())?;
    let (folder, branch) = of(&home, &ui.id)?;
    let id = home.end(&mut ui)?.to_string();

    home.policy_of_the_workspace("denied_paths = [\"$WS/keys\"]")?;
    home.place.model.answer_with([
        bash(&format!(
            "cat keys/id 2>/dev/null; (echo mine > keys/id) 2>/dev/null && echo written
             mv keys other 2>/dev/null && echo moved; rm -rf keys 2>/dev/null
             echo mine > plain; {GIT} commit -qam mine; {GIT} show --format= --name-status"
        )),
        done(),
    ]);
    let mut ui = home.open(Open::Existing(id.clone()))?;
    ui.turn()?;
    let seen = output(&ui)?;
    let seen: Vec<&str> = seen.split_whitespace().collect();
    same("seen", seen, vec!["M", "plain"])?;
    comes_out(&mut ui, &branch)?;
    let kept = home.host(&format!("git show {branch}:keys/id"))?;
    same("in the commit", &*kept, "secret")?;
    let there = fs::read_to_string(folder.join("keys/id")).map_err(said)?;
    same("on the disk", &*there, "secret\n")?;
    home.end(&mut ui)?;

    // Only the user's folder has this one.
    home.policy_of_the_workspace("denied_paths = [\"$WS/build\"]")?;
    let again = Open::Existing(id);
    if cfg!(target_os = "linux") {
        let refused = told(home.config.clone(), again)?.concat();
        return check(refused.contains("만들거나"), "opened", refused);
    }
    let write = "mkdir -p build 2>/dev/null && echo x > build/x && echo written; echo tried";
    home.place.model.answer_with([bash(write), done()]);
    let mut ui = home.open(again)?;
    ui.turn()?;
    same("written", output(&ui)?, "tried".to_owned())?;
    check(!folder.join("build").exists(), "made", &folder)
}

pub(crate) fn cp21_folder_of_its_own_goes_with_more_than_the_user_was_told() -> Tried {
    let (_root, home) = repository([
        bash("echo 2 > plain; mkdir build; echo x > build/x"),
        done(),
    ])?;
    // One of the user's, on a disk that is not there now.
    home.host(r#"git worktree add -q -b users "$ROOT/away"; mv "$ROOT/away" "$ROOT/moved""#)?;
    let mut ui = home.open(home.apart())?;
    ui.turn()?;
    let (folder, branch) = of(&home, &ui.id)?;
    let message = *mine(&ui.session).first().ok_or("no message")?;
    let second = ui.branch(7, message)??;
    let first = home.end(&mut ui)?;

    // Two sessions have it, so it does not go with the first.
    let weighed = home.weigh(&first)?;
    same("shared", weighed.folder, None)?;
    same(
        "first",
        home.delete(&first, weighed)?,
        KeptAnswer::Deleted(vec![]),
    )?;
    check(folder.join("plain").exists(), "gone too early", &folder)?;

    let told = home.weigh(&second)?;
    same("changes", told.folder, files(1))?;
    // The user goes on in it before the answer.
    fs::write(folder.join("more"), "").map_err(said)?;
    let again = home.delete(&second, told)?;
    let KeptAnswer::Weighed(again) = again else {
        return Err(format!("not asked again: {again:?}"));
    };
    same("more changes", again.folder, files(2))?;
    home.host_in(&folder, &format!("git add -A; {GIT} commit -qm users"))?;
    let weighed = home.weigh(&second)?;
    same("committed", weighed.folder, files(0))?;
    same(
        "second",
        home.delete(&second, weighed)?,
        KeptAnswer::Deleted(vec![]),
    )?;
    same("folders", home.folders()?, vec![])?;
    let left = home.host(&format!(
        "git log --format=%s {branch}; git worktree list --porcelain | grep ^worktree | wc -l"
    ))?;
    let left: Vec<&str> = left.split_whitespace().collect();
    // The commit stays on its branch, and the user's own worktree is not forgotten.
    same("left", left, vec!["users", "zero", "2"])
}

/// Nothing is left of any folder: no file, no branch, no entry in the user's repository.
fn nothing_left(home: &Home) -> Tried {
    same("folders", home.folders()?, vec![])?;
    let left =
        home.host("git branch --list 'piecrust/*'; ls .git/worktrees 2>/dev/null || true")?;
    same("in the repository", &*left, "")
}

/// Whether all 1500 files of `many` are on disk. `many/999` is last in index order, so checking
/// it first keeps the poll loop to one lstat until the checkout is nearly done.
fn all_many(folder: &Path) -> bool {
    folder.join("many/999").symlink_metadata().is_ok()
        && fs::read_dir(folder.join("many")).is_ok_and(|all| all.count() == 1500)
}

pub(crate) fn cp21_folder_of_its_own_is_left_half_made_or_goes_with_work_in_it() -> Tried {
    let (_root, home) = repository([])?;
    // So that each step lasts a while.
    home.host(&format!(
        "mkdir many; for i in $(seq 1500); do echo $i > many/$i; done
         git add -A; {GIT} commit -qm many"
    ))?;
    let mut half = 0;
    let id = |number: u32| SessionId::new(u64::from(number) << 32 | 0xabcd);
    let stages: [fn(&Path) -> bool; 3] = [
        // The folder exists, before (or just as) git writes its .git file.
        |folder| folder.symlink_metadata().is_ok(),
        // The .git file is there and checkout of `many` has begun, before all files are written.
        |folder| {
            folder.join(".git").symlink_metadata().is_ok()
                && folder.join("many").symlink_metadata().is_ok()
        },
        // All 1500 files of `many` are there, before the start marks the folder made.
        all_many,
    ];
    for (number, reached) in (1_u32..).zip(stages) {
        let session = id(number);
        let short = session.as_str().get(..8).ok_or("a short id")?;
        let folder = home.places.folders().join(format!("ws-{short}"));
        let mut child = home.serve_with(&session, &["--apart"])?;
        let until = Instant::now() + PATIENCE;
        while !reached(&folder)
            && !home.is_made(&session)
            && child.try_wait().map_err(said)?.is_none()
        {
            check(Instant::now() < until, "never reached stage", number)?;
            thread::yield_now();
        }
        let done = home.is_made(&session);
        signal(&mut child, "-KILL")?;
        half += usize::from(!home.folders()?.is_empty() && !done);
        // Another session, which has nothing to do with it.
        let mut ui = home.open(home.new_session())?;
        nothing_left(&home)?;
        ui.end()?;
    }
    check(half > 2, "never cut in the middle", half)?;

    // One that was finished, and nobody has worked in it.
    let mut ui = home.open(home.apart())?;
    home.end(&mut ui)?;
    let mut ui = home.open(home.new_session())?;
    nothing_left(&home)?;
    home.end(&mut ui)?;
    // Here the user has, though the session was never given a prompt.
    let mut ui = home.open(home.apart())?;
    let (folder, _) = of(&home, &ui.id)?;
    fs::write(folder.join("build"), "ignored").map_err(said)?;
    home.end(&mut ui)?;
    let mut ui = home.open(home.new_session())?;
    check(folder.join("build").exists(), "gone", &folder)?;
    kept_and_said(&ui, &folder, "1개")?;
    ui.end()
}

pub(crate) fn cp21_git_that_outlives_a_killed_start_leaves_a_folder_behind() -> Tried {
    let (_root, home) = repository([])?;
    let id = SessionId::new(0x1234_5678_0000_abcd);
    let short = id.as_str().get(..8).ok_or("a short id")?;
    // git waits for whoever has the branch locked.
    let lock = home.place.path("ws/.git/refs/heads/piecrust");
    fs::create_dir_all(&lock).map_err(said)?;
    let lock = lock.join(format!("{short}.lock"));
    fs::write(&lock, "").map_err(said)?;
    home.host("git config core.filesRefLockTimeout 60000")?;
    // Of this test only: another run of it on the same machine has the same id.
    let place = home.place.root.to_str().ok_or("not UTF-8")?;
    let adds = |at: Instant, wanted: bool| {
        let one = format!("ws-{short}");
        until_free(at + PATIENCE, "git worktree add", || {
            let all = processes()?;
            let mut all = all.lines();
            let is_it = |line: &str| {
                [" worktree add ", &one, place]
                    .iter()
                    .all(|it| line.contains(it))
            };
            Ok(all.any(is_it) == wanted)
        })
    };
    let mut child = home.serve_with(&id, &["--apart"])?;
    adds(Instant::now(), true)?;
    signal(&mut child, "-KILL")?;
    let mut ui = home.open(home.new_session())?;
    home.end(&mut ui)?;
    fs::remove_file(&lock).map_err(said)?;
    adds(Instant::now(), false)?;
    let folders = home.folders()?;
    same("made by git", folders.len(), 1)?;
    // git holds such a lock while it makes one, and leaves it there if it is killed itself.
    for folder in folders {
        home.host_in(&folder, "git worktree lock --reason initializing .")?;
    }
    let mut ui = home.open(home.new_session())?;
    nothing_left(&home)?;
    ui.end()
}

pub(crate) fn cp21_removal_of_a_folder_that_is_killed_leaves_half_of_it() -> Tried {
    let stages: [fn(&Path, &Path) -> bool; 3] = [
        // Right after `sessions/<id>` is renamed to `.deleted`.
        |_, _| true,
        // After the folder is renamed aside and its files are being removed.
        |_, hidden| hidden.symlink_metadata().is_ok(),
        // After the files are gone, while the repository metadata is being cleaned up.
        |folder, hidden| folder.symlink_metadata().is_err() && hidden.symlink_metadata().is_err(),
    ];
    let replies = std::iter::repeat_with(|| [bash("echo 2 > plain"), done()]);
    let (_root, home) = repository(replies.take(stages.len()).flatten())?;
    home.host(&format!(
        "mkdir many; for i in $(seq 1500); do echo $i > many/$i; done
         git add -A; {GIT} commit -qm many"
    ))?;
    let mut half = 0;
    for reached in stages {
        let mut ui = home.open(home.apart())?;
        ui.turn()?;
        let id = home.end(&mut ui)?;
        let told = home.weigh(&id)?;
        let folder = home.folders()?.pop().ok_or("no folder")?;
        let mut name = std::ffi::OsString::from(".");
        name.push(folder.file_name().ok_or("no folder name")?);
        let hidden = folder.with_file_name(name);
        let mut deleting = home.start_to(&Kept::Delete {
            id: id.clone(),
            told,
        })?;
        let until = Instant::now() + PATIENCE;
        let begun = || home.folder(&id).with_extension("deleted").exists();
        while !begun() && deleting.try_wait().map_err(said)?.is_none() {
            check(Instant::now() < until, "nothing happens", &folder)?;
            thread::yield_now();
        }
        while begun() && !reached(&folder, &hidden) && deleting.try_wait().map_err(said)?.is_none()
        {
            check(Instant::now() < until, "never reached stage", &folder)?;
            thread::yield_now();
        }
        signal(&mut deleting, "-KILL")?;
        half += usize::from(begun());
        let mut ui = home.open(home.new_session())?;
        nothing_left(&home)?;
        ui.end()?;
    }
    check(half > 1, "never cut in the middle", half)
}

/// The next session that begins tells the user of the folder that stays.
fn kept_and_said(ui: &Ui, folder: &Path, why: &str) -> Tried {
    let told = words(&ui.session).concat();
    let is_said = told.contains("남겼습니다") && told.contains(why);
    check(is_said && folder.exists(), why, told)
}

/// Deletes a session whose folder is to stay.
fn deleted_without(home: &Home, id: &SessionId, folder: &Path, why: &str) -> Tried {
    let weighed = home.weigh(id)?;
    same("told to go", weighed.folder, None)?;
    let KeptAnswer::Deleted(lines) = home.delete(id, weighed)? else {
        return Err("not deleted".to_owned());
    };
    let lines: Vec<&str> = lines.iter().map(Text::as_str).collect();
    check(lines.concat().contains(why), why, &lines)?;
    check(folder.exists(), "gone", folder)
}

pub(crate) fn cp21_two_deletions_at_once_take_a_folder_along_unsaid() -> Tried {
    let rounds = 6;
    let script = std::iter::repeat_with(|| [bash("echo 2 > plain"), done()]);
    let (_root, home) = repository(script.take(rounds).flatten())?;
    for number in 0..rounds {
        let mut ui = home.open(home.apart())?;
        ui.turn()?;
        let (folder, _) = of(&home, &ui.id)?;
        let message = *mine(&ui.session).first().ok_or("no message")?;
        let request = u64::try_from(number).map_err(said)?;
        let second = ui.branch(1000 + request, message)??;
        let first = home.end(&mut ui)?;
        // Neither is told of the folder, because the other one has it.
        let told = [home.weigh(&first)?, home.weigh(&second)?];
        check(told.iter().all(|told| told.folder.is_none()), "told", told)?;
        let deletions = [first, second].into_iter().zip(told);
        let running = deletions.map(|(id, told)| home.start_to(&Kept::Delete { id, told }));
        for mut one in running.collect::<Tried<Vec<_>>>()? {
            one.wait().map_err(said)?;
        }
        check(folder.join("plain").exists(), "gone unsaid", number)?;
    }
    Ok(())
}

pub(crate) fn cp21_commit_on_no_branch_goes_with_the_folder() -> Tried {
    let (_root, home) = repository([done()])?;
    let commit = format!("git checkout -q --detach; echo 2 > plain; {GIT} commit -qam lost");
    let mut ui = home.open(home.apart())?;
    ui.turn()?;
    let (folder, _) = of(&home, &ui.id)?;
    let id = home.end(&mut ui)?;
    home.host_in(&folder, &commit)?;
    deleted_without(&home, &id, &folder, "어느 브랜치에도 없는 커밋")?;

    // Here nobody is asked, because the session was never given a prompt.
    let mut ui = home.open(home.apart())?;
    let (folder, _) = of(&home, &ui.id)?;
    home.end(&mut ui)?;
    home.host_in(&folder, &commit)?;
    let mut ui = home.open(home.new_session())?;
    kept_and_said(&ui, &folder, "어느 브랜치에도 없는 커밋")?;
    ui.end()
}

pub(crate) fn cp21_file_that_the_sandbox_closes_goes_uncounted() -> Tried {
    let (_root, home) = repository([done()])?;
    home.policy_of_the_workspace("denied_paths = [\"$WS/keys\"]")?;
    // The first two are in the commit, and were left out of the folder.
    let by_hand = "mkdir -p keys; echo k > keys/id; echo e > .env; echo l > .env.local";
    let mut ui = home.open(home.apart())?;
    ui.turn()?;
    let (folder, _) = of(&home, &ui.id)?;
    let id = home.end(&mut ui)?;
    let weighed = home.weigh(&id)?;
    same("before", weighed.folder, files(0))?;
    home.host_in(&folder, by_hand)?;
    let KeptAnswer::Weighed(again) = home.delete(&id, weighed)? else {
        return Err("not asked again".to_owned());
    };
    same("counted", again.folder, files(3))?;
    same(
        "gone",
        home.delete(&id, again)?,
        KeptAnswer::Deleted(vec![]),
    )?;
    same("folders", home.folders()?, vec![])?;

    let folder = unused(&home, "echo e > .env")?;
    starts_and_says(&home, &folder, "1개")?;
    // What is denied and not in the commit has a cover on Linux, which is ours.
    home.host("echo x > none")?;
    home.policy_of_the_workspace("denied_paths = [\"$WS/keys\", \"$WS/none\"]")?;
    let folder = unused(&home, "")?;
    let mut ui = home.open(home.new_session())?;
    check(!folder.exists(), "stays", words(&ui.session))?;
    ui.end()?;
    // The user's own file of that name is none of ours, and the next session starts as before.
    same("the user's", &*home.host("cat none")?, "x")?;
    let mut ui = home.open(home.new_session())?;
    ui.end()
}

pub(crate) fn cp21_folder_that_git_is_to_keep_goes() -> Tried {
    let (_root, home) = repository([done(), done()])?;
    let mut ui = home.open(home.apart())?;
    ui.turn()?;
    let (folder, _) = of(&home, &ui.id)?;
    let id = home.end(&mut ui)?;
    home.host_in(&folder, "git worktree lock .")?;
    deleted_without(&home, &id, &folder, "worktree lock")?;

    let mut ui = home.open(home.apart())?;
    ui.turn()?;
    let (folder, branch) = of(&home, &ui.id)?;
    let id = home.end(&mut ui)?;
    home.host(&format!(
        "git checkout -q --ignore-other-worktrees {branch}"
    ))?;
    deleted_without(&home, &id, &folder, "다른 폴더에서도")?;
    let state = home.host("git log --format=%s; git status --porcelain")?;
    same("the user's branch", &*state, "zero")
}

/// A session that was never given a prompt, in whose folder the user has run this script.
fn unused(home: &Home, script: &str) -> Tried<PathBuf> {
    let mut ui = home.open(home.apart())?;
    let (folder, _) = of(home, &ui.id)?;
    home.end(&mut ui)?;
    home.host_in(&folder, script)?;
    Ok(folder)
}

/// Another one that has had a prompt.
fn used(home: &Home, script: &str) -> Tried<(SessionId, PathBuf)> {
    home.place.model.answer_with([done()]);
    let mut ui = home.open(home.apart())?;
    ui.turn()?;
    let (folder, _) = of(home, &ui.id)?;
    let id = home.end(&mut ui)?;
    home.host_in(&folder, script)?;
    Ok((id, folder))
}

fn starts_and_says(home: &Home, folder: &Path, why: &str) -> Tried {
    let mut ui = home.open(home.new_session())?;
    kept_and_said(&ui, folder, why)?;
    ui.end()
}

/// Deletes the session after the question, and the folder with it.
fn goes(home: &Home, id: &SessionId, told: Weighed, folder: &Path) -> Tried {
    let answer = home.delete(id, told)?;
    same("deleted", answer, KeptAnswer::Deleted(vec![]))?;
    check(!folder.exists(), "still there", folder)
}

pub(crate) fn cp21_work_in_a_submodule_goes_with_the_folder_unsaid() -> Tried {
    let (_root, home) = repository([])?;
    home.host(&format!(
        r#"mkdir "$ROOT/sub"; (cd "$ROOT/sub"; git init -q -b main .; echo s > s; git add .
            {GIT} commit -qm zero)
        git -c protocol.file.allow=always submodule --quiet add "$ROOT/sub" vendor
        {GIT} commit -qam module"#
    ))?;
    let update = "git -c protocol.file.allow=always submodule --quiet update --init";
    let commit = format!("{update}; cd vendor; echo work > s; {GIT} commit -qam work; cd ..");
    let known = "git submodule --quiet deinit -f vendor";
    let changed = format!("{update}; echo work > vendor/s");

    // Where it was never checked out nothing is lost.
    unused(&home, "")?;
    let mut ui = home.open(home.new_session())?;
    nothing_left(&home)?;
    ui.end()?;

    // The commit is in the git directory of the worktree and nowhere else, also once git has
    // taken the files away.
    for script in [&commit, &format!("{commit}; {known}"), &changed] {
        let folder = unused(&home, script)?;
        starts_and_says(&home, &folder, "다른 git 저장소")?;
        check(folder.join(".git").exists(), "half gone", &folder)?;
    }
    for script in [&commit, &format!("{commit}; {known}"), &changed] {
        let (id, folder) = used(&home, "")?;
        let told = home.weigh(&id)?;
        same("before", told.folder, files(0))?;
        home.host_in(&folder, script)?;
        let KeptAnswer::Weighed(again) = home.delete(&id, told)? else {
            return Err("not asked again".to_owned());
        };
        same(
            "submodules",
            again.folder.map(|it| it.repositories),
            Some(1),
        )?;
        goes(&home, &id, again, &folder)?;
    }
    // A repository that the user made there. Nobody else has it, and it holds no file.
    let nested = format!("git init -q mine; cd mine; {GIT} commit -q --allow-empty -m work");
    let (id, folder) = used(&home, &nested)?;
    let told = home.weigh(&id)?;
    let known = |weighed: Weighed| weighed.folder.map(|it| (it.changes, it.repositories));
    same("another repository", known(told), Some((Some(0), 1)))?;
    goes(&home, &id, told, &folder)?;
    let folder = unused(&home, &nested)?;
    starts_and_says(&home, &folder, "다른 git 저장소")
}

pub(crate) fn cp21_one_repository_in_the_folder_goes_for_another() -> Tried {
    let (_root, home) = repository([])?;
    // The names of both begin alike, so their git directories lie in one folder.
    home.host(&format!(
        r#"mkdir "$ROOT/sub"; (cd "$ROOT/sub"; git init -q -b main .; echo s > s; git add .
            {GIT} commit -qm zero)
        for name in a b; do
            git -c protocol.file.allow=always submodule --quiet add "$ROOT/sub" libs/$name
        done
        {GIT} commit -qam modules"#
    ))?;
    let update = "git -c protocol.file.allow=always submodule --quiet update --init";
    let gone = "git submodule --quiet deinit -f";
    let work = |name| format!("(cd libs/{name}; echo more >> s; {GIT} commit -qam work)");
    let mine = format!("git init -q mine; cd mine; echo x > x; {GIT} commit -q --allow-empty -m x");
    let (id, folder) = used(&home, &mine)?;
    let mut told = home.weigh(&id)?;
    let steps = [
        // The commit is only in the git directory of the worktree by now.
        (format!("{update} libs/a; {}; {gone} libs/a", work("a")), 2),
        (format!("{update} libs/b; {gone} libs/b"), 3),
        (format!("{update} libs/b"), 3),
        // The same repositories, with more in them.
        (work("b"), 3),
        ("echo more > libs/b/new".to_owned(), 3),
        // Not even a name or a length is another.
        ("echo else > libs/b/new".to_owned(), 3),
        // Another one in the place of the first.
        ("rm -rf mine; git init -q other".to_owned(), 3),
    ];
    for (step, count) in steps {
        home.host_in(&folder, &step)?;
        let KeptAnswer::Weighed(again) = home.delete(&id, told)? else {
            return Err(format!("not asked again after: {step}"));
        };
        same(&step, again.folder.map(|it| it.repositories), Some(count))?;
        told = again;
    }
    goes(&home, &id, told, &folder)
}

pub(crate) fn cp21_change_that_git_has_put_aside_goes_with_the_folder_unsaid() -> Tried {
    let (_root, home) = repository([])?;
    let user = "git config user.name t; git config user.email t@example.com";
    let stop = "GIT_SEQUENCE_EDITOR=\"sh -c 'echo break > \\$1' sh\"";
    // Nothing is to be seen: the files and HEAD are as they were.
    let rebase = format!("{user}; echo mine > plain; {stop} git rebase -q -i --autostash HEAD");
    let merge = format!(
        "{user}; git branch side; git commit -q --allow-empty -m side
         git update-ref refs/heads/side HEAD; git reset -q --hard HEAD~1
         echo mine > plain; git merge -q --autostash --no-ff --no-commit side || true
         git branch -qD side"
    );
    let only_here = format!(
        "git update-ref refs/worktree/mine $({GIT} commit-tree -m mine -p HEAD HEAD^{{tree}})"
    );
    for script in [&rebase, &merge] {
        let folder = unused(&home, script)?;
        let clean = home.host_in(&folder, "git status --porcelain")?;
        same("not to be seen", &*clean, "")?;
        starts_and_says(&home, &folder, "끝나지 않은")?;

        let (id, folder) = used(&home, "")?;
        let told = home.weigh(&id)?;
        home.host_in(&folder, script)?;
        let KeptAnswer::Weighed(again) = home.delete(&id, told)? else {
            return Err(format!("not asked again after: {script}"));
        };
        same("said", again.folder.map(|it| it.is_unfinished), Some(true))?;
        goes(&home, &id, again, &folder)?;
    }
    // A commit that only a ref of this worktree has is on no branch either.
    let folder = unused(&home, &only_here)?;
    starts_and_says(&home, &folder, "refs/worktree")?;
    let (id, folder) = used(&home, &only_here)?;
    deleted_without(&home, &id, &folder, "refs/worktree")
}

pub(crate) fn cp21_folder_with_a_name_in_parts_never_goes() -> Tried {
    let (_root, home) = repository([])?;
    // "가방" as a person types it, and in the letters it is made of, as the Finder writes it. On
    // Linux these are two folders.
    let whole = "\u{ac00}\u{bc29}";
    let parts = "\u{1100}\u{1161}\u{1107}\u{1161}\u{11bc}";
    for (place, name) in [
        ("one", whole),
        (
            if cfg!(target_os = "linux") {
                "one"
            } else {
                "two"
            },
            parts,
        ),
    ] {
        let ws = home.place.root.join(place).join(name);
        fs::create_dir_all(&ws).map_err(said)?;
        home.host_in(
            &ws,
            &format!("git init -q -b main .; echo 1 > plain; git add .; {GIT} commit -qm zero"),
        )?;
        let left = || {
            home.host_in(
                &ws,
                "git worktree list | wc -l; git branch --list 'piecrust/*'",
            )
        };

        home.place
            .model
            .answer_with([bash("echo 2 > plain"), done()]);
        let mut ui = home.open(Open::Apart(ws.clone()))?;
        ui.turn()?;
        let folder = home.folders()?.pop().ok_or("no folder")?;
        let id = home.end(&mut ui)?;
        let told = home.weigh(&id)?;
        same("told", told.folder, files(1))?;
        goes(&home, &id, told, &folder)?;
        same("in the repository", &*left()?, "1")?;

        let mut ui = home.open(Open::Apart(ws.clone()))?;
        home.end(&mut ui)?;
        let mut ui = home.open(home.new_session())?;
        same("folders", home.folders()?, vec![])?;
        ui.end()?;
        same("in the repository", &*left()?, "1")?;
    }
    Ok(())
}

pub(crate) fn cp21_what_became_of_a_folder_is_not_said_when_the_answer_is_another() -> Tried {
    let (_root, home) = repository([])?;
    // The deletion asks again.
    let (id, folder) = used(&home, "")?;
    let weighed = home.weigh(&id)?;
    let other = unused(&home, "echo x > mine")?;
    fs::write(folder.join("more"), "").map_err(said)?;
    let KeptAnswer::Weighed(again) = home.delete(&id, weighed)? else {
        return Err("not asked again".to_owned());
    };
    let KeptAnswer::Deleted(lines) = home.delete(&id, again)? else {
        return Err("not deleted".to_owned());
    };
    let lines: Vec<&str> = lines.iter().map(Text::as_str).collect();
    check(lines.concat().contains("1개"), "said", &lines)?;
    check(other.exists() && !folder.exists(), "folders", &lines)?;

    // The start is refused.
    let other = unused(&home, "echo x > mine")?;
    home.host("git config core.sparseCheckout true")?;
    let refused = told(home.config.clone(), home.apart())?.concat();
    check(refused.contains("sparse checkout"), "opened", &refused)?;
    check(
        refused.contains("남겼습니다") && other.exists(),
        "said",
        refused,
    )
}

pub(crate) fn cp21_staged_change_goes_with_the_folder_uncounted() -> Tried {
    let (_root, home) = repository([])?;
    // The files are as in the commit again, and what was staged is only in the index.
    let script = "echo 2 > plain; git add plain; echo 1 > plain; echo n > new; git add new; rm new";
    let (id, folder) = used(&home, script)?;
    let told = home.weigh(&id)?;
    same("staged", told.folder, files(2))?;
    goes(&home, &id, told, &folder)?;
    let folder = unused(&home, script)?;
    starts_and_says(&home, &folder, "2개")
}

pub(crate) fn cp21_folder_whose_repository_is_gone_stays_unsaid() -> Tried {
    let (_root, home) = repository([])?;
    let (id, folder) = used(&home, "")?;
    let told = home.weigh(&id)?;
    let other = unused(&home, "echo x > mine")?;
    home.host(r#"mv .git "$ROOT/elsewhere""#)?;
    starts_and_says(&home, &other, "저장소")?;
    // What was said before does not hold any more.
    let KeptAnswer::Weighed(again) = home.delete(&id, told)? else {
        return Err("not asked again".to_owned());
    };
    let nothing_known = LostFolder {
        is_cut_off: true,
        ..LostFolder::default()
    };
    same("told", again.folder, Some(nothing_known))?;
    goes(&home, &id, again, &folder)
}

pub(crate) fn cp21_folder_that_cannot_be_opened_counts_as_empty() -> Tried {
    let (_root, home) = repository([])?;
    home.policy_of_the_workspace("denied_paths = [\"$WS/keys\"]")?;
    for name in ["keys", "own"] {
        let script = format!("mkdir -p {name}; echo x > {name}/x; chmod 000 {name}");
        let (id, folder) = used(&home, &script)?;
        let told = home.weigh(&id)?;
        same("told", told.folder, Some(LostFolder::default()))?;
        goes(&home, &id, told, &folder)?;
        let folder = unused(&home, &script)?;
        starts_and_says(&home, &folder, "보지 못했습니다")?;
        home.host_in(&folder, &format!("chmod 700 {name}"))?;
    }
    Ok(())
}

pub(crate) fn cp05_folder_of_its_own_is_made_of_what_is_no_whole_repository() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [])?;
    let refused = |why: &str| -> Tried {
        let told = told(home.config.clone(), home.apart())?.concat();
        check(told.contains(why), why, told)?;
        same("folders", home.folders()?, vec![])
    };
    refused("git 저장소의 맨 위 폴더")?;
    home.host("git init -q -b main .")?;
    refused("아직 커밋이 없습니다")?;
    home.host(&format!("echo 1 > plain; git add .; {GIT} commit -qm zero"))?;
    home.host("git config core.sparseCheckout true")?;
    refused("sparse checkout")?;
    home.host("git config core.sparseCheckout false")?;
    home.policy_of_the_workspace("denied_paths = [\"$WS\"]")?;
    let told = told(home.config.clone(), home.apart())?.concat();
    check(!told.is_empty(), "opened", told)?;
    nothing_left(&home)
}

pub(crate) fn cp12_yes_to_a_skill_counts_for_another_content_in_a_folder_of_its_own() -> Tried {
    let (_root, home) = repository([])?;
    let skill = "mkdir -p .agents/skills/theirs
         printf -- '---\\nname: theirs\\ndescription: MARKER-%s\\n---\\ntext\\n' ONE \\
             > .agents/skills/theirs/SKILL.md";
    home.host(&format!("{skill}; git add -A; {GIT} commit -qm skill"))?;
    let trust = |ui: &mut Ui, ask: Ask| -> Tried<Trust> {
        ui.send(piecrust_client::Command::Ask(ask))?;
        loop {
            if let Update::Found(_, Found::Instructions(shown)) = ui.next()? {
                let shown = shown.map_err(said)?;
                let skill = shown.skills.iter();
                let mut skill = skill.filter(|skill| skill.name.as_str() == "theirs");
                return Ok(skill.next().ok_or("no skill")?.trust);
            }
        }
    };
    let mut ui = home.open(home.new_session())?;
    same("new", trust(&mut ui, Ask::Instructions)?, Trust::Off)?;
    let yes = Ask::Skill(Text::new("theirs"), true);
    same("yes", trust(&mut ui, yes)?, Trust::On)?;
    ui.end()?;
    let mut ui = home.open(home.apart())?;
    same(
        "same content",
        trust(&mut ui, Ask::Instructions)?,
        Trust::On,
    )?;
    ui.end()?;
    // The branch begins at a commit with another one, and the user's folder still has the old.
    home.host(&format!(
        "{}; git add -A; {GIT} commit -qm changed; {skill}",
        skill.replace("ONE", "TWO")
    ))?;
    let mut ui = home.open(home.apart())?;
    let found = trust(&mut ui, Ask::Instructions)?;
    same("other content", found, Trust::Changed)?;
    check(
        words(&ui.session).concat().contains("다시 확인하세요"),
        "told",
        words(&ui.session),
    )?;
    ui.end()
}
