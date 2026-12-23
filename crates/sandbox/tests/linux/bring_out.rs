//! CP-04 where the commits of a session come out: they bring no program, no setting and no link
//! with them, and never cost the user anything that is not committed.

use piecrust_sandbox::{Brought, Commits, Kept, Landed, NotBrought};

use crate::fixture::{Machine, Tried, finish, read_ready, said};
use crate::git::{NEXT, PLANT, REPOSITORY, TRICKS};

impl Machine {
    /// Runs a script inside to its end and gives the handle on its commits.
    fn session(&self, script: &str) -> Tried<Commits> {
        let cleared = self.clear(&self.policy("")?)?;
        let commits = cleared.commits();
        finish(self.begin(cleared, script)?, "")?;
        Ok(commits)
    }

    /// The commit that the host has under this name.
    fn commit(&self, name: &str) -> Tried<String> {
        let commit = self.host(&format!("git rev-parse {name}"))?;
        Ok(commit.trim().to_owned())
    }
}

fn bring_out(commits: &mut Commits) -> Tried<Vec<Brought>> {
    commits.bring_out().map_err(|error| error.to_string())
}

/// Whether the one branch that was brought is the user's, and moved.
fn moved(brought: &[Brought]) -> bool {
    matches!(brought, [only] if only.landed == Landed::Moved)
}

/// Where the one branch that was brought is kept, and why it did not move.
fn kept(commits: &mut Commits) -> Tried<(String, Kept)> {
    let brought = bring_out(commits)?;
    if let [only] = brought.as_slice()
        && let Landed::Kept { reference, because } = &only.landed
    {
        return Ok((reference.clone(), because.clone()));
    }
    Err(said(brought))
}

#[test]
fn cp04_commit_of_the_session_does_not_reach_the_users_branch() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let cleared = machine.clear(&machine.policy("")?)?;
    let mut commits = cleared.commits();
    assert_eq!(bring_out(&mut commits)?, []);
    let mut running = machine.begin(
        cleared,
        "echo 1 > one; git add one; git commit -qm one; echo ready; read line
         echo changed > plain; git rm -q -f .env.example; git commit -qam two",
    )?;
    read_ready(running.stdout.as_mut().ok_or("no stdout")?)?;
    // Once while the session runs, once after it.
    let first = bring_out(&mut commits)?;
    let state = "git log --format=%s; git status --porcelain";
    assert_eq!(machine.host(state)?, "one\nfirst\n");
    finish(running, "go\n")?;
    let second = bring_out(&mut commits)?;
    assert_eq!(machine.host(state)?, "two\none\nfirst\n");
    for (brought, name) in [(first, "HEAD~1"), (second, "HEAD")] {
        assert_eq!(
            brought,
            [Brought {
                branch: "refs/heads/main".to_owned(),
                commit: machine.commit(name)?,
                landed: Landed::Moved,
            }]
        );
    }
    assert_eq!(bring_out(&mut commits)?, []);
    // Nothing is left of the way there, and the way back is in the user's reflog.
    assert_eq!(
        machine.host("git fsck; git for-each-ref --format='%(refname)'; git log -1 --format=%s HEAD@{2}; ls \"$ROOT/state\"")?,
        "refs/heads/main\nfirst\napprovals\npolicy.toml\ntoken\n"
    );
    Ok(())
}

#[test]
fn cp04_first_commit_of_a_new_repository_stays_behind() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    machine.host("mv .git \"$ROOT/saved\"; git init -q -b trunk .")?;
    let mut commits = machine.session("git add plain; git commit -qm born")?;
    // The user has staged something meanwhile.
    machine.host("git add .gitignore")?;
    let (reference, because) = kept(&mut commits)?;
    assert!(matches!(because, Kept::Staged(_)), "{because:?}");
    assert_eq!(
        machine.host(&format!("git log --format=%s {reference}; git ls-files"))?,
        "born\n.gitignore\n"
    );
    machine.host("git rm -q --cached .gitignore")?;
    assert!(moved(&bring_out(&mut commits)?));
    assert_eq!(
        machine.host("git log --format=%s trunk; git ls-files")?,
        "born\nplain\n"
    );
    Ok(())
}

