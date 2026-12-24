//! Where pi, node and the developer tools are on this machine.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use piecrust_boundary::node_version;
use piecrust_boundary::{Programs, UserEnvironment};

/// The checkout that this program was built from, where `pnpm install` puts pi. `None` in the
/// build for the app, which carries pi with it and must not know where it was built.
const CHECKOUT: Option<&str> = if option_env!("PIECRUST_BUNDLE").is_some() {
    None
} else {
    Some(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
};
/// Below the checkout, or below `Contents/Resources/pi` of the app.
const MODULES: &str = "node_modules";
const PI_CLI: &str =
    "packages/pi-extension/node_modules/@earendil-works/pi-coding-agent/dist/bundle/cli.js";
/// What the newest pi asks for.
const OLDEST_NODE: (u32, u32) = (22, 19);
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
    let on_disk = |path: &Path, remedy: &str| {
        fs::canonicalize(path).map_err(|error| format!("{}: {error}. {remedy}", path.display()))
    };
    let (root, install) = installation(&helper)?;
    #[expect(
        clippy::disallowed_methods,
        reason = "the one place that looks for programs in PATH"
    )]
    let path = std::env::var_os("PATH").unwrap_or_default();
    let home = std::env::home_dir().and_then(|home| fs::canonicalize(home).ok());
    Ok(Programs {
        pi: on_disk(&root.join(MODULES), install)?,
        pi_cli: on_disk(&root.join(PI_CLI), install)?,
        node: node(&path, home.as_deref())?,
        developer_dir: on_disk(
            Path::new(DEVELOPER_DIR),
            "개발자 도구를 설치하세요: xcode-select --install",
        )?,
        helper,
        executables,
    })
}

/// Without a boundary there is no session, so nothing has to say the version.
#[cfg(not(unix))]
fn node_version(_installation: &Path) -> Option<String> {
    None
}

/// Where pi is, for the helper at this place, and what to do if it is not there.
fn installation(helper: &Path) -> Result<(PathBuf, &'static str), String> {
    let contents = helper
        .parent()
        .filter(|programs| programs.ends_with("Contents/MacOS"))
        .and_then(Path::parent);
    if let Some(contents) = contents {
        let remedy = "앱이 온전하지 않습니다. 저장소에서 scripts/bundle-macos.sh로 다시 만드세요";
        return Ok((contents.join("Resources/pi"), remedy));
    }
    let checkout = CHECKOUT.ok_or("이 프로그램은 PieCrust.app 안에서만 돕니다")?;
    let remedy =
        "PieCrust 폴더에서 pi를 설치하세요: corepack enable; pnpm install --frozen-lockfile --prod";
    Ok((checkout.into(), remedy))
}

/// What a host command gets of the environment that this process was started with.
///
/// The app that was started from Finder gives the `PATH` of the login shell to this process.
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
        .ok_or(
            "PATH에 node가 없습니다. pi 1.10.0에는 Node 22.19 이상이 필요합니다. node를 설치하고 \
             터미널에서 node --version이 되는지 확인한 뒤 PieCrust를 다시 여세요",
        )?;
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
    // Read from a file, so that no program runs. One that does not say it is left to pi.
    if let Some(version) = node_version(installation)
        && too_old(&version)
    {
        return Err(format!(
            "node {version}은 너무 낮습니다. pi 1.10.0에는 Node {}.{} 이상이 필요합니다. 새 node를 \
             설치하고 터미널에서 node --version으로 확인한 뒤 PieCrust를 다시 여세요",
            OLDEST_NODE.0, OLDEST_NODE.1
        ));
    }
    Ok(installation.to_owned())
}

fn too_old(version: &str) -> bool {
    let mut numbers = version.split('.').map(|number| number.parse::<u32>().ok());
    match (numbers.next().flatten(), numbers.next().flatten()) {
        (Some(major), Some(minor)) => (major, minor) < OLDEST_NODE,
        _ => false,
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::hash::{BuildHasher, RandomState};
    use std::os::unix::fs::symlink;

    use super::{installation, node};

    #[test]
    fn cp05_node_that_is_too_old_for_pi_starts() {
        let root = fs::canonicalize(std::env::temp_dir()).unwrap();
        let root = root.join(format!("pc-{:x}", RandomState::new().hash_one(0_u8)));
        let with = |version: (u32, u32)| {
            let installation = root.join(format!("node-{}.{}", version.0, version.1));
            fs::create_dir_all(installation.join("bin")).unwrap();
            fs::create_dir_all(installation.join("include/node")).unwrap();
            fs::write(installation.join("bin/node"), "").unwrap();
            let header = format!(
                "#define NODE_MAJOR_VERSION {}\n#define NODE_MINOR_VERSION {}\n\
                 #define NODE_PATCH_VERSION 0\n",
                version.0, version.1
            );
            fs::write(installation.join("include/node/node_version.h"), header).unwrap();
            node(
                installation.join("bin").as_os_str(),
                Some(&root.join("home")),
            )
        };
        for old in [(18, 20), (22, 18)] {
            let refused = with(old).unwrap_err();
            assert!(refused.contains("너무 낮습니다"), "{refused}");
        }
        for new in [(22, 19), (23, 0), (24, 1)] {
            assert!(with(new).is_ok(), "{new:?}");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cp05_app_looks_for_pi_in_the_checkout() {
        let app = "/Applications/PieCrust.app/Contents";
        let helper = format!("{app}/MacOS/piecrust-inside");
        let (root, _) = installation(helper.as_ref()).unwrap();
        assert_eq!(root, std::path::Path::new(app).join("Resources/pi"));
    }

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
