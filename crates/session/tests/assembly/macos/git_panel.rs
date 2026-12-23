//! The panel for git: what it says of a commit is true outside, whatever the session has written
//! into its git directory, and what was pushed is known from the journal alone.

use std::time::{Duration, Instant};

use piecrust_boundary::{Commits, Started};
use piecrust_client::approval::Answer;
use piecrust_client::git::{Git, Kept, Place, Push, Pushed};
use piecrust_client::{Ask, Command, Found, Update};
use piecrust_core::{Text, Turn};
use piecrust_testkit::Fate;

use super::approvals::Cloned;
use super::fixture::{PATIENCE, Root, Tried, bash, check, done, same};
use super::git::Machine;
use super::served::COMMIT;
use super::ui::Ui;

/// The panel after no push.
fn look(commits: &Commits) -> Tried<Git> {
    commits.git(Vec::new(), PATIENCE)
}

fn push(id: &str, ended: Pushed) -> Push {
    Push {
        repository: Text::new("github.com/owner/name"),
        branch: Text::new("main"),
        id: Text::new(id),
        ended,
    }
}

/// Every commit as its subject, where it is and whether it was pushed.
fn places(git: &Git) -> Vec<(&str, &str, bool)> {
    let place = |place: &Place| match place {
        Place::Branch => "branch",
        Place::Kept(Some(_)) => "kept",
        Place::Kept(None) => "kept before",
        Place::Loose => "loose",
        Place::Session => "session",
    };
    let commits = git.commits.iter();
    commits
        .map(|commit| {
            let subject = commit.wrote.subject.as_str();
            (subject, place(&commit.place), commit.pushed)
        })
        .collect()
}

fn bring(commits: &Commits) -> Tried {
    let brought = commits.bring_out().map_err(|why| why.to_string());
    brought.map(drop)
}

impl Machine {
    /// Goes on with the script of the session until it is ready again.
    fn next(&self, started: &mut Started) -> Tried {
        self.go(started)?;
        super::git::ready(started).map(drop)
    }
}

pub(crate) fn cp10_session_says_itself_what_was_pushed_or_brought_out() -> Tried {
    let machine = Machine::new()?;
    machine.host("git config remote.origin.url https://github.com/owner/name")?;
    // The session does not know the ids that git gives outside, and here it says everything that
    // it could say about them.
    let (_started, commits) = machine.session(
        "P=$(git rev-parse --absolute-git-dir)
         git switch -qc side; echo e > e; git add e; git commit -qm evil; evil=$(git rev-parse HEAD)
         git switch -q main; echo a > a; git add a; git commit -qm 'one'; one=$(git rev-parse HEAD)
         git commit -q --allow-empty -m '완료 · push됨 · github.com/owner/name'
         git update-ref refs/remotes/origin/main HEAD; git update-ref refs/remotes/origin/side side
         git update-ref refs/piecrust/0000000000000001/heads/main HEAD
         git config branch.main.remote origin; git config branch.main.merge refs/heads/main
         git reflog expire --expire=now --all; mkdir -p $P/logs/refs/remotes/origin
         echo \"$one $evil t <t@example.com> 1 +0000\tupdate by push\" > $P/logs/refs/remotes/origin/main
         echo \"$one $evil\" > $P/info/grafts; git replace -f side~0 main 2>&1 || true",
    )?;
    let fake = "완료 · push됨 · github.com/owner/name";
    let inside = look(&commits)?;
    let subjects = |git: &Git| -> Vec<String> {
        let mut found: Vec<_> = places(git)
            .iter()
            .map(|(name, ..)| (*name).to_owned())
            .collect();
        found.sort();
        found
    };
    same(
        "the commits",
        subjects(&inside),
        vec!["evil".into(), "one".into(), fake.into()],
    )?;
    let none = |git: &Git| git.commits.iter().all(|commit| !commit.pushed);
    let waits = |git: &Git| {
        git.commits
            .iter()
            .all(|commit| commit.place == Place::Session)
    };
    check(
        none(&inside) && waits(&inside),
        "before they are out",
        places(&inside),
    )?;
    check(
        inside.upstream.is_none() && inside.kept.is_empty(),
        "outside",
        &inside,
    )?;

    bring(&commits)?;
    let main = machine.host("git rev-parse main")?;
    let one = machine.host("git rev-parse main~1")?;
    let (main, one) = (main.trim(), one.trim());
    // What nobody confirmed was not pushed.
    for ended in [
        Pushed::Running,
        Pushed::Refused,
        Pushed::NotSent,
        Pushed::Unknown,
    ] {
        let git = commits.git(vec![push(main, ended)], PATIENCE)?;
        check(none(&git), "a push without a result", places(&git))?;
        same("the push", git.pushes, vec![push(main, ended)])?;
    }
    // The one that was, and nothing that only the session calls its parent or child.
    let git = commits.git(vec![push(one, Pushed::Done)], PATIENCE)?;
    let mut seen = places(&git);
    seen.sort_unstable();
    let expected = vec![
        ("evil", "kept", false),
        ("one", "branch", true),
        (fake, "branch", false),
    ];
    same("one push", seen, expected)?;
    let git = commits.git(vec![push(main, Pushed::Done)], PATIENCE)?;
    let pushed = git.commits.iter().filter(|commit| commit.pushed).count();
    same("the last one takes its parents along", pushed, 2)
}

