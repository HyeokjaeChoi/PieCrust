//! Takes a session directory away, whatever code inside has left in it.

use std::fs::{self, File, OpenOptions, Permissions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::start::unguessable;

/// Opens a folder, never a link, and lets this user into it. The path that comes with it leads
/// to this very folder for as long as it is open, whatever takes the place of its name.
fn enter(path: &Path) -> io::Result<(File, PathBuf)> {
    let folder = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_PATH | libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)?;
    let through = PathBuf::from(format!("/proc/self/fd/{}", folder.as_raw_fd()));
    fs::set_permissions(&through, Permissions::from_mode(0o700))?;
    Ok((folder, through))
}

/// Removes anything but a folder. `false` if it is one.
fn unlinked(path: &Path) -> io::Result<bool> {
    match fs::remove_file(path) {
        Err(error) if error.raw_os_error() == Some(libc::EISDIR) => Ok(false),
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(true),
    }
}

/// Removes `directory`, which holds the files of a session that is over, with all that is in it.
/// Code inside can close what it makes and nest it deeper than any path or stack. So nothing here
/// goes down: what is in a folder is moved up, next to it, until every folder is empty. No link
/// is followed, also not one that something puts in the way meanwhile.
///
/// Fails if something is still there after `patience`. What has gone by then is gone, so another
/// call goes on from there.
pub fn remove(directory: &Path, patience: Duration) -> io::Result<()> {
    let until = Instant::now() + patience;
    let in_time = || match Instant::now() < until {
        true => Ok(()),
        false => Err(io::Error::other("something in it is still there")),
    };
    if !directory.is_absolute() {
        return Err(io::Error::other("not an absolute path"));
    }
    let (_open, top) = match enter(directory) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        entered => entered?,
    };
    let tag = unguessable();
    let mut moved = 0_u64;
    loop {
        let mut empty = true;
        for entry in fs::read_dir(&top)? {
            empty = false;
            in_time()?;
            let entry = entry?.path();
            if unlinked(&entry)? {
                continue;
            }
            let (_open, folder) = enter(&entry)?;
            for below in fs::read_dir(&folder)? {
                in_time()?;
                let below = below?.path();
                if !unlinked(&below)? {
                    // Only who may write in a folder can move it to another one.
                    enter(&below)?;
                    moved += 1;
                    fs::rename(&below, top.join(format!("{tag}-{moved}")))?;
                }
            }
            match fs::remove_dir(&entry) {
                // Something came into it meanwhile. The next round finds it.
                Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty => {}
                removed => removed?,
            }
        }
        if empty {
            return fs::remove_dir(directory);
        }
    }
}
