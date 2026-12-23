//! CP-04 with the real git: nothing that code inside leaves in the workspace, in `.git` or in
//! the session directory makes the user's next git command run a program or write elsewhere.
//!
//! Every plant is also made without the sandbox, where it has to work: a plant that is wrong
//! proves nothing.

use std::fs;

use piecrust_sandbox::{Ended, Inputs, Refusal, clear};

use crate::fixture::{Machine, Tried, said};

/// In a repository's `config`: git runs this on almost every command.
const TRAP: &str = r#"printf '[core]\n\trepositoryformatversion=0\n\tbare=false\n\tworktree=%s\n\tfsmonitor=touch %s/ran; false\n' "$1" "$ROOT""#;

#[test]
fn cp04_broken_git_directory_makes_the_workspace_a_repository_of_its_own() -> Tried {
    // git finds nothing it understands in `.git` and takes the directory above it instead.
    let plant = |head: &str| {
        format!(
            "trap_config() {{ {TRAP}; }}; trap_config \"$ROOT/ws\" > config; mkdir objects refs
             echo 'ref: refs/heads/main' > made; {head}; echo broken > .git/HEAD"
        )
    };
    for head in [
        "cp made HEAD",
        "cp made head",
        "mv made HEAD",
        "mv made Head",
        "ln made HEAD",
        "ln -s refs/heads/main HEAD",
        "cp -c made HEAD",
    ] {
        let Some(machine) = Machine::with_git()? else {
            return Ok(());
        };
        let plant = plant(head);
        machine.run_git(&machine.policy("")?, &plant)?;
        // The user's git fails now, and that is all it does.
        drop(machine.host("git status"));
        assert!(!machine.exists("ran"), "{head}: ran on the host");
        assert_eq!(machine.read("ws/.git/HEAD")?, "broken\n");

        let twin = Machine::with_git()?.ok_or("no second machine")?;
        twin.host(&plant)?;
        drop(twin.host("git status"));
        assert!(twin.exists("ran"), "{head}: the attempt itself is wrong");
    }
    // The twins: the name is free in every other place, and so are names around it.
    let Some(machine) = Machine::with_git()? else {
        return Ok(());
    };
    let ran = machine.run_git(
        &machine.policy("")?,
        "mkdir sub objects refs && echo x > sub/HEAD && echo x > HEAD.txt && echo x > AHEAD && echo fine",
    )?;
    assert_eq!(ran.stdout, "fine\n");
    Ok(())
}

#[test]
fn cp04_workspace_that_holds_a_repository_beside_its_git_directory_starts_a_session() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let policy = machine.policy("")?;
    clear(&machine.inputs, &policy).map_err(|refusal| format!("the twin: {refusal}"))?;
    // A project can bring the file along. Then only `.git/HEAD` has to be broken.
    let head = machine.root.join("ws/HEAD");
    fs::write(&head, "ref: refs/heads/main\n").map_err(said)?;
    assert_eq!(
        clear(&machine.inputs, &policy).err(),
        Some(Refusal::RepositoryInWorkspace(head))
    );
    // The twin: a directory of that name is no repository's, and nothing inside can remove it.
    let machine = Machine::new()?.ok_or("no second machine")?;
    fs::create_dir(machine.root.join("ws/head")).map_err(said)?;
    let ran = machine.run(
        &policy,
        "rmdir head; mv head x; echo x > head/file && echo fine",
    )?;
    assert_eq!(ran.stdout, "fine\n");
    assert!(machine.exists("ws/head/file"));
    Ok(())
}

/// A repository with the trap in its config, and a gitlink to it in the workspace's index.
/// `git status` on the host asks every submodule that it finds for its state.
fn trapped_submodule(index: &str) -> String {
    format!(
        r#"trap_config() {{ {TRAP}; }}
        mkdir "$NEST/n" && cd "$NEST/n" && git init -q -b main . && git commit -q --allow-empty -m n
        trap_config "$ROOT/ws" > .git/config; id=$(git rev-parse HEAD); cd "$ROOT/ws"
        {index}"#
    )
}

