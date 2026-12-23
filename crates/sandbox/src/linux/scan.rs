//! What lies in the folders that the sandbox gets to see and must be covered there.
//!
//! An earlier session wrote in these folders, so any name and any kind of file can be here.
//! No link is followed, and what cannot be read is hidden: the program inside runs as the same
//! user and could open it again.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::FileTypeExt;
use std::path::{Path, PathBuf};

use crate::Refusal;

#[derive(Debug, Default)]
pub(super) struct Found {
    /// Secret files (`.env`) of the workspace.
    pub(super) secrets: Vec<PathBuf>,
    /// Unix sockets: a mount would let the program inside talk to whoever listens.
    pub(super) sockets: Vec<PathBuf>,
    /// Directories that this user cannot read now.
    pub(super) unreadable: Vec<PathBuf>,
    /// Entries named `.git` below the root of the workspace.
    pub(super) repositories: Vec<PathBuf>,
}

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
/// workspace, where `.env` files and repositories count as well.
// ponytail: reads every directory before each start. Ask git for the ignored folders if a
// workspace is ever so large that this shows.
pub(super) fn scan(root: &Path, workspace: bool, found: &mut Found) -> Result<(), Refusal> {
    let mut to_read = vec![root.to_owned()];
    while let Some(directory) = to_read.pop() {
        // Names can be readable where the entries themselves are not.
        let entries =
            fs::symlink_metadata(directory.join(".")).and_then(|_| fs::read_dir(&directory));
        let entries = match entries {
            Ok(entries) => entries,
            Err(error) => match error.kind() {
                io::ErrorKind::PermissionDenied => {
                    found.unreadable.push(directory);
                    continue;
                }
                // Gone meanwhile, a single file as the root, or deeper than any path reaches.
                io::ErrorKind::NotFound
                | io::ErrorKind::NotADirectory
                | io::ErrorKind::InvalidFilename => continue,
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
            if workspace && name.eq_ignore_ascii_case(".git") {
                if directory != root {
                    found.repositories.push(path);
                }
            } else if kind.is_dir() {
                to_read.push(path);
            } else if kind.is_socket() {
                found.sockets.push(path);
            } else if workspace && is_secret(name.as_bytes()) {
                // A named pipe counts too: password managers serve `.env` as one. Of a link,
                // the file that it leads to is covered. One that leads nowhere, or
                // out of the workspace, opens nothing inside.
                match fs::canonicalize(&path) {
                    Ok(target) if target.starts_with(root) && !target.is_dir() => {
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
pub(super) fn parents<'a>(
    root: &Path,
    paths: impl Iterator<Item = &'a Path>,
) -> BTreeSet<&'a Path> {
    paths
        .flat_map(|path| path.ancestors().skip(1))
        .filter(|parent| parent.starts_with(root) && *parent != root)
        .collect()
}