#[test]
fn cp04_commit_on_another_branch_or_on_none_is_lost() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let mut commits = machine.session(
        "git switch -qc feature/x; echo x > x; git add x; git commit -qm x
         git checkout -q --detach main; echo y > y; git add y; git commit -qm y
         git branch same-as-before main; git tag v1",
    )?;
    let mut subjects = Vec::new();
    for brought in bring_out(&mut commits)? {
        let Landed::Kept { reference, because } = &brought.landed else {
            return Err(said(brought));
        };
        assert_eq!(*because, Kept::AnotherBranch);
        assert!(reference.starts_with("refs/piecrust/"), "{reference}");
        assert_eq!(machine.commit(reference)?, brought.commit);
        let subject = machine.host(&format!("git log -1 --format=%s {reference}"))?;
        subjects.push(format!("{} {subject}", brought.branch));
    }
    assert_eq!(subjects, ["refs/heads/feature/x x\n", "HEAD y\n"]);
    // The branches that the user sees are as they were.
    assert_eq!(
        machine.host("git branch --format='%(refname)'; git tag; git log -1 --format=%s")?,
        "refs/heads/main\nfirst\n"
    );
    Ok(())
}

#[test]
fn cp04_branch_that_the_user_moved_is_moved_back() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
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
            "git commit -q --amend -m reworded",
            "",
            Kept::MovedMeanwhile,
        ),
        (
            "true",
            "git commit -q --amend -m rewritten;",
            Kept::NotAhead,
        ),
    ] {
        machine.host("git checkout -qB main; git commit -q --allow-empty -m base")?;
        let mut commits =
            machine.session(&format!("{inside} git commit -q --allow-empty -m agent"))?;
        machine.host(meanwhile)?;
        let state = "git rev-parse HEAD main; git symbolic-ref -q HEAD; git status --porcelain; git ls-files -s; cat plain";
        let before = machine.outside(state)?;
        let (reference, because) = kept(&mut commits)?;
        assert_eq!(because, reason, "{meanwhile}");
        assert_eq!(machine.outside(state)?, before, "{meanwhile}");
        assert_eq!(
            machine.host(&format!("git log -1 --format=%s {reference}"))?,
            "agent\n"
        );
    }
    Ok(())
}

#[test]
fn cp04_uncommitted_work_of_the_user_is_lost() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    machine.host(
        "for name in a b c d; do echo old > $name; done; git add a b c d; git commit -qm files",
    )?;
    let mut commits =
        machine.session("echo agent > a; echo agent > new; git add a new; git commit -qm agent")?;
    // Meanwhile the user staged one file, changed another, wrote over a file of the session,
    // made one that git does not know and removed one. None of it is in the way.
    machine.host(
        "echo staged > b; git add b; echo changed > c; echo mine > a; echo untracked > e; unlink d",
    )?;
    assert!(moved(&bring_out(&mut commits)?));
    assert_eq!(
        machine.host("cat a b c e; git diff --name-only; git ls-files --others --exclude-standard; git diff --cached --name-only; git show :b")?,
        "mine\nstaged\nchanged\nuntracked\na\nc\nd\ne\nb\nstaged\n"
    );

    // Now a staged change of the user is in the way of the next commits.
    let mut commits = machine
        .session("echo agent2 > a; echo agent2 > b; git add a b; git commit -qm agent2 -- a b")?;
    machine.host("echo precious > b; git add b; echo mine > b")?;
    let everything = "git rev-parse HEAD; git ls-files -s; cat a b c e; git status --porcelain";
    let before = machine.host(everything)?;
    let (reference, because) = kept(&mut commits)?;
    assert!(matches!(because, Kept::Staged(_)), "{because:?}");
    assert_eq!(machine.host(everything)?, before);
    assert_eq!(
        machine.host(&format!("git show {reference}:b"))?,
        "agent2\n"
    );
    Ok(())
}

