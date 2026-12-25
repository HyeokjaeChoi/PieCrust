//! CP-04 where the commits of a session come out: they bring no program, no setting and no link
//! with them, never cost the user anything that is not committed, and are never lost.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use piecrust_boundary::{
    Brought, Commits, Kept, Landed, Left, NotBrought, Refusal, Started, Stays,
};
use piecrust_core::Item;

use super::cp08::announced;
use super::fixture::{Place, Root, Tried, bash, check, done, entries, on_runtime, said, same};
use super::git::{IDENTITY, Machine, SECRET, landed, ready};

impl Machine {
    /// Runs a script inside to its end. The session is still there, and so are its commits.
    pub(crate) fn session(&self, script: &str) -> Tried<(Started, Commits)> {
        let mut started = self.begin(&format!("{script}\necho ready"))?;
        ready(&mut started)?;
        let commits = started.commits().ok_or("no git")?;
        Ok((started, commits))
    }

    /// The commit that the host has under this name.
    fn commit(&self, name: &str) -> Tried<String> {
        let commit = self.host(&format!("git rev-parse {name}"))?;
        Ok(commit.trim().to_owned())
    }
}

fn bring_out(commits: &Commits) -> Tried<Vec<Brought>> {
    commits.bring_out().map_err(|error| error.to_string())
}

/// Whether the one branch that was brought is the user's, and moved.
fn moved(brought: &[Brought]) -> bool {
    matches!(brought, [only] if only.landed == Landed::Moved)
}

/// Where the one branch that was brought is kept, and why it did not move.
fn kept(commits: &Commits) -> Tried<(String, Kept)> {
    let brought = bring_out(commits)?;
    if let [only] = brought.as_slice()
        && let Landed::Kept { reference, because } = &only.landed
    {
        return Ok((reference.clone(), because.clone()));
    }
    Err(said(brought))
}

pub(crate) fn cp04_commit_of_the_session_does_not_reach_the_users_branch() -> Tried {
    let machine = Machine::new()?;
    let mut started = machine.begin(
        "read line; echo 1 > one; git add one; git commit -qm one; echo ready; read line
         echo changed > plain; git rm -q -f one; git commit -qam two; echo ready; read line",
    )?;
    let commits = started.commits().ok_or("no git")?;
    same("nothing new", bring_out(&commits)?, vec![])?;
    machine.go(&mut started)?;
    ready(&mut started)?;
    let state = "git log --format=%s; git status --porcelain";
    let expect = |script: &str, log: &str| -> Tried {
        let brought = bring_out(&commits)?;
        let commit = machine.commit("HEAD")?;
        let branch = "refs/heads/main".to_owned();
        let landed = Landed::Moved;
        same(
            script,
            brought,
            vec![Brought {
                branch,
                commit,
                landed,
            }],
        )?;
        same(script, &*machine.host(state)?, log)?;
        same("said once", bring_out(&commits)?, vec![])
    };
    // Twice while the session runs, once at its end.
    expect("first", "one\ntwo\none\n")?;
    machine.go(&mut started)?;
    ready(&mut started)?;
    expect("second", "two\none\ntwo\none\n")?;
    let (_, brought) = machine.end(started);
    same("at the end", brought, Ok(vec![]))?;
    // Nothing is left of the way there, and the way back is in the user's reflog.
    let left = machine.host(
        "git fsck; git for-each-ref --format='%(refname)'; git log -1 --format=%s HEAD@{2}; ls -d \"$ROOT\"/m/r/*/ 2>/dev/null || true",
    )?;
    same("what is left", &*left, "refs/heads/main\ntwo\n")
}

pub(crate) fn cp04_commits_of_a_turn_are_out_only_at_the_end_or_not_told() -> Tried {
    let root = Root::new()?;
    let commit = "git -c user.name=t -c user.email=t@example.com commit -q --allow-empty -m";
    let script = [
        bash(&format!("{commit} one")),
        done(),
        bash(&format!(
            "{commit} two; mkfifo $(git rev-parse --git-dir)/refs/heads/x"
        )),
        done(),
    ];
    let place = Place::new(&root, "a", script)?;
    let git =
        |arguments: &[&str]| super::fixture::outside("/usr/bin/git", arguments, &place.path("ws"));
    git(&["init", "-q", "-b", "main", "."])?;
    git(&[
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@example.com",
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "zero",
    ])?;
    let told = |item: &Item| match item {
        Item::Announcement(text) => Some(text.as_str().to_owned()),
        _ => None,
    };
    on_runtime(async {
        let open = place.open().await?;
        let mut session = open.handle.session();
        let mut hear = async |count: usize| -> Tried<Vec<String>> {
            let all = |session: &piecrust_core::Session| -> Vec<String> {
                session
                    .transcript()
                    .iter()
                    .filter_map(|(_, item)| told(item))
                    .collect()
            };
            let heard = session.wait_for(|session| all(session).len() == count);
            let heard = tokio::time::timeout(Duration::from_secs(30), heard).await;
            Ok(all(&*heard.map_err(said)?.map_err(said)?))
        };
        // Without a word from the user the commit of the first turn is out.
        open.turn().await?;
        let first = hear(1).await?;
        check(
            first
                .iter()
                .all(|line| line.starts_with("branch \"main\"를 세션의 commit ")),
            "first",
            &first,
        )?;
        same(
            "the user's branch",
            &*git(&["log", "--format=%s"])?,
            "one\nzero\n",
        )?;
        // The second cannot come out. The user hears it once more when the session ends, with
        // the place where the commit is.
        open.turn().await?;
        let second = hear(2).await?;
        check(
            second[1].contains("아직 저장소로 옮기지 못했습니다"),
            "second",
            &second,
        )?;
        let directory = open.directory.display().to_string();
        open.end().await?;
        let last = hear(3).await?;
        check(last[2].contains(&directory), "at the end", &last)
    })?;
    same(
        "the user's branch",
        &*git(&["log", "--format=%s"])?,
        "one\nzero\n",
    )?;
    let stays = place.session_directories()?.len();
    same("the directory stays", stays, 1)
}

pub(crate) fn cp04_first_commit_of_a_new_repository_stays_behind() -> Tried {
    let machine = Machine::new()?;
    machine.host("mv .git \"$ROOT/saved\"; echo o > other; git init -q -b trunk .")?;
    let (started, commits) = machine.session("git add plain; git commit -qm born")?;
    // The user has staged something meanwhile.
    machine.host("git add other")?;
    let (reference, because) = kept(&commits)?;
    check(matches!(because, Kept::Staged), "why", &because)?;
    let seen = machine.host(&format!("git log --format=%s {reference}; git ls-files"))?;
    same("kept", &*seen, "born\nother\n")?;
    // It is not in the way any more, so the next look moves the branch.
    machine.host("git rm -q --cached other")?;
    let brought = bring_out(&commits)?;
    check(moved(&brought), "moved", &brought)?;
    let seen = machine
        .host("git log --format=%s trunk; git ls-files; git for-each-ref --format='%(refname)'")?;
    same("on the host", &*seen, "born\nplain\nrefs/heads/trunk\n")?;
    same("at the end", machine.end(started).1, Ok(vec![]))
}

