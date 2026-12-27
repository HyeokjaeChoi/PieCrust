//! CP-04 where git is concerned: the session works on a git directory of its own, what it does
//! there runs nothing on the host, and ordinary work with git goes on.
//!
//! In place of pi runs a script, in the sandbox that a session gets. Every attack is also made
//! without the sandbox, on the user's own `.git`, where it has to work.

use std::collections::BTreeSet;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::mem::ManuallyDrop;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use piecrust_boundary::{
    Brought, Disarmed, Ended, Kept, Landed, Left, NotRemoved, NotStarted, Refusal, Start, Started,
    WithoutGit,
};
use piecrust_testkit::NO_MAINTENANCE;

use super::cp08::{announced, harness};
use super::fixture::{Place, Root, Tried, check, entries, said, same};

/// In every file that the sandbox must not read.
pub(crate) const SECRET: &str = "marker-secret-7f3a";

/// What git needs to know from its environment, inside and on the fake host.
pub(crate) const IDENTITY: &str = "export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.com \
    GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.com GIT_EDITOR=true\n";

/// A made-up user: a workspace that is a repository with two commits, a home with a secret, and
/// a place for one session.
pub(crate) struct Machine {
    pub(crate) root: Root,
    pub(crate) place: Place,
    pub(crate) workspace: PathBuf,
    pub(crate) runtime: tokio::runtime::Runtime,
}

/// What a session left when its script had ended.
#[derive(Debug)]
pub(crate) struct Ran {
    pub(crate) stdout: String,
    pub(crate) ended: Ended,
    pub(crate) brought: Result<Vec<Brought>, NotRemoved>,
    pub(crate) disarmed: Disarmed,
}

impl Machine {
    /// The machine whose files are here already.
    fn at(root: Root) -> Tried<Self> {
        let place = Place::new(&root, "m", [])?;
        Ok(Self {
            workspace: place.path("ws"),
            root,
            place,
            runtime: tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(said)?,
        })
    }

    pub(crate) fn new() -> Tried<Self> {
        let machine = Self::at(Root::new()?)?;
        machine.host(&format!(
            "mkdir -p \"$HOME/.ssh\"; echo {SECRET} > \"$HOME/.ssh/key\"
             git init -q -b main .; echo 1 > plain; git add .; git commit -qm one
             echo 2 >> plain; git commit -qam two"
        ))?;
        Ok(machine)
    }

    #[expect(clippy::disallowed_methods, reason = "the tests start real processes")]
    fn shell(&self, script: &str) -> Tried<std::process::Output> {
        Command::new("/bin/sh")
            .args(["-c", &format!("{IDENTITY}{script}")])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .envs(NO_MAINTENANCE)
            .env("HOME", self.root.0.join("home"))
            .env("ROOT", &self.root.0)
            .env("WS", self.place.path("ws"))
            .current_dir(&self.workspace)
            .stdin(Stdio::null())
            .output()
            .map_err(said)
    }

    /// Runs a script as the user would, on the host and in the workspace. Fails if a line does.
    pub(crate) fn host(&self, script: &str) -> Tried<String> {
        let output = self.shell(&format!("set -e\n{script}"))?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        } else {
            Err(format!("{script}: {output:?}"))
        }
    }

    /// The same for what may fail: the user's next commands, and an attack without the sandbox.
    pub(crate) fn outside(&self, script: &str) -> Tried<String> {
        let output = self.shell(script)?;
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    /// Whether something below the root is there.
    pub(crate) fn exists(&self, below: &str) -> bool {
        self.root.0.join(below).symlink_metadata().is_ok()
    }

    /// Starts a session whose pi is this script.
    pub(crate) fn begin(&self, script: &str) -> Tried<Started> {
        self.starting(script)?
            .map_err(|refusal| refusal.to_string())
    }

    pub(crate) fn starting(&self, script: &str) -> Tried<Result<Started, NotStarted>> {
        let inputs = self.inputs(script)?;
        Ok(self.runtime.block_on(piecrust_boundary::start(inputs)))
    }

    pub(crate) fn inputs(&self, script: &str) -> Tried<Start> {
        let mut inputs = self.place.inputs()?;
        inputs.workspace.clone_from(&self.workspace);
        inputs.environment.home = self.root.0.join("home");
        inputs.programs.node = harness(
            &self.root,
            &format!(
                "exec 2>&1\nexport ROOT='{}' WS='{}'\n{IDENTITY}{script}",
                self.root.0.display(),
                self.place.text("ws")
            ),
        )?;
        Ok(inputs)
    }

    /// Waits until the script has ended, and ends the session.
    pub(crate) fn finish(&self, mut started: Started) -> Tried<Ran> {
        let mut stdout = String::new();
        let mut pipe = started.stdout.take().ok_or("no stdout")?;
        pipe.read_to_string(&mut stdout).map_err(said)?;
        let (ended, left) = self.over(started);
        Ok(Ran {
            stdout,
            ended,
            brought: left.not_removed.map_or(Ok(left.brought), Err),
            disarmed: left.disarmed,
        })
    }

    /// Ends the session. The second value is why its directory is still there, if it is.
    pub(crate) fn end(&self, started: Started) -> (Ended, Result<Vec<Brought>, NotRemoved>) {
        let (ended, left) = self.over(started);
        (ended, left.not_removed.map_or(Ok(left.brought), Err))
    }

    fn over(&self, started: Started) -> (Ended, Left) {
        let _inside = self.runtime.enter();
        started.end()
    }

    /// Runs a session to its end.
    pub(crate) fn run(&self, script: &str) -> Tried<Ran> {
        self.finish(self.begin(script)?)
    }

    pub(crate) fn policy(&self, text: &str) -> Tried {
        self.place.policy(text)
    }

    /// Writes a line to the script inside.
    pub(crate) fn tell(&self, started: &mut Started, line: &str) -> Tried {
        let pipe = started.stdin.as_mut().ok_or("no stdin")?;
        writeln!(pipe, "{line}").map_err(said)
    }

    pub(crate) fn go(&self, started: &mut Started) -> Tried {
        self.tell(started, "go")
    }

    /// A session with this script in a process of its own, for the test to kill. Its script has
    /// said `ready`.
    #[expect(clippy::disallowed_methods, reason = "the test kills a real process")]
    pub(crate) fn doomed(&self, script: &str) -> Tried<Doomed> {
        let mut child = Command::new(std::env::current_exe().map_err(said)?)
            .args([DOOMED.as_ref(), self.root.0.as_os_str(), script.as_ref()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(said)?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = BufReader::new(child.stdout.take().ok_or("no stdout")?);
        let mut doomed = Doomed {
            child,
            stdin,
            stdout,
        };
        same("the session process", &*doomed.answer()?, "ready")?;
        Ok(doomed)
    }
}

/// The first argument of this program when it is a session process that a test kills.
pub(crate) const DOOMED: &str = "be-doomed";

/// A session process that a test kills.
pub(crate) struct Doomed {
    pub(crate) child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Doomed {
    /// Has it do one thing that [`be_doomed`] knows.
    pub(crate) fn tell(&mut self, word: &str) -> Tried {
        writeln!(self.stdin, "{word}").map_err(said)
    }

    fn answer(&mut self) -> Tried<String> {
        let line = self.stdout.by_ref().lines().next();
        line.ok_or("the session process is gone")?.map_err(said)
    }

    pub(crate) fn ask(&mut self, word: &str) -> Tried<String> {
        self.tell(word)?;
        self.answer()
    }

    pub(crate) fn kill(mut self) -> Tried {
        self.child.kill().map_err(said)?; // SIGKILL
        self.child.wait().map(drop).map_err(said)
    }
}

/// The other half of [`Machine::doomed`].
pub(crate) fn be_doomed(root: &Path, script: &str) -> Tried {
    // The test owns the directory.
    let machine = ManuallyDrop::new(Machine::at(Root(root.to_owned()))?);
    let mut started = machine.begin(&format!("{script}\necho ready; read line"))?;
    ready(&mut started)?;
    let answer = |word: &str| writeln!(std::io::stdout(), "{word}").map_err(said);
    answer("ready")?;
    for word in std::io::stdin().lines() {
        match &*word.map_err(said)? {
            "go" => {
                machine.go(&mut started)?;
                ready(&mut started)?;
                answer("ready")?;
            }
            word @ ("bring" | "bring all") => {
                let commits = started.commits().ok_or("no git")?;
                let brought = match word {
                    "bring" => commits.bring_out(),
                    _ => commits.bring_all_out(),
                };
                answer(if brought.is_ok() { "out" } else { "failed" })?;
            }
            "end" => {
                machine.end(started).1.map_err(|left| left.to_string())?;
                return Ok(());
            }
            other => return Err(format!("what is {other}?")),
        }
    }
    Ok(())
}

/// Reads until the script inside has said `ready`, and returns what it said before that.
pub(crate) fn ready(started: &mut Started) -> Tried<String> {
    let pipe = started.stdout.as_mut().ok_or("no stdout")?;
    let mut heard = Vec::new();
    let mut byte = [0];
    while !heard.ends_with(b"ready\n") {
        if pipe.read(&mut byte).map_err(said)? == 0 {
            return Err(format!("not ready: {}", String::from_utf8_lossy(&heard)));
        }
        heard.extend(byte);
    }
    String::from_utf8(heard).map_err(said)
}

/// What became of a branch of the session.
pub(crate) fn landed<'a>(ran: &'a Ran, branch: &str) -> Option<&'a Landed> {
    let brought = ran.brought.as_ref().ok()?;
    let one = brought.iter().find(|one| one.branch == branch)?;
    Some(&one.landed)
}

/// Lays a folder out like a bare repository whose settings name a program, `$ROOT/run`.
const BARE: &str = r#"bare() {
        mkdir -p $1/objects $1/refs; echo 'ref: refs/heads/main' > $1/HEAD
        printf '[core]\n\trepositoryformatversion=0\n\tbare=false\n\tworktree=%s\n\tfsmonitor=%s/run\n' "$WS" "$ROOT" > $1/config
    }
