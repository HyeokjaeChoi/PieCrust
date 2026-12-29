//! What the user attaches reaches the model, and in the sandbox it can only be read.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;

use piecrust_client::attach::{Picked, Upload, listed, pick};
use piecrust_client::{Command, Link, Open, Update, connect};
use piecrust_core::status::Order;
use piecrust_core::{Item, Session, Turn};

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
pub(crate) fn large(fill: u8) -> Vec<u8> {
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

pub(crate) fn cp12_images_that_the_model_never_got_fill_its_budget() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [bash("sleep 1000"), done()])?;
    let mut ui = home.open(home.new_session())?;
    let send = |ui: &Ui, steers, fill| {
        let files = vec![Upload::new("shot.png".to_owned(), &large(fill))];
        let text = "look".to_owned();
        ui.send(Command::Attach {
            text,
            steers,
            files,
        })
    };
    ui.submit("wait")?;
    ui.until_turn(Turn::Running)?;
    // It waits for the command to end, and is taken back before that: once pi holds it, which only
    // the counts of the queue say.
    let holds = |session: &Session, count| {
        format!("{:?}", session.queue()).contains(&format!("held: [{count}, 0]"))
    };
    send(&ui, true, 1)?;
    ui.until(|session| holds(session, 1))?;
    ui.send(Command::Unqueue)?;
    ui.until(|session| holds(session, 0))?;
    ui.send(Command::Abort(ui.session.run()))?;
    ui.until_turn(Turn::Idle)?;

    // Both together are more than a request may carry, and the model has neither.
    send(&ui, false, 2)?;
    let refused = |session: &Session| {
        let mut items = session.transcript().iter();
        items.any(|(_, item)| matches!(item, Item::Announcement(text) if text.as_str().contains("보낸 그림이 너무 많이")))
    };
    ui.until(|session| session.turn() != Turn::Idle || refused(session))?;
    check(!refused(&ui.session), "refused", &ui.session)?;
    ui.until_turn(Turn::Idle)?;
    same("requests", home.place.model.requests().len(), 2)?;
    ui.end()
}

/// The workspace that a UI shows is not always its path, and `pick` needs the path.
pub(crate) fn cp07_attached_link_is_followed_out_of_a_workspace_with_an_odd_name() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [])?;
    // A Text shows this space as another one.
    let workspace = home.place.path("w\u{a0}s");
    let outside = home.place.path("outside");
    for folder in [&workspace, &outside] {
        fs::create_dir(folder).map_err(said)?;
        fs::write(folder.join("note.txt"), "a note").map_err(said)?;
    }
    symlink(&outside, workspace.join("folder")).map_err(said)?;
    let workspace = fs::canonicalize(workspace).map_err(said)?;

    let open = Some(Open::New(workspace.clone()));
    let Link { updates, commands } = connect(home.config.clone(), open);
    let mut ui = Ui {
        id: String::new(),
        session: Session::default(),
        updates,
        commands,
    };
    let (shown, folder) = match ui.next()? {
        Update::Attached {
            workspace, folder, ..
        } => (workspace, folder),
        other => return Err(format!("not attached: {other:?}")),
    };
    check(Path::new(shown.as_str()) != workspace, "shown", &shown)?;
    same("folder", &folder.workspace, &workspace)?;
    let own = pick(Path::new("note.txt"), &folder);
    same("own file", own, Ok(Picked::Mention("note.txt".to_owned())))?;
    let through = pick(&workspace.join("folder/note.txt"), &folder);
    check(through.is_err(), "through the link", &through)?;
    ui.end()
}
