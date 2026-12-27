// The commit of a checkout, for build.rs. The tests of `asked` include it as well.

/// Runs git in `folder`. `None` without git, or outside a checkout.
#[expect(
    clippy::disallowed_methods,
    reason = "build.rs asks git for the commit that is built"
)]
fn git(folder: &std::path::Path, arguments: &[&str]) -> Option<String> {
    let output = std::process::Command::new("git")
        .args(arguments)
        .current_dir(folder)
        // git sets these for its hooks, and they would name another repository.
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .output()
        .ok()?;
    let said = String::from_utf8(output.stdout).ok()?;
    let said = said.trim();
    (output.status.success() && !said.is_empty()).then(|| said.to_owned())
}