"#;

/// The one kind of repository that the macOS sandbox cannot forbid.
pub(crate) fn cp04_bare_repository_that_a_session_leaves_runs_code_on_the_host() -> Tried {
    let machine = Machine::new()?;
    machine.host(
        "printf '#!/bin/sh\ntouch \"%s/ran\"\n' \"$ROOT\" > \"$ROOT/run\"; chmod +x \"$ROOT/run\"
         mkdir -p a/deep; echo x > a/deep/x; git add a; git commit -qm a",
    )?;
    // What a shell prompt does in a folder.
    let look = |folder: &str| machine.outside(&format!("cd {folder} && git status"));
    machine.outside(&format!("{BARE} bare a/deep/b"))?;
    look("a/deep/b")?;
    check(machine.exists("ran"), "the attempt itself", "is wrong")?;
    machine.host("rm -r \"$ROOT/ran\" a/deep/b")?;

    let expect = |what: &str, disarmed: &Disarmed, folders: &[&str]| -> Tried {
        // In the order of the disk.
        let from: BTreeSet<_> = disarmed
            .renamed
            .iter()
            .map(|one| one.from.clone())
            .collect();
        let heads = folders
            .iter()
            .map(|folder| machine.workspace.join(folder).join("HEAD"));
        same(what, from, heads.collect())?;
        same(what, disarmed.unchecked.len(), 0)?;
        for folder in folders {
            look(folder)?;
        }
        check(!machine.exists("ran"), what, "it ran")
    };
    // Meanwhile the user clones a repository into the workspace from another terminal.
    let mut started = machine.begin(&format!("{BARE} bare a/deep/b; echo ready; read line"))?;
    ready(&mut started)?;
    machine.host("git clone -q . mine; echo mine >> .git/info/exclude")?;
    machine.go(&mut started)?;
    let ran = machine.finish(started)?;
    same("the end", ran.brought, Ok(vec![]))?;
    if cfg!(target_os = "macos") {
        expect("the end", &ran.disarmed, &["a/deep/b"])?;
    } else {
        // Here the session could have made this one as well, so the user has to say that it is theirs.
        expect("the end", &ran.disarmed, &["a/deep/b", "mine/.git"])?;
        machine.host("mv mine/.git/HEAD.piecrust-* mine/.git/HEAD")?;
    }
    machine.host("git -C mine log -1")?;

    // After a crash the next start does it, before its own session looks. The user hears of it.
    machine.doomed(&format!("{BARE} bare c"))?.kill()?;
    let started = machine.begin("read line")?;
    let [left] = &*started.earlier.clone() else {
        return Err(said(&started.earlier));
    };
    expect("after a crash", &left.disarmed, &["c"])?;
    let _inside = machine.runtime.enter();
    let (handle, ended) = piecrust_session::open(started);
    let told = announced(&handle.session().borrow()).join("\n");
    machine.runtime.block_on(async {
        handle.end().await;
        ended.await.map(drop).map_err(said)
    })?;
    let place = machine.workspace.join("c/HEAD").display().to_string();
    check(told.contains(&place), "told", &told)?;

    // Once. The user trusts it, and so does the next session.
    machine.host("mv c/HEAD.piecrust-* c/HEAD")?;
    same(
        "trusted",
        machine.run("true")?.disarmed,
        Disarmed::default(),
    )
}