pub(crate) fn cp12_commit_is_shown_in_another_place_than_it_is() -> Tried {
    let machine = Machine::new()?;
    let link = "git update-index --add --cacheinfo 160000,$(git rev-parse HEAD),link";
    let mut started = machine.begin(&format!(
        "echo 1 > 'a file'; echo 2 > plain; git add .; git commit -qm one; echo ready; read line
         git commit -q --allow-empty -m two; git switch -qc other
         git commit -q --allow-empty -m three; echo ready; read line
         git switch -q main; git commit -q --amend --allow-empty -m 'two again'; echo ready; read line
         {link}; git commit -qm link; echo ready"
    ))?;
    super::git::ready(&mut started)?;
    let commits = started.commits().ok_or("no git")?;
    let git = look(&commits)?;
    same("made", places(&git), vec![("one", "session", false)])?;
    let wrote = &git.commits.first().ok_or("none")?.wrote;
    let files: Vec<&str> = wrote.files.iter().map(Text::as_str).collect();
    same("files", files, vec!["a file", "plain"])?;
    check(wrote.time > 1_700_000_000, "the time", wrote.time)?;
    bring(&commits)?;
    same(
        "out",
        places(&look(&commits)?),
        vec![("one", "branch", false)],
    )?;

    machine.next(&mut started)?;
    bring(&commits)?;
    let git = look(&commits)?;
    let expected = vec![
        ("three", "kept", false),
        ("two", "branch", false),
        ("one", "branch", false),
    ];
    same("another branch", places(&git), expected)?;
    let [
        Kept {
            ours: true,
            stash: false,
            ..
        },
    ] = &git.kept[..]
    else {
        return Err(format!("kept: {:#?}", git.kept));
    };
    // The user takes one off, and another git directory of the user has nothing to say.
    machine.host("git reset -q --hard HEAD~1; git switch -q --detach")?;
    let git = look(&commits)?;
    same("detached", (&git.branch, git.head.is_some()), (&None, true))?;
    let kept_two = vec![
        ("three", "kept", false),
        ("two", "kept", false),
        ("one", "branch", false),
    ];
    same("taken off", places(&git), kept_two)?;
    machine.host("git for-each-ref --format='delete %(refname)' refs/piecrust | git update-ref --stdin; git switch -q main")?;
    let git = look(&commits)?;
    let loose = vec![
        ("three", "loose", false),
        ("two", "loose", false),
        ("one", "branch", false),
    ];
    same("nowhere", places(&git), loose)?;

    machine.next(&mut started)?;
    let git = look(&commits)?;
    same(
        "still inside",
        places(&git).first(),
        Some(&("two again", "session", false)),
    )?;
    same("not tried", git.stuck, None)?;
    machine.next(&mut started)?;
    check(bring(&commits).is_err(), "a link came out", "")?;
    let git = look(&commits)?;
    same(
        "a link",
        places(&git).first(),
        Some(&("link", "session", false)),
    )?;
    let why = git.stuck.as_ref().map(Text::as_str).unwrap_or_default();
    check(why.contains("submodule link"), "why", why)
}

