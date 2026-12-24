//! The `PATH` of the user's login shell. An app that was started from Finder has only the system's
//! short one, with no node in it and none of the user's tools.

use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::mpsc::sync_channel;
use std::thread;
use std::time::Duration;

/// Files that a shell reads at its start may wait for a network or for a key press.
const PATIENCE: Duration = Duration::from_secs(5);
/// Printed around the answer, so that what those files print is not taken for it.
const MARK: &str = "__piecrust_path__";
/// Bytes that are read of what the shell prints.
const MAX_SAID: usize = 1 << 20;

/// The `PATH` for a session program that lies in an app bundle, asked for once. `None` elsewhere,
/// where the program inherits the one of the terminal, and if the shell does not say in time.
pub(crate) fn path_for(program: &Path) -> Option<&'static OsString> {
    static PATH: OnceLock<Option<OsString>> = OnceLock::new();
    let programs = program.parent()?;
    if !programs.ends_with("Contents/MacOS") {
        return None;
    }
    let found = PATH.get_or_init(|| {
        #[expect(
            clippy::disallowed_methods,
            reason = "the one place that reads which shell the user has"
        )]
        let shell = std::env::var_os("SHELL");
        let shell = shell.filter(|shell| Path::new(shell).is_absolute());
        let home = std::env::home_dir()?;
        ask(
            shell.as_deref().unwrap_or(OsStr::new("/bin/zsh")),
            &home,
            PATIENCE,
        )
    });
    found.as_ref()
}

/// What the shell has in `PATH` as a login shell in a terminal has it. It starts in the home, so
/// that nothing of a workspace runs.
#[expect(
    clippy::disallowed_methods,
    reason = "this crate starts the user's shell to ask it for PATH, and reads nothing else of it"
)]
fn ask(shell: &OsStr, home: &Path, patience: Duration) -> Option<OsString> {
    // Commands with a full path, and no variable: fish and zsh agree on these words.
    let script = format!("/bin/echo; /bin/echo {MARK}; /usr/bin/printenv PATH; /bin/echo {MARK}");
    let mut child = Command::new(shell)
        // Interactive too: version managers write to the file that only such a shell reads.
        .args(["-ilc", &script])
        .env("HOME", home)
        .current_dir(home)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (told, said) = sync_channel(1);
    // Not until the end of the output: what the shell has started may hold it open.
    thread::spawn(move || {
        let mut all = Vec::new();
        let mut piece = [0; 4096];
        while all.len() < MAX_SAID {
            let Ok(read @ 1..) = stdout.read(&mut piece) else {
                break;
            };
            all.extend(piece.iter().take(read));
            if let Some(path) = between_marks(&all) {
                drop(told.send(path));
                return;
            }
        }
    });
    let path = said.recv_timeout(patience).ok();
    drop(child.kill());
    drop(child.wait());
    path
}

/// The absolute directories of the line between the two marks.
fn between_marks(said: &[u8]) -> Option<OsString> {
    let mut lines = said.split(|byte| *byte == b'\n');
    lines.find(|line| *line == MARK.as_bytes())?;
    let path = lines.next()?;
    // The second mark, with its line end.
    (lines.next()? == MARK.as_bytes() && lines.next().is_some()).then_some(())?;
    let absolute = std::env::split_paths(OsStr::from_bytes(path)).filter(|part| part.is_absolute());
    let path = std::env::join_paths(absolute).ok()?;
    (!path.is_empty()).then_some(path)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::hash::{BuildHasher, RandomState};
    use std::os::unix::fs::PermissionsExt;
    use std::time::Instant;

    use super::*;

    #[test]
    fn cp14_path_of_the_login_shell_is_what_its_files_print() {
        let said = |text: &str| between_marks(text.as_bytes());
        let whole = format!("Welcome!\n\n{MARK}\n/opt/bin:.:bin::/usr/bin\n{MARK}\n");
        // What is relative would be looked for in a workspace.
        assert_eq!(said(&whole), Some("/opt/bin:/usr/bin".into()));
        // Not all of it has arrived.
        assert_eq!(said(&whole[..whole.len() - 1]), None);
        assert_eq!(said(&format!("{MARK}\n\n{MARK}\n")), None);
        assert_eq!(said("/usr/bin\n"), None);
    }

    #[test]
    fn cp14_shell_that_never_answers_holds_the_start() {
        let home = std::env::temp_dir();
        let home = home.join(format!("pc-{:x}", RandomState::new().hash_one(0_u8)));
        fs::create_dir(&home).unwrap();
        let shell = home.join("shell");
        let script = |body: &str| {
            fs::write(&shell, format!("#!/bin/sh\n{body}\n")).unwrap();
            fs::set_permissions(&shell, fs::Permissions::from_mode(0o700)).unwrap();
        };
        // It leaves a process behind that holds its output.
        script(&format!(
            "printf '{MARK}\\n%s\\n{MARK}\\n' \"$PWD\"; /bin/sleep 30 & exec /bin/sleep 30"
        ));
        let started = Instant::now();
        let asked = ask(shell.as_os_str(), &home, Duration::from_secs(20));
        // Its directory is the home, never that of the caller.
        let home_on_disk = fs::canonicalize(&home).unwrap();
        assert_eq!(asked.map(std::path::PathBuf::from), Some(home_on_disk));
        script("exec /bin/sleep 30");
        assert_eq!(
            ask(shell.as_os_str(), &home, Duration::from_millis(200)),
            None
        );
        assert!(started.elapsed() < Duration::from_secs(15));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn cp14_program_outside_an_app_takes_another_path() {
        assert_eq!(
            path_for(Path::new("/work/target/release/piecrust-session")),
            None
        );
    }
}
