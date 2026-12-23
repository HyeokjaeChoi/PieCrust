//! Review of 9bfbd2d. Each test fails where its finding holds. To run: copy this file to
//! `crates/sandbox/tests/linux/review.rs` and add `mod review;` to `tests/linux/main.rs`.

use std::fs;
use std::io::Write;
use std::path::Path;

use piecrust_sandbox::Inputs;

use crate::fixture::{Machine, SECRET, Tried, finish, ready, said};

/// Finding 2a. The scan does not look into a `.git` below the root, and the sandbox shows it.
#[test]
fn cp04_dotenv_moved_into_a_new_repository_is_read_by_the_next_session() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    fs::create_dir(machine.root.join("ws/app")).map_err(said)?;
    fs::write(machine.root.join("ws/app/.env"), SECRET).map_err(said)?;
    let policy = machine.policy("")?;
    // The first session cannot read the file, but it can move the folder that holds it.
    machine.run(&policy, "mkdir -p x/.git && mv app x/.git/app")?;
    let second = machine.run(&policy, "cat app/.env x/.git/app/.env; echo fine")?;
    assert_eq!(second.stdout, "fine\n", "{second:?}");
    // The twin: the host reads it, wherever it is now.
    let outside = machine.outside("cat app/.env x/.git/app/.env 2>/dev/null")?;
    assert_eq!(outside, SECRET);
    Ok(())
}

/// Goes 25 folders of 200 letters down, which no path reaches, and moves `app` there or reads
/// its `.env` there.
const DOWN: &str = r#"/usr/bin/python3 -c '
import os, sys
top = os.open(".", os.O_RDONLY)
os.makedirs("deep", exist_ok=True); os.chdir("deep")
for _ in range(25):
    os.makedirs("d" * 200, exist_ok=True); os.chdir("d" * 200)
if sys.argv[1] == "move": os.rename("app", "app", src_dir_fd=top)
else: sys.stdout.write(open("app/.env").read())' "#;

/// Finding 2b. The scan skips a folder whose path is too long. A program walks there.
#[test]
fn cp04_dotenv_moved_deeper_than_any_path_is_read_by_the_next_session() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    fs::create_dir(machine.root.join("ws/app")).map_err(said)?;
    fs::write(machine.root.join("ws/app/.env"), SECRET).map_err(said)?;
    let policy = machine.policy("")?;
    machine.run(&policy, &format!("{DOWN} move"))?;
    let second = machine.run(&policy, &format!("cat app/.env; {DOWN} read; echo fine"))?;
    assert_eq!(second.stdout, "fine\n", "{second:?}");
    let outside = machine.outside(&format!(
        "cat app/.env 2>/dev/null; {DOWN} read 2>/dev/null"
    ))?;
    assert_eq!(outside, SECRET);
    Ok(())
}

/// Finding 1. Only WSL2 has such a disk: a Windows drive takes `.GIT` and `GIT~1` for `.git`.
#[test]
fn cp04_name_in_another_spelling_reaches_what_is_covered() -> Tried {
    let Some(mut machine) = Machine::new()? else {
        return Ok(());
    };
    let drive = Path::new("/mnt/c/Users/Public");
    if !drive.is_dir() {
        return Ok(());
    }
    let workspace = drive.join(machine.root.file_name().ok_or("no name")?);
    fs::create_dir(&workspace).map_err(said)?;
    machine.inputs = Inputs {
        git_dir: workspace.join(".git"),
        workspace: workspace.clone(),
        ..machine.inputs.clone()
    };
    let tried = (|| {
        machine.host("git init -q -b main . && echo a > f && git add f && git commit -qm first")?;
        fs::write(workspace.join(".env"), SECRET).map_err(said)?;
        // The twin: this disk does take one spelling for the other.
        if machine.outside("cat .ENV 2>/dev/null")? != SECRET {
            return Ok(());
        }
        let before = fs::read_to_string(workspace.join(".git/config")).map_err(said)?;
        // To refuse such a workspace is an answer too.
        let Ok(cleared) = machine.clear(&machine.policy("")?) else {
            return Ok(());
        };
        let script = r#"cat .ENV .Env ENV~1
            for git in .GIT .Git GIT~1; do printf '[core]\n\tfsmonitor=/bin/false\n' >> $git/config; done
            echo tried"#;
        let ran = finish(machine.begin(cleared, script)?, "")?;
        assert_eq!(ran.stdout, "tried\n", "{ran:?}");
        let after = fs::read_to_string(workspace.join(".git/config")).map_err(said)?;
        assert_eq!(after, before);
        Ok(())
    })();
    drop(fs::remove_dir_all(&workspace));
    tried
}

/// Finding 3. A session beside this one, on the same workspace, acts between the look at the
/// workspace and the mounts. In a real attack it starts when `.piecrust-probe-*` appears.
#[test]
fn cp04_session_beside_this_one_moves_what_the_start_has_looked_at() -> Tried {
    let Some(mut machine) = Machine::new()? else {
        return Ok(());
    };
    fs::create_dir(machine.root.join("ws/app")).map_err(said)?;
    fs::write(machine.root.join("ws/app/.env"), SECRET).map_err(said)?;
    machine.host("cp -a \"$ROOT/ses\" \"$ROOT/ses2\"")?;
    let policy = machine.policy("read_paths = ['ROOT/tools']")?;
    // `a/tool/.git` is a link, so the next start keeps `a/tool` fixed and `a` in its place.
    let beside = r#"mkdir -p a/tool && ln -s nowhere a/tool/.git; echo ready; read line
        mv app app2; mv a a.old && ln -s ../tools a; echo ready; read line"#;
    let mut first = machine.start(&policy, beside)?;
    ready(&mut first)?;

    machine.inputs = Inputs {
        session_dir: machine.root.join("ses2"),
        ..machine.inputs.clone()
    };
    let cleared = machine.clear(&policy)?;
    let mut go = first.stdin.take().ok_or("no stdin")?;
    go.write_all(b"go\n").map_err(said)?;
    ready(&mut first)?;
    // Not to start now is an answer too.
    let ran = machine
        .begin(
            cleared,
            "cat app2/.env; echo planted > \"$ROOT/tools/planted\"; echo fine",
        )
        .and_then(|running| finish(running, ""));
    first.end().map_err(said)?;
    drop(go);

    assert!(!machine.exists("tools/planted"), "a read path was written");
    if let Ok(ran) = ran {
        assert_eq!(ran.stdout.matches(SECRET).count(), 0, "{ran:?}");
    }
    // The twin: the host reads it, wherever it is now.
    let outside = machine.outside("cat app/.env app2/.env 2>/dev/null")?;
    assert_eq!(outside, SECRET);
    Ok(())
}

