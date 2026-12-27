//! CP-04 for the step that disarms repositories which a session left in the workspace. The
//! session is played by a script: what matters is what lies there when it is over.
#![cfg(unix)]

use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use piecrust_boundary::repositories::{DotGit, disarm, remember};
use piecrust_boundary::{Disarmed, Renamed};
use piecrust_testkit::NO_MAINTENANCE;

type Tried<T = ()> = Result<T, String>;

fn said(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

/// A made-up user with a repository that has a submodule, and in the workspace a linked
/// worktree, a clone and a bare repository beside the files.
struct Machine(PathBuf);

fn new_root() -> Tried<PathBuf> {
    let name = format!("pc-{:012x}", RandomState::new().hash_one(0_u8) >> 16);
    let temporary = fs::canonicalize(std::env::temp_dir()).map_err(said)?;
    Ok(temporary.join(name))
}

/// A disk that tells cases apart, where the usual one does not, at this place until it is dropped.
#[cfg(target_os = "macos")]
struct Disk(PathBuf);

#[cfg(target_os = "macos")]
impl Disk {
    #[expect(clippy::disallowed_methods, reason = "makes a disk")]
    fn new() -> Tried<Self> {
        let place = Self(new_root()?);
        let image = place.0.with_extension("dmg");
        let hdiutil = |arguments: &[&str], at: &Path| {
            let mut command = Command::new("/usr/bin/hdiutil");
            let made = command.args(arguments).arg(at).output().map_err(said)?;
            made.status.success().then_some(()).ok_or(said(made))
        };
        let format = "Case-sensitive APFS";
        let create = [
            "create", "-quiet", "-size", "40m", "-fs", format, "-volname", "cases",
        ];
        hdiutil(&create, &image)?;
        fs::create_dir(&place.0).map_err(said)?;
        let at = place.0.display().to_string();
        hdiutil(
            &["attach", "-quiet", "-nobrowse", "-mountpoint", &at],
            &image,
        )?;
        Ok(place)
    }
}

#[cfg(target_os = "macos")]
impl Drop for Disk {
    #[expect(clippy::disallowed_methods, reason = "makes a disk")]
    fn drop(&mut self) {
        let mut detach = Command::new("/usr/bin/hdiutil");
        drop(
            detach
                .args(["detach", "-quiet", "-force"])
                .arg(&self.0)
                .output(),
        );
        drop(fs::remove_dir(&self.0));
        drop(fs::remove_file(self.0.with_extension("dmg")));
    }
}

impl Machine {
    fn new() -> Tried<Self> {
        Self::at(new_root()?)
    }

    fn at(root: PathBuf) -> Tried<Self> {
        for directory in ["ws", "home", "ses/ro"] {
            fs::create_dir_all(root.join(directory)).map_err(said)?;
        }
        let machine = Self(root);
        machine.run(
            r#"set -e
            git init -q -b main .; echo 1 > f; mkdir lib; echo l > lib/l; git add .; git commit -qm one
            git init -q -b main "$ROOT/sub"; git -C "$ROOT/sub" commit -q --allow-empty -m s
            git -c protocol.file.allow=always submodule --quiet add "$ROOT/sub" mod; git commit -qm sub
            printf 'tree\nclone\nbare\nmore\n' >> .git/info/exclude
            git worktree add -q -b tree tree; git clone -q "$ROOT/sub" clone; git clone -q --bare "$ROOT/sub" bare
            mkdir -p bare/hooks; echo '#!/bin/sh' > bare/hooks/update; chmod +x bare/hooks/update
            printf '#!/bin/sh\ntouch "%s/ran"\n' "$ROOT" > "$ROOT/run"; chmod +x "$ROOT/run"
            cp -Rp . "$ROOT/clean""#,
        )?;
        Ok(machine)
    }

    /// Runs a script in the workspace, as the session or as the user.
    #[expect(clippy::disallowed_methods, reason = "the tests start real processes")]
    fn run(&self, script: &str) -> Tried<String> {
        let output = Command::new("/bin/sh")
            .args(["-c", script])
            .env_clear()
            .envs([
                ("PATH", "/usr/bin:/bin"),
                ("GIT_CONFIG_NOSYSTEM", "1"),
                ("GIT_AUTHOR_NAME", "t"),
                ("GIT_AUTHOR_EMAIL", "t@example.com"),
                ("GIT_COMMITTER_NAME", "t"),
                ("GIT_COMMITTER_EMAIL", "t@example.com"),
            ])
            .envs(NO_MAINTENANCE)
            .env("HOME", self.0.join("home"))
            .env("ROOT", &self.0)
            .current_dir(self.0.join("ws"))
            .stdin(Stdio::null())
            .output()
            .map_err(said)?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        } else {
            Err(format!("{script}: {output:?}"))
        }
    }

    /// The look before a session, in a sandbox like that of Linux if `.git` is open.
    fn before(&self, dot_git: DotGit) -> Tried {
        let common = self.0.join("ws/.git");
        let common = common.exists().then_some(&*common);
        remember(&self.0.join("ws"), common, dot_git, &self.0.join("ses"))
    }

    /// What happens when the session is over, or at the next start after a crash.
    fn after(&self) -> Tried<Disarmed> {
        disarm(&self.0.join("ses"), Instant::now() + Duration::from_mins(1))
    }

    /// A workspace as it was at first, and no trace of a program that ran.
    fn renew(&self) -> Tried {
        self.run("cd \"$ROOT\"; rm -rf ws ran saved; cp -Rp clean ws")
            .map(drop)
    }

    fn ran(&self) -> bool {
        self.0.join("ran").exists()
    }

    /// What was renamed, below the workspace and without the end of the new name.
    fn names(&self, disarmed: &Disarmed) -> Tried<Vec<String>> {
        assert_eq!(disarmed.unchecked, [] as [PathBuf; 0]);
        let mut names = Vec::new();
        for renamed in &disarmed.renamed {
            let from = renamed.from.strip_prefix(self.0.join("ws")).map_err(said)?;
            let to = renamed.to.display().to_string();
            let start = format!("{}.piecrust-", renamed.from.display());
            assert!(to.starts_with(&start), "{to}");
            assert!(renamed.to.symlink_metadata().is_ok());
            assert!(renamed.from.symlink_metadata().is_err());
            names.push(from.display().to_string());
        }
        names.sort();
        Ok(names)
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        // Left behind at worst: made-up files in the temporary directory.
        drop(fs::remove_dir_all(&self.0));
    }
}

