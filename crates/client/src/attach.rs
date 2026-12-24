//! The files that wait in the composer to go with the next prompt. The user's act of naming one is
//! the permission, for that file only: no link is followed, and what looks like a secret goes only
//! after the user said so once more.

use std::fs::{self, File, Metadata};
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use piecrust_core::FilePath;
pub use piecrust_protocol::attach::{
    ATTACHED_MARK, MAX_ATTACHED, MAX_ATTACHED_BYTES, Upload, image_type, listed, written,
};

/// One file, read when it was named. A later change of it changes nothing.
#[derive(Clone, PartialEq, Eq)]
pub struct Attachment {
    pub name: String,
    pub bytes: Arc<[u8]>,
    /// It looks like a secret, and the user has not said yet that it may go.
    pub secret: bool,
}

impl std::fmt::Debug for Attachment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (name, length) = (&self.name, self.bytes.len());
        write!(
            f,
            "Attachment({name:?}, {length} bytes, secret: {})",
            self.secret
        )
    }
}

impl Attachment {
    /// An image from the clipboard, or other bytes that no file had.
    pub fn new(name: String, bytes: Vec<u8>) -> Self {
        let secret = secret_name(Path::new(&name)) || holds_key(&bytes);
        let bytes = bytes.into();
        Self {
            name,
            bytes,
            secret,
        }
    }

    pub fn is_image(&self) -> bool {
        image_type(&self.bytes).is_some()
    }

    /// The name and the size, on one line. Draw it through [`Text`](piecrust_core::Text).
    pub fn label(&self) -> String {
        let length = self.bytes.len();
        let size = match length {
            0..1024 => format!("{length} B"),
            1024..0x10_0000 => format!("{} KiB", length >> 10),
            _ => format!("{:.1} MiB", length as f64 / f64::from(1 << 20)),
        };
        format!("{} · {size}", self.name)
    }
}

/// What a path that the user named stands for.
#[derive(Debug, PartialEq, Eq)]
pub enum Picked {
    /// A file of the workspace: the prompt names it, and the sandbox reads it itself. These are
    /// the words for [`FilePath::mention`].
    Mention(String),
    File(Attachment),
}

