//! Keeps what the user attached where the sandbox can read it and cannot write: below `ro/` of
//! the folder of the run. The bytes come from a UI, so this never opens a path of the user. It goes
//! away with that folder.

use std::fs::{DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Files of one run, and their bytes: a UI that sends without end must not fill the disk.
const MOST: u32 = 1000;
const MOST_BYTES: usize = 256 << 20;
/// Bytes of a name. macOS takes 255.
const MOST_NAME: usize = 200;

/// Where the attached files of one run go.
#[derive(Debug, Clone)]
pub struct Attachments {
    folder: PathBuf,
    /// The files that were made and their bytes.
    made: Arc<Mutex<(u32, usize)>>,
}

impl Attachments {
    pub(crate) fn new(folder: PathBuf) -> Self {
        let made = Arc::default();
        Self { folder, made }
    }

    /// Keeps the bytes in a new file that only reads, in a folder of its own, and returns where it
    /// is. Of the name only the last part counts. Call it off the runtime.
    pub fn keep(&self, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
        let number = {
            let mut made = self
                .made
                .lock()
                .map_err(|_| io::Error::other("attachments"))?;
            let all = made.1.saturating_add(bytes.len());
            if made.0 >= MOST || all > MOST_BYTES {
                return Err(io::Error::from(io::ErrorKind::QuotaExceeded));
            }
            *made = (made.0 + 1, all);
            made.0
        };
        let folder = self.folder.join(number.to_string());
        let mut private = DirBuilder::new();
        private.recursive(true).mode(0o700).create(&folder)?;
        let path = folder.join(clean(name));
        let mut file = OpenOptions::new();
        let mut file = file.write(true).create_new(true).mode(0o400).open(&path)?;
        file.write_all(bytes)?;
        Ok(path)
    }
}

/// A name of one file that can be written on one line.
fn clean(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let shown = piecrust_core::Text::new(last);
    let mut kept: String = shown.as_str().chars().filter(|c| !c.is_control()).collect();
    // The end holds the kind of the file.
    while kept.len() > MOST_NAME {
        kept.remove(0);
    }
    match Path::new(&kept).file_name() {
        Some(_) => kept,
        None => "file".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn cp04_attached_name_writes_outside_its_folder() {
        let at = std::env::temp_dir().join(format!("piecrust-kept-{}", std::process::id()));
        drop(fs::remove_dir_all(&at));
        let attachments = Attachments::new(at.join("attached"));
        let long = "가".repeat(200) + ".png";
        for name in [
            "../../x",
            "/etc/passwd",
            "..",
            ".",
            "",
            "a\nb\u{202e}c",
            long.as_str(),
        ] {
            let path = attachments.keep(name, b"1").unwrap();
            let inside = path.parent().and_then(Path::parent);
            assert_eq!(inside, Some(at.join("attached").as_path()), "{name:?}");
            let kept = path.file_name().unwrap().to_str().unwrap();
            assert!(
                kept.len() <= MOST_NAME && !kept.contains(['\n', '\u{202e}']),
                "{kept:?}"
            );
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o400);
        }
        // Two of one name are two files.
        let one = attachments.keep("a", b"1").unwrap();
        let two = attachments.keep("a", b"2").unwrap();
        assert_ne!(one, two);
        assert_eq!(fs::read(one).unwrap(), b"1");
        assert!(attachments.keep("big", &vec![0; MOST_BYTES]).is_err());
        fs::remove_dir_all(at).unwrap();
    }
}
