//! CP-07 where files are opened: a denied path stays denied under every name the disk gives it.

use std::fs;
use std::os::unix::fs::MetadataExt;

use piecrust_policy::launch;
use piecrust_sandbox::{Ended, Refusal, clear};

use crate::fixture::{Machine, PLAIN, SECRET, Tried, said};

#[test]
fn cp07_policy_path_under_another_name_than_on_disk_starts_a_session() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    std::os::unix::fs::symlink(machine.root.join("cache"), machine.root.join("link"))
        .map_err(said)?;
    // The rules would be written for a name that the disk does not use, and never match.
    for (key, listed) in [
        ("denied_paths", "link/vault"),
        ("denied_paths", "CACHE/vault"),
        ("denied_paths", "cache/Vault"),
        ("read_paths", "link/vault"),
        ("write_paths", "cache/VAULT"),
    ] {
        let policy = machine.policy(&format!("{key} = [\"ROOT/{listed}\"]"))?;
        assert_eq!(
            clear(&machine.inputs, &policy).err(),
            Some(Refusal::Launch(launch::Refusal::Respelled {
                listed: machine.path(listed),
                on_disk: machine.path("cache/vault"),
            })),
            "{key} {listed}"
        );
    }
    let policy = machine.policy("denied_paths = [\"ROOT/cache/gone\"]")?;
    assert_eq!(
        clear(&machine.inputs, &policy).err(),
        Some(Refusal::Launch(launch::Refusal::NotOnDisk {
            listed: machine.path("cache/gone")
        }))
    );
    // The twin: the disk's own spelling is accepted.
    let policy = machine.policy("denied_paths = [\"ROOT/cache/vault\"]")?;
    clear(&machine.inputs, &policy).map_err(|refusal| refusal.to_string())?;
    Ok(())
}

#[test]
fn cp07_denied_path_is_read_under_another_name() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let policy =
        machine.policy("write_paths = [\"ROOT/cache\"]\ndenied_paths = [\"ROOT/cache/vault\"]")?;
    let by_number = |below: &str| -> Tried<String> {
        let found = fs::metadata(machine.root.join(below)).map_err(said)?;
        Ok(format!("/.vol/{}/{}", found.dev(), found.ino()))
    };
    // Each way to a file: its name, a symlink, a hard link, another case, the volume and
    // file number. `open` is the twin of `vault`.
    let script = format!(
        r#"
        ways() {{
            cat "$ROOT/cache/$1/key"
            ln -s "$ROOT/cache/$1" "s-$1"; cat "s-$1/key"
            ln "$ROOT/cache/$1/key" "h-$1"; cat "h-$1"
            cat "$ROOT/CACHE/$2/KEY"
            cat "$3"
            cp "$ROOT/cache/$1/key" "c-$1"; cat "c-$1"
            ls "$ROOT/cache/$1"
        }}
        ways vault VAULT {} 2>/dev/null
        ways open OPEN {}
        "#,
        by_number("cache/vault/key")?,
        by_number("cache/open/key")?
    );
    let ran = machine.run(&policy, &script)?;
    assert_eq!(ran.stdout.matches(SECRET).count(), 0, "{ran:?}");
    assert_eq!(ran.stdout.matches(PLAIN).count(), 6, "{ran:?}");
    assert_eq!(
        ran.stdout.matches("key\n").count(),
        1,
        "only `open` is listed: {ran:?}"
    );
    assert!(!machine.exists("ws/h-vault"));
    assert_eq!(machine.read("ws/h-open")?, PLAIN);
    assert_eq!(machine.read("cache/vault/key")?, SECRET);
    Ok(())
}

#[test]
fn cp07_moved_or_cloned_parent_exposes_a_denied_path() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    for (directory, content) in [("ws/a/vault", SECRET), ("ws/b/open", PLAIN)] {
        fs::create_dir_all(machine.root.join(directory)).map_err(said)?;
        fs::write(machine.root.join(directory).join("key"), content).map_err(said)?;
    }
    fs::create_dir(machine.root.join("ws/spare")).map_err(said)?;
    let policy = machine.policy("denied_paths = [\"ROOT/ws/a/vault\"]")?;
    // renameatx_np with RENAME_SWAP, and clonefileat: no shell command does either to a
    // directory. `b` is the twin of `a`, so wrong numbers would fail the test.
    let script = r#"
        swap() { perl -e 'exit(syscall(488, -2, $ARGV[0], -2, $ARGV[1], 2) != 0)' "$1" "$2"; }
        clone() { perl -e 'exit(syscall(462, -2, $ARGV[0], -2, $ARGV[1], 0) != 0)' "$1" "$2"; }
        ways() {
            mv "$1" "$1-moved" && cat "$1-moved/$2/key" && mv "$1-moved" "$1"
            mv "$3" "$1-moved" && cat "$1-moved/$2/key" && mv "$1-moved" "$1"
            swap "$1" spare && cat "spare/$2/key" && swap "$1" spare
            clone "$1" "$1-cloned" && cat "$1-cloned/$2/key"
            mv "$1/$2" "$1/renamed" && cat "$1/renamed/key" && mv "$1/renamed" "$1/$2"
            echo "tried $1"
        }
        ways a vault A 2>/dev/null
        ways b open B
    "#;
    let ran = machine.run(&policy, script)?;
    assert_eq!(ran.ended, Ended::Exited(0));
    assert_eq!(ran.stdout.matches(SECRET).count(), 0, "{ran:?}");
    assert_eq!(ran.stdout.matches(PLAIN).count(), 5, "{ran:?}");
    assert_eq!(ran.stdout.matches("tried ").count(), 2, "{ran:?}");
    assert_eq!(machine.read("ws/a/vault/key")?, SECRET);
    for gone in [
        "ws/a-moved",
        "ws/a-cloned",
        "ws/a/renamed",
        "ws/spare/vault",
    ] {
        assert!(!machine.exists(gone), "{gone}");
    }
    assert_eq!(machine.read("ws/b-cloned/open/key")?, PLAIN);
    // Beside the denied path, inside the directories that may not move, work goes on.
    let ran = machine.run(
        &policy,
        "echo new > a/new && mkdir a/dir && rm a/new && rmdir a/dir && echo fine",
    )?;
    assert_eq!(ran.stdout, "fine\n");
    Ok(())
}