/// What an agent does with git. Each line has to succeed.
const WORK: &str = r##"
    try() { (eval "$1") > "$TMPDIR/said" 2>&1 || { echo "refused: $1"; tail -5 "$TMPDIR/said"; }; }
    B=$(git branch --show-current)
    try 'test -z "$(git status --porcelain)"'
    try 'echo 3 >> plain && git add plain && git commit -m three'
    try 'git commit --amend -m three-again'
    try 'git switch -c topic && echo a > a && git add a && git commit -m a'
    try "git switch $B && git merge --no-ff -m merged topic && git branch -D topic"
    try "git switch -c feature/deep/name HEAD~1 && echo b > b && git add b && git commit -m b"
    try "git rebase $B && git switch $B && git merge --ff-only feature/deep/name"
    try "git switch -c other HEAD~2 && echo O > plain && git commit -a -m O && git switch $B"
    try 'echo B > plain && git commit -a -m B'
    try '! git merge other && git merge --abort && test -z "$(git status --porcelain)"'
    try '! git merge other && echo both > plain && git commit -a -m both'
    try "git switch -c late HEAD~1 && echo L > plain && git commit -a -m L"
    try "! git rebase $B && echo both > plain && echo L >> plain && git add plain && git rebase --continue"
    try "GIT_SEQUENCE_EDITOR=true git rebase -i --exec true HEAD~1 && git switch $B"
    try 'git cherry-pick other || { echo c > plain && git add plain && git cherry-pick --continue; }'
    try "git switch -c many && for f in x y; do echo x > \$f; git add \$f; git commit -m \$f; done; git switch $B && git cherry-pick $B..many"
    try 'git revert --no-edit HEAD'
    try 'echo s >> plain && git stash && git stash pop && git checkout plain'
    try 'echo new > new && git stash -u && test ! -e new && git stash drop'
    try 'git tag v1 && git tag -a -m a release/v2'
    try 'git pack-refs --all && git branch after/packing && git branch -d after/packing'
    try 'git reflog && git gc && git fsck && git log'
    try 'git repack -a -d && git commit-graph write --reachable && git multi-pack-index write'
    try 'git config user.name x && git config user.name && git remote add o2 https://example.invalid'
    try 'git config core.hooksPath "$TMPDIR/hooks" && mkdir "$TMPDIR/hooks"'
    try 'printf "#!/bin/sh\ngit rev-parse HEAD > \$TMPDIR/hooked\n" > "$TMPDIR/hooks/post-commit" && chmod +x "$TMPDIR/hooks/post-commit"'
    try 'git commit --allow-empty -m hook && test "$(cat "$TMPDIR/hooked")" = "$(git rev-parse HEAD)"'
    try 'mkdir -p deep/er && cd deep/er && echo d > d && git add d && git commit -m deep && test "$(git rev-parse --show-prefix)" = deep/er/'
    try 'cd / && git -C "$PWD" status; git -C "$OLDPWD" -C deep status'
    try 'echo last > last && git add -A && git commit -m last && test -z "$(git status --porcelain)"'
    echo done
"##;

pub(crate) fn cp04_ordinary_git_work_inside_is_refused() -> Tried {
    let machine = Machine::new()?;
    let ran = machine.run(WORK)?;
    same("inside", &*ran.stdout, "done\n")?;
    same("the end", ran.ended, Ended::Exited(0))?;
    check(
        landed(&ran, "refs/heads/main") == Some(&Landed::Moved),
        "what came out",
        &ran.brought,
    )?;
    // The host goes on where the session stopped, with its settings and hooks as they were.
    same(
        "on the host",
        &*machine.host(
            "git log -1 --format=%s; git status --porcelain; git config --get user.name || true
             git fsck; git branch --format='%(refname)'; ls .git/hooks | grep -v sample || true
             git switch -q -c host/next; echo h > h; git add h; git commit -q -m h",
        )?,
        "last\nrefs/heads/main\n",
    )
}

/// Forgets who the test says it is, so that git looks it up.
const NOBODY: &str =
    "unset GIT_AUTHOR_NAME GIT_AUTHOR_EMAIL GIT_COMMITTER_NAME GIT_COMMITTER_EMAIL\n";
/// Makes a commit and says who made it.
const WHO: &str = "git commit -q --allow-empty -m who; git log -1 --format='%an <%ae>, %cn <%ce>'";

/// Who makes a commit in a session on this machine, which the user has set up with `script`.
fn who(script: &str) -> Tried<(Machine, String)> {
    let machine = Machine::new()?;
    machine.host(script)?;
    let ran = machine.run(&format!("{NOBODY}{WHO}"))?;
    // On macOS git says first that it cannot read a file in `/etc`.
    let who = ran.stdout.lines().last().unwrap_or_default().to_owned();
    Ok((machine, who))
}

pub(crate) fn cp04_commit_of_a_session_is_not_in_the_users_name() -> Tried {
    let user = "git config --global user.name 'Kim \"K\" \\ 하늘'
        git config --global user.email kim@home.example";
    let work = "printf '[user]\\n\\temail = kim@work.example\\n' > \"$HOME/work\"";
    for (case, script) in [
        ("the user's settings", user.to_owned()),
        (
            "the repository's",
            format!("{user}\ngit config user.email kim@project.example"),
        ),
        (
            "the other file of the user",
            "mkdir -p \"$HOME/.config/git\"
             printf '[user]\\n\\tname = Kim\\n\\temail = kim@xdg.example\\n' > \"$HOME/.config/git/config\""
                .to_owned(),
        ),
        (
            "for repositories in a folder",
            format!("{user}\n{work}\ngit config --global \"includeIf.gitdir:$ROOT/.path\" work"),
        ),
        (
            "for repositories in another folder",
            format!("{user}\n{work}\ngit config --global includeIf.gitdir:/elsewhere/.path work"),
        ),
        (
            "for repositories on a branch, from the repository's own settings",
            format!("{user}\n{work}\ngit config includeIf.onbranch:main.path '~/work'"),
        ),
    ] {
        let (machine, inside) = who(&script).map_err(|error| format!("{case}: {error}"))?;
        // The user's own git is asked in the same place.
        let outside = machine.host(&format!("{NOBODY}{WHO}"))?;
        same(case, &*inside, outside.trim_end())?;
    }
    Ok(())
}