/// Reads what the user named. A relative path starts at the workspace. An image goes as a file
/// wherever it is, so that the model sees it.
pub fn pick(path: &Path, workspace: &Path) -> Result<Picked, String> {
    let path = workspace.join(path);
    let unreadable = |_| "파일을 읽을 수 없습니다".to_owned();
    let before = fs::symlink_metadata(&path).map_err(unreadable)?;
    if before.file_type().is_symlink() {
        return Err("링크는 첨부하지 않습니다. 원본 파일을 고르세요".to_owned());
    }
    // Also before opening: opening a pipe would wait for ever.
    if !before.is_file() {
        return Err("일반 파일만 첨부할 수 있습니다".to_owned());
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let name = name.into_owned();
    // Where it really is: a folder on the way may be a link that code inside has made.
    let real = path.parent().map(fs::canonicalize).transpose();
    let real = real.map_err(unreadable)?.unwrap_or_default().join(&name);
    // There is none before a session is open.
    let root = fs::canonicalize(workspace).ok();
    let inside = root
        .as_deref()
        .and_then(|root| real.strip_prefix(root).ok());
    if root.is_some() && inside.is_none() && path.starts_with(workspace) {
        return Err("링크를 따라 워크스페이스 밖으로 나가는 경로입니다".to_owned());
    }
    let mut file = File::open(&real).map_err(unreadable)?;
    let opened = file.metadata().map_err(unreadable)?;
    if !same_file(&before, &opened) {
        return Err("읽는 동안 파일이 바뀌었습니다".to_owned());
    }
    let mut bytes = Vec::new();
    let start = file.by_ref().take(16).read_to_end(&mut bytes);
    start.map_err(unreadable)?;
    if let Some(inside) = inside
        && image_type(&bytes).is_none()
        && let Some(inside) = inside.to_str().and_then(FilePath::new)
    {
        return Ok(Picked::Mention(inside.mention()));
    }
    // One byte more than may go, to tell.
    let rest = file.take(MAX_ATTACHED_BYTES as u64 + 1 - bytes.len() as u64);
    { rest }.read_to_end(&mut bytes).map_err(unreadable)?;
    if bytes.len() > MAX_ATTACHED_BYTES {
        return Err(too_large());
    }
    let mut attachment = Attachment::new(name, bytes);
    attachment.secret |= secret_name(&real);
    Ok(Picked::File(attachment))
}

/// That what was opened is what was looked at, so no link came between.
#[cfg(unix)]
fn same_file(before: &Metadata, opened: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    (before.dev(), before.ino()) == (opened.dev(), opened.ino())
}

#[cfg(not(unix))]
fn same_file(_before: &Metadata, opened: &Metadata) -> bool {
    opened.is_file()
}

/// By the names on the way: what the sandbox keeps closed, and where keys are kept.
fn secret_name(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let name = name.to_lowercase();
    let folder = path.components().any(|part| {
        let part = part.as_os_str().to_string_lossy().to_lowercase();
        matches!(part.as_str(), ".ssh" | ".aws" | ".gnupg")
    });
    // The three that the sandbox leaves open.
    let example = matches!(
        name.as_str(),
        ".env.example" | ".env.sample" | ".env.template"
    );
    let env = name
        .strip_prefix(".env")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'));
    let key = [".pem", ".key", ".p12", ".pfx"]
        .iter()
        .any(|end| name.ends_with(end));
    let private = name.starts_with("id_") && !name.ends_with(".pub");
    let kept = matches!(
        name.as_str(),
        ".netrc" | ".npmrc" | ".pypirc" | ".git-credentials" | "credentials"
    );
    folder || (env && !example) || key || private || kept
}

/// A private key under any name.
fn holds_key(bytes: &[u8]) -> bool {
    bytes.windows(16).any(|part| part == b"PRIVATE KEY-----")
}

fn too_large() -> String {
    format!("첨부는 모두 합해 {}MiB까지입니다", MAX_ATTACHED_BYTES >> 20)
}

/// What waits in the composer.
#[derive(Debug, Clone, Default)]
pub struct Tray {
    files: Vec<Attachment>,
    /// With the prompt that is on its way, so that it can come back with it.
    sent: Vec<Attachment>,
}

impl Tray {
    pub fn files(&self) -> &[Attachment] {
        &self.files
    }

    /// Naming a secret a second time is the yes to it.
    pub fn add(&mut self, attachment: Attachment) -> Result<(), String> {
        let same =
            |file: &&mut Attachment| file.name == attachment.name && file.bytes == attachment.bytes;
        if let Some(file) = self.files.iter_mut().find(same) {
            file.secret = false;
            return Ok(());
        }
        if self.files.len() >= MAX_ATTACHED {
            return Err(format!("첨부는 {MAX_ATTACHED}개까지입니다"));
        }
        let held: usize = self.files.iter().map(|file| file.bytes.len()).sum();
        if held + attachment.bytes.len() > MAX_ATTACHED_BYTES {
            return Err(too_large());
        }
        self.files.push(attachment);
        Ok(())
    }

    /// The user's yes to one that looks like a secret.
    pub fn allow(&mut self, at: usize) {
        if let Some(file) = self.files.get_mut(at) {
            file.secret = false;
        }
    }

    pub fn remove(&mut self, at: usize) {
        if at < self.files.len() {
            self.files.remove(at);
        }
    }

    pub fn clear(&mut self) {
        self.files.clear();
    }

    /// Why the prompt cannot go yet.
    pub fn held(&self) -> Option<String> {
        let secret = self.files.iter().find(|file| file.secret)?;
        Some(format!(
            "{}: 비밀이 든 파일로 보입니다. 보내도 되는지 먼저 확인하세요",
            secret.name
        ))
    }

    /// What goes with the prompt that is sent now. A secret without a yes does not: ask
    /// [`held`](Self::held) first.
    pub fn uploads(&self) -> Vec<Upload> {
        let upload = |file: &Attachment| Upload::new(file.name.clone(), &file.bytes);
        let may_go = self.files.iter().filter(|file| !file.secret);
        may_go.map(upload).collect()
    }

    /// That is on its way.
    pub fn sent(&mut self) {
        let all = std::mem::take(&mut self.files);
        let (stays, gone) = all.into_iter().partition(|file| file.secret);
        (self.files, self.sent) = (stays, gone);
    }

    /// The prompt came back, and the files with it.
    pub fn returned(&mut self) {
        let sent = std::mem::take(&mut self.sent);
        for file in sent {
            // What was added meanwhile may have filled it. Then it has to be named again.
            drop(self.add(file));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> std::path::PathBuf {
        let at =
            std::env::temp_dir().join(format!("piecrust-attach-{}-{name}", std::process::id()));
        drop(fs::remove_dir_all(&at));
        fs::create_dir_all(at.join("work")).unwrap();
        fs::create_dir_all(at.join("out")).unwrap();
        fs::canonicalize(at).unwrap()
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR";

    #[test]
    #[cfg(unix)]
    fn cp07_attached_link_is_followed_out() {
        let at = folder("link");
        let (work, out) = (at.join("work"), at.join("out"));
        fs::write(out.join("kept.txt"), "outside").unwrap();
        std::os::unix::fs::symlink(out.join("kept.txt"), work.join("file")).unwrap();
        std::os::unix::fs::symlink(&out, work.join("folder")).unwrap();
        for path in ["file", "folder/kept.txt"] {
            let picked = pick(Path::new(path), &work);
            assert!(picked.is_err(), "{path}: {picked:?}");
        }
        // Named by its own place it goes, as a copy.
        let picked = pick(&out.join("kept.txt"), &work);
        assert!(matches!(picked, Ok(Picked::File(file)) if &*file.bytes == b"outside"));
        fs::remove_dir_all(at).unwrap();
    }

    #[test]
    fn cp12_attached_file_is_not_what_was_named() {
        let at = folder("kind");
        let work = at.join("work");
        fs::write(work.join("a b.txt"), "text").unwrap();
        fs::write(work.join("shot.dat"), PNG).unwrap();
        fs::write(at.join("out/big"), vec![0; MAX_ATTACHED_BYTES + 1]).unwrap();
        // Text of the workspace is named, an image goes as a file whatever its name says.
        let named = pick(Path::new("a b.txt"), &work).unwrap();
        assert_eq!(named, Picked::Mention("\"a b.txt\"".to_owned()));
        assert!(matches!(pick(Path::new("shot.dat"), &work), Ok(Picked::File(f)) if f.is_image()));
        assert!(pick(&at.join("out/big"), &work).is_err());
        let most = vec![0; MAX_ATTACHED_BYTES];
        fs::write(at.join("out/most"), &most).unwrap();
        let picked = pick(&at.join("out/most"), &work);
        assert!(matches!(picked, Ok(Picked::File(f)) if f.bytes.len() == most.len()));
        // Where it lies says as much as its name.
        fs::create_dir(at.join("out/.ssh")).unwrap();
        fs::write(at.join("out/.ssh/config"), "Host x").unwrap();
        let picked = pick(&at.join("out/.ssh/config"), &work);
        assert!(matches!(picked, Ok(Picked::File(f)) if f.secret));
        #[cfg(unix)]
        {
            let of = |path: &str| fs::metadata(at.join(path)).unwrap();
            assert!(same_file(&of("out/most"), &of("out/most")));
            assert!(!same_file(&of("out/most"), &of("out/big")));
        }
        for (length, label) in [
            (1023, "a · 1023 B"),
            (2048, "a · 2 KiB"),
            (3 << 20, "a · 3.0 MiB"),
        ] {
            let file = Attachment::new("a".to_owned(), vec![0; length]);
            assert_eq!(file.label(), label);
            assert!(!file.is_image());
            assert!(format!("{file:?}").starts_with("Attachment(\"a\""));
        }
        assert!(pick(&at.join("out"), &work).is_err());
        assert!(pick(Path::new("missing"), &work).is_err());
        fs::remove_dir_all(at).unwrap();
    }

    #[test]
    fn cp06_secret_is_attached_without_a_second_yes() {
        for name in [
            ".env",
            ".env.local",
            "server.pem",
            "id_ed25519",
            ".ssh/config",
            ".netrc",
        ] {
            assert!(secret_name(Path::new(name)), "{name}");
        }
        for name in [
            ".env.example",
            "id_ed25519.pub",
            "envelope",
            "key.txt",
            "photo.png",
        ] {
            assert!(!secret_name(Path::new(name)), "{name}");
        }
        let key = Attachment::new(
            "notes".to_owned(),
            b"-----BEGIN PRIVATE KEY-----\n".to_vec(),
        );
        let mut tray = Tray::default();
        tray.add(key.clone()).unwrap();
        assert!(tray.held().is_some());
        assert_eq!(tray.uploads(), []);
        tray.sent();
        assert_eq!(tray.files().len(), 1);
        tray.add(key).unwrap();
        assert_eq!(tray.held(), None);
        assert_eq!(tray.uploads().len(), 1);
        tray.sent();
        assert_eq!(tray.files(), []);
        tray.returned();
        assert_eq!(tray.files().len(), 1);
    }

    #[test]
    fn cp12_attachments_grow_past_the_limits() {
        let mut tray = Tray::default();
        for n in 0..MAX_ATTACHED {
            tray.add(Attachment::new(n.to_string(), vec![1])).unwrap();
        }
        assert!(
            tray.add(Attachment::new("one more".to_owned(), vec![1]))
                .is_err()
        );
        tray.clear();
        tray.add(Attachment::new("a".to_owned(), vec![0; MAX_ATTACHED_BYTES]))
            .unwrap();
        let more = tray.add(Attachment::new("b".to_owned(), vec![0]));
        assert!(more.unwrap_err().contains("10MiB"));
        tray.clear();
        for name in ["one.pem", "two.pem", "three.txt"] {
            tray.add(Attachment::new(
                name.to_owned(),
                b"a line that is no key".to_vec(),
            ))
            .unwrap();
        }
        let secrets =
            |tray: &Tray| -> Vec<bool> { tray.files().iter().map(|f| f.secret).collect() };
        tray.allow(1);
        assert_eq!(secrets(&tray), [true, false, false]);
        tray.remove(3);
        tray.remove(0);
        let names: Vec<&str> = tray.files().iter().map(|file| file.name.as_str()).collect();
        assert_eq!(names, ["two.pem", "three.txt"]);
    }
}