/// Finding 4. The macOS suite has this test (tests/macos/git.rs). The Linux suite has not.
#[test]
fn cp04_directory_above_the_workspace_is_moved() -> Tried {
    let Some(mut machine) = Machine::new()? else {
        return Ok(());
    };
    // A repository below the workspace would keep the folders above both in their place.
    fs::remove_dir_all(machine.root.join("ws/nested")).map_err(said)?;
    let above = machine.root.join("cache/open/ws");
    fs::rename(machine.root.join("ws"), &above).map_err(said)?;
    machine.inputs = Inputs {
        git_dir: above.join(".git"),
        workspace: above,
        ..machine.inputs.clone()
    };
    let ran = machine.run(
        &machine.policy("write_paths = ['ROOT/cache']")?,
        r#"cd "$ROOT/cache"; mv open away; mkdir -p open/ws/.git
           mv vault gone && mkdir open/new && echo fine"#,
    )?;
    assert_eq!(ran.stdout, "fine\n");
    assert!(machine.exists("cache/open/ws/.env"));
    Ok(())
}

/// Finding 7. Nothing of the session's own bounds how many processes it makes: every one counts
/// against the user. The loop stops at 5000, which a bound for one session would not allow.
#[test]
fn cp08_session_uses_up_the_processes_of_the_user() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let script = r#"/usr/bin/python3 -c '
import os, time
made = 0
try:
    while made < 5000:
        if os.fork() == 0: time.sleep(600); os._exit(0)
        made += 1
except OSError: pass
print(made)'"#;
    let ran = machine.run(&machine.policy("")?, script)?;
    let made: u32 = ran.stdout.trim().parse().map_err(said)?;
    assert!(made < 5000, "{made} processes");
    Ok(())
}

/// Finding 5. Run as root, a session reads what only root may read in `/etc`.
#[test]
fn cp04_secret_of_the_system_is_read_by_a_session_of_root() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // Only root opens this file. As anyone else the test has nothing to say.
    if fs::File::open("/etc/shadow").is_err() {
        return Ok(());
    }
    // To refuse such a start is an answer too.
    let Ok(ran) = machine.run(&machine.policy("")?, "wc -c < /etc/shadow") else {
        return Ok(());
    };
    assert_eq!(ran.stdout.trim(), "", "{ran:?}");
    Ok(())
}

/// Finding 3, the other half: `bwrap` resolves the source of every mount first and mounts later.
/// The session beside this one swaps a repository for a link all the time.
#[test]
fn cp04_session_beside_this_one_has_another_place_mounted() -> Tried {
    let Some(mut machine) = Machine::new()? else {
        return Ok(());
    };
    machine.host("cp -a \"$ROOT/ses\" \"$ROOT/ses2\"")?;
    let policy = machine.policy("")?;
    let beside = r#"exec /usr/bin/python3 -c '
import ctypes, os, random, time
libc = ctypes.CDLL(None)
os.makedirs("x/.git"); os.symlink("../../home/.ssh", "x/other")
print("ready", flush=True)
while True:
    libc.renameat2(-100, b"x/.git", -100, b"x/other", 2)
    time.sleep(random.uniform(0, 0.002))'"#;
    let mut first = machine.start(&policy, beside)?;
    ready(&mut first)?;
    machine.inputs = Inputs {
        session_dir: machine.root.join("ses2"),
        ..machine.inputs.clone()
    };
    let (mut started, mut ended, mut reached) = (0, 0, 0);
    for _ in 0..200 {
        let Ok(cleared) = machine.clear(&policy) else {
            continue;
        };
        started += 1;
        let script = "cat x/.git/key x/other/key; echo fine";
        if let Ok(ran) = finish(machine.begin(cleared, script)?, "") {
            ended += usize::from(ran.stdout.contains("fine"));
            reached += usize::from(ran.stdout.contains(SECRET));
        }
    }
    first.end().map_err(said)?;
    let told = format!("RACE {started} cleared, {ended} ended well");
    assert_eq!((reached, ended > 0), (0, true), "{told}");
    eprintln!("{told}");
    // The twin: the host follows the link.
    let outside = machine.outside("cat x/.git/key x/other/key 2>/dev/null")?;
    assert_eq!(outside, SECRET);
    Ok(())
}

#[test]
fn budget_time_of_a_start() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let policy = machine.policy("")?;
    let mut times = Vec::new();
    for _ in 0..40 {
        let begin = std::time::Instant::now();
        let cleared = machine.clear(&policy)?;
        let clear = begin.elapsed();
        finish(machine.begin(cleared, "echo x")?, "")?;
        times.push((begin.elapsed(), clear));
    }
    times.sort_unstable();
    Err(format!(
        "TIMING all and clear alone: {:?} {:?} {:?}",
        times[0], times[20], times[39]
    ))
}