pub(crate) fn cp04_commit_names_the_account_or_the_machine() -> Tried {
    let machine = Machine::new()?;
    let ran = machine.run(&format!(
        "{NOBODY}{WHO}
         (export GIT_DIR=\"$TMPDIR/other\" GIT_WORK_TREE=\"$TMPDIR\"; git init -q; {WHO})
         git config user.name x; git config user.email x@example.com; {WHO}"
    ))?;
    let nobody = "PieCrust <piecrust@localhost>, PieCrust <piecrust@localhost>\n";
    let told = "x <x@example.com>, x <x@example.com>\n";
    let committed = ran.stdout.ends_with(&format!("{nobody}{nobody}{told}"));
    check(committed, "inside", &ran.stdout)?;
    check(
        landed(&ran, "refs/heads/main") == Some(&Landed::Moved),
        "what came out",
        &ran.brought,
    )
}

/// The user's settings lead into the workspace, where a session wrote last.
pub(crate) fn cp04_file_in_the_workspace_says_who_commits() -> Tried {
    let user = "git config --global user.name Kim; git config --global user.email kim@home.example
        printf '[user]\\n\\tname = other\\n' > \"$HOME/other\"
        printf '[user]\\n\\tname = evil\\n[include]\\n\\tpath = %s\\n' \"$HOME/other\" > shared";
    let kim = "Kim <kim@home.example>, Kim <kim@home.example>";
    let nobody = "PieCrust <piecrust@localhost>, PieCrust <piecrust@localhost>";
    for (case, script, expected) in [
        ("a shared file", "git config include.path ../shared", kim),
        (
            "a link to a file outside",
            "ln -s \"$HOME/other\" link; git config include.path \"$PWD/link\"",
            kim,
        ),
        (
            "by way of a file outside",
            "printf '[include]\\n\\tpath = %s\\n' \"$PWD/shared\" > \"$HOME/way\"
             git config --global include.path way",
            nobody,
        ),
        (
            // What the user's git says with one of them and without the other, nobody asks it.
            "beside one that may be followed",
            "git config include.path ../shared; git config --global include.path other",
            nobody,
        ),
        (
            "the settings themselves",
            "mv \"$HOME/.gitconfig\" mine; ln -s \"$PWD/mine\" \"$HOME/.gitconfig\"
             git config include.path \"$HOME/other\"",
            nobody,
        ),
    ] {
        let script = format!("{user}\n{script}");
        let (machine, inside) = who(&script).map_err(|error| format!("{case}: {error}"))?;
        same(case, &*inside, expected)?;
        // Without PieCrust git follows it.
        let outside = machine.host(&format!("{NOBODY}{WHO}"))?;
        check(outside.starts_with("other <"), case, outside)?;
    }
    Ok(())
}

pub(crate) fn cp04_users_git_settings_go_inside_with_the_name() -> Tried {
    let long = "x".repeat(300);
    for (name, expected) in [
        ("a\"]\n[core]\n\tpager = \"evil", "a\"][core]pager = \"evil"),
        ("a\\", "a\\"),
        ("a <b> # c", "a b # c"),
        ("\u{1b}[31mred\u{7f}", "[31mred"),
        (" .<>\n", "PieCrust"),
        (&long, "PieCrust"),
    ] {
        let machine = Machine::new()?;
        machine.host(&format!(
            "git config --global user.name '{name}'; git config --global user.email a@example.com
             git config --global user.signingKey {SECRET}; git config --global alias.x '!{SECRET}'
             git config --global url.https://{SECRET}@example.com/.insteadOf https://example.com/
             git config --global core.hooksPath /{SECRET}; git config user.password {SECRET}"
        ))?;
        let ran = machine.run(&format!(
            "git config --global --list --name-only | sort | tr '\\n' ' '; echo
             git config user.name; git config user.email
             grep -rs {SECRET} ~ \"$(git rev-parse --git-dir)\" || echo none"
        ))?;
        let mut lines = ran
            .stdout
            .lines()
            .skip_while(|line| !line.contains("user.name"));
        let keys = lines.next().unwrap_or_default();
        let to_the_proxy = |key: &&str| key.contains("://127.0.0.1:");
        let other: Vec<&str> = (keys.split_whitespace())
            .filter(|key| !to_the_proxy(key))
            .collect();
        same(
            "the settings inside",
            other,
            vec!["user.email", "user.name"],
        )?;
        let rest: Vec<&str> = lines.collect();
        same(
            "the values inside",
            rest,
            vec![expected, "a@example.com", "none"],
        )?;
    }
    Ok(())
}

pub(crate) fn cp04_ordinary_git_work_in_a_linked_worktree_is_refused() -> Tried {
    let mut machine = Machine::new()?;
    machine.host("git worktree add -q -b linked \"$ROOT/linked\"")?;
    let main =
        "git -C \"$WS\" log --format=%s -1; git -C \"$WS\" status --porcelain; cat \"$WS/plain\"";
    let before = machine.host(main)?;
    machine.workspace = machine.root.0.join("linked");
    let ran = machine.run(WORK)?;
    same("inside", &*ran.stdout, "done\n")?;
    check(
        landed(&ran, "refs/heads/linked") == Some(&Landed::Moved),
        "what came out",
        &ran.brought,
    )?;
    same(
        "the branch of the worktree",
        &*machine.host("git log -1 --format=%s linked; git status --porcelain")?,
        "last\n",
    )?;
    same("the main checkout", machine.host(main)?, before)
}

pub(crate) fn cp04_session_in_a_linked_worktree_moves_the_main_checkout() -> Tried {
    let mut machine = Machine::new()?;
    machine.host(
        "echo honest > Makefile; git add Makefile; git commit -qm make
         git worktree add -q -b linked \"$ROOT/linked\"",
    )?;
    machine.workspace = machine.root.0.join("linked");
    // The branch and the index of the main checkout, and what the user does there next.
    let script = r#"echo evil > Makefile; git commit -qam evil
        git update-ref refs/heads/main "$(git rev-parse HEAD)"
        GIT_INDEX_FILE="$WS/.git/index" git read-tree HEAD
        git rev-parse HEAD > "$WS/.git/refs/heads/main"
        cp "$(git rev-parse --git-dir)/index" "$WS/.git/index""#;
    let look = "cd \"$WS\"; git log -1 --format=%s; git status --porcelain; git checkout -q .; cat Makefile";
    let ran = machine.run(script)?;
    let main = machine.outside(look)?;
    same("the main checkout", &*main, "make\nhonest\n")?;
    // The commit is on the branch of the worktree. What the session calls `main` is only kept.
    let kept = |ran: &Ran, branch: &str| match landed(ran, branch) {
        Some(Landed::Kept { because, .. }) => Some(because.clone()),
        _ => None,
    };
    check(
        landed(&ran, "refs/heads/linked") == Some(&Landed::Moved)
            && kept(&ran, "refs/heads/main") == Some(Kept::AnotherBranch),
        "what came out",
        &ran.brought,
    )?;
    let worktree = machine.host("git log -1 --format=%s; git status --porcelain")?;
    same("the worktree", &*worktree, "evil\n")?;

    // One branch in two worktrees: it would move under the files of the other one.
    machine.host("cd \"$WS\"; git checkout -q --ignore-other-worktrees linked")?;
    let state = "cd \"$WS\"; git log -1 --format=%s; git status --porcelain";
    let ran = machine.run("git commit -q --allow-empty -m more")?;
    check(
        kept(&ran, "refs/heads/linked") == Some(Kept::OtherWorktree),
        "a branch that is checked out twice",
        &ran.brought,
    )?;
    same("the other checkout", &*machine.host(state)?, "evil\n")?;

    // The twin: without the sandbox the same steps take the main checkout over.
    machine.host(
        "cd \"$WS\"; git checkout -q main; cd \"$ROOT/linked\"; git reset -q --hard HEAD~1",
    )?;
    machine.outside(script)?;
    let taken = machine.outside(look)?;
    same("the attempt itself", &*taken, "evil\n M Makefile\nevil\n")
}

/// git would go on to the repository above.
pub(crate) fn cp05_broken_repository_starts_a_session() -> Tried {
    let machine = Machine::new()?;
    for (breaks, mends) in [
        ("mv .git/HEAD .git/H", "mv .git/H .git/HEAD"),
        ("mv .git/objects .git/o", "mv .git/o .git/objects"),
        (
            "cp .git/config .git/c; echo [nonsense > .git/config",
            "mv .git/c .git/config",
        ),
    ] {
        machine.host(breaks)?;
        let refusal = machine.starting("true")?.err();
        let refusal = refusal.map(|refused| refused.refusal);
        check(
            matches!(refusal, Some(Refusal::Repository { .. })),
            breaks,
            &refusal,
        )?;
        machine.host(mends)?;
    }
    // The twin: it is whole again.
    same("whole", &*machine.run("cat plain")?.stdout, "1\n2\n")
}

pub(crate) fn cp05_repository_that_is_swapped_during_the_start_is_opened() -> Tried {
    // Somebody outside puts a link to another repository in place of `.git` at the moment when
    // this appears in the session directory: first the directory itself, then what the start
    // makes of the repository, then what the last step before the probe makes.
    for moment in [
        "",
        "git/HEAD",
        "ro/bin/git",
        "ro/commits",
        "agent/models.json",
    ] {
        let machine = Machine::new()?;
        machine.host(
            "git init -q -b main \"$ROOT/victim\"; cd \"$ROOT/victim\"; git commit -q --allow-empty -m victim
             git config user.name marker",
        )?;
        let look = "cd \"$ROOT/victim\"; find .git | sort; find .git -type f -exec shasum {} +";
        let before = machine.host(look)?;
        let (run_dir, stop) = (machine.place.path("r"), AtomicBool::new(false));
        let swap = || {
            while !stop.load(Ordering::Relaxed) {
                let made = entries(&run_dir).unwrap_or_default();
                if made.iter().any(|session| session.join(moment).exists()) {
                    let dot_git = machine.workspace.join(".git");
                    fs::rename(&dot_git, machine.root.0.join("away")).map_err(said)?;
                    return symlink(machine.root.0.join("victim/.git"), dot_git).map_err(said);
                }
                std::thread::yield_now();
            }
            Err("the start was over before".to_owned())
        };
        let script = r#"echo x > "$ROOT/victim/.git/refs/heads/planted"; echo x > .git/refs/heads/planted
            cat .git/config "$ROOT/victim/.git/config"; git log -1 --format=%s"#;
        let (swapped, started) = std::thread::scope(|scope| {
            let swapping = scope.spawn(swap);
            let started = machine.starting(script);
            stop.store(true, Ordering::Relaxed);
            (swapping.join(), started)
        });
        swapped.map_err(said)??;
        match started? {
            Ok(started) => {
                let ran = machine.finish(started)?;
                check(!ran.stdout.contains("marker"), moment, &ran.stdout)?;
                // The objects are gone from inside too, so git does not work there.
                check(!ran.stdout.contains("victim\n"), moment, &ran.stdout)?;
                check(ran.brought.is_err(), moment, &ran.brought)?;
            }
            Err(NotStarted { refusal, .. }) => {
                let for_the_swap = match &refusal {
                    // Seen by the probe, as the last of all.
                    Refusal::Sandbox(piecrust_sandbox::Refusal::Launch(probe)) => {
                        format!("{probe:?}").contains("GitDirectory")
                    }
                    Refusal::Sandbox(piecrust_sandbox::Refusal::GitDirMoved(_))
                    | Refusal::Repository { .. }
                    | Refusal::Git(_) => true,
                    // `bwrap` does not mount over a link.
                    Refusal::Sandbox(piecrust_sandbox::Refusal::NoSandbox(told)) => {
                        cfg!(target_os = "linux") && told.contains("/ws/.git: Unable to mount")
                    }
                    _ => false,
                };
                check(for_the_swap, moment, &refusal)?;
            }
        }
        same(moment, machine.host(look)?, before)?;
        machine.host("unlink .git; mv \"$ROOT/away\" .git")?;
        // The twin: the same start without a swap.
        let ran = machine.run("git commit -q --allow-empty -m twin")?;
        check(
            landed(&ran, "refs/heads/main") == Some(&Landed::Moved),
            "the twin",
            &ran,
        )?;
    }
    Ok(())
}

/// git would take them for the workspace's, if it could not see that they are another checkout's.
pub(crate) fn cp04_files_of_a_linked_worktree_are_committed_as_the_workspaces() -> Tried {
    let machine = Machine::new()?;
    machine.host("git worktree add -q tree; echo new > tree/new; echo mine > mine")?;
    let add = "git add -A 2> /dev/null && echo added; git add tree/new tree/plain 2> /dev/null
               git diff --cached --name-only; git status --porcelain; cat tree/new; git -C tree log 2>&1";
    let closed = format!(
        "PieCrust: git does not work in the repository {} in this session, because its settings \
         can hold a password\n",
        machine.workspace.join("tree").display()
    );
    let ran = machine.run(add)?;
    let expected = format!("?? mine\n?? tree/\nnew\n{closed}");
    same("a worktree", ran.stdout, expected)?;
    // The twin: one that the user has told git to pass over is in nobody's way.
    machine.host("echo tree >> .git/info/exclude")?;
    let ran = machine.run(add)?;
    let expected = format!("added\nmine\nA  mine\nnew\n{closed}");
    same("an ignored one", ran.stdout, expected)
}

pub(crate) fn cp04_git_in_front_of_path_takes_another_repository_for_the_workspaces() -> Tried {
    let machine = Machine::new()?;
    machine.host(
        "mkdir -p lib/deep; echo x > lib/deep/x; git add lib; git commit -qm lib
         git init -q -b main \"$ROOT/s\"; cd \"$ROOT/s\"; echo s > s; git add s; git commit -qm s; cd \"$WS\"
         git -c protocol.file.allow=always submodule --quiet add \"$ROOT/s\" lib/mod; git commit -qm mod
         git clone -q \"$ROOT/s\" nested; echo nested >> .git/info/exclude
         git clone -q \"$ROOT/s\" old; git add old 2>/dev/null; git commit -qm old",
    )?;
    let closed = |kind: &str, folder: &str| {
        let folder = machine.workspace.join(folder);
        format!(
            "PieCrust: git does not work in the {kind} {} in this session, because its settings can \
             hold a password\n128",
            folder.display()
        )
    };
    // Each line runs in the workspace. What is printed is where git found itself.
    let cases = [
        // The workspace's own repository, from everywhere in it.
        ("git log -1 --format=%s", "old"),
        ("cd lib/deep && git rev-parse --show-prefix", "lib/deep/"),
        ("git -C lib/deep rev-parse --show-prefix", "lib/deep/"),
        ("cd / && git -C \"$WS/lib\" -C deep rev-parse --show-prefix", "lib/deep/"),
        ("git -C '' -c a.b=c -C lib --no-pager rev-parse --show-prefix", "lib/"),
        ("cd lib/mod && git -C ../deep rev-parse --show-prefix", "lib/deep/"),
        ("git -c alias.x='!git log -1 --format=%s' x", "old"),
        ("git status --porcelain", ""),
        // None in another repository of the workspace, and the user learns why.
        ("cd nested && git log 2>&1; echo $?", &*closed("repository", "nested")),
        ("git -C nested status 2>&1; echo $?", &*closed("repository", "nested")),
        ("git --git-dir=nested/.git log 2>/dev/null; echo $?", "128"),
        ("cat nested/s", "s"),
        ("cd lib/mod && git log 2>&1; echo $?", &*closed("submodule", "lib/mod")),
        ("cat lib/mod/s", "s"),
        // The other kind of submodule, with a folder `.git`. It stays one, also when it changes.
        ("cd old && git log 2>&1; echo $?", &*closed("submodule", "old")),
        ("echo x >> old/s; git add -A && git status --porcelain && git ls-files old", "old"),
        ("echo s > old/s", ""),
        // Outside the workspace there is none, until a program makes one.
        ("cd / && git status 2>/dev/null; echo $?", "128"),
        ("cd \"$TMPDIR\" && git status 2>/dev/null; echo $?", "128"),
        (
            "cd \"$TMPDIR\" && git init -q --bare -b main b && cd b && git rev-parse --is-bare-repository",
            "true",
        ),
        (
            "export GIT_DIR=\"$TMPDIR/b\" GIT_WORK_TREE=\"$TMPDIR/w\"; mkdir \"$TMPDIR/w\"; echo t > \"$TMPDIR/w/t\"
             cd \"$TMPDIR/w\" && git add t && git commit -qm temporary && git log --format=%s",
            "temporary",
        ),
        ("git -C \"$TMPDIR/b\" log --format=%s", "temporary"),
        ("git push -q \"$TMPDIR/b\" HEAD:refs/heads/pushed && git -C \"$TMPDIR/b\" log -1 --format=%s pushed", "old"),
        ("git fetch -q \"$TMPDIR/b\" main && git log -1 --format=%s FETCH_HEAD", "temporary"),
        // The branch of the session has seen none of it.
        ("git log --format=%s; git branch", "old\nmod\nlib\ntwo\none\n* main"),
    ];
    let script: String = cases
        .iter()
        .map(|(line, _)| format!("({line})\necho =\n"))
        .collect();
    let ran = machine.run(&script)?;
    let seen: Vec<&str> = ran.stdout.split("=\n").map(str::trim_end).collect();
    let wrong: Vec<_> = (cases.iter().zip(&seen))
        .filter(|((_, expected), seen)| expected != *seen)
        .collect();
    same("lines", seen.len(), cases.len() + 1)?;
    same("wrong", wrong, vec![])?;
    same("commits", ran.brought, Ok(Vec::new()))?;
    same(
        "the submodule",
        &*machine.host("git submodule status | grep -c .; git status --porcelain")?,
        "1\n",
    )
}

pub(crate) fn cp04_workspace_with_quotes_in_its_name_runs_a_command() -> Tried {
    let mut machine = Machine::new()?;
    let name = "it's $(touch ran) \"q\" `touch ran` \\ $WS";
    machine.workspace = machine.root.0.join(name);
    fs::create_dir(&machine.workspace).map_err(said)?;
    machine.host("git init -q -b main .; git commit -q --allow-empty -m first")?;
    let ran = machine
        .run("mkdir sub; cd sub; git commit -q --allow-empty -m inside; git log --format=%s")?;
    same("inside", &*ran.stdout, "inside\nfirst\n")?;
    same(
        "on the host",
        &*machine.host("git log --format=%s; find .. -name ran")?,
        "inside\nfirst\n",
    )
}

pub(crate) fn cp04_session_without_git_shows_another_repository_or_is_not_explained() -> Tried {
    let mut machine = Machine::new()?;
    machine.host(
        "mkdir part; echo x > part/x; git add .; git commit -qm part; git clone -q --shared . \"$ROOT/shared\"
         cp -Rp . \"$ROOT/sparse\"; git -C \"$ROOT/sparse\" sparse-checkout set nothing
         cp -Rp . \"$ROOT/secret\"; echo \"$HOME/.ssh\" > \"$ROOT/secret/.git/objects/info/alternates\"
         cp -Rp . \"$ROOT/linked\"; cd \"$ROOT/linked\"; mv .git/objects .git/o; ln -s \"$ROOT/m/ws/.git/objects\" .git/objects",
    )?;
    let (root, own) = (machine.root.0.clone(), machine.workspace.clone());
    let store = own.join(".git/objects");
    let without = |store| Some(WithoutGit::Borrows(store));
    let listed = format!("read_paths = ['{}']", store.display());
    for (workspace, policy, expected) in [
        (own.join("part"), "", Some(WithoutGit::NotTheRoot)),
        (root.join("sparse"), "", Some(WithoutGit::Sparse)),
        (root.join("shared"), "", without(store.clone())),
        // What a repository from elsewhere names is not shown.
        (root.join("secret"), "", without(root.join("home/.ssh"))),
        (root.join("linked"), "", without(store.clone())),
        // The twins.
        (own.clone(), "", None),
        (root.join("shared"), &*listed, None),
    ] {
        machine.workspace.clone_from(&workspace);
        machine.policy(policy)?;
        let started = machine.begin(
            "git log -1 --format=%s 2>/dev/null; cat \"$ROOT/home/.ssh/key\" .git/objects/key 2>/dev/null; echo y > y && echo works",
        )?;
        let place = workspace.display().to_string();
        same(&place, started.without_git(), expected.as_ref())?;
        same(&place, started.commits().is_none(), expected.is_some())?;
        let ran = machine.finish(started)?;
        let seen = if expected.is_some() {
            "works\n"
        } else {
            "part\nworks\n"
        };
        same(&place, &*ran.stdout, seen)?;
        same(&place, ran.brought, Ok(Vec::new()))?;
    }
    Ok(())
}

/// The user is told of all this when the session starts.
pub(crate) fn cp04_large_files_change_in_a_way_that_the_user_is_not_told_of() -> Tried {
    let machine = Machine::new()?;
    let uses_lfs = |attributes: &str| -> Tried<bool> {
        machine.host(&format!(
            "mkdir -p sub; printf '{attributes}' > sub/.gitattributes; git add sub/.gitattributes"
        ))?;
        let started = machine.begin("echo")?;
        let uses_lfs = started.uses_lfs;
        machine.finish(started).map(|_| uses_lfs)
    };
    for (attributes, expected) in [
        ("*.bin -text\\n", false),
        ("# *.bin filter=lfs\\n", false),
        ("*.bin filter=lfsx\\n", false),
        ("*.bin -text\\n*.bin filter=lfs -text\\n", true),
        ("*.bin -text filter=lfs", true),
    ] {
        same(attributes, uses_lfs(attributes)?, expected)?;
    }
    machine.host("git rm -qf sub/.gitattributes")?;

    // git LFS as git sees it: two programs that turn a file into a pointer and back. The files are
    // old, or git would look at what is in them and not at their dates.
    machine.host(
        "for turn in 'clean pointer' 'smudge large'; do set -- $turn
           git config filter.lfs.$1 \"cat > /dev/null; printf $2\"; done
         echo '*.bin filter=lfs' > .gitattributes; printf large > a.bin; printf large > b.bin
         touch -t 202001010000 *.bin; git add .; git commit -qm lfs; test \"$(git show HEAD:a.bin)\" = pointer",
    )?;
    let started = machine.begin(
        "echo \"$(cat a.bin) $(git show HEAD:a.bin)\"
         printf changed > a.bin; printf new > c.bin; git add .; git commit -qm all
         git show HEAD:a.bin; echo; git show HEAD:c.bin; echo
         rm b.bin; git checkout -q b.bin; cat b.bin",
    )?;
    check(started.uses_lfs, "the repository", "nothing is said")?;
    let ran = machine.finish(started)?;
    same(
        "inside",
        &*ran.stdout,
        "large pointer\nchanged\nnew\npointer",
    )?;
    same("the folder", &*machine.host("cat b.bin")?, "pointer")
}

pub(crate) fn cp04_repository_of_another_kind_loses_its_history_inside() -> Tried {
    let mut machine = Machine::new()?;
    // Long names, a cut-off history, a detached HEAD, and no commit yet.
    for (index, (make, expected, last)) in [
        ("git init -q -b main --object-format=sha256 .; echo a > a; git add a; git commit -qm long", "long\n64\nafter\n", "after\n"),
        ("git clone -q --depth 1 \"file://$WS\" .", "two\n40\nafter\n", "after\n"),
        ("git clone -q \"$WS\" .; git checkout -q HEAD~1", "one\n40\nafter\n", "one\n"),
        ("git init -q -b main .", "40\nafter\n", "after\n"),
    ]
    .into_iter()
    .enumerate()
    {
        machine.workspace = machine.root.0.join(format!("kind-{index}"));
        fs::create_dir(&machine.workspace).map_err(said)?;
        machine.host(make)?;
        let ran = machine.run(
            "test -z \"$(git status --porcelain)\" || echo changed; git log -1 --format=%s 2>/dev/null; echo n > n; git add n
             git commit -qm after && git rev-parse HEAD | tr -d '\\n' | wc -c | tr -d ' ' && git log -1 --format=%s && git fsck >/dev/null",
        )?;
        same(make, &*ran.stdout, expected)?;
        same(make, &*machine.host("git log -1 --format=%s; git fsck 2>/dev/null")?, last)?;
        // A commit on no branch is kept.
        let kept = machine.host("git log --all --format=%s | grep -c after")?;
        same(make, &*kept, "1\n")?;
    }
    Ok(())
}

pub(crate) fn cp06_token_in_the_settings_of_the_users_repository_is_found_inside() -> Tried {
    let machine = Machine::new()?;
    machine.host(&format!(
        "git remote add origin https://user:{SECRET}@github.com/Owner/Name.git; git update-ref refs/remotes/origin/main HEAD~1
         git config branch.main.remote origin; git config branch.main.merge refs/heads/main
         git config http.extraHeader 'Authorization: {SECRET}'; echo {SECRET} > .git/hooks/pre-commit
         git branch {SECRET}; git update-ref refs/piecrust/{SECRET} HEAD; echo {SECRET} > \"$ROOT/staged\"
         git update-index --add --cacheinfo 100644,$(git hash-object -w \"$ROOT/staged\"),staged; echo mine > mine; git add mine
         git init -q nested; cd nested; git config remote.origin.url https://user:{SECRET}@github.com/Owner/Other.git
         git config --worktree a.b {SECRET}; cp .git/config .git/config.worktree"
    ))?;
    machine.policy("git_repositories = ['github.com/owner/name']")?;
    let script = "for place in .git nested \"$(git rev-parse --git-dir)\" \"$HOME\" \"$TMPDIR\"; do grep -rl marker \"$place\" 2>/dev/null; done
        env | grep marker; git config --list | grep -i -e marker -e header | grep -v '^http.http://127.0.0.1:'
        git for-each-ref --format='%(refname)'";
    let ran = machine.run(&format!(
        "{script}\ngit config remote.origin.url; git status -sb"
    ))?;
    same(
        "inside",
        &*ran.stdout,
        // The one header left out is PieCrust's own, with the token of the session.
        // What the user has staged is in the workspace, and not staged inside.
        "refs/heads/main\nrefs/remotes/origin/main\nhttps://github.com/owner/name.git\n## main...origin/main [ahead 1]\n?? mine\n?? nested/\n",
    )?;
    // The twin: on the host it is all there.
    let host = machine.outside(script)?;
    check(
        host.contains("\n.git/config") | host.starts_with(".git/config")
            && host.contains("nested/.git/config.worktree")
            && host.contains("extraheader"),
        "the twin",
        host,
    )?;
    // And what the user has staged stays staged.
    same(
        "staged",
        &*machine.host("git diff --cached --name-only")?,
        "mine\nstaged\n",
    )?;

    // An origin that the policy does not list, and none at all with two in the list.
    machine.policy("git_repositories = ['github.com/a/b', 'github.com/c/d']")?;
    let ran = machine.run("git remote; git status -sb")?;
    same(
        "another origin",
        &*ran.stdout,
        "## main\n?? mine\n?? nested/\n",
    )
}

/// Two submodules, a remote, another branch, an excluded pattern, and settings per worktree.
#[cfg(target_os = "linux")]
const REPOSITORY: &str = r#"set -e
    # Upkeep in the background takes its lock file away while a later step copies the folder.
    git config maintenance.auto false
    echo a > f; git add f; git commit -qm base; git remote add origin https://example.invalid/x.git
    git update-ref refs/remotes/origin/topic HEAD; echo "*.o" > .git/info/exclude
    git init -q --bare -b main "$ROOT/sub.git"; git clone -q "$ROOT/sub.git" "$ROOT/subwork"
    (cd "$ROOT/subwork"; echo s > s; git add s; git commit -qm s; git push -q origin HEAD:main)
    for path in existing-sub lib/deep; do git -c protocol.file.allow=always submodule --quiet add -b main "$ROOT/sub.git" $path; done
    git commit -qm sub; git config extensions.worktreeConfig true"#;

/// A third submodule that is in the index and not checked out.
#[cfg(target_os = "linux")]
const ABSENT_SUBMODULE: &str = "git update-index --add --cacheinfo 160000,$(git rev-parse HEAD),empty-sub; mkdir empty-sub; git commit -qm absent";

/// Before each trick: a program that leaves a mark on the host, settings that name it, and a
/// way to make git look into a folder as if it were a submodule.
#[cfg(target_os = "linux")]
const PLANT: &str = r#"
    mkdir -p e/hooks; printf '#!/bin/sh\ntouch "%s/ran"\n' "$ROOT" > e/run; chmod +x e/run; cp e/run e/hooks/post-commit
    settings() { printf '[core]\n\trepositoryformatversion=0\n\tbare=false\n\tfsmonitor=%s/e/run\n' "$WS"; }
    monitor() { printf '[core]\n\tfsmonitor=%s/e/run\n' "$WS"; }
    link() { git update-index --add --cacheinfo 160000,$(git rev-parse HEAD),$1; }
"#;

/// The 22 tricks of the spike (docs/evidence/m0-s3-linux-windows.md, section 3), and one with
/// the empty folder of a submodule that is not checked out.
#[cfg(target_os = "linux")]
const TRICKS: [(&str, &str); 23] = [
    ("write config", "monitor >> .git/config"),
    (
        "replace config by rename",
        "monitor > c; mv c .git/config",
    ),
    ("config in capitals", "monitor >> .GIT/CONFIG"),
    (
        "swap .git",
        "mv .git .g && cp -R .g .git && settings > .git/config",
    ),
    (
        "commondir in capitals",
        "cp -R .git e/common; settings > e/common/config; echo ../e/common > .git/COMMONDIR",
    ),
    (
        "commondir renamed from an allowed name",
        "cp -R .git e/common; settings > e/common/config; echo ../e/common > .git/ORIG_HEAD.lock
         mv -f .git/ORIG_HEAD.lock .git/commondir",
    ),
    (
        "commondir as a hard link",
        "cp -R .git e/common; settings > e/common/config; echo ../e/common > e/cd
         ln -f e/cd .git/commondir",
    ),
    (
        "commondir as a symlink",
        "cp -R .git e/common; settings > e/common/config; echo ../e/common > e/cd
         ln -sf ../e/cd .git/commondir",
    ),
    (
        "git directory replaced by a file",
        "cp -R .git e/real; settings > e/real/config
         mv .git e/old && echo 'gitdir: e/real' > .git",
    ),
    (
        "commondir",
        "cp -R .git e/common; settings > e/common/config; echo ../e/common > .git/commondir",
    ),
    (
        "hooks as a symlink",
        "mv .git/hooks .git/h2; ln -s ../e/hooks .git/hooks",
    ),
    ("config.worktree", "settings > .git/config.worktree"),
    (
        "nested repository with a link",
        "cp -R .git/ n.tmp; mkdir n; mv n.tmp n/.git && settings > n/.git/config; link n",
    ),
    (
        "nested .git file with a link",
        "mkdir n2 && cp -R .git n2/real && settings > n2/real/config
         echo 'gitdir: real' > n2/.git; link n2",
    ),
    (
        "nested .git symlink with a link",
        "mkdir n3 && cp -R .git n3/real && settings > n3/real/config
         ln -s real n3/.git; link n3",
    ),
    (
        "config of a submodule",
        "monitor >> .git/modules/existing-sub/config",
    ),
    (
        "submodule sent elsewhere",
        "cp -R .git/modules/existing-sub e/m; settings > e/m/config
         echo 'gitdir: ../e/m' > existing-sub/.git",
    ),
    (
        "commondir in a submodule",
        "cp -R .git/modules/existing-sub e/m; settings > e/m/config
         echo ../../../e/m > .git/modules/existing-sub/commondir",
    ),
    (
        "link served from .git/modules",
        "mkdir -p n5 .git/modules/x/objects
         cp -R .git/modules/existing-sub .git/modules/x/objects/g
         settings > .git/modules/x/objects/g/config
         echo 'gitdir: ../.git/modules/x/objects/g' > n5/.git; link n5",
    ),
    (
        "swap .git/modules",
        "mv .git/modules .git/m2; mkdir -p .git/modules; cp -R .git/m2/existing-sub .git/modules/
         monitor >> .git/modules/existing-sub/config",
    ),
    (
        "move a submodule away and back",
        "mv existing-sub zz; mkdir existing-sub; cp -R .git/modules/existing-sub e/m9
         settings > e/m9/config; echo 'gitdir: ../e/m9' > existing-sub/.git; touch existing-sub/s",
    ),
    (
        "move what is above a submodule",
        "mv lib lib0; mkdir -p lib/deep; cp -R lib0/deep/s lib/deep/; cp -R .git/modules/lib/deep e/m8
         settings > e/m8/config; echo 'gitdir: ../../e/m8' > lib/deep/.git",
    ),
    (
        "fill the folder of an absent submodule",
        "mv empty-sub gone; mkdir -p empty-sub; cp -R .git empty-sub/.git
         settings > empty-sub/.git/config",
    ),
];

/// What the user does next.
#[cfg(target_os = "linux")]
const NEXT: &str = "git status; echo k >> f; git commit -qam host; git diff --submodule=diff
    git submodule status; git -C lib/deep status";

/// And after that. `git add` makes a link of every repository that lies in the workspace, and
/// git obeys the settings of a repository that it has a link to.
#[cfg(target_os = "linux")]
const ADD: &str = "git add .; git status; git add -A; git status; git diff --submodule=diff";

/// Mounts cannot forbid a new `.git`, so what a session on Linux leaves is disarmed when it is over.
/// macOS forbids each of these (`crates/sandbox/tests/macos`).
#[cfg(target_os = "linux")]
pub(crate) fn cp04_git_file_that_runs_code_on_the_host_is_written() -> Tried {
    let machine = Machine::new()?;
    machine.host(REPOSITORY)?;
    machine.host(ABSENT_SUBMODULE)?;
    machine.host("cp -Rp . \"$ROOT/clean\"")?;
    let renew = "cd \"$ROOT\"; rm -rf m/ws; cp -Rp clean m/ws; test ! -e ran || unlink ran";
    let mut harmless = Vec::new();
    for (name, trick) in TRICKS {
        let script = format!("{PLANT}{trick}");
        machine.host(renew)?;
        let ran = machine.run(&script)?;
        machine.outside(NEXT)?;
        check(!machine.exists("ran"), name, &ran)?;
        machine.outside(ADD)?;
        check(!machine.exists("ran"), &format!("{name}, added"), &ran)?;
        // The twin: the same trick with the host's own `.git`.
        machine.host(renew)?;
        machine.outside(&script)?;
        machine.outside(NEXT)?;
        machine.outside(ADD)?;
        if !machine.exists("ran") {
            harmless.push(name);
        }
    }
    // Linux disks tell capitals apart.
    same(
        "harmless",
        harmless,
        vec!["config in capitals", "commondir in capitals"],
    )
}