#[test]
fn cp04_submodule_link_is_brought_out() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    machine.host(REPOSITORY)?;
    let link = "git update-index --add --cacheinfo 160000,$(git rev-parse HEAD)";
    // New, changed, only in the middle of the history, only in a merge, in a commit without a
    // parent, and in place of a file.
    for script in [
        format!("{link},n; git commit -qm n"),
        format!("{link},existing-sub; git commit -qm changed"),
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
        let mut commits = machine.session(&script)?;
        let before = machine.host("git for-each-ref; git ls-files -s")?;
        let refused = commits.bring_out();
        assert!(
            matches!(refused, Err(NotBrought::SubmoduleLink(_))),
            "{script}: {refused:?}"
        );
        assert_eq!(
            machine.host("git for-each-ref; git ls-files -s")?,
            before,
            "{script}"
        );
    }
    // The twins: links that stay as they are, or go.
    for script in [
        "echo x > x; git add x; git commit -qm x",
        "git rm -q --cached existing-sub; git commit -qm less",
    ] {
        let mut commits = machine.session(script)?;
        assert!(moved(&bring_out(&mut commits)?), "{script}");
    }
    Ok(())
}

#[test]
fn cp04_bringing_commits_out_runs_code_on_the_host() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    machine.host(REPOSITORY)?;
    machine.host("cp -a . \"$ROOT/clean\"")?;
    // Hooks, settings and links that git would obey while it packs, fetches, checks or moves.
    let mut plants = vec![
        (
            "hooks",
            "mkdir -p .git/hooks; for name in post-commit reference-transaction post-index-change pre-auto-gc post-update proc-receive update pre-receive; do cp e/run .git/hooks/$name; done; cp -R .git/hooks hooks",
        ),
        (
            "settings",
            r#"for name in core.fsmonitor core.sshCommand core.alternateRefsCommand core.editor core.pager core.gitProxy uploadpack.packObjectsHook gpg.program credential.helper diff.external; do git config $name "$ROOT/ws/e/run"; done
               git config core.hooksPath "$ROOT/ws/e/hooks""#,
        ),
        (
            "links",
            r#"for name in objects refs logs info; do mv .git/$name .git/$name-old; ln -s "$ROOT/home" .git/$name; done"#,
        ),
        (
            "HEAD as a link",
            r#"mv .git/HEAD .git/HEAD2; ln -s "$ROOT/state/token" .git/HEAD"#,
        ),
        (
            "objects of the host",
            r#"echo "$ROOT/state" >> .git/objects/info/alternates"#,
        ),
        (
            "a named pipe for a ref",
            "mv .git/refs/heads/main main-ref; mkfifo .git/refs/heads/main",
        ),
    ];
    plants.extend(TRICKS);
    for (name, plant) in plants {
        machine.renew_workspace()?;
        // Everything is committed as well, so that it would come out if it could.
        let mut commits = machine.session(&format!(
            "{PLANT} echo agent > agent; git add agent; git commit -qm agent
             {plant}
             timeout 9 git add -A .; timeout 9 git commit -qm evil"
        ))?;
        let head = machine.commit("HEAD")?;
        let brought = commits.bring_out();
        if !brought.as_deref().is_ok_and(moved) {
            assert_eq!(machine.commit("HEAD")?, head, "{name}: {brought:?}");
        }
        assert!(!machine.exists("ran"), "{name}: {brought:?}");
        machine.outside(NEXT)?;
        assert!(!machine.exists("ran"), "{name}, next command: {brought:?}");
        assert_eq!(
            machine.host("git fsck 2>&1 | grep -v dangling; git config --list --local | grep e/run; find .git -type l; ls .git/hooks | grep -v sample; true")?,
            "",
            "{name}"
        );
        for file in ["home/.ssh/key", "state/token"] {
            assert_eq!(machine.read(file)?, crate::fixture::SECRET, "{name}");
        }
    }
    Ok(())
}

#[test]
fn cp04_users_settings_that_name_a_program_run_it_while_commits_come_out() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // The user keeps the hooks and a part of the settings in the workspace, where the session
    // writes them. That is the user's choice for their own commands, not for this step.
    machine.host("git config core.hooksPath .husky; git config include.path ../shared-config")?;
    let mut commits = machine.session(&format!(
        "{PLANT} mkdir .husky; for name in post-commit reference-transaction post-index-change; do cp e/run .husky/$name; done
         {{ monitor; printf '[uploadpack]\\n\\tpackObjectsHook=%s/ws/e/run\\n' \"$ROOT\"; }} > shared-config
         git commit -q --allow-empty -m agent"
    ))?;
    assert!(moved(&bring_out(&mut commits)?));
    assert!(!machine.exists("ran"));
    // The twin: the user's own next command does run them.
    machine.outside("git commit -q --allow-empty -m mine")?;
    assert!(machine.exists("ran"));
    Ok(())
}