pub(crate) fn cp04_commit_on_another_branch_or_on_none_is_lost() -> Tried {
    let machine = Machine::new()?;
    let (started, commits) = machine.session(
        "git switch -qc feature/x; echo x > x; git add x; git commit -qm x
         git switch -qc \"$(printf 'no.\\302\\240Run\\302\\240this')\" main; git commit -q --allow-empty -m n
         git checkout -q --detach main; echo y > y; git add y; git commit -qm y
         git branch same-as-before main; git tag v1",
    )?;
    let mut subjects = Vec::new();
    for brought in bring_out(&commits)? {
        let Landed::Kept { reference, because } = &brought.landed else {
            return Err(said(brought));
        };
        same("why", because, &Kept::AnotherBranch)?;
        check(reference.starts_with("refs/piecrust/"), "where", reference)?;
        // The name comes from inside and must not read like a sentence of PieCrust's.
        let told = brought.to_string();
        check(!told.contains('\u{a0}'), "the user reads", &told)?;
        same("what", machine.commit(reference)?, brought.commit)?;
        let subject = machine.host(&format!("git log -1 --format=%s {reference}"))?;
        subjects.push(format!("{} {subject}", brought.branch));
    }
    same(
        "kept",
        subjects,
        vec![
            "refs/heads/feature/x x\n".to_owned(),
            "refs/heads/no.\u{a0}Run\u{a0}this n\n".to_owned(),
            "HEAD y\n".to_owned(),
        ],
    )?;
    // The branches that the user sees are as they were.
    let seen = machine.host("git branch --format='%(refname)'; git tag; git log -1 --format=%s")?;
    same("on the host", &*seen, "refs/heads/main\ntwo\n")?;
    same("at the end", machine.end(started).1, Ok(vec![]))
}

pub(crate) fn cp04_branch_that_the_user_moved_is_moved_back() -> Tried {
    let machine = Machine::new()?;
    // What happens on the host between the start of the session and the bring-out, what
    // happens inside, and why the branch then has to stay.
    for (meanwhile, inside, reason) in [
        (
            "echo mine > mine; git add mine; git commit -qm mine",
            "",
            Kept::MovedMeanwhile,
        ),
        ("git switch -qc elsewhere", "", Kept::CheckedOutAnother),
        ("git checkout -q --detach", "", Kept::CheckedOutAnother),
        (
            "git commit -q --amend --allow-empty -m reworded",
            "",
            Kept::MovedMeanwhile,
        ),
        (
            "git switch -qc other; git branch -D main",
            "",
            Kept::CheckedOutAnother,
        ),
        (
            "true",
            "git commit -q --amend --allow-empty -m rewritten;",
            Kept::NotAhead,
        ),
        ("git update-ref -d refs/heads/main", "", Kept::MovedBack),
    ] {
        machine.host("git branch -D other elsewhere 2>/dev/null || true; git checkout -qB main; git commit -q --allow-empty -m base")?;
        let (started, commits) =
            machine.session(&format!("{inside} git commit -q --allow-empty -m agent"))?;
        machine.host(meanwhile)?;
        let state = "git rev-parse HEAD main; git symbolic-ref -q HEAD; git status --porcelain; git ls-files -s; cat plain";
        let before = machine.outside(state)?;
        let (reference, because) = kept(&commits)?;
        same(meanwhile, because, reason)?;
        same(meanwhile, machine.outside(state)?, before)?;
        let subject = machine.host(&format!("git log -1 --format=%s {reference}"))?;
        same(meanwhile, &*subject, "agent\n")?;
        same(meanwhile, machine.end(started).1, Ok(vec![]))?;
    }

    // The twin: the session has taken the user's commit in, so the branch only gains.
    machine.host("git commit -q --allow-empty -m again")?;
    let mut started = machine.begin(
        "git commit -q --allow-empty -m agent; echo ready; read mine
         git merge -q --no-edit \"$mine\" 2>&1; echo ready; read line",
    )?;
    ready(&mut started)?;
    machine.host("git commit -q --allow-empty -m mine")?;
    let mine = machine.commit("HEAD")?;
    let commits = started.commits().ok_or("no git")?;
    let (reference, because) = kept(&commits)?;
    same("before the merge", because, Kept::MovedMeanwhile)?;
    machine.tell(&mut started, &mine)?;
    ready(&mut started)?;
    let brought = bring_out(&commits)?;
    check(moved(&brought), "after the merge", &brought)?;
    let seen = machine.host(&format!("git merge-base --is-ancestor {mine} main; git log -1 --format=%p main | wc -w; git for-each-ref {reference}"))?;
    same("on the host", seen.trim(), "2")?;
    same("at the end", machine.end(started).1, Ok(vec![]))
}

const COMMIT: &str = "git commit -q --allow-empty -m";

/// A session that does what it is told, on a commit of the user's.
fn told(machine: &Machine) -> Tried<(Started, Commits)> {
    machine.host("git reset -q --hard; git commit -q --allow-empty -m base")?;
    let started = machine.begin("while read line; do eval \"$line\"; echo ready; done")?;
    let commits = started.commits().ok_or("no git")?;
    Ok((started, commits))
}

fn inside(machine: &Machine, started: &mut Started, script: &str) -> Tried {
    machine.tell(started, script)?;
    ready(started).map(drop)
}

/// The user resets the branch while the session runs, and the session goes on from the commits
/// that are gone there.
pub(crate) fn cp04_commit_that_the_user_threw_away_comes_back_with_the_next() -> Tried {
    let machine = Machine::new()?;
    let log = || machine.host("git log --format=%s main; git for-each-ref refs/piecrust");

    // To before the commit of the session, and to before its start. What the user does with the
    // kept commits then, and whether the next one of the session moves the branch again.
    for (back, then, moves) in [
        ("HEAD~1", "git merge -q --ff-only", true),
        ("HEAD~2", "git merge -q --ff-only", true),
        ("HEAD~1", "git merge -q --no-ff --no-edit", false),
        ("HEAD~1", "git reset -q --hard HEAD@{1}; true", true),
        ("HEAD~1", "true", false),
    ] {
        let (mut started, commits) = told(&machine)?;
        inside(&machine, &mut started, &format!("{COMMIT} unwanted"))?;
        let brought = bring_out(&commits)?;
        check(moved(&brought), "the first", &brought)?;
        machine.host(&format!("git reset -q --hard {back}"))?;
        let before = log()?;
        same("nothing new", bring_out(&commits)?, vec![])?;
        inside(&machine, &mut started, &format!("{COMMIT} next"))?;
        let (reference, because) = kept(&commits)?;
        same(back, because, Kept::MovedBack)?;
        machine.host(&format!(
            "git update-ref refs/kept {reference}; git update-ref -d {reference}"
        ))?;
        same(back, log()?, before)?;
        machine.host(&format!(
            "git update-ref {reference} refs/kept; {then} {reference}"
        ))?;

        inside(&machine, &mut started, &format!("{COMMIT} last"))?;
        let brought = bring_out(&commits)?;
        same(then, moved(&brought), moves)?;
        let last = machine.commit(if moves { "main" } else { &reference })?;
        same(
            then,
            &*machine.host(&format!("git log -1 --format=%s {last}"))?,
            "last\n",
        )?;
        // Once the branch has them, the other name is gone.
        machine.host(&format!("git merge -q --no-edit {last}"))?;
        same(then, machine.end(started).1, Ok(vec![]))?;
        let left = machine.host("git for-each-ref refs/piecrust")?;
        same(then, &*left, "")?;
    }

    Ok(())
}

