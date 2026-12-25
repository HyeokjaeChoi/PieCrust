//! A prompt with files: the files are kept where the sandbox can read them, the prompt names them,
//! and the images among them go to the model as images.

use piecrust_boundary::Attachments;
use piecrust_core::{Event, Item};
use piecrust_pi::Image;
use piecrust_protocol::attach::{
    ATTACHED_MARK, MAX_ATTACHED, MAX_ATTACHED_BYTES, Upload, image_type, listed,
};

/// pi keeps every image in its history and sends it with each request again. The API takes no
/// request of more than 32 MiB, and past that a session would be stuck: every later one refused.
/// Counted in base64, as they are sent.
const MOST_IMAGES: usize = 20 << 20;
/// pi summarizes all but the newest messages, about this many tokens of them.
const PI_KEEPS: usize = 20_000;

pub(crate) const FULL: &str = "보낸 그림이 너무 많이 쌓여 더 보낼 수 없습니다. 대화를 압축하면 \
                               오래된 그림이 빠집니다. 새 세션을 시작해도 됩니다.";

/// An image that the model has: where its copy is, and its bytes in base64.
pub(crate) type Sent = (String, usize);

pub(crate) fn full(sent: &[Sent], new: &[(String, Image)]) -> bool {
    let new_ones = new.iter().map(|(_, image)| image.data.len());
    let all = sent.iter().map(|(_, size)| *size).chain(new_ones);
    !new.is_empty() && all.sum::<usize>() > MOST_IMAGES
}

/// Takes away the images that pi now reports a message with.
pub(crate) fn seen(unseen: &mut Vec<String>, events: &[Event]) {
    for event in events {
        if let Event::UserMessage(text) = event {
            unseen.retain(|path| !listed(text).any(|listed| listed == path));
        }
    }
}

/// Takes away the images that went with the messages which pi has summarized. It counts four
/// characters or a 1,200th of an image as a token, and keeps the message that goes past the mark.
pub(crate) fn compacted<'a>(
    sent: &mut Vec<Sent>,
    transcript: impl DoubleEndedIterator<Item = &'a Item>,
) {
    let mut tokens = 0;
    for item in transcript.rev() {
        let names = |path: &str| match item {
            Item::User(text) => listed(text.as_str()).any(|listed| listed == path),
            _ => false,
        };
        if tokens >= PI_KEEPS {
            sent.retain(|(path, _)| !names(path));
        // The others are not part of what pi sends to the model.
        } else if matches!(
            item,
            Item::User(_) | Item::Answer(..) | Item::Thinking(..) | Item::Tool(_)
        ) {
            let characters = item.texts().map(|text| text.as_str().chars().count());
            let images = sent.iter().filter(|(path, _)| names(path)).count();
            tokens += characters.sum::<usize>() / 4 + 1_200 * images;
        }
    }
}

/// The prompt for the harness, or why the files cannot go with it. It writes files: call it off the
/// runtime.
pub(crate) fn prompt(
    attachments: &Attachments,
    text: &str,
    files: Vec<Upload>,
) -> Result<(String, Vec<(String, Image)>), String> {
    if files.len() > MAX_ATTACHED {
        return Err(format!("첨부는 {MAX_ATTACHED}개까지입니다"));
    }
    let mut left = MAX_ATTACHED_BYTES;
    let mut read = Vec::with_capacity(files.len());
    for file in files {
        let bytes = file.bytes().ok_or("첨부를 읽을 수 없습니다")?;
        let less = left.checked_sub(bytes.len());
        left = less.ok_or("첨부가 너무 큽니다")?;
        read.push((file, bytes));
    }
    let (mut prompt, mut images) = (format!("{text}{ATTACHED_MARK}"), Vec::new());
    for (file, bytes) in read {
        let kept = attachments.keep(&file.name, &bytes);
        let kept = kept.map_err(|error| format!("첨부를 둘 수 없습니다: {}", error.kind()))?;
        let kept = kept.display().to_string();
        prompt.push_str(&format!("\n- {kept}"));
        if let Some(mime) = image_type(&bytes) {
            let data = file.data;
            images.push((kept, Image { mime, data }));
        }
    }
    Ok((prompt, images))
}
