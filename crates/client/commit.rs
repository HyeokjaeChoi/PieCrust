// The commit of a checkout, for build.rs. The tests of `asked` include it as well.

/// Runs git in `folder`. `Err` says why git failed or returned nothing.
#[expect(
    clippy::disallowed_methods,
    reason = "build.rs asks git for the commit that is built"
)]
fn git(folder: &std::path::Path, arguments: &[&str]) -> Result<String, String> {
    let output = std::process::Command::new("git")
        .args(arguments)
        .current_dir(folder)
        // git sets these for its hooks, and they would name another repository.
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .output()
        .map_err(|error| format!("could not run git: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stderr = stderr.trim();
        let detail = if stderr.is_empty() {
            String::new()
        } else {
            format!(": {stderr}")
        };
        return Err(format!("git exited with {}{detail}", output.status));
    }
    let said = String::from_utf8(output.stdout)
        .map_err(|error| format!("git output was not UTF-8: {error}"))?;
    let said = said.trim();
    if said.is_empty() {
        return Err("git returned empty output".to_owned());
    }
    Ok(said.to_owned())
}

/// Paths that change when another commit is made on the current branch.
/// When a loose ref file does not exist yet (a packed branch), watches the closest
/// existing parent directory inside `.git` so the next commit invalidates the build script.
fn watch_paths(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    let branch = git(folder, &["symbolic-ref", "-q", "HEAD"]).ok();
    let common_dir = git(folder, &["rev-parse", "--git-common-dir"])
        .ok()
        .map(|dir| folder.join(dir));
    let mut paths = Vec::new();
    let names = ["HEAD", "packed-refs"].into_iter().chain(branch.as_deref());
    for name in names {
        let Ok(file) = git(folder, &["rev-parse", "--git-path", name]) else {
            continue;
        };
        let file = folder.join(file);
        let target = if file.exists() {
            Some(file)
        } else {
            closest_existing_parent(&file, common_dir.as_deref())
        };
        if let Some(target) = target
            && !paths.contains(&target)
        {
            paths.push(target);
        }
    }
    paths
}

fn closest_existing_parent(
    file: &std::path::Path,
    stop: Option<&std::path::Path>,
) -> Option<std::path::PathBuf> {
    let mut dir = file.parent()?;
    loop {
        if dir.exists() {
            return Some(dir.to_owned());
        }
        if stop == Some(dir) {
            return None;
        }
        dir = dir.parent()?;
    }
}
