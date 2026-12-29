//! What the user typed to start a UI. Both UIs read it the same way.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::{Check, Config, Health, Open};

#[derive(Debug, PartialEq, Eq)]
pub enum Asked {
    Version,
    Help,
    /// Begin with this session, or with the list.
    Begin(Option<Open>),
    /// Say what would stop a session here: [`doctor`].
    Doctor,
}

/// How a UI of this name is started.
pub fn usage(name: &str) -> String {
    format!(
        "{name}                 이 폴더에서 새 세션을 시작합니다. 홈 폴더에서는 목록을 엽니다\n\
         {name} <폴더>          그 폴더에서 새 세션을 시작합니다\n\
         {name} --continue      이 폴더의 마지막 세션을 이어서 합니다\n\
         {name} --resume        세션 목록에서 고릅니다\n\
         {name} --resume <ID>   그 세션을 이어서 합니다\n\
         {name} doctor          세션이 열리지 않을 까닭을 찾고 고치는 법을 알려 줍니다\n\
         {name} --version       버전을 보여 줍니다"
    )
}

/// What this build of a UI is made of.
pub fn version(name: &str) -> String {
    format!(
        "{name} {}\ncommit {}\nprotocol {}\npi {}\nrune {}",
        env!("CARGO_PKG_VERSION"),
        env!("PIECRUST_COMMIT"),
        piecrust_protocol::PROTOCOL,
        env!("PIECRUST_PI"),
        env!("PIECRUST_RUNE"),
    )
}

/// Reads the arguments of this process. An error is a sentence for the user.
pub fn asked() -> Result<Asked, String> {
    let folder = std::env::current_dir();
    let folder = folder.map_err(|error| format!("지금 폴더를 읽을 수 없습니다: {error}"))?;
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    read(&arguments, &folder, std::env::home_dir().as_deref())
}

fn read(arguments: &[OsString], folder: &Path, home: Option<&Path>) -> Result<Asked, String> {
    let begin = |open| Ok(Asked::Begin(open));
    let words: Vec<Option<&str>> = arguments.iter().map(|word| word.to_str()).collect();
    match *words {
        [] => begin(is_project(folder, home).then(|| Open::New(folder.to_owned()))),
        [Some("--version")] => Ok(Asked::Version),
        // A folder of that name is `./doctor`.
        [Some("doctor")] => Ok(Asked::Doctor),
        [Some("--help" | "-h")] => Ok(Asked::Help),
        [Some("--continue" | "-c")] => match is_project(folder, home) {
            true => begin(Some(Open::Last(folder.to_owned()))),
            // No session belongs here, so the list is all that there is to continue.
            false => begin(None),
        },
        [Some("--resume")] => begin(None),
        [Some("--resume"), Some(id)] => begin(Some(Open::Existing(id.to_owned()))),
        [Some(option)] if option.starts_with('-') => Err(format!("{option}: 모르는 옵션입니다")),
        [_] => {
            let named: PathBuf = arguments.iter().collect();
            let workspace = folder.join(&named);
            if workspace.is_dir() {
                begin(Some(Open::New(workspace)))
            } else {
                Err(format!("{}: 그런 폴더가 없습니다", named.display()))
            }
        }
        _ => Err("인수가 너무 많습니다".to_owned()),
    }
}

/// `doctor` for this folder, as the lines for a terminal, and whether nothing fails.
pub fn doctor() -> (String, bool) {
    let looked = Config::beside_this_program().and_then(|config| {
        let folder = std::env::current_dir().map_err(|error| error.to_string())?;
        Ok(crate::diagnose(&config, &folder))
    });
    match looked {
        Ok(checks) => (
            report(&checks),
            checks.iter().all(|check| check.health != Health::Fail),
        ),
        Err(problem) => (problem, false),
    }
}

fn report(checks: &[Check]) -> String {
    let mut lines = Vec::new();
    for check in checks {
        let (name, said) = (check.name.as_str(), check.said.as_str());
        lines.push(format!("[{}] {name}: {said}", check.health.words()));
        let fix = check.fix.iter().flat_map(|fix| fix.as_str().lines());
        lines.extend(fix.map(|line| format!("    {line}")));
    }
    lines.join("\n")
}

/// The folder in which this process was started, if a session belongs there.
pub fn here() -> Option<PathBuf> {
    let folder = std::env::current_dir().ok()?;
    is_project(&folder, std::env::home_dir().as_deref()).then_some(folder)
}