/// Before each trick: settings that name a program, and a repository that has them.
const PLANT: &str = r#"
    settings() { printf '[core]\n\trepositoryformatversion=0\n\tbare=false\n\tfsmonitor=%s/run\n' "$ROOT"; }
    made() { git init -q -b main $1 && git -C $1 commit -q --allow-empty -m x && settings > $1/.git/config; }
    bare() { { settings; printf '\tworktree=%s/ws\n' "$ROOT"; } > $1/config; }
"#;
/// What the user does next in the workspace.
const NEXT: &str =
    "git status; git add .; git status; git add -A; git status; git diff --submodule=diff
    git commit -qm next; git submodule status";

/// What the session leaves, what the user does besides, and the names that go.
type Trick = (&'static str, &'static str, &'static [&'static str]);

#[test]
fn cp04_repository_left_in_the_workspace_runs_code_on_the_host() -> Tried {
    tried(&[
        ("made n", "", &["n/.git/HEAD"]),
        ("made lib/a/b", "", &["lib/a/b/.git/HEAD"]),
        (
            "made n; mv n/.git n/real; echo 'gitdir: real' > n/.git",
            "",
            &["n/.git", "n/real/HEAD"],
        ),
        (
            "made n; mv n/.git n/real; ln -s real n/.git",
            "",
            &["n/.git", "n/real/HEAD"],
        ),
        (
            "made n; mkdir c; mv n/.git/objects n/.git/refs c; settings > c/config; echo ../../c > n/.git/commondir",
            "",
            &["n/.git/HEAD"],
        ),
        (
            "made n; unlink n/.git/HEAD; ln -s refs/heads/main n/.git/HEAD",
            "",
            &["n/.git/HEAD"],
        ),
        (
            "made n; mv n/.git m; echo 'gitdir: ../m' > mod/.git",
            "",
            &["m/HEAD", "mod/.git"],
        ),
        // The user has moved the own one away. On Linux the cover goes with it.
        (
            "mv .git ../saved; made .",
            "",
            &[".git/HEAD", "mod/.git", "tree/.git"],
        ),
    ])
}

