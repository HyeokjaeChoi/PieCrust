//! A folder that is held open, and what is in it by one name each.
//!
//! Code inside can put a link where a folder was, between a look at its path and the use of it.
//! So whoever works outside the sandbox where that code writes, or may write, opens the folder
//! once and goes on from what is open. No path does that on macOS: `/.vol/<disk>/<file>` is turned
//! into the path that the folder has at that moment, and that is looked up like any other.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

pub use rustix::fs::{FileType, Stat};

use rustix::fs::{AtFlags, Dir, Mode, OFlags, fstat, open, openat, renameat, statat, unlinkat};

/// To list a folder. No link, and nothing but a folder.
const LISTED: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

/// An open folder, whatever takes the place of its name. It follows no link.
#[derive(Debug)]
pub struct OpenFolder(OwnedFd);

impl OpenFolder {
    /// Opens the folder with this absolute path. Fails if there is a link on the way, so the path
    /// has to be resolved.
    ///
    /// macOS checks the whole way in one call. From folder to folder, as on Linux, does not do
    /// there: each of them would have to be opened for reading, and the user may only pass
    /// through some.
    #[cfg(target_os = "macos")]
    pub fn open(path: &Path) -> io::Result<Self> {
        resolved(path)?;
        let flags = LISTED.difference(OFlags::NOFOLLOW) | OFlags::NOFOLLOW_ANY;
        Ok(Self(open(path, flags, Mode::empty())?))
    }

    /// Opens the folder with this absolute path. Fails if there is a link on the way, so the path
    /// has to be resolved.
    #[cfg(target_os = "linux")]
    pub fn open(path: &Path) -> io::Result<Self> {
        use std::path::Component;
        resolved(path)?;
        // Passes through without reading.
        let passed = LISTED | OFlags::PATH;
        let mut at = open("/", passed, Mode::empty())?;
        for part in path.components().filter(|part| *part != Component::RootDir) {
            at = openat(&at, one(part.as_os_str())?, passed, Mode::empty())?;
        }
        Ok(Self(openat(&at, ".", LISTED, Mode::empty())?))
    }

    /// The folder with this name in it.
    pub fn folder(&self, name: &OsStr) -> io::Result<Self> {
        Ok(Self(openat(&self.0, one(name)?, LISTED, Mode::empty())?))
    }

    /// The plain file with this name, to read. Nothing in its place holds this up.
    pub fn file(&self, name: &OsStr) -> io::Result<File> {
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        let flags = flags | OFlags::NOCTTY | OFlags::CLOEXEC;
        let file: File = openat(&self.0, one(name)?, flags, Mode::empty())?.into();
        match file.metadata()?.is_file() {
            true => Ok(file),
            false => Err(io::Error::other("일반 파일이 아닙니다")),
        }
    }

    /// A new file that only this user can read, to write. Fails if the name is taken, by a link
    /// too.
    pub fn new_file(&self, name: &OsStr) -> io::Result<File> {
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC;
        Ok(openat(&self.0, one(name)?, flags, Mode::RUSR | Mode::WUSR)?.into())
    }

    /// Removes the name, if it still is that of this file.
    pub fn remove(&self, name: &OsStr, file: &File) -> io::Result<()> {
        let (there, made) = (self.about(name)?, fstat(file)?);
        if (there.st_dev, there.st_ino) != (made.st_dev, made.st_ino) {
            return Err(io::Error::other("다른 파일이 그 이름을 가졌습니다"));
        }
        Ok(unlinkat(&self.0, one(name)?, AtFlags::empty())?)
    }

    pub fn rename(&self, old: &OsStr, new: &OsStr) -> io::Result<()> {
        Ok(renameat(&self.0, one(old)?, &self.0, one(new)?)?)
    }

    /// What the folder itself is.
    pub fn itself(&self) -> io::Result<Stat> {
        Ok(fstat(&self.0)?)
    }

    /// What has this name, a link itself.
    pub fn about(&self, name: &OsStr) -> io::Result<Stat> {
        Ok(statat(&self.0, one(name)?, AtFlags::SYMLINK_NOFOLLOW)?)
    }

    /// The name and the kind of everything in it. Each is the name of one thing, so that whoever
    /// goes down by them does not come out.
    pub fn entries(
        &self,
    ) -> io::Result<impl Iterator<Item = io::Result<(OsString, FileType)>> + '_> {
        let entry = |entry: rustix::io::Result<rustix::fs::DirEntry>| {
            let entry = entry?;
            let name = one(OsStr::from_bytes(entry.file_name().to_bytes()))?.to_owned();
            // Some disks do not say it here.
            let kind = match entry.file_type() {
                FileType::Unknown => FileType::from_raw_mode(self.about(&name)?.st_mode),
                kind => kind,
            };
            Ok((name, kind))
        };
        let own = |entry: &rustix::io::Result<rustix::fs::DirEntry>| {
            let name = entry.as_ref().map(|entry| entry.file_name().to_bytes());
            matches!(name, Ok(b"." | b".."))
        };
        let entries = Dir::read_from(&self.0)?;
        Ok(entries.filter(move |entry| !own(entry)).map(entry))
    }
}

