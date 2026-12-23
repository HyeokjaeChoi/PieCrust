//! What lies in the folders that the sandbox gets to see and must be covered there.
//!
//! An earlier session wrote in these folders, so any name and any kind of file can be here.
//! No link is followed. **What this has not looked at is covered**: the program inside runs as
//! the same user, and could open what is closed and walk to where no path reaches.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};

use crate::{Refusal, os};

#[derive(Debug, Default)]
pub(super) struct Found {
    /// Secret files (`.env`) of the workspace.
    pub(super) secrets: Vec<PathBuf>,
    /// Unix sockets: a mount would let the program inside talk to whoever listens.
    pub(super) sockets: Vec<PathBuf>,
    /// Directories that were not looked at.
    pub(super) unseen: Vec<PathBuf>,
    /// Entries named `.git` below the root of the workspace. Their settings can hold a token.
    pub(super) repositories: Vec<PathBuf>,
    /// Folders that nothing inside may change: those that hold a link named `.git`, which no
    /// mount can cover.
    pub(super) fixed: BTreeSet<PathBuf>,
}

impl Found {
    /// Everything that nothing inside may open or change.
    pub(super) fn covered(&self) -> impl Iterator<Item = &Path> {
        let covered = self.unseen.iter().chain(&self.sockets).chain(&self.secrets);
        let covered = covered.chain(&self.repositories).chain(&self.fixed);
        covered.map(PathBuf::as_path)
    }
}

/// The longest path that is looked at, in bytes. The kernel takes 4095, and `bwrap` puts the
/// name of its own folder in front.
const LONGEST: usize = 3800;

/// The types of disk, as `statfs` names them, on which another spelling of a name leads to the
/// same entry or to none, so that a cover holds: ext4, btrfs, xfs, f2fs, tmpfs, overlayfs and
/// ZFS. On a drive of Windows `.GIT` and `GIT~1` are entries of their own that lead to `.git`,
/// and what a file server does nobody knows here.
const DISKS: [u64; 7] = [
    0xEF53,
    0x9123_683E,
    0x5846_5342,
    0xF2F5_2010,
    0x0102_1994,
    0x794C_7630,
    ZFS,
];
const ZFS: u64 = 0x2FC1_2FC1;

/// Whether a file of this name holds secrets: `.env` and `.env.*`, but not the templates.
fn is_secret(name: &[u8]) -> bool {
    match name.strip_prefix(b".env") {
        Some(b"") => true,
        Some(rest) => {
            rest.starts_with(b".") && !matches!(rest, b".example" | b".sample" | b".template")
        }
        None => false,
    }
}

/// Looks through one folder that the sandbox will see. `workspace` says that it is the
/// workspace, where `.env` files and repositories count as well. `closes` says that something in
/// it must stay closed or unchanged, which not every disk allows.
// ponytail: reads every directory before each start. Ask git for the ignored folders if a
// workspace is ever so large that this shows.
pub(super) fn scan(
    root: &Path,
    workspace: bool,
    closes: bool,
    found: &mut Found,
) -> Result<(), Refusal> {
    let own_git = root.join(".git");
    let mut disk = None;
    let mut to_read = vec![root.to_owned()];
    while let Some(directory) = to_read.pop() {
        // Names can be readable where the entries themselves are not.
        let entries = fs::symlink_metadata(directory.join(".")).and_then(|it| {
            // Another disk can be mounted below.
            if closes && disk.replace(it.dev()) != Some(it.dev()) {
                let kind = os::type_of_disk(&directory)?;
                if !DISKS.contains(&kind) {
                    return Ok(Err(kind));
                }
                // The snapshots of ZFS are in no list of names, and hold what is covered here.
                let snapshots = directory.join(".zfs");
                if kind == ZFS && snapshots.is_dir() {
                    found.unseen.push(snapshots);
                }
            }
            fs::read_dir(&directory).map(Ok)
        });
        let entries = match entries {
            Ok(Ok(entries)) => entries,
            Ok(Err(kind)) => return Err(Refusal::FileSystem(directory, format!("{kind:#x}"))),
            Err(error) => match error.kind() {
                io::ErrorKind::PermissionDenied => {
                    found.unseen.push(directory);
                    continue;
                }
                // Gone meanwhile, or a single file as the root.
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => continue,
                _ => return Err(Refusal::Unresolved(directory)),
            },
        };
        for entry in entries {
            let unresolved = |_| Refusal::Unresolved(directory.clone());
            let entry = entry.map_err(unresolved)?;
            let kind = match entry.file_type() {
                Ok(kind) => kind,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(unresolved(error)),
            };
            let (name, path) = (entry.file_name(), entry.path());
            // The sandbox puts something else in its place.
            if workspace && path == own_git {
                continue;
            }
            if workspace && name.eq_ignore_ascii_case(".git") {
                if kind.is_symlink() {
                    found.fixed.insert(directory.clone());
                } else {
                    found.repositories.push(path);
                }
                continue;
            }
            if kind.is_dir() {
                if path.as_os_str().len() > LONGEST {
                    found.unseen.push(path);
                } else {
                    to_read.push(path);
                }
            } else if kind.is_socket() {
                found.sockets.push(path);
            } else if workspace && is_secret(name.as_bytes()) {
                // A named pipe counts too: password managers serve `.env` as one. Of a link,
                // the file that it leads to is covered. One that leads nowhere, into the host's
                // own `.git` or out of the workspace, opens nothing inside.
                match fs::canonicalize(&path) {
                    Ok(target)
                        if target.starts_with(root)
                            && !target.starts_with(&own_git)
                            && !target.is_dir() =>
                    {
                        found.secrets.push(target);
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

/// The directories between `root` and each of these paths. As mount points of their own they
/// cannot be moved away, so nothing can take the place of what they hold. Outer ones first.
pub(super) fn parents<'a>(root: &Path, paths: &[&'a Path]) -> BTreeSet<&'a Path> {
    paths
        .iter()
        .flat_map(|path| path.ancestors().skip(1))
        .filter(|parent| parent.starts_with(root) && *parent != root)
        .collect()
}