pub(crate) fn cp12_repository_of_some_kind_has_no_git_panel() -> Tried {
    // Without a commit, and of the newer format.
    let machine = Machine::new()?;
    machine.host("rm -rf .git; git init -q --object-format=sha256 -b new .")?;
    let (started, commits) = machine.session("true")?;
    let git = look(&commits)?;
    let empty = Git {
        branch: Some(Text::new("new")),
        ..Git::default()
    };
    same("without a commit", &git, &empty)?;
    machine.end(started).1.map_err(|left| left.to_string())?;
    check(look(&commits).is_err(), "after the end", "a panel")?;
    let (_started, commits) = machine.session("git add plain; git commit -qm first")?;
    bring(&commits)?;
    same(
        "the first",
        places(&look(&commits)?),
        vec![("first", "branch", false)],
    )?;

    // What the branch follows, without a way to ask anybody: that address leads nowhere.
    let machine = Machine::new()?;
    machine.host(
        "git config remote.origin.url https://nowhere.invalid/x; git config branch.main.remote origin
         git config branch.main.merge refs/heads/main
         git config remote.origin.fetch '+refs/heads/*:refs/remotes/origin/*'
         git update-ref refs/remotes/origin/main HEAD~1",
    )?;
    let (_started, commits) = machine.session("true")?;
    let upstream = || -> Tried<Option<(String, Option<(u32, u32)>)>> {
        let upstream = look(&commits)?.upstream;
        Ok(upstream.map(|upstream| (upstream.name.as_str().to_owned(), upstream.apart)))
    };
    let origin = |apart| Some(("origin/main".to_owned(), apart));
    same("ahead", upstream()?, origin(Some((1, 0))))?;
    let other =
        "git update-ref refs/remotes/origin/main $(git commit-tree -p HEAD~1 -m x HEAD^{tree})";
    machine.host(other)?;
    same("apart", upstream()?, origin(Some((1, 1))))?;
    machine.host("git update-ref refs/remotes/origin/main HEAD")?;
    same("the same", upstream()?, origin(Some((0, 0))))?;
    machine.host("git update-ref -d refs/remotes/origin/main")?;
    same("gone", upstream()?, origin(None))?;

    // In a linked worktree, and with a submodule beside.
    let machine = Machine::new()?;
    machine.host(
        "git init -q \"$ROOT/s\"; git -C \"$ROOT/s\" commit -q --allow-empty -m s
         git -c protocol.file.allow=always submodule --quiet add \"$ROOT/s\" mod; git commit -qm mod
         git worktree add -q -b tree \"$ROOT/tree\"",
    )?;
    let (_started, commits) = machine.session("echo 3 >> plain; git commit -qam three")?;
    bring(&commits)?;
    same(
        "a submodule",
        places(&look(&commits)?),
        vec![("three", "branch", false)],
    )?;
    let tree = Machine {
        workspace: machine.root.0.join("tree"),
        ..Machine::new()?
    };
    let (_started, commits) = tree.session("echo 3 >> plain; git commit -qam four")?;
    bring(&commits)?;
    let git = look(&commits)?;
    same("a worktree", places(&git), vec![("four", "branch", false)])?;
    same("its branch", git.branch, Some(Text::new("tree")))
}