/// Refuses a path that a walk could climb out with, and one that starts anywhere.
fn resolved(path: &Path) -> io::Result<()> {
    let mut names = path.as_os_str().as_bytes().split(|byte| *byte == b'/');
    match path.is_absolute() && !names.any(|name| matches!(name, b"." | b"..")) {
        true => Ok(()),
        false => Err(io::ErrorKind::InvalidInput.into()),
    }
}

/// Refuses what is not the name of one thing in a folder: `..` leads out, `.` is no way down, and a
/// link in the middle of a path would be followed.
fn one(name: &OsStr) -> io::Result<&OsStr> {
    match matches!(name.as_bytes(), b"" | b"." | b"..") || name.as_bytes().contains(&b'/') {
        true => Err(io::ErrorKind::InvalidInput.into()),
        false => Ok(name),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::hash::{BuildHasher, RandomState};
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn cp04_name_leads_out_of_an_open_folder() {
        let name = format!("pc-{:016x}", RandomState::new().hash_one(0_u8));
        let root = fs::canonicalize(std::env::temp_dir()).unwrap().join(name);
        for folder in ["in/below", "out/below"] {
            fs::create_dir_all(root.join(folder)).unwrap();
            fs::write(root.join(folder).join("text"), folder).unwrap();
        }
        symlink("../out", root.join("in/way")).unwrap();
        symlink("../out/below/text", root.join("in/link")).unwrap();
        symlink("../out/new", root.join("in/new")).unwrap();
        fs::write(root.join("in/text"), "in").unwrap();
        let open = OpenFolder::open(&root.join("in")).unwrap();
        let name = OsStr::new;

        for way in ["in/way", "in/way/below", "in/text", "in/none"] {
            assert!(OpenFolder::open(&root.join(way)).is_err(), "opened {way}");
        }
        // It is there, where the tests run.
        assert!(OpenFolder::open("src".as_ref()).is_err(), "relative");
        // A walk that came by such a name would climb.
        for way in ["in/..", "in/below/..", "in/../in", "in/.", "in/./below"] {
            assert!(OpenFolder::open(&root.join(way)).is_err(), "opened {way}");
        }
        assert!(OpenFolder::open(&root.join("in/below")).is_ok());
        for way in [
            "way",
            "..",
            ".",
            "",
            "way/below",
            "below/../way",
            "below/",
            "text",
        ] {
            assert!(open.folder(name(way)).is_err(), "went to {way}");
        }
        for way in ["link", "way/below/text", "below/text", "..", "below"] {
            assert!(open.file(name(way)).is_err(), "read {way}");
        }
        for way in ["new", "link", "text", "way/new"] {
            assert!(open.new_file(name(way)).is_err(), "made {way}");
        }
        assert!(open.rename(name("text"), name("way/text")).is_err());
        assert!(open.rename(name("way/below"), name("taken")).is_err());
        let kind = |name: &str| {
            open.about(OsStr::new(name))
                .map(|it| FileType::from_raw_mode(it.st_mode))
        };
        assert!(kind("way").unwrap().is_symlink());
        assert!(kind("way/below").is_err());
        let mut found: Vec<_> = open.entries().unwrap().map(Result::unwrap).collect();
        found.sort_by(|one, other| one.0.cmp(&other.0));
        let found: Vec<_> = found
            .iter()
            .map(|(name, kind)| (name.to_str().unwrap(), *kind))
            .collect();
        let link = FileType::Symlink;
        let all = [
            ("below", FileType::Directory),
            ("link", link),
            ("new", link),
        ];
        assert_eq!(
            found,
            [&all[..], &[("text", FileType::RegularFile), ("way", link)]].concat()
        );

        // Only the file that is meant goes, and only what is in here.
        let made = open.new_file(name("made")).unwrap();
        fs::rename(root.join("in/made"), root.join("in/kept")).unwrap();
        fs::write(root.join("in/made"), "of somebody else").unwrap();
        assert!(open.remove(name("made"), &made).is_err());
        open.remove(name("kept"), &made).unwrap();
        assert!(root.join("in/made").exists() && !root.join("in/kept").exists());
        let below = open.folder(name("below")).unwrap();
        below.rename(name("text"), name("other")).unwrap();
        assert!(root.join("in/below/other").exists());
        assert_eq!(fs::read_dir(root.join("out")).unwrap().count(), 1);
        fs::remove_dir_all(&root).unwrap();
    }
}
