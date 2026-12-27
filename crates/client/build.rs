//! What `--version` says of a build. Only a release build records the commit: in development,
//! every commit would build the programs again.

use std::path::Path;

include!("commit.rs");

fn main() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = here.join("../..");
    let lock = root.join("Cargo.lock");
    let package = root.join("packages/pi-extension/package.json");
    for file in [
        Path::new("build.rs"),
        Path::new("commit.rs"),
        &lock,
        &package,
    ] {
        println!("cargo::rerun-if-changed={}", file.display());
    }
    let read = |file: &Path| std::fs::read_to_string(file).unwrap_or_default();
    // The extension pins one version of pi, and scripts/arch-check.mjs one revision of rune.
    let between = |text: &str, start: &str, end: char| {
        let rest = text.split_once(start)?.1;
        Some(rest.split_once(end)?.0.to_owned())
    };
    let unknown = || "unknown".to_owned();
    let pi = between(
        &read(&package),
        "\"@earendil-works/pi-coding-agent\": \"",
        '"',
    );
    let rune = between(&read(&lock), "github.com/anomalyco/rune?rev=", '#');
    #[expect(
        clippy::disallowed_methods,
        reason = "cargo tells a build script its profile in the environment"
    )]
    let commit = if std::env::var("PROFILE").is_ok_and(|profile| profile == "release") {
        // Another commit moves HEAD or the branch that it names, which may be packed.
        let branch = git(here, &["symbolic-ref", "-q", "HEAD"]);
        let names = ["HEAD", "packed-refs"].into_iter().chain(branch.as_deref());
        for name in names {
            if let Some(file) = git(here, &["rev-parse", "--git-path", name]) {
                let file = here.join(file);
                if file.exists() {
                    println!("cargo::rerun-if-changed={}", file.display());
                }
            }
        }
        git(here, &["rev-parse", "HEAD"]).unwrap_or_else(unknown)
    } else {
        "not recorded in a debug build".to_owned()
    };
    println!("cargo::rustc-env=PIECRUST_COMMIT={commit}");
    println!(
        "cargo::rustc-env=PIECRUST_PI={}",
        pi.unwrap_or_else(unknown)
    );
    println!(
        "cargo::rustc-env=PIECRUST_RUNE={}",
        rune.unwrap_or_else(unknown)
    );
}