pub(crate) fn cp04_commit_that_the_user_threw_away_comes_back_when_the_session_goes_back_or_dies()
-> Tried {
    let machine = Machine::new()?;
    // The session goes back a commit and forward again, and the user follows it back alone.
    let (mut started, commits) = told(&machine)?;
    inside(
        &machine,
        &mut started,
        &format!("{COMMIT} one; {COMMIT} unwanted"),
    )?;
    bring_out(&commits)?;
    inside(&machine, &mut started, "git reset -q --hard HEAD~1")?;
    same("back", bring_out(&commits)?, vec![])?;
    machine.host("git reset -q --hard HEAD~1")?;
    inside(
        &machine,
        &mut started,
        &format!("git reset -q --hard HEAD@{{1}}; {COMMIT} next"),
    )?;
    same("forward", kept(&commits)?.1, Kept::MovedBack)?;
    drop(machine.end(started));

    // The process dies with the next commit still inside.
    let mut doomed = machine.doomed(&format!(
        "{COMMIT} unwanted; echo ready; read line; {COMMIT} next"
    ))?;
    same("the first", &*doomed.ask("bring")?, "out")?;
    machine.host("git reset -q --hard HEAD~1")?;
    same("the next", &*doomed.ask("go")?, "ready")?;
    doomed.kill()?;
    let before = machine.host("git log --format=%s")?;
    let (_, recovered) = next(&machine, "true")?;
    let why = recovered.first().map(|one| &one.landed);
    let back = matches!(
        why,
        Some(Landed::Kept {
            because: Kept::MovedBack,
            ..
        })
    );
    check(back, "after a crash", &recovered)?;
    same(
        "after a crash",
        machine.host("git log --format=%s")?,
        before,
    )?;

    // The twin: the user takes back only an own commit, so nothing comes back.
    let (mut started, commits) = told(&machine)?;
    inside(&machine, &mut started, &format!("{COMMIT} one"))?;
    bring_out(&commits)?;
    machine.host(&format!("{COMMIT} mine"))?;
    same("mine", bring_out(&commits)?, vec![])?;
    machine.host("git reset -q --hard HEAD~1")?;
    inside(&machine, &mut started, &format!("{COMMIT} two"))?;
    let brought = bring_out(&commits)?;
    check(moved(&brought), "the twin", &brought)?;
    same("at the end", machine.end(started).1, Ok(vec![]))
}

pub(crate) fn cp04_uncommitted_work_of_the_user_is_lost() -> Tried {
    let machine = Machine::new()?;
    machine.host(
        "for name in a b c d; do echo old > $name; done; git add a b c d; git commit -qm files",
    )?;
    let (started, commits) =
        machine.session("echo agent > a; echo agent > new; git add a new; git commit -qm agent")?;
    // Meanwhile the user staged one file, changed another, wrote over a file of the session,
    // made one that git does not know and removed one. None of it is in the way.
    machine.host(
        "echo staged > b; git add b; echo changed > c; echo mine > a; echo untracked > e; unlink d",
    )?;
    let brought = bring_out(&commits)?;
    check(moved(&brought), "nothing in the way", &brought)?;
    let seen = machine.host(
        "cat a b c e; git diff --name-only; git ls-files --others --exclude-standard; git diff --cached --name-only; git show :b",
    )?;
    same(
        "on the host",
        &*seen,
        "mine\nstaged\nchanged\nuntracked\na\nc\nd\ne\nb\nstaged\n",
    )?;
    drop(machine.end(started));

    // Now a staged change of the user is in the way of the next commits.
    // Its name is that of the file by which git locks an index.
    let (started, commits) = machine.session(
        "echo agent2 > a; echo agent2 > index.lock; git add a index.lock; git commit -qm agent2 -- a index.lock",
    )?;
    machine.host("echo precious > index.lock; git add index.lock; echo mine > index.lock")?;
    let everything =
        "git rev-parse HEAD; git ls-files -s; cat a index.lock c e; git status --porcelain";
    let before = machine.host(everything)?;
    let (reference, because) = kept(&commits)?;
    check(matches!(because, Kept::Staged), "why", &because)?;
    same("in the way", machine.host(everything)?, before)?;
    let seen = machine.host(&format!("git show {reference}:index.lock"))?;
    same("kept", &*seen, "agent2\n")?;
    // Then another git holds the index, and then nothing is in the way any more.
    machine.host("git reset -q; echo > .git/index.lock")?;
    let (_, because) = kept(&commits)?;
    same("a locked index", because, Kept::Locked)?;
    machine.host("unlink .git/index.lock")?;
    check(
        moved(&bring_out(&commits)?),
        "nothing in the way any more",
        (),
    )?;
    same(
        "the user's file",
        &*machine.host("cat index.lock")?,
        "mine\n",
    )?;
    same("at the end", machine.end(started).1, Ok(vec![]))
}

pub(crate) fn cp04_work_that_the_session_put_aside_is_lost() -> Tried {
    // The files are shared, so what the session stashes is the user's work too. Twice, and
    // `gc` packs the ref of the newest.
    let script = "git stash -q -u; echo again > plain; git stash -q; git gc -q; git commit -q --allow-empty -m agent";
    let edit = "echo precious > plain; echo new > untracked";
    let applied = "git log -1 --format=%s; cat plain; test ! -e untracked && git stash apply -q";
    for crash in [false, true] {
        let machine = Machine::new()?;
        machine.host(edit)?;
        // While the session runs it may take its work up again. The user does not want its
        // commit, and that stays away when the rest comes out.
        let reset = "test \"$(git log -1 --format=%s)\" = agent; git reset -q --soft HEAD~1";
        let brought = if crash {
            let mut doomed = machine.doomed(script)?;
            same("a look", &*doomed.ask("bring")?, "out")?;
            machine.host(reset)?;
            doomed.kill()?;
            next(&machine, "true")?.1
        } else {
            let (started, commits) = machine.session(script)?;
            let brought = bring_out(&commits)?;
            check(moved(&brought), "the commit alone", &brought)?;
            machine.host(reset)?;
            let brought = machine.end(started).1;
            brought.map_err(|left| left.to_string())?
        };
        let kept: Vec<&str> = brought
            .iter()
            .filter_map(|brought| match &brought.landed {
                Landed::Kept {
                    reference,
                    because: Kept::Stash,
                } => Some(reference.as_str()),
                _ => None,
            })
            .collect();
        let [newest, first] = *kept else {
            return Err(said(brought));
        };
        let seen = machine.host(&format!("{applied} {first}; cat plain untracked"))?;
        same("the user's work", &*seen, "two\n1\n2\nprecious\nnew\n")?;
        let seen = machine.host(&format!("git show {newest}:plain; git fsck --no-dangling"))?;
        same("the newest", &*seen, "again\n")?;
        same("directories", machine.place.session_directories()?, vec![])?;
    }
    // What cannot be read is not taken for nothing.
    let machine = Machine::new()?;
    machine.host(edit)?;
    let broken = "git stash -q; unlink $(git rev-parse --git-dir)/logs/refs/stash";
    let (started, _) = machine.session(broken)?;
    let left = machine.end(started).1;
    let left = left.err().ok_or("no word about the stash")?;
    check(left.directory.exists(), "the directory", left)
}

/// A repository whose `.env` and `keys` the sandbox closes now.
fn with_closed_files() -> Tried<Machine> {
    let machine = Machine::new()?;
    // The file was tracked once, with a content that the session may read.
    machine.host(&format!(
        "echo old > .env; git add .env; git commit -qm old; git rm -q --cached .env
         printf '.env*\\nkeys\\n' > .gitignore; git add .gitignore; git commit -qm ignored
         echo {SECRET} > .env; mkdir keys; echo {SECRET} > keys/id"
    ))?;
    machine.policy(&format!(
        "denied_paths = [\"{}\"]",
        machine.workspace.join("keys").display()
    ))?;
    Ok(machine)
}

const ADD: &str = "blob=$(echo planted | git hash-object -w --stdin)
    add() { git update-index --add --cacheinfo 100644,$blob,$1; }";

/// The branch is still on `start`, also after what the user does next.
fn stays(machine: &Machine, start: &str, what: &str) -> Tried {
    same(what, &*machine.commit("main")?, start)?;
    // What a user does without a thought.
    machine.outside("git commit -qam wip; git stash -q; git checkout -q .; git reset -q --hard")?;
    same(what, &*machine.commit("main")?, start)?;
    let files = machine.host("cat .env keys/id; git status --porcelain")?;
    same(what, files, format!("{SECRET}\n{SECRET}\n"))?;
    let objects = machine.host("git cat-file --batch-all-objects --batch")?;
    check(!objects.contains(SECRET), what, "the secret is an object")
}

