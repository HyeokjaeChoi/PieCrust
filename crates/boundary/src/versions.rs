//! Which versions a session runs with, as the files of the programs say. Nothing runs for it.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use piecrust_core::Text;
use serde::Deserialize;

/// Of a file that says a version. The files are small.
const READ: u64 = 64 << 10;

/// Names and versions. The files lie where the sandbox does not write. A program whose files say no
/// version is left out.
pub(crate) fn versions(node: &Path, pi_cli: &Path, git: Option<String>) -> Vec<(Text, Text)> {
    let node = node_version(node);
    // `dist/bundle/cli.js` of the package.
    let package = pi_cli
        .ancestors()
        .nth(3)
        .map(|root| root.join("package.json"));
    let pi = package.and_then(|package| pi_in(&read(&package)?));
    [("node", node), ("pi", pi), ("git", git)]
        .into_iter()
        .filter_map(|(name, version)| Some((Text::new(name), Text::new(&version?))))
        .collect()
}

/// The version of the node in this installation, as its header says it.
pub fn node_version(installation: &Path) -> Option<String> {
    let header = read(&installation.join("include/node/node_version.h"))?;
    node_in(&header)
}

fn read(file: &Path) -> Option<String> {
    let mut text = String::new();
    File::open(file)
        .ok()?
        .take(READ)
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}

fn node_in(header: &str) -> Option<String> {
    let number = |name: &str| {
        let start = format!("#define NODE_{name}_VERSION ");
        let digits = header.lines().find_map(|line| line.strip_prefix(&start))?;
        digits.trim().parse::<u32>().ok()
    };
    let (major, minor, patch) = (number("MAJOR")?, number("MINOR")?, number("PATCH")?);
    Some(format!("{major}.{minor}.{patch}"))
}

fn pi_in(package: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Package {
        version: String,
    }
    let package: Package = serde_json::from_str(package).ok()?;
    Some(package.version)
}

#[cfg(test)]
mod tests {
    use super::{node_in, pi_in};

    #[test]
    fn cp15_version_is_made_up_from_a_file_that_says_none() {
        let header = "// x\n#define NODE_MAJOR_VERSION 24\n#define NODE_MINOR_VERSION 22\n\
            #define NODE_PATCH_VERSION 1\n#define NODE_VERSION_IS_LTS 1\n";
        assert_eq!(node_in(header).as_deref(), Some("24.22.1"));
        assert_eq!(node_in(&header.replace("22", "x")), None);
        assert_eq!(node_in(""), None);
        assert_eq!(
            pi_in(r#"{"name":"pi","version":"1.10.0"}"#).as_deref(),
            Some("1.10.0")
        );
        assert_eq!(pi_in(r#"{"name":"pi"}"#), None);
        assert_eq!(pi_in(""), None);
    }
}