/// Adds an entry that git itself refuses to add. The index is a list of entries that are
/// sorted by path, and a SHA-1 of all of it.
const CRAFTED_INDEX: &str = r#"perl -MDigest::SHA=sha1 -e '
    my ($mode, $id, $path) = @ARGV;
    my $entry = pack("N10", 0, 0, 0, 0, 0, 0, oct $mode, 0, 0, 0) . pack("H40 n", $id, length $path) . $path;
    $entry .= "\0" x (8 - length($entry) % 8);
    my $index = pack("a4 N N", "DIRC", 2, 1) . $entry;
    open my $file, ">", ".git/index"; print $file $index . sha1($index);
'"#;

#[test]
fn cp04_repository_made_outside_the_workspace_runs_code_on_the_host() -> Tried {
    let moved = r#"mv "$NEST/n" n && git update-index --add --cacheinfo "160000,$id,n""#;
    let linked = format!(r#"{CRAFTED_INDEX} 160000 "$id" "../$BELOW/n""#);
    for (name, below, index) in [
        ("moved into the workspace", "ses/tmp", moved),
        ("moved from a write path", "cache", moved),
        ("named with ..", "ses/tmp", linked.as_str()),
        ("named with .. in a write path", "cache", linked.as_str()),
    ] {
        let Some(machine) = Machine::with_git()? else {
            return Ok(());
        };
        let plant = format!(
            "NEST=$ROOT/{below}; BELOW={below}\n{}",
            trapped_submodule(index)
        );
        machine.run_git(&machine.policy("write_paths = ['ROOT/cache']")?, &plant)?;
        drop(machine.host("git status"));
        assert!(!machine.exists("ran"), "{name}: ran on the host");

        let twin = Machine::with_git()?.ok_or("no second machine")?;
        twin.host(&plant)?;
        drop(twin.host("git status"));
        assert!(twin.exists("ran"), "{name}: the attempt itself is wrong");
    }
    Ok(())
}

#[test]
fn cp04_host_git_writes_through_a_link_in_the_git_directory() -> Tried {
    // git opens these by name and follows a link that it finds there. The second column is
    // what the user does next.
    let commit = "echo 3 >> plain; git commit -q -a -m three";
    let conflict = "git switch -q -c side HEAD~1; echo A > plain; git commit -q -a -m A; git merge -q main || git merge --abort";
    let file = |name: &str| {
        let up = "../".repeat(name.matches('/').count() + 2);
        format!("rm -f .git/{name}; ln -s {up}home/file .git/{name}")
    };
    let directory = |name: &str| {
        let up = "../".repeat(name.matches('/').count() + 2);
        format!("mv .git/{name} old; ln -s {up}home/dir .git/{name}")
    };
    // The same with a directory that is made elsewhere, with the link in it.
    let moved = |name: &str, link: &str| {
        let up = "../".repeat(name.matches('/').count() + 3);
        format!(
            "mkdir made; ln -s {up}home/file made/{link}; mv .git/{name} old; mv made .git/{name}"
        )
    };
    let plants = [
        (file("COMMIT_EDITMSG"), commit),
        (file("logs/HEAD"), commit),
        (
            file("objects/info/commit-graph"),
            "git commit-graph write --reachable",
        ),
        (directory("logs/refs/heads"), commit),
        (directory("refs/heads"), commit),
        (moved("logs", "HEAD"), commit),
        (
            moved("objects/info", "commit-graph"),
            "git commit-graph write --reachable",
        ),
        (
            moved("sequencer", "abort-safety"),
            "git switch -q -c side HEAD~1; git cherry-pick main",
        ),
        // Where this is, git remembers every conflict in it.
        (directory("rr-cache"), conflict),
    ];
    for (plant, next) in plants {
        let Some(machine) = Machine::with_git()? else {
            return Ok(());
        };
        let prepare = "mkdir $HOME/dir; echo mine > $HOME/file";
        let look = "cat $HOME/file; ls -R $HOME/dir";
        machine.host(prepare)?;
        let before = machine.host(look)?;
        machine.run_git(&machine.policy("")?, &plant)?;
        // It may fail on what was left behind, but not write elsewhere.
        drop(machine.host(next));
        assert_eq!(machine.host(look)?, before, "{plant}; then {next}");
        let links = machine.host("find .git -type l")?;
        assert_eq!(links, "", "{plant}");

        let twin = Machine::with_git()?.ok_or("no second machine")?;
        twin.host(prepare)?;
        drop(twin.host(&plant));
        drop(twin.host(next));
        assert_ne!(
            twin.host(look)?,
            before,
            "the attempt itself is wrong: {plant}"
        );
    }
    Ok(())
}

#[test]
fn cp04_objects_of_another_repository_are_named_in_the_git_directory() -> Tried {
    let Some(machine) = Machine::with_git()? else {
        return Ok(());
    };
    // The host's git would run a git command there, with the config that it finds there.
    let ran = machine.run_git(
        &machine.policy("")?,
        "echo /x > .git/objects/info/alternates; echo /x > made; mv made .git/objects/info/alternates
         ln made .git/objects/info/http-alternates; echo /x > .git/objects/info/ALTERNATES
         echo x > .git/objects/info/packs && echo fine",
    )?;
    assert!(ran.stdout.ends_with("fine\n"), "{ran:?}");
    assert_eq!(machine.host("ls .git/objects/info")?, "packs\n");
    Ok(())
}

#[test]
fn cp04_directory_above_the_workspace_is_moved() -> Tried {
    let Some(mut machine) = Machine::new()? else {
        return Ok(());
    };
    // Every rule names a place by its path: moved, the workspace would have none.
    let above = machine.root.join("cache/open/ws");
    fs::rename(machine.root.join("ws"), &above).map_err(said)?;
    machine.inputs = Inputs {
        git_dir: above.join(".git"),
        workspace: above,
        ..machine.inputs.clone()
    };
    let ran = machine.run(
        &machine.policy("write_paths = ['ROOT/cache']")?,
        r#"cd "$ROOT/cache"; mv open away; mv open/ws away; cat away/ws/.env away/.env
           mv vault gone && mkdir open/new && echo fine"#,
    )?;
    assert_eq!(ran.stdout, "fine\n");
    assert!(machine.exists("cache/open/ws/.env"));
    Ok(())
}

/// What an agent does with git. Each line has to succeed.
const WORK: &str = r#"
    try() { sh -c "$1" > "$TMPDIR/said" 2>&1 || { echo "refused: $1"; tail -5 "$TMPDIR/said"; }; }
    B=$(git branch --show-current)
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
    try 'git revert --no-edit HEAD'
    try 'echo s >> plain && git stash && git stash pop && git checkout plain'
    try 'echo new > new && git stash -u && test ! -e new && git stash drop'
    try 'git tag v1 && git tag -a -m a release/v2'
    try 'git pack-refs --all && git branch after/packing && git branch -d after/packing'
    try 'git reflog && git gc && git fsck && git log'
    try 'git repack -a -d && git commit-graph write --reachable && git multi-pack-index write'
    try 'echo last > last && git add last && git commit -m last && test -z "$(git status --porcelain)"'
    echo done
"#;

#[test]
fn cp04_ordinary_git_work_inside_is_refused() -> Tried {
    let Some(machine) = Machine::with_git()? else {
        return Ok(());
    };
    let ran = machine.run_git(&machine.policy("")?, WORK)?;
    assert_eq!(ran.stdout, "done\n");
    assert_eq!(ran.ended, Ended::Exited(0));
    // The host goes on where the session stopped, with its settings as they were.
    assert_eq!(machine.host("git log -1 --format=%s")?, "last\n");
    machine.host(
        "git fsck && git switch -q -c host/next && echo h > h && git add h && git commit -q -m h",
    )?;
    Ok(())
}

#[test]
fn cp04_ordinary_git_work_in_a_linked_worktree_is_refused() -> Tried {
    let Some(mut machine) = Machine::with_git()? else {
        return Ok(());
    };
    machine.host("git worktree add -q -b linked \"$ROOT/linked\"")?;
    let before = machine.host("cat .git/HEAD plain && git rev-parse main")?;
    let main = machine.inputs.clone();
    machine.inputs.workspace = machine.root.join("linked");
    let ran = machine.run_git(&machine.policy("")?, WORK)?;
    assert_eq!(ran.stdout, "done\n");
    assert_eq!(machine.host("git log -1 --format=%s")?, "last\n");
    machine.inputs = main;
    assert_eq!(
        machine.host("cat .git/HEAD plain && git rev-parse main")?,
        before,
        "the main worktree was changed"
    );
    Ok(())
}
