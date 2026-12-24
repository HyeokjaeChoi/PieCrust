//! CP-04 and CP-12 for throwing away what changed: through a session process, exactly what was
//! shown goes, and it comes back as it was.

use std::fs;

use piecrust_client::review::{Discarded, Review};
use piecrust_client::{Ask, Changed, Command, Found, Update, read_diff};

use super::fixture::{Root, Tried, check, done, said, same};
use super::ui::{Home, Ui};

fn changed(ui: &mut Ui) -> Tried<Vec<Changed>> {
    ui.send(Command::Ask(Ask::Changes))?;
    loop {
        if let Update::Found(_, Found::Changes(found)) = ui.next()? {
            return Ok(read_diff(&found.map_err(|why| why.as_str().to_owned())?));
        }
    }
}

/// What can be got back afterwards, or why it was not done.
fn reviewed(ui: &mut Ui, review: Review) -> Tried<Result<Vec<Discarded>, String>> {
    ui.send(Command::Ask(Ask::Review(review)))?;
    loop {
        if let Update::Found(_, Found::Review(found)) = ui.next()? {
            return Ok(found.map_err(|why| why.as_str().to_owned()));
        }
    }
}

fn discard(files: &[Changed], name: &str, hunk: Option<usize>) -> Tried<Review> {
    let file = files.iter().find(|file| file.name == name);
    let discard = file.and_then(|file| file.discard(hunk));
    Ok(Review::Discard(Box::new(discard.ok_or_else(|| {
        format!("no {name} to discard in {files:?}")
    })?)))
}

pub(crate) fn cp04_diff_discard_through_a_session_changes_something_else() -> Tried {
    let root = Root::new()?;
    let home = Home::with_git(&root, [done()])?;
    let path = |name: &str| home.place.path(&format!("ws/{name}"));
    let read = |name: &str| fs::read(path(name)).map_err(said);
    // CRLF, no newline at the end, a name with a space and Hangul, and a binary file.
    let old: String = (1..=30).map(|line| format!("{line}\r\n")).collect();
    let old = format!("{old}end");
    let text = "두 줄.txt";
    home.write("ws/두 줄.txt", &old)?;
    home.write("ws/binary", "a\0b")?;
    home.git("add .")?;
    home.git("-c user.name=t -c user.email=t@example.com commit -qm one")?;
    let new = old
        .replace("\n2\r\n", "\nTWO\r\n")
        .replace("\n20\r\n", "\n");
    let new = format!("{new} of it");
    home.write("ws/두 줄.txt", &new)?;
    // Longer, too: a change of the same size in the second of the commit can look like none.
    home.write("ws/binary", "a\0cd")?;
    home.write("ws/새 파일.txt", "untracked")?;
    let mut ui = home.open(home.new_session())?;

    let files = changed(&mut ui)?;
    let shown = files.iter().find(|file| file.name == text);
    same("hunks", shown.map(|file| file.hunks.len()), Some(3))?;
    // The second hunk alone goes.
    let listed = reviewed(&mut ui, discard(&files, text, Some(1))?)??;
    same("kept", listed.len(), 1)?;
    let without = new.replace("\n19\r\n21\r\n", "\n19\r\n20\r\n21\r\n");
    same("one hunk", read(text)?, without.clone().into_bytes())?;
    // What was shown before is no longer there.
    let late = reviewed(&mut ui, discard(&files, text, Some(0))?)?;
    check(late.is_err(), "a file that changed since", &late)?;
    same("untouched", read(text)?, without.clone().into_bytes())?;

    let files = changed(&mut ui)?;
    let listed = reviewed(&mut ui, discard(&files, "binary", None)?)??;
    same("binary", read("binary")?, b"a\0b".to_vec())?;
    same("two kept", listed.len(), 2)?;
    reviewed(&mut ui, discard(&files, "새 파일.txt", None)?)??;
    check(!path("새 파일.txt").exists(), "untracked", "still there")?;
    let listed = reviewed(&mut ui, discard(&files, text, Some(1))?)??;
    let end = without.replace("end of it", "end");
    same("the last line", read(text)?, end.into_bytes())?;

    // A later change is not lost by an undo.
    home.write("ws/binary", "mine")?;
    let binary = listed.iter().find(|one| one.path.as_str() == "binary");
    let late = reviewed(&mut ui, Review::Undo(binary.ok_or("no binary")?.id))?;
    check(late.is_err(), "undo over a later change", &late)?;
    same("mine", read("binary")?, b"mine".to_vec())?;
    home.write("ws/binary", "a\0b")?;
    // The newest first, so that each finds what it left.
    let mut left = listed;
    while let Some(newest) = left.first() {
        left = reviewed(&mut ui, Review::Undo(newest.id))??;
    }
    same("text", read(text)?, new.into_bytes())?;
    same("binary again", read("binary")?, b"a\0cd".to_vec())?;
    same(
        "untracked again",
        read("새 파일.txt")?,
        b"untracked".to_vec(),
    )?;
    ui.end()
}