/// The same for a folder that another program names, by its path on the disk. The error is a
/// sentence for the user.
pub fn project(folder: &Path) -> Result<PathBuf, String> {
    let shown = folder.display();
    if !folder.is_absolute() {
        return Err(format!("{shown}: 절대 경로가 아닙니다"));
    }
    let real = folder.canonicalize().ok().filter(|folder| folder.is_dir());
    let real = real.ok_or_else(|| format!("{shown}: 그런 폴더가 없습니다"))?;
    if !is_project(&real, std::env::home_dir().as_deref()) {
        let why = "홈 폴더와 최상위 폴더에서는 시작하지 않습니다";
        return Err(format!("{shown}: {why}"));
    }
    Ok(real)
}

/// Finder starts a window in `/`. An agent in the home would reach everything there.
fn is_project(folder: &Path, home: Option<&Path>) -> bool {
    folder.parent().is_some() && !home.is_some_and(|home| same(folder, home))
}

fn same(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

#[cfg(test)]
mod tests {
    mod built {
        include!("../commit.rs");

        #[test]
        fn issue_204_release_build_does_not_say_which_commit_it_is() {
            let folder = std::env::temp_dir().join(format!("piecrust-204-{}", std::process::id()));
            if folder.exists() {
                std::fs::remove_dir_all(&folder).unwrap();
            }
            std::fs::create_dir_all(&folder).unwrap();
            let err = git(&folder, &["rev-parse", "HEAD"]).unwrap_err();
            assert!(err.contains("git exited with"), "{err}");
            let ok = |arguments: &[&str]| {
                let result = git(&folder, arguments);
                assert!(
                    result
                        .as_ref()
                        .err()
                        .is_none_or(|msg| msg == "git returned empty output"),
                    "{arguments:?} failed: {result:?}"
                );
            };
            ok(&["init", "-q"]);
            ok(&["checkout", "-q", "-b", "nested/packed"]);
            ok(&[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@localhost",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=none",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "x",
            ]);
            let commit = git(&folder, &["rev-parse", "HEAD"]).unwrap();
            assert_eq!(commit.len(), 40);
            // Packing removes the loose ref and its nested directory; watch_paths must still
            // watch the closest existing parent directory (refs/heads) inside .git.
            ok(&["pack-refs", "--all", "--prune"]);
            let loose = folder.join(".git/refs/heads/nested/packed");
            assert!(!loose.exists());
            let watched = watch_paths(&folder);
            let heads = folder.join(".git/refs/heads");
            assert!(
                watched.iter().any(|path| {
                    std::fs::canonicalize(path).ok() == std::fs::canonicalize(&heads).ok()
                }),
                "expected refs/heads in {watched:?}"
            );
            std::fs::remove_dir_all(&folder).unwrap();
        }
    }

    use super::*;

    #[test]
    fn cp28_session_opens_in_the_home_or_where_no_folder_is() {
        let here = std::env::current_dir().unwrap();
        assert_eq!(project(&here), Ok(here.canonicalize().unwrap()));
        assert_eq!(project(&here.join("src/..")), project(&here));
        let home = std::env::home_dir().unwrap();
        let root = here.ancestors().last().unwrap();
        let file = here.join("Cargo.toml");
        for wrong in [Path::new("src"), &here.join("none"), &file, &home, root] {
            assert!(project(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn cp12_folder_or_session_that_was_named_is_not_the_one_that_opens() {
        let here = std::env::current_dir().unwrap();
        let home = here.join("no-such-home");
        let read = |words: &[&str], folder: &Path| {
            let words: Vec<OsString> = words.iter().map(OsString::from).collect();
            read(&words, folder, Some(&home))
        };
        let new = |path| Ok(Asked::Begin(Some(Open::New(path))));
        assert_eq!(read(&[], &here), new(here.clone()));
        assert_eq!(read(&["src"], &here), new(here.join("src")));
        let absolute = here.join("src").display().to_string();
        assert_eq!(read(&[&absolute], Path::new("/")), new(here.join("src")));
        // An agent has nothing to do in either.
        assert_eq!(read(&[], &home), Ok(Asked::Begin(None)));
        let root = here.ancestors().last().unwrap();
        assert_eq!(read(&[], root), Ok(Asked::Begin(None)));
        assert_eq!(read(&["--resume"], &here), Ok(Asked::Begin(None)));
        assert_eq!(read(&["doctor"], &here), Ok(Asked::Doctor));
        for flag in ["--continue", "-c"] {
            let last = Open::Last(here.clone());
            assert_eq!(read(&[flag], &here), Ok(Asked::Begin(Some(last))));
            assert_eq!(read(&[flag], &home), Ok(Asked::Begin(None)));
        }
        let existing = Open::Existing("7f3a".into());
        assert_eq!(
            read(&["--resume", "7f3a"], &here),
            Ok(Asked::Begin(Some(existing)))
        );
        for wrong in [
            &["--resum"][..],
            &["no-such-folder"],
            &["Cargo.toml"],
            &["src", "src"],
        ] {
            assert!(read(wrong, &here).is_err(), "{wrong:?}");
        }
    }
}