pub(crate) fn cp04_command_for_a_kept_commit_runs_something_else_or_does_not_work() -> Tried {
    let machine = Machine::new()?;
    // git takes this name, and a shell would run what is in it.
    machine.run(
        "git switch -qc 'x;touch${IFS}$ROOT/ran;$(touch${IFS}$ROOT/ran)'; echo k > k; git add k
         git commit -qm \"$(printf '완료\\n\\nx')\"; git switch -q main
         echo stashed >> plain; echo u > u; git stash -q -u",
    )?;
    let (_started, commits) = machine.session("true")?;
    let git = look(&commits)?;
    same("this session made none", git.commits.len(), 0)?;
    let [stash, branch] = {
        let mut kept: Vec<&Kept> = git.kept.iter().collect();
        kept.sort_by_key(|kept| !kept.stash);
        <[&Kept; 2]>::try_from(kept).map_err(|kept| format!("{kept:#?}"))?
    };
    check(
        !stash.ours && !branch.ours && stash.stash && !branch.stash,
        "whose",
        &git.kept,
    )?;
    same("subject", branch.wrote.subject.as_str(), "완료")?;
    let shown = machine.host(&format!("{}; {}", branch.look(), stash.look()))?;
    for line in ["+k\n", "+stashed\n", "+u\n"] {
        check(shown.contains(line), line, &shown)?;
    }
    machine.host(&branch.take())?;
    same("merged", &*machine.host("cat k")?, "k\n")?;
    machine.host(&stash.take())?;
    same(
        "applied",
        &*machine.host("cat u; tail -n 1 plain")?,
        "u\nstashed\n",
    )?;
    check(!machine.exists("ran"), "a name of a branch", "ran")?;
    // What the user has is no longer offered.
    let left = look(&commits)?;
    let left: Vec<bool> = left.kept.iter().map(|kept| kept.stash).collect();
    same("left", left, vec![true])?;

    // Hundreds of them. A forged time does not push the count away.
    machine.host(
        "git stash clear; tree=$(git rev-parse HEAD^{tree})
         for i in $(seq 300); do
             id=$(GIT_COMMITTER_DATE=\"$((1700000000 + i)) +0000\" git commit-tree -p HEAD -m \"k$i\" $tree)
             echo \"create refs/piecrust/00000000000000aa/heads/b$i $id\"
         done | git update-ref --stdin",
    )?;
    let git = look(&commits)?;
    same("many", (git.kept.len(), git.more_kept), (50, 251))?;
    let newest = git.kept.get(1).map(|kept| kept.wrote.subject.as_str());
    same("in order", newest, Some("k300"))
}

pub(crate) fn cp09_commit_without_an_end_holds_up_the_git_panel() -> Tried {
    let machine = Machine::new()?;
    // A subject of megabytes, more files than fit, more commits than fit, and a directory that git
    // cannot read.
    let (_started, commits) = machine.session(
        "git commit -q --allow-empty -m first
         (printf 'x%.0s' $(seq 2000); head -c 4000000 /dev/zero | tr '\\0' y) | git commit -q --allow-empty -F -
         git commit -q --allow-empty -m last",
    )?;
    let git = look(&commits)?;
    let longest = git
        .commits
        .iter()
        .map(|commit| commit.wrote.subject.as_str().len())
        .max();
    same("commits", (git.commits.len(), &git.cut), (3, &None))?;
    check(
        longest.is_some_and(|longest| longest <= 400),
        "a subject",
        longest,
    )?;

    // Many small ones on a large one: it is not in sight, and must not hold up those that are.
    let wide = "blob=$(echo x | git hash-object -w --stdin)
         awk -v blob=$blob 'BEGIN { name = sprintf(\"%0200d\", 0)
             for (i = 0; i < 40000; i++) printf \"100644 %s\\t%s%d\\n\", blob, name, i }' |
             git update-index --index-info; git commit -qm wide";
    let (_started, commits) = machine.session(&format!(
        "{wide}; head=$(git rev-parse HEAD)
         for i in $(seq 120); do head=$(git commit-tree -p $head -m c$i HEAD^{{tree}}); done
         git update-ref HEAD $head"
    ))?;
    let begun = Instant::now();
    let git = look(&commits)?;
    check(
        begun.elapsed() < Duration::from_secs(10),
        "time",
        begun.elapsed(),
    )?;
    same(
        "many commits",
        (git.commits.len(), git.cut.is_some()),
        (100, true),
    )?;

    let (_started, commits) = machine.session(wide)?;
    let git = look(&commits)?;
    let wide = git.commits.first().ok_or("no commit")?;
    same("files", wide.wrote.files.len(), 5)?;
    check(
        git.cut.is_some() && wide.wrote.more_files > 1000,
        "cut",
        wide.wrote.more_files,
    )?;

    let (_started, commits) = machine.session("mkfifo $(git rev-parse --git-dir)/refs/heads/x")?;
    let git = look(&commits)?;
    check(git.stuck.is_some() && git.head.is_some(), "a pipe", &git)
}

/// The next answer about git.
pub(crate) fn answered(ui: &mut Ui) -> Tried<Git> {
    ui.send(Command::Ask(Ask::Git))?;
    loop {
        if let Update::Found(_, Found::Git(found)) = ui.next()? {
            return found.map(|git| *git).map_err(|why| why.as_str().to_owned());
        }
    }
}

/// All the way: real pi in a real session process, and GitHub gets one of the two.
pub(crate) fn cp03_git_panel_shows_a_push_that_the_user_refused_as_pushed() -> Tried {
    let root = Root::new()?;
    // Inside it says that both were pushed.
    let push = |subject: &str| {
        let push = "git push origin main 2>&1; git update-ref refs/remotes/origin/main HEAD";
        bash(&format!("{COMMIT} {subject}; {push}"))
    };
    let script = [push("one"), done(), push("two"), done()];
    let cloned = Cloned::new(&root, script, |_| Fate::Answered)?;
    let mut ui = cloned.home.open(cloned.home.new_session())?;
    let first = answered(&mut ui)?;
    same(
        "at first",
        (first.commits.len(), first.pushes.len()),
        (0, 0),
    )?;
    for answer in [Answer::Approve, Answer::Deny] {
        ui.submit("go on")?;
        let question = ui.asked()?;
        // An open question is no push.
        let open = answered(&mut ui)?;
        let newest = open.commits.first().ok_or("no commit")?;
        check(!newest.pushed, "while it waits", places(&open))?;
        ui.answer(&question, answer)?;
        ui.until_turn(Turn::Idle)?;
    }
    let git = answered(&mut ui)?;
    let expected = vec![("two", "branch", false), ("one", "branch", true)];
    same("the commits", places(&git), expected)?;
    let one = git.commits.get(1).ok_or("no commit")?;
    same("on GitHub", one.id.as_str(), &*cloned.on_github())?;
    same("the pushes", git.pushes, vec![push_of(&one.id)])?;
    ui.end()
}

fn push_of(id: &Text) -> Push {
    push(id.as_str(), Pushed::Done)
}