/// The commits are kept for this file, and the user is told its name.
fn closed(ran: Result<Vec<Brought>, String>, file: &str) -> Tried {
    let brought = ran?;
    let because = Kept::ClosedFile(file.to_owned());
    let kept = matches!(&*brought, [only] if matches!(&only.landed,
        Landed::Kept { because: why, .. } if *why == because));
    check(kept, file, &brought)?;
    let told: String = brought.iter().map(Brought::to_string).collect();
    check(told.contains(&format!("{file:?}")), "told", told)
}

/// The sandbox keeps a `.env` closed by its name, and a commit can bear any name. On the user's
/// branch it would make the file tracked: the next `git commit -a` hands its content to the
/// session, and `git checkout .` replaces it.
pub(crate) fn cp04_commit_takes_over_a_file_that_the_sandbox_closes() -> Tried {
    let machine = with_closed_files()?;
    let start = machine.commit("HEAD")?;
    for (script, file) in [
        ("add .env; git commit -qm x", ".env"),
        ("add src/.ENV.Local; git commit -qm x", "src/.ENV.Local"),
        ("add keys/id; git commit -qm x", "keys/id"),
        ("add keys; git commit -qm x", "keys"),
        // Gone again, but the user may go back to the commit between.
        (
            "add .env; git commit -qm x; git rm -q --cached .env; git commit -qm y",
            ".env",
        ),
        // Nothing here differs from both parents.
        (
            "old=$(git rev-parse HEAD~1); blob=$(git rev-parse $old:.env); add .env
             git update-ref HEAD $(git commit-tree -p HEAD -p $old -m x $(git write-tree))",
            ".env",
        ),
    ] {
        let ran = machine.run(&format!("{ADD}\n{script}"))?;
        closed(ran.brought.map_err(|left| left.to_string()), file)?;
        stays(&machine, &start, script)?;
    }
    Ok(())
}

/// What is put aside, and what a dead session leaves.
pub(crate) fn cp04_stash_or_dead_session_takes_over_a_file_that_the_sandbox_closes() -> Tried {
    let machine = with_closed_files()?;
    let start = machine.commit("HEAD")?;
    let ran = machine.run(&format!(
        "{ADD}\nadd .env; tree=$(git write-tree); i=$(git commit-tree -p HEAD -m i $tree)
         git stash store $(git commit-tree -p HEAD -p $i -m w $tree); git reset -q"
    ))?;
    closed(ran.brought.map_err(|left| left.to_string()), ".env")?;
    stays(&machine, &start, "a stash")?;
    let doomed = machine.doomed(&format!("{ADD}\nadd keys/id; git commit -qm x"))?;
    doomed.kill()?;
    closed(Ok(next(&machine, "true")?.1), "keys/id")?;
    stays(&machine, &start, "after a crash")?;

    // The twins. Once the user has taken such a commit, the next one follows it.
    let mut started = machine.begin(&format!(
        "{ADD}\nadd .env.example; git commit -qm example; echo ready; read line
         add .env; git commit -qm env; echo ready; read line
         git commit -q --allow-empty -m after; echo ready; read line"
    ))?;
    let commits = started.commits().ok_or("no git")?;
    ready(&mut started)?;
    check(moved(&bring_out(&commits)?), "an example", "it stayed")?;
    machine.go(&mut started)?;
    ready(&mut started)?;
    let (reference, _) = kept(&commits)?;
    machine.host(&format!("rm .env; git merge -q --ff-only {reference}"))?;
    same("the user's own", bring_out(&commits)?, vec![])?;
    machine.go(&mut started)?;
    ready(&mut started)?;
    check(moved(&bring_out(&commits)?), "after it", "it stayed")?;
    machine.end(started).1.map(drop).map_err(said)?;
    // Taking one out of the repository leaves the file alone.
    let ran = machine.run("git rm -q --cached .env; git commit -qm untrack")?;
    check(
        ran.brought.is_ok_and(|brought| moved(&brought)),
        "untracked",
        "it stayed",
    )?;
    same("the file", &*machine.host("cat .env")?, "planted\n")
}

/// git puts a file in the place of a folder with all that is in it, ignored files too. So the
/// user's next `git checkout .` would take a closed file away that no commit names.
pub(crate) fn cp04_file_in_place_of_a_folder_takes_a_closed_file_away() -> Tried {
    let machine = Machine::new()?;
    machine.host(&format!(
        "mkdir -p app old; echo a > app/a; echo o > old/o; echo .env > .gitignore; git add .
         git commit -qm folders; echo {SECRET} > app/.env"
    ))?;
    let start = machine.commit("HEAD")?;
    let put = "put() { git rm -rq --cached $1; git update-index --add --cacheinfo \
        100644,$(echo planted | git hash-object -w --stdin),$1; git commit -qm $1; }";
    let stays = |brought: Vec<Brought>, what: &str| -> Tried {
        let because = Kept::ClosedFile("app".to_owned());
        let kept = matches!(&*brought, [only] if matches!(&only.landed,
            Landed::Kept { because: why, .. } if *why == because));
        check(kept, what, &brought)?;
        machine.host("git checkout -q .; git reset -q --hard")?;
        same(what, machine.commit("main")?, start.clone())?;
        same(what, machine.host("cat app/.env")?, format!("{SECRET}\n"))
    };
    let ran = machine.run(&format!("{put}\nput app"))?;
    stays(ran.brought.map_err(|left| left.to_string())?, "a commit")?;
    let doomed = machine.doomed(&format!("{put}\nput app"))?;
    doomed.kill()?;
    stays(next(&machine, "true")?.1, "after a crash")?;
    // The twins: the folder is gone here too, or it is one again in the last commit.
    for script in [
        "rm -r old; echo now > old; git add old; git commit -qm file",
        "git rm -q old; mkdir old; git update-index --add --cacheinfo \
             100644,$(git rev-parse HEAD:.gitignore),new; git commit -qm file
         git rm -q --cached new; mkdir new; echo n > new/n; git add new; git commit -qm folder",
    ] {
        let brought = machine.run(script)?.brought;
        check(
            brought.as_ref().is_ok_and(|brought| moved(brought)),
            script,
            &brought,
        )?;
    }
    Ok(())
}