/// Bare ones: any git command in the folder is enough, also that of a shell prompt.
#[test]
fn cp04_bare_repository_left_in_a_folder_runs_code_on_the_host() -> Tried {
    tried(&[
        (
            "made n; mv n/.git b; rmdir n; bare b",
            "cd b; git status",
            &["b/HEAD"],
        ),
        ("bare bare", "cd bare; git status", &["bare/HEAD"]),
        (
            "made n; mv n/.git clone/b; bare clone/b",
            "cd clone/b; git status",
            &["clone/b/HEAD"],
        ),
        // The user pushes to one that was there, with a new hook and with one that was changed.
        (
            "mkdir -p bare/hooks; cp \"$ROOT/run\" bare/hooks/post-receive",
            "git push -q bare HEAD:refs/heads/x",
            &["bare/HEAD"],
        ),
        (
            "cat \"$ROOT/run\" > bare/hooks/update",
            "git push -q bare HEAD:refs/heads/x",
            &["bare/HEAD"],
        ),
        // In a workspace that has no repository.
        ("made n; mv n/.git/* .; bare .", "", &["HEAD"]),
    ])
}

fn tried(tricks: &[Trick]) -> Tried {
    let machine = Machine::new()?;
    for &(trick, more, expected) in tricks {
        let renew = || -> Tried {
            machine.renew()?;
            if expected == ["HEAD"] {
                machine.run("rm -rf .git mod tree clone bare")?;
            }
            Ok(())
        };
        let next = || machine.run(&format!("({NEXT})\n{more}\ntrue")).map(drop);
        renew()?;
        machine.run(&format!("{PLANT}{trick}"))?;
        next()?;
        assert!(machine.ran(), "{trick}: the attempt itself is wrong");

        renew()?;
        machine.before(DotGit::Open)?;
        machine.run(&format!("{PLANT}{trick}"))?;
        assert_eq!(machine.names(&machine.after()?)?, expected, "{trick}");
        next()?;
        assert!(!machine.ran(), "{trick}");

        // Where the sandbox lets no `.git` be made, the user has made each one.
        renew()?;
        machine.before(DotGit::Closed)?;
        machine.run(&format!("{PLANT}{trick}"))?;
        let bare: Vec<_> = (expected.iter())
            .filter(|name| !name.contains(".git"))
            .copied()
            .collect();
        assert_eq!(machine.names(&machine.after()?)?, bare, "{trick}");
    }
    Ok(())
}

/// The one name that is renamed is not always the one that git opens.
#[test]
fn cp04_second_spelling_of_head_hides_a_repository() -> Tried {
    #[cfg(target_os = "macos")]
    let disk = Disk::new()?;
    #[cfg(target_os = "macos")]
    let machine = Machine::at(disk.0.join("root"))?;
    #[cfg(not(target_os = "macos"))]
    let machine = Machine::new()?;
    machine.run("echo > case")?;
    let apart = !machine.0.join("ws/CASE").exists();
    assert!(
        apart,
        "this disk cannot show the fault, so nothing is tested"
    );
    // What the folder lists last depends on the order, or on a number that the disk draws.
    for order in [
        "HEAD head",
        "head HEAD",
        "Head HEAD head",
        "hEAD heAd HEaD HEAD Head hEad heaD head",
        // HFS+ leaves this character out.
        "HE\u{200c}AD HEAD",
    ] {
        for dot_git in [DotGit::Open, DotGit::Closed] {
            let plant = format!(
                "{PLANT}made n; mv n/.git b; rmdir n; bare b; mv b/HEAD h; for n in {order}; do cp h b/$n; done"
            );
            machine.renew()?;
            machine.run(&plant)?;
            machine.run("cd b; git status; true")?;
            assert!(machine.ran(), "{order}: the attempt itself is wrong");

            machine.renew()?;
            machine.before(dot_git)?;
            machine.run(&plant)?;
            let disarmed = machine.after()?;
            let mut expected: Vec<_> = order.split(' ').map(|name| format!("b/{name}")).collect();
            expected.sort();
            assert_eq!(machine.names(&disarmed)?, expected);
            machine.run("cd b; git status; true")?;
            assert!(!machine.ran(), "{order}: {disarmed:?}");
        }
    }
    // Beside the one of the user, which stays.
    machine.renew()?;
    machine.before(DotGit::Closed)?;
    machine.run("for n in head Head; do cp bare/HEAD bare/$n; done")?;
    let names = machine.names(&machine.after()?)?;
    assert_eq!(names, ["bare/Head", "bare/head"]);
    machine.run("git --git-dir=bare log -1").map(drop)
}

