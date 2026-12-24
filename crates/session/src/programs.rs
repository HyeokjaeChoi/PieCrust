//! Where pi, node and the developer tools are on this machine.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use piecrust_boundary::{Programs, UserEnvironment};

/// Where `pnpm install` puts what `packages/pi-extension` asks for.
const MODULES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../node_modules");
const PI_CLI: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../packages/pi-extension/node_modules/@earendil-works/pi-coding-agent/dist/bundle/cli.js"
);
/// What `xcode-select` chose, and where Linux has its tools.
const DEVELOPER_DIR: &str = if cfg!(target_os = "macos") {
    "/var/db/xcode_select_link"
} else {
    "/usr"
};

/// Finds the programs that a session needs. `helper` is `piecrust-inside` or a program that acts
/// as it, `executables` is every other PieCrust program that takes part. An error says what the
/// user can do about it.
pub fn programs(helper: PathBuf, executables: Vec<PathBuf>) -> Result<Programs, String> {
    let on_disk = |path: &str, remedy: &str| {
        fs::canonicalize(path).map_err(|error| format!("{path}: {error}. {remedy}"))
    };
    let install =
        "PieCrust 폴더에서 pi를 설치하세요: corepack enable; pnpm install --frozen-lockfile --prod";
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
        developer_dir: on_disk(
            DEVELOPER_DIR,
            "개발자 도구를 설치하세요: xcode-select --install",
        )?,
        helper,
        executables,
    })
}

/// What a host command gets of the environment that this process was started with.
///
/// A UI that was started from Finder or the Dock has only the system's short `PATH`, and passes
/// that on.
#[expect(
    clippy::disallowed_methods,
    reason = "the one place that reads what is passed on to host commands"
)]
pub fn environment() -> Result<UserEnvironment, String> {
    Ok(UserEnvironment {
        path: std::env::var_os("PATH").unwrap_or_default(),
        home: std::env::home_dir().ok_or("this user has no home directory")?,
        config_home: std::env::var_os("XDG_CONFIG_HOME").filter(|path| !path.is_empty()),
        language: std::env::var_os("LANG"),
    })
}

/// The installation that the first `node` in `path` belongs to: the directory above `bin/node`.
///
/// The sandbox may read `bin`, `lib`, `include` and `share` of that directory. For
/// `~/.local/bin/node` they would be those of every program in `~/.local` and for `~/bin/node`
/// those of the home, so an installation in the home must lie in a directory that is named after
/// node, as every version manager has it.
fn node(path: &OsStr, home: Option<&Path>) -> Result<PathBuf, String> {
    let found = std::env::split_paths(path)
        .filter(|directory| directory.is_absolute())
        .find_map(|directory| fs::canonicalize(directory.join("node")).ok())
        .ok_or("PATH에 node가 없습니다. pi 1.10.0에는 Node 22.19 이상이 필요합니다")?;
    let installation = found
        .parent()
        .and_then(Path::parent)
        .filter(|above| above.join("bin/node") == found)
        .ok_or_else(|| {
            format!(
                "{}는 설치된 node의 bin/node가 아닙니다. PATH의 맨 앞에 진짜 node를 두세요",
                found.display()
            )
        })?;
    let home = home.ok_or("이 사용자에게 홈 폴더가 없습니다")?;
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
            "node가 {}에 설치되어 있어서, 샌드박스가 거기 있는 다른 프로그램까지 읽게 됩니다. \
             nvm, fnm, Homebrew처럼 node만의 폴더에 두세요",
            installation.display()
        ));
    }
    Ok(installation.to_owned())
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::hash::{BuildHasher, RandomState};
    use std::os::unix::fs::symlink;

    use super::node;

    #[test]
    fn cp04_node_in_a_shared_directory_opens_the_home_to_the_sandbox() {
        let root = fs::canonicalize(std::env::temp_dir()).unwrap();
        let root = root.join(format!("pc-{:x}", RandomState::new().hash_one(0_u8)));
        let home = root.join("home/nodefan");
        let install = |directory: &str| {
            let bin = home.join(directory).join("bin");
            fs::create_dir_all(&bin).unwrap();
            fs::write(bin.join("node"), "").unwrap();
            node(bin.as_os_str(), Some(&home))
        };
        // The name of the user does not count as a name for the directory.
        for shared in ["", ".local", "tools"] {
            let refused = install(shared).unwrap_err();
            assert!(refused.contains("다른 프로그램까지"), "{refused}");
        }
        for own in [".nvm/versions/node/v24.22.1", "node-v24.22.1-darwin-arm64"] {
            assert_eq!(install(own), Ok(home.join(own)));
        }
        // What counts is where the program lies, not the link that PATH names.
        let links = root.join("links");
        fs::create_dir(&links).unwrap();
        symlink(home.join(".local/bin/node"), links.join("node")).unwrap();
        assert!(node(links.as_os_str(), Some(&home)).is_err());
        // Outside the home, but above it.
        fs::create_dir(root.join("bin")).unwrap();
        fs::write(root.join("bin/node"), "").unwrap();
        assert!(node(root.join("bin").as_os_str(), Some(&home)).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