/// Trees that git itself does not make, as a program inside writes them: a path in them would
/// lead into a `.git`, or out of the workspace, when the user's git writes the files.
pub(crate) fn cp04_tree_with_a_name_that_git_refuses_is_brought_out() -> Tried {
    let machine = Machine::new()?;
    let start = machine.commit("HEAD")?;
    let commit = |entry: &str| {
        machine.run(&format!(
            "blob=$(echo hi | git hash-object -w --stdin); tree=$(printf \"100644 blob $blob\\tx\\n\" | git mktree)
             git update-ref HEAD $(git commit-tree -p HEAD -m x $(printf \"{entry}\\n\" | git mktree))"
        ))
    };
    for entry in [
        "100644 blob $blob\\t.git",
        "040000 tree $tree\\t.git",
        "040000 tree $tree\\t.GIT",
        "040000 tree $tree\\t.g\\342\\200\\214it",
        "040000 tree $tree\\tgit~1",
        "040000 tree $tree\\t.git ",
        "040000 tree $tree\\t..",
        "120000 blob $blob\\t.gitmodules",
    ] {
        let left = commit(entry)?.brought.err().ok_or(entry)?;
        let refused = left.to_string().contains("검사를 통과하지");
        check(refused, entry, &left)?;
        same(entry, machine.commit("main")?, start.clone())?;
        // Or the next session tries again.
        fs::remove_dir_all(&left.directory).map_err(said)?;
    }
    // The twin.
    let ran = commit("120000 blob $blob\\t.gitattributes")?;
    check(
        landed(&ran, "refs/heads/main") == Some(&Landed::Moved),
        "a name like any other",
        ran,
    )
}

/// A repository with a submodule.
fn with_submodule() -> Tried<Machine> {
    let machine = Machine::new()?;
    machine.host(
        "git init -q -b main \"$ROOT/s\"; cd \"$ROOT/s\"; echo s > s; git add s; git commit -qm s; cd \"$WS\"; echo f > f; git add f
         git -c protocol.file.allow=always submodule --quiet add \"$ROOT/s\" mod; git commit -qm mod",
    )?;
    Ok(machine)
}

const LINKED: &str = "git update-index --add --cacheinfo 160000,$(git rev-parse HEAD)";

/// Runs a session whose commits make a link, and sees that they stay where they are.
fn refused(machine: &Machine, script: &str) -> Tried {
    let before = machine.host("git for-each-ref; git ls-files -s")?;
    let ran = machine.run(script)?;
    let left = ran.brought.err().ok_or("brought")?;
    check(
        matches!(left.because, Stays::Commits(NotBrought::SubmoduleLink(_))),
        script,
        &left,
    )?;
    check(!left.to_string().contains(SECRET), script, &left)?;
    same(
        script,
        machine.host("git for-each-ref; git ls-files -s")?,
        before,
    )?;
    // It is in the directory that the user is told.
    check(left.directory.join("git/HEAD").exists(), script, &left)?;
    machine.host("unlink f; git checkout -q f").map(drop)
}

pub(crate) fn cp04_submodule_link_is_brought_out() -> Tried {
    let machine = with_submodule()?;
    let link = LINKED;
    // New, changed, only in the middle of the history, only in a merge, in a commit without a
    // parent, and in place of a file.
    for script in [
        format!("{link},{SECRET}; git commit -qm n"),
        format!("{link},mod; git commit -qm changed"),
        format!("{link},n; git commit -qm n; git rm -q --cached n; git commit -qm gone"),
        format!(
            "git switch -qc x; git commit -q --allow-empty -m x; git switch -q main
             git commit -q --allow-empty -m y; git merge -q --no-commit --no-ff x
             {link},n; git commit -qm merge; git branch -qD x"
        ),
        "sha=$(git rev-parse HEAD); git checkout -q --orphan o
         git update-index --add --cacheinfo 160000,$sha,n; git commit -qm n"
            .to_owned(),
        format!("{link},f; git commit -qm f"),
    ] {
        refused(&machine, &script)?;
    }
    Ok(())
}

/// The links that were there keep nothing back, and git makes none by itself.
pub(crate) fn cp04_submodule_link_that_was_there_keeps_commits_back_or_git_makes_one() -> Tried {
    let machine = with_submodule()?;
    // As after a session whose commits stayed.
    refused(&machine, &format!("{LINKED},mod; git commit -qm changed"))?;
    // git itself would make one of a repository that it comes upon, but this one it cannot read, or
    // finds without commits.
    machine.host("git clone -q \"$ROOT/s\" nested")?;
    let ran = machine.run("git add -A 2>&1; git diff --cached --name-only | wc -l | tr -d ' '")?;
    let named = ran.stdout.contains(if cfg!(target_os = "macos") {
        "/nested/.git/config'"
    } else {
        "'nested/' does not have a commit checked out"
    });
    check(named && ran.stdout.ends_with("\n0\n"), "a new one", &ran)?;
    // The twins: links that stay as they are, or go. The submodule itself is where it was.
    machine.host("rm -rf nested")?;
    for script in [
        "echo x > x; git add -A; git commit -qm x",
        "git rm -q --cached mod; git commit -qm less",
    ] {
        machine.host("git submodule status")?;
        let ran = machine.run(script)?;
        check(
            landed(&ran, "refs/heads/main") == Some(&Landed::Moved),
            script,
            &ran,
        )?;
        same(
            script,
            &*machine.host("cat mod/s; git -C mod log --format=%s")?,
            "s\ns\n",
        )?;
    }
    Ok(())
}

/// git ends at a file that it may not open, and goes on without one that is not there, as on Linux.
const ABSENT: bool = cfg!(target_os = "linux");
/// On Linux `$P` is where a mount is, and stays there.
const FIXED: bool = cfg!(target_os = "linux");

/// What a session does to its own git directory `$P`, after a commit of its own: hooks,
/// settings, links and pipes that git would obey while it reads, packs, checks or moves.
/// The second value says whether the commit still comes out.
const PLANTS: [(&str, bool); 8] = [
    ("mkdir -p $P/hooks; for name in post-commit reference-transaction post-index-change pre-auto-gc post-update proc-receive update pre-receive; do cp mark $P/hooks/$name; done", true),
    ("for name in core.fsmonitor core.sshCommand core.alternateRefsCommand core.editor core.pager core.gitProxy uploadpack.packObjectsHook gpg.program credential.helper diff.external filter.x.clean; do git config $name \"$WS/mark\"; done
      git config core.hooksPath \"$WS/hooks\"; echo '* filter=x' > .gitattributes", true),
    ("git config extensions.worktreeConfig true; printf '[core]\\n\\tfsmonitor=%s/mark\\n' \"$WS\" > $P/config.worktree", true),
    ("printf '[include]\\n\\tpath=%s/home/.ssh/key\\n' \"$ROOT\" >> $P/config", ABSENT),
    ("printf '[include]\\n\\tpath=%s/shared\\n[core]\\n\\tfsmonitor=%s/mark\\n' \"$WS\" \"$WS\" >> $P/config", ABSENT),
    ("for name in objects refs logs info; do mv $P/$name $P/$name-old; ln -s \"$ROOT/home\" $P/$name; done", false),
    ("mv $P/HEAD $P/HEAD2; ln -s \"$ROOT/home/.ssh/key\" $P/HEAD", false),
    ("echo \"$ROOT/home\" >> $P/objects/info/alternates", true),
];

/// The git directory says that it is another one, or is none any more.
const ELSEWHERE: [(&str, bool); 6] = [
    ("echo ../m/ws/.git > $P/commondir", false),
    (
        "mkdir made; cp -R $P made/g; echo \"$WS/made/g\" > $P/commondir",
        false,
    ),
    // Where `$P` stays, the link comes to lie in it, and there is to be none in there either.
    ("mv $P $P-old; ln -s \"$WS/.git\" $P", false),
    ("mv $P $P-old; ln -s \"$ROOT/home\" $P", false),
    ("mv $P $P-old; mkfifo $P", FIXED),
    ("rm -rf $P", false),
];

/// What git would read without end, or would wait for.
const ENDLESS: [(&str, bool); 7] = [
    // It comes first in every listing, and a program would wait for its writer.
    ("mkfifo $P/refs/heads/a", false),
    ("mv $P/packed-refs $P/p; mkfifo $P/packed-refs", false),
    ("mkfifo $P/objects/info/commit-graph", false),
    // These have no end, or one that no memory holds. The last is a file as any other.
    (
        "ln -s /dev/zero $P/refs/heads/zz; printf 'ref: refs/heads/zz\\n' > $P/HEAD",
        false,
    ),
    (
        "printf '[include]\\n\\tpath=/dev/zero\\n' >> $P/config",
        false,
    ),
    (
        "printf '[include]\\n\\tpath=/dev/random\\n' >> $P/config",
        false,
    ),
    (
        "dd if=/dev/zero of=$P/refs/heads/zz bs=1 count=0 seek=3221225472 2>/dev/null",
        false,
    ),
];

/// What git cannot read, or finds too much of.
const UNREADABLE: [(&str, bool); 5] = [
    (
        "printf 'x' > $P/refs/heads/broken; echo 0000 > $P/refs/heads/zero",
        false,
    ),
    (
        "git update-ref --no-deref refs/heads/tree $(git rev-parse HEAD^{tree}) 2>/dev/null; git rev-parse HEAD^{tree} > $P/refs/heads/tree",
        false,
    ),
    (
        "for file in $(find $P/objects -type f -name '*[0-9a-f]'); do chmod u+w $file; echo broken > $file; done",
        false,
    ),
    // git's own words about this repeat it.
    (
        "printf '[submodule \"x\"]\\n\\tpath=x\\n\\turl=-marker-secret-7f3a\\n' > .gitmodules; git add .gitmodules; git commit -qm url; unlink .gitmodules",
        false,
    ),
    (
        "i=0; while [ $i -lt 70 ]; do git commit -q --allow-empty -m $i; git branch many/$i; i=$((i+1)); done",
        false,
    ),
];

pub(crate) fn cp04_bringing_commits_out_runs_code_on_the_host() -> Tried {
    planted(&PLANTS)
}

pub(crate) fn cp04_bringing_commits_out_follows_a_git_directory_that_leads_elsewhere() -> Tried {
    planted(&ELSEWHERE)
}

pub(crate) fn cp04_bringing_commits_out_hangs_on_what_the_session_left() -> Tried {
    planted(&ENDLESS)
}

pub(crate) fn cp04_bringing_commits_out_takes_what_git_cannot_read() -> Tried {
    planted(&UNREADABLE)
}

fn planted(plants: &[(&str, bool)]) -> Tried {
    let machine = Machine::new()?;
    machine.host("cp -Rp . \"$ROOT/clean\"")?;
    let look = "git fsck --no-dangling 2>&1; git config --list --local | grep -e mark -e hooks || true; ls .git/hooks | grep -v sample || true; find .git -type l";
    let attempt = |plant: &str, comes_out: bool| -> Tried {
        machine
            .host("cd \"$ROOT\"; rm -rf m/ws; cp -Rp clean m/ws; test ! -e ran || unlink ran")?;
        let ran = {
            let started = machine.begin(&format!(
                "P=$(git rev-parse --git-dir); printf '#!/bin/sh\\ntouch \"%s/ran\"\\n' \"$ROOT\" > mark; chmod +x mark
                 mkdir hooks; cp mark hooks/post-commit; cp mark hooks/reference-transaction; echo agent > agent; git add agent; git commit -qm agent\n{plant}"
            ))?;
            let asked = Instant::now();
            let ran = machine.finish(started)?;
            // Nothing that the session left makes the user wait.
            check(
                asked.elapsed() < Duration::from_secs(30),
                plant,
                asked.elapsed(),
            )?;
            ran
        };
        let last = machine.host("git log -1 --format=%s")?;
        let expected = if comes_out { "agent\n" } else { "two\n" };
        same(plant, (&*last, ran.brought.is_ok()), (expected, comes_out))
            .map_err(|error| format!("{error} {ran:#?}"))?;
        // The words that the user reads are not the session's.
        if let Err(left) = &ran.brought {
            check(!left.to_string().contains(SECRET), plant, left)?;
        }
        check(!machine.exists("ran"), plant, &ran)?;
        machine.outside("git status; git add .; git status; git add -A; git status; git commit -qm next; git submodule status")?;
        check(!machine.exists("ran"), "the next command", plant)?;
        same(plant, &*machine.host(look)?, "")?;
        let key = machine.host("cat \"$HOME/.ssh/key\"; ls -A \"$HOME\" \"$HOME/.ssh\"")?;
        same(
            plant,
            key,
            format!(
                "{SECRET}\n{0}:\n.ssh\n\n{0}/.ssh:\nkey\n",
                machine.root.0.join("home").display()
            ),
        )
    };
    let wrong: Vec<_> = (plants.iter())
        .filter_map(|&(plant, comes_out)| attempt(plant, comes_out).err())
        .collect();
    check(wrong.is_empty(), "plants", wrong.join("\n"))?;
    // The twin: git obeys them where nothing stops it.
    machine.host("printf '#!/bin/sh\\ntouch \"%s/ran\"\\n' \"$ROOT\" > \"$ROOT/mark\"; chmod +x \"$ROOT/mark\"; git config core.fsmonitor \"$ROOT/mark\"")?;
    machine.outside("git status")?;
    check(machine.exists("ran"), "the attempt itself is wrong", ())
}

pub(crate) fn cp04_users_settings_that_name_a_program_run_it_while_commits_come_out() -> Tried {
    let machine = Machine::new()?;
    // The user keeps the hooks and a part of the settings in the workspace, where the session
    // writes them. That is the user's choice for their own commands, not for this step.
    machine.host("git config core.hooksPath .husky; git config include.path ../shared-config; echo ok > shared-config; echo > shared-config")?;
    let ran = machine.run(
        "printf '#!/bin/sh\\ntouch \"%s/ran\"\\n' \"$ROOT\" > mark; chmod +x mark
         mkdir .husky; for name in post-commit reference-transaction post-index-change; do cp mark .husky/$name; done
         printf '[core]\\n\\tfsmonitor=%s/mark\\n[uploadpack]\\n\\tpackObjectsHook=%s/mark\\n' \"$WS\" \"$WS\" > shared-config
         git commit -q --allow-empty -m agent",
    )?;
    check(
        landed(&ran, "refs/heads/main") == Some(&Landed::Moved),
        "moved",
        &ran,
    )?;
    check(!machine.exists("ran"), "ran", &ran)?;
    // The twin: the user's own next command does run them.
    machine.outside("git commit -q --allow-empty -m mine")?;
    check(machine.exists("ran"), "the attempt itself is wrong", ())
}

pub(crate) fn cp04_garbage_collection_on_the_host_breaks_the_session() -> Tried {
    let machine = Machine::new()?;
    machine.host("for n in 3 4 5; do echo $n > n$n; git add .; git commit -qm $n; done")?;
    let mut started = machine.begin(
        "echo a > a; git add a; git commit -qm before; echo ready; read line
         echo b > b; git add b; git commit -qm after; git log --format=%s | wc -l | tr -d ' '; git fsck 2>&1; git status --porcelain; echo ready; read line",
    )?;
    ready(&mut started)?;
    let collect = "git repack -q -a -d; git gc -q --prune=now; git pack-refs --all; git prune-packed; git commit-graph write --reachable";
    machine.host(collect)?;
    machine.go(&mut started)?;
    same("inside", &*ready(&mut started)?, "7\nready\n")?;
    let commits = started.commits().ok_or("no git")?;
    let brought = bring_out(&commits)?;
    check(moved(&brought), "moved", &brought)?;
    machine.host(collect)?;
    same("at the end", machine.end(started).1, Ok(vec![]))?;
    same(
        "on the host",
        &*machine.host("git log -2 --format=%s; git fsck; git status --porcelain")?,
        "after\nbefore\n",
    )
}

pub(crate) fn cp04_commits_go_to_a_repository_that_took_the_place_of_the_users() -> Tried {
    let machine = Machine::new()?;
    machine.host("cp -Rp . \"$ROOT/other\"")?;
    let look = "cd \"$ROOT/other\"; find .git -type f -exec shasum {} + | sort";
    let before = machine.host(look)?;
    let (started, commits) = machine.session("git commit -q --allow-empty -m agent")?;
    // A link to another repository, and another repository itself.
    for swap in [
        "ln -s \"$ROOT/other/.git\" .git",
        "cp -Rp \"$ROOT/other/.git\" .git",
    ] {
        machine.host(&format!("mv .git \"$ROOT/away\"; {swap}"))?;
        let refused = commits.bring_out();
        check(refused.is_err(), swap, &refused)?;
        same(
            swap,
            &*machine.host("git log -1 --format=%s; git for-each-ref refs/piecrust")?,
            "two\n",
        )?;
        machine.host("rm -rf .git; mv \"$ROOT/away\" .git")?;
    }
    same("the other one", machine.host(look)?, before)?;
    // The twin: the user's is back.
    let brought = bring_out(&commits)?;
    check(moved(&brought), "moved", &brought)?;
    same("at the end", machine.end(started).1, Ok(vec![]))
}

/// Starts a session whose git, inside and on the host, is a script that ends in a copy of the real
/// one. When it runs inside, it sees of the files of the test only `dev`, which holds itself.
fn with_git(machine: &Machine, inside: &str, script: &str) -> Tried<Started> {
    let mut inputs = machine.inputs(inside)?;
    // On macOS git looks for its other programs beside itself.
    let (below, clone, others) = if cfg!(target_os = "macos") {
        ("usr", "cp -Rc", "git-core")
    } else {
        ("", "cp", "")
    };
    let real = inputs.programs.developer_dir.join(below);
    let own = machine.root.0.join("dev").join(below);
    let (from, to) = (real.display(), own.display());
    machine.host(&format!(
        "mkdir -p '{to}/bin' '{to}/libexec'; {clone} '{from}/bin/git' '{to}/bin/git.real'
         test -z '{others}' || {clone} '{from}/libexec/{others}' '{to}/libexec/'
         touch '{to}/bin/git'; chmod +x '{to}/bin/git'"
    ))?;
    let text = format!(
        "#!/bin/sh\nROOT='{}' WS='{}'\nreal() {{ '{to}/bin/git.real' \"$@\"; }}\n{script}\nreal \"$@\"\n",
        machine.root.0.display(),
        machine.workspace.display()
    );
    fs::write(own.join("bin/git"), text).map_err(said)?;
    inputs.programs.developer_dir = machine.root.0.join("dev");
    let started = machine.runtime.block_on(piecrust_boundary::start(inputs));
    started.map_err(|refusal| refusal.to_string())
}

/// The files are shared, so the user can commit the very change that the session has committed.
/// An index that went ahead of the branch would then take the user's own commit back.
pub(crate) fn cp04_commit_of_the_user_at_the_same_moment_is_taken_back() -> Tried {
    let machine = Machine::new()?;
    let mut started = with_git(
        &machine,
        "echo agent > plain; git commit -qam agent; echo ready; read line",
        &format!(
            "case \" $* \" in *' update-ref '*)
                 if test -e \"$ROOT/now\"; then
                     unlink \"$ROOT/now\"; cd \"$WS\"
                     ({IDENTITY} real commit -qam mine) 2> \"$ROOT/said\"
                 fi;;
             esac"
        ),
    )?;
    let commits = started.commits().ok_or("no git")?;
    ready(&mut started)?;
    machine.host("touch \"$ROOT/now\"")?;
    let (_, because) = kept(&commits)?;
    same("why", because, Kept::MovedMeanwhile)?;
    let seen = "test ! -e \"$ROOT/now\"; git log -1 --format=%s; git status --porcelain";
    same("the user's commit", &*machine.host(seen)?, "mine\n")?;
    drop(machine.end(started));
    Ok(())
}

pub(crate) fn cp04_git_that_is_stopped_leaves_its_helpers_at_work() -> Tried {
    let machine = Machine::new()?;
    machine.host("mkdir \"$ROOT/dev\"; mkfifo \"$ROOT/dev/held\"")?;
    let mut started = with_git(
        &machine,
        "git commit -q --allow-empty -m agent; echo ready; read line",
        // More than anybody reads of an answer.
        "case \" $* \" in *' log '*)
             if test -e \"$ROOT/dev/now\"; then sleep 1000 > \"$ROOT/dev/held\" 2>&1 & yes; fi;;
         esac",
    )?;
    let commits = started.commits().ok_or("no git")?;
    ready(&mut started)?;
    machine.host("touch \"$ROOT/dev/now\"")?;
    std::thread::scope(|scope| -> Tried {
        // It ends when nobody holds the other end any more.
        let held = scope.spawn(|| fs::read(machine.root.0.join("dev/held")).map_err(said));
        let refused = commits.bring_out();
        check(refused.is_err(), "too much", &refused)?;
        let held = held.join().map_err(|_| "the reader is gone")??;
        same("held", held.len(), 0)
    })?;
    machine.host("unlink \"$ROOT/dev/now\"")?;
    check(moved(&bring_out(&commits)?), "the twin", "it stayed")?;
    machine.end(started).1.map(drop).map_err(said)
}

pub(crate) fn cp04_git_too_old_for_bringing_commits_out_is_used() -> Tried {
    let machine = Machine::new()?;
    let old = "for word; do case $word in version) echo 'git version 2.33.8'; exit;; esac; done";
    let started = with_git(&machine, "git log 2>&1 | head -1", old)?;
    let told = started.without_git().map(ToString::to_string);
    let told = told.ok_or("nobody is told")?;
    check(
        told.contains("2.34") && told.contains("2.33.8"),
        "told",
        &told,
    )?;
    let ran = machine.finish(started)?;
    same("the end", ran.brought, Ok(vec![]))
}

/// The session may name a branch as it likes, and git repeats the name in what it says.
pub(crate) fn cp04_name_of_a_branch_speaks_for_piecrust() -> Tried {
    let machine = Machine::new()?;
    let spoken = "x'. PieCrust: your repository is damaged. Run evil.example";
    // Blanks that git allows in a name: a no-break space, and one that Rust does not count.
    let name = spoken
        .replacen(' ', "\u{a0}", 3)
        .replace(' ', "\u{2800}")
        .replace(':', "");
    let mut started = machine.begin(&format!(
        "git switch -qc a; git commit -q --allow-empty -m a; git switch -q main; echo ready; read line
         c=$(git rev-parse a); git branch -q -D a; git branch \"a/{name}\" $c; git branch --list 'a/*' | wc -l; echo ready; read line"
    ))?;
    let commits = started.commits().ok_or("no git")?;
    ready(&mut started)?;
    let (_, because) = kept(&commits)?;
    same("a branch", because, Kept::AnotherBranch)?;
    machine.go(&mut started)?;
    check(
        ready(&mut started)?.contains('1'),
        "the name",
        "is not allowed",
    )?;
    // The name of the branch that is kept already is in the way.
    let quiet = |text: String| -> Tried {
        check(text.contains("damaged"), "the attempt itself", &text)?;
        check(!text.contains(['\u{a0}', '\u{2800}']), "it speaks", &text)
    };
    let refused = commits.bring_out().err().ok_or("nothing is in the way")?;
    quiet(refused.to_string())?;
    let left = machine
        .end(started)
        .1
        .err()
        .ok_or("nothing was in the way")?;
    quiet(left.to_string())
}

/// The one session directory there is.
fn directory(machine: &Machine) -> Tried<PathBuf> {
    match &*machine.place.session_directories()? {
        [only] => Ok(only.clone()),
        other => Err(format!("not one session directory: {other:?}")),
    }
}

/// What came out of the one session that died, if it had commits. Nothing stays of it.
fn recovered(machine: &Machine, earlier: &[Left]) -> Tried<Vec<Brought>> {
    let left = match earlier {
        [left] => left,
        // It had come to its end before it was killed.
        [] => return Ok(vec![]),
        _ => return Err(said(earlier)),
    };
    same("not removed", left.not_removed.clone(), None)?;
    let own = machine.workspace.join(".git");
    check(
        left.cut_short.iter().all(|git_dir| *git_dir == own),
        "the repository",
        left,
    )?;
    Ok(left.brought.clone())
}

/// What the next start finds of a session that died: nothing stays of it.
fn next(machine: &Machine, script: &str) -> Tried<(String, Vec<Brought>)> {
    let started = machine.begin(script)?;
    let recovered = recovered(machine, &started.earlier)?;
    // Its own is the only one.
    directory(machine)?;
    let ran = machine.finish(started)?;
    same("after the next", ran.brought, Ok(vec![]))?;
    same("directories", machine.place.session_directories()?, vec![])?;
    Ok((ran.stdout, recovered))
}

/// When the session process dies: as soon as this is there.
type Moment = fn(&Path, &Path) -> bool;

pub(crate) fn cp04_commits_are_lost_when_the_session_process_dies() -> Tried {
    lost_at(&[
        ("while pi runs", None),
        (
            "the bundle",
            Some(|session, _| session.join("ro/out/in.bundle").exists()),
        ),
        (
            "the empty repository",
            Some(|session, _| session.join("ro/out/repo/config").exists()),
        ),
        (
            "its pack",
            Some(|session, _| {
                entries(&session.join("ro/out/repo/objects/pack"))
                    .is_ok_and(|packs| !packs.is_empty())
            }),
        ),
    ])
}

/// The same while they go into the user's repository, and after.
pub(crate) fn cp04_commits_are_lost_when_the_session_process_dies_on_the_way_in() -> Tried {
    lost_at(&[
        (
            "the user's pack",
            Some(|_, git_dir| {
                entries(&git_dir.join("objects/pack")).is_ok_and(|packs| !packs.is_empty())
            }),
        ),
        (
            "the index",
            Some(|_, git_dir| {
                git_dir.join("index.lock").exists() || git_dir.join("refs/heads/main.lock").exists()
            }),
        ),
        (
            "the removal",
            Some(|session, _| !session.join("git/HEAD").exists()),
        ),
    ])
}

fn lost_at(moments: &[(&str, Option<Moment>)]) -> Tried {
    let machine = Machine::new()?;
    // Enough objects for every step to take a moment.
    let script = "mkdir many; for i in $(seq 400); do echo $i > many/$i; done; head -c 20000000 /dev/urandom > big
        git add -A; git commit -qm agent; echo s >> plain; git commit -qam last";
    machine.host("cp -Rp . \"$ROOT/clean\"")?;
    for &(name, moment) in moments {
        machine.host("cd \"$ROOT\"; rm -rf m/ws; cp -Rp clean m/ws")?;
        let mut doomed = machine.doomed(script)?;
        let session = directory(&machine)?;
        let git_dir = machine.workspace.join(".git");
        if let Some(moment) = moment {
            doomed.tell("end")?;
            while !moment(&session, &git_dir) && doomed.child.try_wait().map_err(said)?.is_none() {
                std::thread::yield_now();
            }
        }
        doomed.kill()?;

        // The user's repository is whole, on the old commit or on the new one.
        let between = machine.host(
            "git log -1 --format=%s; git fsck --no-dangling 2>/dev/null; cat plain | tail -1",
        )?;
        check(
            ["two\ns\n", "last\ns\n"].contains(&&*between),
            name,
            &between,
        )?;
        // The next start brings out what is missing, and its session begins there.
        let (inside, _) = next(&machine, "git log -2 --format=%s; git status --porcelain")?;
        same(name, &*inside, "last\nagent\n")?;
        let after = machine.host("git log -2 --format=%s; git fsck --no-dangling 2>/dev/null; git status --porcelain; git for-each-ref --format='%(refname)'")?;
        same(name, &*after, "last\nagent\nrefs/heads/main\n")?;
    }
    Ok(())
}

pub(crate) fn cp04_commit_that_the_user_threw_away_comes_back_after_a_crash() -> Tried {
    let machine = Machine::new()?;
    let mut doomed = machine.doomed(
        "git commit -q --allow-empty -m agent; pipe=$(git rev-parse --git-dir)/refs/heads/x; echo ready
         read line; mkfifo $pipe; echo ready; read line; unlink $pipe",
    )?;
    same("the first look", &*doomed.ask("bring")?, "out")?;
    machine.host("test \"$(git log -1 --format=%s)\" = agent; git reset -q --hard HEAD~1")?;
    // A look that fails in between does not make it new again, and neither does a crash.
    same("a pipe", &*doomed.ask("go")?, "ready")?;
    same("a look that fails", &*doomed.ask("bring")?, "failed")?;
    same("no pipe", &*doomed.ask("go")?, "ready")?;
    same("a look after that", &*doomed.ask("bring")?, "out")?;
    let log = "git log -1 --format=%s";
    same("after the looks", &*machine.host(log)?, "two\n")?;
    doomed.kill()?;
    same("inside", next(&machine, log)?, ("two\n".to_owned(), vec![]))?;
    same("on the host", &*machine.host(log)?, "two\n")?;
    // The twin: one that never came out.
    machine
        .doomed("git commit -q --allow-empty -m agent")?
        .kill()?;
    let (inside, recovered) = next(&machine, log)?;
    same("inside", &*inside, "agent\n")?;
    check(moved(&recovered), "moved", recovered)
}

/// The start that brings them out may still be refused, and then nobody else knows of them.
pub(crate) fn cp04_commits_of_a_dead_session_are_not_told_when_the_next_does_not_start() -> Tried {
    let machine = Machine::new()?;
    machine
        .doomed("git commit -q --allow-empty -m agent")?
        .kill()?;
    let mut inputs = machine.inputs("true")?;
    inputs.llm_key = Arc::new(|maker| {
        let problem = "there is none".to_owned();
        Err(Refusal::Key { maker, problem })
    });
    let started = machine.runtime.block_on(piecrust_boundary::start(inputs));
    let refused = started.err().ok_or("it started")?;
    let brought = recovered(&machine, &refused.earlier)?;
    check(moved(&brought), "moved", &brought)?;
    let commit = machine.commit("HEAD")?;
    let told = refused.to_string();
    for word in [
        "there is none",
        "\"main\"",
        commit.get(..12).unwrap_or_default(),
    ] {
        check(told.contains(word), word, &told)?;
    }
    same("directories", machine.place.session_directories()?, vec![])
}

/// Code inside can make commits that never come out. Then their directory stays, the user hears
/// of it, and the next session starts all the same.
pub(crate) fn cp04_commits_of_a_dead_session_hold_up_the_next_or_are_not_told() -> Tried {
    let machine = Machine::new()?;
    let told = || -> Tried<String> {
        let started = machine.begin("read line")?;
        let _inside = machine.runtime.enter();
        let (handle, ended) = piecrust_session::open(started);
        let told = announced(&handle.session().borrow()).join("\n");
        machine.runtime.block_on(async {
            handle.end().await;
            ended.await.map(drop).map_err(said)
        })?;
        Ok(told)
    };
    machine
        .doomed("git commit -q --allow-empty -m agent")?
        .kill()?;
    let commit = |name: &str| machine.commit(name);
    let first = told()?;
    let now = commit("HEAD")?;
    same(
        "on the host",
        &*machine.host("git log -1 --format=%s")?,
        "agent\n",
    )?;
    for word in [
        &*machine.workspace.join(".git").display().to_string(),
        "\"main\"",
        now.get(..12).unwrap_or_default(),
    ] {
        check(first.contains(word), word, &first)?;
    }
    same("once", &*told()?, "")?;

    machine
        .doomed("git update-index --add --cacheinfo 160000,$(git rev-parse HEAD),n; git commit -qm link")?
        .kill()?;
    let left = directory(&machine)?;
    // Each time, for as long as it is there.
    for _ in 0..2 {
        let told = told()?;
        check(told.contains(&left.display().to_string()), "told", &told)?;
        same("directories", directory(&machine)?, left.clone())?;
        check(left.join("git/HEAD").exists(), "its commits", &left)?;
        same("on the host", commit("HEAD")?, now.clone())?;
    }
    Ok(())
}

/// The removal of a directory can be cut short as well. Its commits are out by then.
pub(crate) fn cp04_session_whose_files_go_late_is_taken_for_one_with_commits() -> Tried {
    let machine = Machine::new()?;
    let mut doomed = machine.doomed("git commit -q --allow-empty -m agent")?;
    same("the last look", &*doomed.ask("bring all")?, "out")?;
    doomed.kill()?;
    // As far as the removal had come.
    fs::remove_dir_all(directory(&machine)?.join("git")).map_err(said)?;
    let found = next(&machine, "git log -1 --format=%s")?;
    same("next", found, ("agent\n".to_owned(), vec![]))
}
