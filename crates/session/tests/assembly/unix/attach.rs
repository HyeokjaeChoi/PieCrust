//! What the user attaches reaches the model, and in the sandbox it can only be read.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use piecrust_client::Command;
use piecrust_client::attach::{Upload, listed};
use piecrust_core::status::Order;
use piecrust_core::{Item, Turn};

use super::fixture::{Root, Tried, bash, check, done, output, said, same};
use super::ui::{Home, Ui};

/// One black pixel.
pub(super) const PIXEL: &[u8] =
    b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\
    \x00\x00\x00\x1f\x15\xc4\x89\x00\x00\x00\x0aIDATx\x9cc\x00\x01\x00\x00\x05\x00\x01\x0d\x0a\x2d\
    \xb4\x00\x00\x00\x00IEND\xae\x42\x60\x82";

/// The files of the run are beside the home that code inside has.
const LOOK: &str = "kept=$(dirname \"$HOME\")/ro/attached; cat \"$kept\"/*/note.txt; \
    echo more >>\"$kept\"/*/note.txt || echo refused; \
    echo more >\"$kept\"/new || echo refused";

pub(crate) fn cp04_attached_file_can_be_changed_or_does_not_reach_the_model() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [bash(LOOK), done()])?;
    let mut ui = home.open(home.new_session())?;
    let files = vec![
        Upload::new("shot.png".to_owned(), PIXEL),
        Upload::new("../note.txt".to_owned(), b"the note\n"),
    ];
    ui.send(Command::Attach {
        text: "look at these".to_owned(),
        steers: false,
        files,
    })?;
    ui.until(|session| session.turn() != Turn::Idle)?;
    ui.until_turn(Turn::Idle)?;

    let prompt = ui
        .session
        .transcript()
        .iter()
        .find_map(|(_, item)| match item {
            Item::User(text) => Some(text.as_str().to_owned()),
            _ => None,
        });
    let prompt = prompt.ok_or("no prompt in the transcript")?;
    let paths: Vec<&str> = listed(&prompt).collect();
    let [shot, note] = paths.as_slice() else {
        return Err(format!("not two files: {prompt}"));
    };
    check(prompt.starts_with("look at these"), "the words", &prompt)?;
    for (path, content) in [(*shot, PIXEL), (*note, b"the note\n".as_slice())] {
        check(path.contains("/ro/attached/"), "where it is", path)?;
        same("content", fs::read(path).map_err(said)?.as_slice(), content)?;
        let mode = fs::metadata(path).map_err(said)?.permissions().mode();
        same("mode", mode & 0o777, 0o400)?;
    }

    // The model sees the image as an image.
    let asked = home.place.model.requests();
    let first = &asked.first().ok_or("no request")?.body["messages"];
    let parts = first[0]["content"].as_array().ok_or("no parts")?;
    let image = parts.iter().find(|part| part["type"] == "image");
    let image = image.ok_or_else(|| format!("no image: {first}"))?;
    same(
        "kind",
        image["source"]["media_type"].as_str(),
        Some("image/png"),
    )?;
    let sent = Upload::new(String::new(), PIXEL);
    same(
        "bytes",
        image["source"]["data"].as_str(),
        Some(sent.data.as_str()),
    )?;

    let seen = output(&ui.session)?;
    check(seen.contains("the note"), "read inside", &seen)?;
    same("refusals", seen.matches("refused").count(), 2)?;
    same(
        "content",
        fs::read(note).map_err(said)?,
        b"the note\n".to_vec(),
    )?;

    ui.end()?;
    home.wait_for_the_end(&ui.id)?;
    // The copies went with the run.
    check(fs::metadata(note).is_err(), "kept after the end", note)
}

/// A PNG of one pixel with this much behind it.
fn large(fill: u8) -> Vec<u8> {
    let mut image = PIXEL.to_vec();
    image.resize(8 << 20, fill);
    image
}

pub(crate) fn cp12_images_pile_up_until_the_model_takes_no_request() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [done(), done(), done(), done(), done()])?;
    let mut ui = home.open(home.new_session())?;
    let send = |ui: &Ui, text: &str, fill: u8| {
        let files = vec![Upload::new("shot.png".to_owned(), &large(fill))];
        let (text, steers) = (text.to_owned(), false);
        ui.send(Command::Attach {
            text,
            steers,
            files,
        })
    };
    let turn = |ui: &mut Ui| -> Tried {
        ui.until(|session| session.turn() != Turn::Idle)?;
        ui.until_turn(Turn::Idle)
    };
    send(&ui, "first", 1)?;
    turn(&mut ui)?;

    // Two of them are more than a request may carry.
    send(&ui, "second", 2)?;
    ui.until(|session| {
        let mut items = session.transcript().iter();
        items.any(|(_, item)| matches!(item, Item::Announcement(text) if text.as_str().contains("보낸 그림이 너무 많이")))
    })?;
    same("requests", home.place.model.requests().len(), 1)?;

    // Enough that the first prompt is summarized away.
    for word in ["old ", "new "] {
        ui.submit(&word.repeat(30_000))?;
        ui.until_turn(Turn::Idle)?;
    }
    ui.send(Command::Order(Order::Compact))?;
    ui.until(|session| session.status().compacting.is_some())?;
    ui.until(|session| session.status().compacting.is_none())?;

    send(&ui, "second", 2)?;
    turn(&mut ui)?;
    let asked = home.place.model.requests().pop().ok_or("no request")?.body;
    let messages = asked["messages"].as_array().ok_or("no messages")?;
    let parts = messages
        .iter()
        .filter_map(|message| message["content"].as_array());
    let sent: Vec<usize> = parts
        .flatten()
        .filter_map(|part| Some(part["source"]["data"].as_str()?.len()))
        .collect();
    // pi itself has dropped the first one.
    same("images", sent.len(), 1)?;

    ui.end()
}