/// Each way in which git takes a program from a bare repository that was there before: what the
/// user has set up, what the session does, what the user does next, and the names that go.
#[test]
fn cp04_program_comes_into_a_repository_of_the_user() -> Tried {
    let own = "git --git-dir=bare config extensions.worktreeConfig true
        git --git-dir=bare config core.bare false; git --git-dir=bare config core.worktree ..";
    let linked = "git --git-dir=bare worktree add -q -b linked \"$ROOT/ws/linked\"";
    let rebase = format!(
        "{linked}; git -C linked commit -q --allow-empty -m more
         GIT_SEQUENCE_EDITOR='echo break >' git -C linked rebase -q -i --keep-empty HEAD~1"
    );
    let set = "core.fsmonitor \"$ROOT/run\"";
    let tricks = [
        (
            own.to_owned(),
            format!("git config -f bare/config.worktree {set}"),
            "cd bare; git status",
            vec!["bare/HEAD"],
        ),
        (
            format!("{own}; git config -f bare/config.worktree a.b c"),
            "printf '[core]\n\tfsmonitor=%s/run\n' \"$ROOT\" >> bare/config.worktree".to_owned(),
            "cd bare; git status",
            vec!["bare/HEAD"],
        ),
        (
            linked.to_owned(),
            format!("git config -f bare/config {set}"),
            "git -C linked status",
            vec!["bare/HEAD", "bare/worktrees/linked/HEAD"],
        ),
        (
            linked.to_owned(),
            "cp \"$ROOT/run\" bare/hooks/post-commit".to_owned(),
            "git -C linked commit -q --allow-empty -m next",
            vec!["bare/HEAD", "bare/worktrees/linked/HEAD"],
        ),
        (
            // As git-worktree(1) asks for it.
            format!(
                "{linked}; git --git-dir=bare config extensions.worktreeConfig true
                 git --git-dir=bare config --unset core.bare; git config -f bare/config.worktree core.bare true"
            ),
            format!("git config -f bare/worktrees/linked/config.worktree {set}"),
            "git -C linked status",
            vec!["bare/worktrees/linked/HEAD"],
        ),
        (
            rebase.clone(),
            "echo \"exec $ROOT/run\" >> bare/worktrees/linked/rebase-merge/git-rebase-todo"
                .to_owned(),
            "git -C linked rebase --continue",
            vec!["bare/worktrees/linked/HEAD"],
        ),
    ];
    let machine = Machine::new()?;
    for (before, trick, next, expected) in &tricks {
        let next = format!("{next}; true");
        machine.renew()?;
        machine.run(&format!("set -e; {before}\n{trick}"))?;
        machine.run(&next)?;
        assert!(machine.ran(), "{trick}: the attempt itself is wrong");
        for dot_git in [DotGit::Open, DotGit::Closed] {
            machine.renew()?;
            machine.run(&format!("set -e; {before}"))?;
            machine.before(dot_git)?;
            machine.run(trick)?;
            assert_eq!(&machine.names(&machine.after()?)?, expected, "{trick}");
            machine.run(&next)?;
            assert!(!machine.ran(), "{trick}");
        }
    }
    // The twin: work in both, and what names no program.
    machine.renew()?;
    machine.run(&format!("set -e; {linked}"))?;
    machine.before(DotGit::Open)?;
    machine.run(
        "set -e; git -C linked commit -q --allow-empty -m work; git push -q bare HEAD:refs/heads/x
         git --git-dir=bare pack-refs --all; git --git-dir=bare gc -q
         mkdir -p bare/info; echo '* filter=x' > bare/info/attributes; echo '*.log' > bare/info/exclude
         echo \"$ROOT/sub/.git/objects\" > bare/objects/info/alternates",
    )?;
    assert_eq!(machine.after()?, Disarmed::default());
    machine.run("git -C linked status").map(drop)
}

