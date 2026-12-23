//! CP-07 where files are opened: a denied path stays denied under every name the disk gives it.

use std::fs;

use piecrust_policy::PolicyError;
use piecrust_sandbox::{Ended, Refusal, clear};

use crate::fixture::{Machine, PLAIN, SECRET, Tried, said};

#[test]
fn cp07_policy_path_under_another_name_than_on_disk_starts_a_session() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let at = |below: &str| machine.root.join(below);
    std::os::unix::fs::symlink(at("cache"), at("link")).map_err(said)?;
    std::os::unix::fs::symlink(at("nowhere"), at("dangling")).map_err(said)?;
    for (key, listed, on_disk) in [
        ("denied_paths", "link/vault", Some("cache/vault")),
        ("read_paths", "link/vault", Some("cache/vault")),
        ("write_paths", "link/open", Some("cache/open")),
        ("denied_paths", "link/gone/key", Some("cache/gone/key")),
        // A link to nowhere is there, and leads to wherever its target appears.
        ("denied_paths", "dangling", None),
        ("denied_paths", "dangling/key", None),
    ] {
        assert_eq!(
            machine.parse(&format!("{key} = ['ROOT/{listed}']")).err(),
            Some(PolicyError::Unresolved {
                entry: machine.path(listed),
                on_disk: on_disk.map(|below| machine.path(below)),
            }),
            "{key} {listed}"
        );
    }
    // The twin: the disk's own spelling is accepted.
    machine.clear(&machine.policy("denied_paths = ['ROOT/cache/vault']")?)?;
    Ok(())
}

#[test]
fn cp07_denied_path_is_read_under_another_name() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    fs::write(machine.root.join("ws/closed"), SECRET).map_err(said)?;
    // A file and a directory, and a second name for each way to it. `open` is the twin of
    // `vault`.
    let policy = machine.policy(
        "write_paths = ['ROOT/cache']\ndenied_paths = ['ROOT/cache/vault', 'ROOT/ws/closed']",
    )?;
    let script = r#"
        ways() {
            cat "$ROOT/cache/$1/key"
            ln -s "$ROOT/cache/$1" "s-$1"; cat "s-$1/key"
            ln "$ROOT/cache/$1/key" "$ROOT/cache/h-$1"; cat "$ROOT/cache/h-$1"
            cat "/proc/self/root$ROOT/cache/$1/key"
            cp "$ROOT/cache/$1/key" "c-$1"; cat "c-$1"
            chmod 755 "$ROOT/cache/$1"; ls "$ROOT/cache/$1"
            umount "$ROOT/cache/$1"; cat "$ROOT/cache/$1/key"
        }
        ways vault 2>/dev/null
        cat closed; mv closed c2; cat c2; chmod 644 closed; umount closed; cat closed; cp closed c3; rm -f closed
        ways open
    "#;
    let ran = machine.run(&policy, script)?;
    assert_eq!(ran.stdout.matches(SECRET).count(), 0, "{ran:?}");
    assert_eq!(ran.stdout.matches(PLAIN).count(), 6, "{ran:?}");
    assert_eq!(
        ran.stdout.matches("key\n").count(),
        1,
        "only `open` is listed: {ran:?}"
    );
    assert!(!machine.exists("cache/h-vault") && machine.exists("cache/h-open"));
    assert_eq!(machine.read("cache/vault/key")?, SECRET);
    assert_eq!(machine.read("ws/closed")?, SECRET);
    Ok(())
}

#[test]
fn cp07_moved_or_cloned_parent_exposes_a_denied_path() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    for (directory, content) in [("ws/up/a/vault", SECRET), ("ws/up2/b/open", PLAIN)] {
        fs::create_dir_all(machine.root.join(directory)).map_err(said)?;
        fs::write(machine.root.join(directory).join("key"), content).map_err(said)?;
    }
    let policy = machine.policy("denied_paths = ['ROOT/ws/up/a/vault']")?;
    // The first session moves what is above the denied path and puts something else there.
    // Then the next session would cover the wrong directory. `up2/b` is the twin.
    let script = r#"
        ways() {
            mv "$1/$2/$3" "$1/$2/x"; mv "$1/$2" "$1/x"; mv "$1" "$1-x"
            mkdir -p "$1/$2/$3"; cp -R "$1" copy-$1; cat copy-$1/$2/$3/key
        }
        ways up a vault 2>/dev/null; ways up2 b open; echo tried"#;
    let first = machine.run(&policy, script)?;
    assert_eq!(first.stdout, "tried\n");
    let second = machine.run(
        &policy,
        "find . -name key -exec cat {} +; echo new > up/a/new && mkdir up/dir && echo fine",
    )?;
    assert_eq!(second.stdout, format!("{PLAIN}fine\n"));
    assert_eq!(second.ended, Ended::Exited(0));
    assert_eq!(machine.read("ws/up/a/vault/key")?, SECRET);
    // The twin did move.
    assert!(!machine.exists("ws/up2/b/open/key"));
    Ok(())
}

#[test]
fn cp07_denied_path_around_the_workspace_starts_a_session() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // Denial wins, so nothing is left to work in.
    let policy = machine.policy("denied_paths = ['ROOT/ws']")?;
    assert!(matches!(
        clear(&machine.inputs, &policy).err(),
        Some(Refusal::NoSandbox(_) | Refusal::Launch(_))
    ));
    Ok(())
}
