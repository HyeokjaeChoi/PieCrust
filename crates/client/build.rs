//! What `--version` says of a build. Only a release build records the commit: in development,
//! every commit would build the programs again.

use std::path::Path;

include!("commit.rs");

fn main() -> Result<(), String> {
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
    let read = |file: &Path| {
        std::fs::read_to_string(file)
            .map_err(|error| format!("cannot read {}: {error}", file.display()))
    };
    // The extension pins one version of pi, and scripts/arch-check.mjs one revision of rune.
    let between = |text: &str, start: &str, end: char| {
        let rest = text.split_once(start)?.1;
        Some(rest.split_once(end)?.0.to_owned())
    };
    let pi = between(
        &read(&package)?,
        "\"@earendil-works/pi-coding-agent\": \"",
        '"',
    )
    .ok_or_else(|| {
        format!(
            "cannot find @earendil-works/pi-coding-agent version in {}",
            package.display()
        )
    })?;
    let rune = between(&read(&lock)?, "github.com/anomalyco/rune?rev=", '#')
        .ok_or_else(|| format!("cannot find rune revision in {}", lock.display()))?;
    #[expect(
        clippy::disallowed_methods,
        reason = "cargo tells a build script its profile in the environment"
    )]
    let commit = if std::env::var("PROFILE").is_ok_and(|profile| profile == "release") {
        // Another commit moves HEAD or the branch that it names, which may be packed.
        for path in watch_paths(here) {
            println!("cargo::rerun-if-changed={}", path.display());
        }
        match git(here, &["rev-parse", "HEAD"]) {
            Ok(commit) => commit,
            Err(reason) => {
                let reason = reason.replace(['\r', '\n'], " ");
                println!("cargo::warning=PIECRUST_COMMIT is unknown: {reason}");
                "unknown".to_owned()
            }
        }
    } else {
        "not recorded in a debug build".to_owned()
    };
    println!("cargo::rustc-env=PIECRUST_COMMIT={commit}");
    println!("cargo::rustc-env=PIECRUST_PI={pi}");
    println!("cargo::rustc-env=PIECRUST_RUNE={rune}");
    Ok(())
}
