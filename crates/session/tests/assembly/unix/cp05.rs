//! CP-05 for a whole session: which repository it opens, and what a refused start leaves.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::Command;

use piecrust_boundary::Refusal;

use super::fixture::{
    Place, Root, Tried, ask, bash, check, done, entries, named_pipe, on_runtime, output, outside,
    said, same,
};

fn git(directory: &Path, arguments: &[&str]) -> Tried<String> {
    let identity = ["-c", "user.name=t", "-c", "user.email=t@example.com"];
    outside("/usr/bin/git", &[&identity, arguments].concat(), directory)
}

/// A repository with one commit and a linked worktree.
fn repository(root: &Root, name: &str, worktree: &Path) -> Tried<std::path::PathBuf> {
    let main = root.0.join(name);
    fs::create_dir(&main).map_err(said)?;
    git(&main, &["init", "-q", "-b", "main", "."])?;
    git(&main, &["commit", "-q", "--allow-empty", "-m", "first"])?;
    let worktree = worktree.to_str().ok_or("not UTF-8")?;
    git(&main, &["worktree", "add", "-q", "-b", "side", worktree])?;
    Ok(main)
}

pub(crate) fn cp05_linked_worktree_starts_without_its_repository() -> Tried {
    let root = Root::new()?;
    let script = "git -c user.name=t -c user.email=t@example.com commit -q --allow-empty -m inside
        git log --format=%s
        echo x > ../../main/new || echo refused";
    let place = Place::new(&root, "a", [bash(script), done()])?;
    let main = repository(&root, "main", &place.path("ws"))?;
    on_runtime(async {
        let open = place.open().await?;
        let said = output(&open.turn().await?)?;
        check(
            said.starts_with("inside\nfirst\n") && said.contains("refused"),
            "inside",
            said,
        )?;
        open.end().await.map(drop)
    })?;
    same(
        "the branch in the main repository",
        &*git(&main, &["log", "--format=%s", "side"])?,
        "inside\nfirst\n",
    )?;
    same("the main checkout", main.join("new").exists(), false)
}

pub(crate) fn cp05_forged_git_link_opens_another_repository() -> Tried {
    let root = Root::new()?;
    // Another repository of the same user, with a worktree that is not the workspace.
    let victim = repository(&root, "victim", &root.0.join("real"))?;
    let victim = victim.join(".git").display().to_string();

    // A repository inside the workspace that lists the workspace as its worktree and names the
    // other repository as the common one.
    let forged = |place: &Place| -> Tried {
        let fake = place.path("ws/fake/worktrees/x");
        fs::create_dir_all(&fake).map_err(said)?;
        fs::write(fake.join("commondir"), format!("{victim}\n")).map_err(said)?;
        fs::write(
            place.path("ws/.git"),
            format!("gitdir: {}\n", fake.display()),
        )
        .map_err(said)
    };
    type Prepare<'a> = &'a dyn Fn(&Place) -> Tried;
    let cases: [(&str, Prepare<'_>); 6] = [
        ("a file that names it", &|place| {
            fs::write(place.path("ws/.git"), format!("gitdir: {victim}\n")).map_err(said)
        }),
        ("a file that names another worktree of it", &|place| {
            let link = format!("gitdir: {victim}/worktrees/real\n");
            fs::write(place.path("ws/.git"), link).map_err(said)
        }),
        ("a repository in the workspace that names it", &|place| {
            forged(place)?;
            let back = format!("{}\n", place.text("ws/.git"));
            fs::write(place.path("ws/fake/worktrees/x/gitdir"), back).map_err(said)
        }),
        ("a link to it", &|place| {
            symlink(&victim, place.path("ws/.git")).map_err(said)
        }),
        ("a named pipe", &|place| named_pipe(&place.path("ws/.git"))),
        ("a named pipe where the way back should be", &|place| {
            forged(place)?;
            named_pipe(&place.path("ws/fake/worktrees/x/gitdir"))
        }),
    ];
    for (number, (what, prepare)) in cases.into_iter().enumerate() {
        let place = Place::new(&root, &number.to_string(), [])?;
        prepare(&place)?;
        on_runtime(async {
            let refusal = place.refusal().await?;
            same(what, refusal, Refusal::Git(place.path("ws/.git")))
        })?;
        same(what, place.path("r").exists(), false)?;
    }
    Ok(())
}

/// The directories of all sessions lie in it, and later the sockets of the UIs.
pub(crate) fn cp05_directory_of_all_sessions_is_open_to_one_of_them() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [])?;
    on_runtime(async {
        for (run_dir, workspace) in [("ws/r", "ws"), ("r", "r/other")] {
            place.private(run_dir)?;
            place.private(workspace)?;
            let mut inputs = place.inputs()?;
            inputs.run_dir = place.path(run_dir);
            inputs.workspace = place.path(workspace);
            let refusal = piecrust_boundary::start(inputs).await.err();
            let refusal = refusal.ok_or(format!("{run_dir}: it started"))?.to_string();
            let root = fs::canonicalize(place.path(workspace)).map_err(said)?;
            let named = refusal.contains(&root.display().to_string());
            check(
                named && refusal.contains("PieCrust의 파일과"),
                run_dir,
                refusal,
            )?;
        }
        Ok(())
    })
}

pub(crate) fn cp05_refused_start_leaves_something_behind() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [])?;
    // A helper that writes down what the probe is told, the proxy's port with it, and fails.
    let helper = root.0.join("helper");
    fs::write(&helper, "#!/bin/sh\nprintf '%s\\n' \"$@\" > told\nexit 1\n").map_err(said)?;
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o755)).map_err(said)?;
    on_runtime(async {
        let mut inputs = place.inputs()?;
        inputs.programs.helper = helper;
        let refusal = piecrust_boundary::start(inputs).await.err();
        check(
            matches!(&refusal, Some(refused) if matches!(refused.refusal, Refusal::Sandbox(_))),
            "the refusal",
            &refusal,
        )?;
        same("session directories", entries(&place.path("r"))?, vec![])?;

        let told = fs::read_to_string(place.path("ws/told")).map_err(said)?;
        let port = if cfg!(target_os = "macos") {
            told.lines()
                .find_map(|line| line.strip_prefix("proxy=connect:"))
        } else {
            // `watch`, a descriptor, and the ports that lead out.
            told.lines()
                .nth(2)
                .and_then(|ports| ports.split(',').next())
        };
        let port = port.ok_or_else(|| format!("no port: {told}"))?;
        // The runtime closes the listener in the turn after the proxy was dropped.
        tokio::task::yield_now().await;
        let answer = ask(port.parse().map_err(said)?, "").await;
        check(
            answer
                .as_ref()
                .is_err_and(|error| error.contains("ConnectionRefused")),
            "the proxy",
            answer,
        )
    })
}

/// This harness is what says that the sandbox holds, so a name that it lacks must not pass.
#[expect(clippy::disallowed_methods, reason = "runs this test program again")]
pub(crate) fn cp05_run_of_a_test_that_is_not_there_passes() -> Tried {
    let absent = Command::new(std::env::current_exe().map_err(said)?)
        .args(["--exact", "cp05_no_such_test"])
        .output()
        .map_err(said)?;
    let told = String::from_utf8_lossy(&absent.stderr);
    check(
        !absent.status.success() && told.contains("no such test"),
        "a failure",
        (absent.status, &told),
    )
}