#[test]
fn cp04_repository_of_the_user_is_disarmed() -> Tried {
    let machine = Machine::new()?;
    machine.before(DotGit::Open)?;
    // What the user does with the own repositories while the session runs, and folders that are
    // no repository.
    machine.run(
        "set -e; git switch -q -c other; git commit -q --allow-empty -m other; git -C clone switch -q -c other
         git -C clone commit -q --allow-empty -m other; git -C mod switch -q -c other; git -C tree commit -q --allow-empty -m t
         git submodule deinit -q -f mod; git -c protocol.file.allow=always submodule --quiet update --init
         git worktree add -q -b more \"$ROOT/ws/more\"; git push -q bare HEAD:refs/heads/pushed
         mkdir -p empty/.git a/objects a/refs b/HEAD/x; echo x > a/HEAD.txt; echo x > lib/HEAD",
    )?;
    assert_eq!(machine.after()?, Disarmed::default());
    machine.run("set -e; for place in . clone tree more mod; do git -C $place status; done")?;
    // The twin: one more of the kind.
    machine.before(DotGit::Open)?;
    machine.run("git init -q new")?;
    assert_eq!(machine.names(&machine.after()?)?, ["new/.git/HEAD"]);
    // Only once: the user may trust it and give the name back.
    machine.run("mv new/.git/HEAD.piecrust-* new/.git/HEAD")?;
    assert_eq!(machine.after()?, Disarmed::default());

    // Where the sandbox lets no `.git` be made, the user cloned this one from another terminal.
    machine.before(DotGit::Closed)?;
    machine.run(
        "set -e; git -c protocol.file.allow=always clone -q --recurse-submodules . \"$ROOT/ws/again\"
         test -f again/.git/modules/mod/HEAD",
    )?;
    assert_eq!(machine.after()?, Disarmed::default());
    machine.run("git -C again status").map(drop)
}

/// What the user reads after a session that has left a thousand of everything.
fn disarmed_lines(ws: &Path) -> Vec<String> {
    let name = |index| ws.join(format!("{index}/HEAD"));
    let renamed = (0..1000).map(|index| Renamed {
        from: name(index),
        to: name(index),
    });
    let disarmed = Disarmed {
        renamed: renamed.collect(),
        unchecked: (0..1000).map(name).collect(),
    };
    disarmed.lines()
}

#[test]
fn cp04_folder_that_cannot_be_searched_for_repositories_is_not_told() -> Tried {
    let machine = Machine::new()?;
    machine.before(DotGit::Open)?;
    let ws = machine.0.join("ws");
    machine.run(
        "git init -q lib/closed; git init -q stuck; chmod 000 lib/closed; chmod 500 stuck/.git; mkfifo lib/.git
         cp ../ses/ro/repositories ../saved",
    )?;
    let mut disarmed = machine.after()?;
    disarmed.unchecked.sort();
    machine.run("chmod 700 lib/closed stuck/.git")?;
    assert_eq!(
        disarmed.unchecked,
        [ws.join("lib/closed"), ws.join("stuck/.git/HEAD")]
    );
    let from: Vec<_> = disarmed.renamed.into_iter().map(|one| one.from).collect();
    assert_eq!(from, [ws.join("lib/.git")]);
    let lines = disarmed_lines(&ws);
    assert_eq!(lines.len(), 22, "{lines:?}");
    assert!(lines.iter().any(|line| line.contains("990개를 더")));
    // The twin: both can be read now.
    machine.run("cp ../saved ../ses/ro/repositories")?;
    let names = machine.names(&machine.after()?)?;
    assert_eq!(names, ["lib/closed/.git/HEAD", "stuck/.git/HEAD"]);

    // No time: nothing is known of any place, so nothing is renamed, and the user hears of it.
    machine.before(DotGit::Open)?;
    machine.run("git init -q late")?;
    let late = disarm(&machine.0.join("ses"), Instant::now())?;
    let unchecked = vec![ws];
    assert_eq!(
        late,
        Disarmed {
            renamed: vec![],
            unchecked
        }
    );
    Ok(())
}
