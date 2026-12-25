//! Files that the user attaches to a prompt. The UI reads them and hands the bytes over: the
//! session process never learns where they came from.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};

/// Files with one prompt.
pub const MAX_ATTACHED: usize = 8;
/// Bytes of all of them. pi writes a message with its images back as one line, which has to stay
/// below what is read from it.
pub const MAX_ATTACHED_BYTES: usize = 10 << 20;
/// Stands between what the user wrote and the list of the files, one in each line after it.
pub const ATTACHED_MARK: &str =
    "\n\n첨부한 파일 (읽기 전용 사본. 세션을 다시 열면 다시 첨부해야 읽을 수 있습니다):";

/// One attached file on its way.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Upload {
    /// Only a name, never a path. The session process does not trust that.
    pub name: String,
    /// The bytes in base64.
    pub data: String,
}

impl Upload {
    pub fn new(name: String, bytes: &[u8]) -> Self {
        let data = STANDARD.encode(bytes);
        Self { name, data }
    }

    /// `None` if the text is not base64.
    pub fn bytes(&self) -> Option<Vec<u8>> {
        STANDARD.decode(&self.data).ok()
    }
}

/// Without the bytes: they would fill a log.
impl std::fmt::Debug for Upload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self { name, data } = self;
        write!(f, "Upload({name:?}, {} bytes)", data.len() / 4 * 3)
    }
}

/// The media type of an image that models take, told by how the content starts, never by the name.
pub fn image_type(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some("image/gif"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Some("image/webp"),
        _ => None,
    }
}

/// What the user wrote, without the list of files that came with it.
pub fn written(prompt: &str) -> &str {
    prompt
        .split_once(ATTACHED_MARK)
        .map_or(prompt, |(text, _)| text)
}

/// The paths in the list, if the prompt has one.
pub fn listed(prompt: &str) -> impl Iterator<Item = &str> {
    let list = prompt
        .split_once(ATTACHED_MARK)
        .map_or("", |(_, list)| list);
    list.lines().filter_map(|line| line.strip_prefix("- "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cp12_attached_image_is_taken_for_something_else_or_the_other_way() {
        let images: [(&[u8], &str); 5] = [
            (b"\x89PNG\r\n\x1a\n...", "image/png"),
            (b"\xff\xd8\xff\xe0...", "image/jpeg"),
            (b"GIF87a...", "image/gif"),
            (b"GIF89a...", "image/gif"),
            (b"RIFF\x10\0\0\0WEBPVP8 ", "image/webp"),
        ];
        for (bytes, kind) in images {
            assert_eq!(image_type(bytes), Some(kind), "{bytes:?}");
        }
        for bytes in [
            &b"RIFF\x10\0\0\0WAVEfmt "[..],
            b"GIF88a",
            b"PNG",
            b"<svg/>",
            b"",
        ] {
            assert_eq!(image_type(bytes), None, "{bytes:?}");
        }
    }

    #[test]
    fn cp12_list_of_attached_files_is_taken_for_words_of_the_user() {
        let prompt = format!("look\n- not a file{ATTACHED_MARK}\n- /a/one\n- /a/two words");
        assert_eq!(written(&prompt), "look\n- not a file");
        assert_eq!(
            listed(&prompt).collect::<Vec<_>>(),
            ["/a/one", "/a/two words"]
        );
        assert_eq!(written("plain"), "plain");
        assert_eq!(listed("- /a/one").count(), 0);
        let file = Upload::new("a".to_owned(), b"\0bytes\xff");
        assert_eq!(file.bytes(), Some(b"\0bytes\xff".to_vec()));
        let shown = format!("{file:?}");
        assert!(shown.starts_with("Upload(\"a\"") && !shown.contains(&file.data));
        const { assert!(MAX_ATTACHED_BYTES > 1 << 20) };
    }
}
