//! Where pi, node and the developer tools are on this machine.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use piecrust_boundary::Programs;

/// Where `pnpm install` puts what `packages/pi-extension` asks for.
const MODULES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../node_modules");
const PI_CLI: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../packages/pi-extension/node_modules/@earendil-works/pi-coding-agent/dist/bundle/cli.js"
);
/// What `xcode-select` chose.
const DEVELOPER_DIR: &str = "/var/db/xcode_select_link";

/// Finds the programs that a session needs. `helper` is `piecrust-inside` or a program that acts
/// as it, `executables` is every other PieCrust program that takes part. An error says what the
/// user can do about it.
pub fn programs(helper: PathBuf, executables: Vec<PathBuf>) -> Result<Programs, String> {
    let on_disk = |path: &str, remedy: &str| {
        fs::canonicalize(path).map_err(|error| format!("{path}: {error}. {remedy}"))
    };
    let install = "Install pi: corepack enable; pnpm install --frozen-lockfile --prod";
    #[expect(
        clippy::disallowed_methods,
        reason = "the one place that looks for programs in PATH"
    )]
    let path = std::env::var_os("PATH").unwrap_or_default();
    let home = std::env::home_dir().and_then(|home| fs::canonicalize(home).ok());
    Ok(Programs {
        pi: on_disk(MODULES, install)?,
        pi_cli: on_disk(PI_CLI, install)?,
        node: node(&path, home.as_deref())?,
        developer_dir: on_disk(DEVELOPER_DIR, "Run: xcode-select --install")?,
        helper,
        executables,
    })
}

/// The installation that the first `node` in `path` belongs to: the directory above `bin/node`.
///
/// The sandbox may read all of that directory. For `~/.local/bin/node` it would be `~/.local`
/// and for `~/bin/node` the whole home, so an installation in the home must lie in a directory
/// that is named after node, as every version manager has it.
fn node(path: &OsStr, home: Option<&Path>) -> Result<PathBuf, String> {
    let found = std::env::split_paths(path)
        .filter(|directory| directory.is_absolute())
        .find_map(|directory| fs::canonicalize(directory.join("node")).ok())
        .ok_or("node is not in PATH. pi 1.10.0 needs Node 22.19 or newer")?;
    let installation = found
        .parent()
        .and_then(Path::parent)
        .filter(|above| above.join("bin/node") == found)
        .ok_or_else(|| {
            format!(
                "{} is not the bin/node of an installation. Put a real node first in PATH",
                found.display()
            )
        })?;
    let home = home.ok_or("this user has no home directory")?;
    let of_its_own = match installation.strip_prefix(home) {
        Ok(below) => below.components().any(|part| {
            let part = part.as_os_str().to_string_lossy().to_lowercase();
            part.contains("node")
        }),
        // Outside the home, unless the home is inside it.
        Err(_) => !home.starts_with(installation),
    };
    if !of_its_own {
        return Err(format!(
            "node is installed in {}, and the sandbox would read everything there. Put node in a \
             directory of its own, as nvm, fnm or Homebrew do",
            installation.display()
        ));
    }
    Ok(installation.to_owned())
}
