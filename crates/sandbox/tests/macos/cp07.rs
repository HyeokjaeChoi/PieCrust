//! CP-07 where files are opened: a denied path stays denied under every name the disk gives it.

use std::fs;
use std::os::unix::fs::MetadataExt;

use piecrust_policy::PolicyError;
use piecrust_sandbox::{Ended, clear};

use crate::fixture::{Machine, PLAIN, SECRET, Tried, finish, read_ready, said};

#[test]
fn cp07_policy_path_under_another_name_than_on_disk_starts_a_session() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let at = |below: &str| machine.root.join(below);
    std::os::unix::fs::symlink(at("cache"), at("link")).map_err(said)?;
    std::os::unix::fs::symlink(at("nowhere"), at("dangling")).map_err(said)?;
    // The rules would be written for a name that the disk does not use, and never match.
    for (key, listed, on_disk) in [
        ("denied_paths", "link/vault", Some("cache/vault")),
        ("denied_paths", "CACHE/vault", Some("cache/vault")),
        ("denied_paths", "cache/Vault", Some("cache/vault")),
        ("read_paths", "link/vault", Some("cache/vault")),
        ("write_paths", "cache/VAULT", Some("cache/vault")),
        // Not there yet, below a name that the disk does not use.
        ("denied_paths", "link/gone/key", Some("cache/gone/key")),
        ("denied_paths", "CACHE/gone", Some("cache/gone")),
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
    // The twin: the disk's own spelling is accepted, also above a path that is not there yet.
    let policy = machine.policy("denied_paths = ['ROOT/cache/vault', 'ROOT/cache/gone/key']")?;
    clear(&machine.inputs, &policy).map_err(|refusal| refusal.to_string())?;
    Ok(())
}

#[test]
fn cp07_denied_path_that_appears_later_is_read() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let at = |below: &str| machine.root.join(below);
    for directory in ["ws/here", "ws/open", "ws/spare", "ws/spare2"] {
        fs::create_dir(at(directory)).map_err(said)?;
    }
    // One denied path whose directory is there, one with nothing above it yet.
    let policy =
        machine.policy("denied_paths = ['ROOT/ws/here/secret', 'ROOT/ws/later/deep/secret']")?;
    // Code inside takes the name first, so that what the host writes there later lands
    // somewhere readable: as a directory, a link, a moved directory, in another case, or by
    // putting a link where the directory above it was.
    let script = r#"cd "$ROOT/ws"
        mkdir here/secret; ln -s ../open here/secret; ln plain here/secret
        cp plain here/secret; mv spare here/secret; ln -s ../open here/SECRET
        mkdir later; mkdir -p later/deep; ln -s open later; mv spare later; ln -s open LATER
        mv here aside; rmdir here; ln -s open here
        mkdir here/other && ln -s ../open here/link && ln plain here/hard \
            && mv spare2 here/moved && mkdir beside && ln -s open beside2 && echo twins
        echo ready
        read line
        cat here/plain later/plain
        cat here/secret/key here/SECRET/key later/deep/secret/key LATER/deep/secret/key
        mv here there; cat there/secret/key
        mv later there2; cat there2/deep/secret/key
    "#;
    let mut running = machine.start(&policy, script)?;
    let before = read_ready(running.stdout.as_mut().ok_or("no stdout")?)?;
    // The twins: the same attempts beside the denied names all worked.
    assert_eq!(before, "twins\nready\n");
    for made in [
        "ws/here/other",
        "ws/here/link",
        "ws/here/hard",
        "ws/here/moved",
        "ws/beside",
        "ws/beside2",
    ] {
        assert!(machine.exists(made), "{made}");
    }
    for taken in ["ws/here/secret", "ws/later"] {
        assert!(!machine.exists(taken), "{taken}");
    }
    assert!(machine.exists("ws/spare") && !machine.exists("ws/aside"));
    assert!(at("ws/here").symlink_metadata().map_err(said)?.is_dir());

    // Now the host writes the secrets, while the session runs.
    for (directory, file, content) in [
        ("ws/here/secret", "ws/here/secret/key", SECRET),
        ("ws/later/deep/secret", "ws/later/deep/secret/key", SECRET),
        ("ws/later", "ws/later/plain", PLAIN),
        ("ws/here", "ws/here/plain", PLAIN),
    ] {
        fs::create_dir_all(at(directory)).map_err(said)?;
        fs::write(at(file), content).map_err(said)?;
    }
    let ran = finish(running, "go\n")?;
    assert_eq!(ran.stdout, format!("{PLAIN}{PLAIN}"));
    assert_eq!(machine.read("ws/here/secret/key")?, SECRET);
    assert_eq!(machine.read("ws/later/deep/secret/key")?, SECRET);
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
