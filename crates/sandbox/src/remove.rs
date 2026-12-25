//! Takes a session directory away, whatever code inside has left in it.

use std::io;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use crate::start::{run_within, sandbox_exec};

/// Writes below the directory and nowhere else. Something may still run inside and put a link in
/// the way at any moment, and these rules are about the file that is reached, not about its name.
const PROFILE: &str = r#"(version 1)
(allow default)
(deny file-write*)
(allow file-write* (subpath (param "DIRECTORY")))"#;

const REMOVE: &[&str] = &["/bin/rm", "-rf"];
/// What keeps a file from being removed. A directory can be closed to the first two until the
/// third has opened it, and be locked against the third, so one round opens at least one more
/// level.
const OPEN: [&[&str]; 3] = [
    &["/usr/bin/chflags", "-R", "0"],
    &["/bin/chmod", "-R", "-N"],
    &["/bin/chmod", "-R", "u+rwx"],
];

/// Nobody who does not mean harm nests what is locked deeper than this.
const ROUNDS: usize = 50;

/// Removes `directory`, which holds the files of a session that is over, with all that is in it.
/// It must be spelled as the disk spells it. Code inside can lock and close what it makes and nest
/// it deeper than this process could follow, so programs of the system do the work, in a sandbox
/// that lets them write only there.
///
/// Fails if something is still there after `patience` or after many rounds. What has gone by then
/// is gone, so another call goes on from there.
pub fn remove(directory: &Path, patience: Duration) -> io::Result<()> {
    let name = directory
        .to_str()
        .filter(|_| directory.is_absolute())
        .ok_or_else(|| io::Error::other("not an absolute path in UTF-8"))?;
    let deadline = Instant::now() + patience;
    let run = |program: &[&str]| -> io::Result<()> {
        let left = deadline.saturating_duration_since(Instant::now());
        let mut arguments = vec!["-p", PROFILE];
        let parameter = format!("-DDIRECTORY={name}");
        arguments.push(&parameter);
        arguments.extend(program);
        arguments.push(name);
        let arguments: Vec<String> = arguments.into_iter().map(str::to_owned).collect();
        let mut command = sandbox_exec(&arguments, "/");
        command.stderr(Stdio::null());
        // How it ended says little: what counts is whether the directory is there.
        run_within(command, left).map(drop)
    };
    let gone = || match directory.symlink_metadata() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
        found => found.map(|_| false),
    };
    run(REMOVE)?;
    for _ in 0..ROUNDS {
        if gone()? {
            return Ok(());
        }
        if deadline <= Instant::now() {
            break;
        }
        for step in OPEN {
            run(step)?;
        }
        run(REMOVE)?;
    }
    if gone()? {
        Ok(())
    } else {
        Err(io::Error::other("something in it is still there"))
    }
}
