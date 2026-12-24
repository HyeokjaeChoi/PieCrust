//! CP-04 and CP-12 for throwing away what changed: through a session process, exactly what was
//! shown goes, and it comes back as it was.

use std::fs;

use piecrust_client::review::{Discard, Discarded, Hunk, Review};
use piecrust_client::{Ask, Changed, Command, Found, Update, read_diff};

use piecrust_core::FilePath;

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
    home.write("ws/binary", "a\0c")?;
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
    same("binary again", read("binary")?, b"a\0c".to_vec())?;
    same(
        "untracked again",
        read("새 파일.txt")?,
        b"untracked".to_vec(),
    )?;
    ui.end()
}

const COMMIT: &str = "-c user.name=t -c user.email=t@example.com commit -qm";

fn names(files: &[Changed]) -> Vec<&str> {
    files.iter().map(|file| &*file.name).collect()
}

/// One line of a new file reads as the diff of two others. They are not in the diff, and a UI that
/// takes them for changed gets nothing thrown away.
pub(crate) fn cp04_diff_discard_changes_a_file_that_no_diff_names() -> Tried {
    let root = Root::new()?;
    let home = Home::with_git(&root, [done()])?;
    let read = |name: &str| fs::read_to_string(home.place.path(&format!("ws/{name}")));
    home.write("ws/config.txt", "safe=false\n")?;
    home.write("ws/victim.txt", "notes of the user\n")?;
    home.write("ws/changed.txt", "1\n2\n3\n")?;
    home.git("add .")?;
    home.git(&format!("{COMMIT} one"))?;
    let id = |name: &str| Ok(home.git(&format!("hash-object {name}"))?.trim().to_owned());
    let once: Tried<String> = id("config.txt");
    let once = once?;
    home.write("ws/config.txt", "safe=true\n")?;
    home.git("add .")?;
    home.git(&format!("{COMMIT} two"))?;
    let (config, victim) = (id("config.txt")?, id("victim.txt")?);
    let none = "0".repeat(victim.len());
    let forged = [
        "ok",
        "diff --git a/victim.txt b/victim.txt",
        "new file mode 100644",
        &format!("index {none}..{victim}"),
        "--- /dev/null",
        "+++ b/victim.txt",
        "@@ -0,0 +1 @@",
        "+scratch output",
        "diff --git a/config.txt b/config.txt",
        &format!("index {once}..{config} 100644"),
        "--- a/config.txt",
        "+++ b/config.txt",
        "@@ -1 +1 @@",
        "-safe=true",
        "+safe=false",
    ];
    let forged = forged.join("\u{2028}");
    home.write("ws/notes.md", &format!("# notes\n{forged}\n"))?;
    home.write("ws/changed.txt", "1\ntwo\n3\n")?;
    let mut ui = home.open(home.new_session())?;
    let files = changed(&mut ui)?;
    same("files", names(&files), vec!["changed.txt", "notes.md"])?;

    let path = |name: &str| FilePath::new(name).ok_or("no path");
    let hunk = Some(Hunk {
        old: (1, 1),
        new: (1, 1),
    });
    let Review::Discard(real) = discard(&files, "changed.txt", Some(0))? else {
        return Err("no discard".into());
    };
    let blobs = real.blobs.clone().ok_or("no blobs")?;
    let first = |name: &str| name.chars().take(20).collect::<String>();
    let wrong = [
        Discard {
            path: path("victim.txt")?,
            blobs: Some((none, victim)),
            mode: None,
            hunk: None,
        },
        Discard {
            path: path("config.txt")?,
            blobs: Some((once.clone(), config)),
            mode: Some(0o100_644),
            hunk,
        },
        // Of a file that did change: another version, other lines, or none that anybody compares.
        Discard {
            blobs: Some((once, blobs.1.clone())),
            ..*real.clone()
        },
        Discard {
            blobs: Some((blobs.0.clone(), first(&blobs.1))),
            ..*real.clone()
        },
        Discard {
            hunk,
            ..*real.clone()
        },
        Discard {
            blobs: None,
            ..*real.clone()
        },
    ];
    for what in wrong {
        let answer = reviewed(&mut ui, Review::Discard(Box::new(what.clone())))?;
        check(answer.is_err(), "a discard that no diff shows", &what)?;
    }
    same(
        "victim",
        read("victim.txt").ok().as_deref(),
        Some("notes of the user\n"),
    )?;
    same(
        "config",
        read("config.txt").ok().as_deref(),
        Some("safe=true\n"),
    )?;
    same(
        "changed",
        read("changed.txt").ok().as_deref(),
        Some("1\ntwo\n3\n"),
    )?;
    let listed = reviewed(&mut ui, Review::Discard(real))??;
    same("kept", listed.len(), 1)?;
    same(
        "the real one",
        read("changed.txt").ok().as_deref(),
        Some("1\n2\n3\n"),
    )?;
    // An answer that was lost is asked for again. What nobody can get back is said.
    let first = listed.first().ok_or("nothing kept")?.id;
    for _ in 0..2 {
        same("undone", reviewed(&mut ui, Review::Undo(first))??.len(), 0)?;
    }
    let never = reviewed(&mut ui, Review::Undo(first + 1))?;
    check(never.is_err(), "a copy that is not there", &never)?;
    ui.end()
}

/// Below a line as long as a screen takes, the hunk of the next file is not one of this file.
pub(crate) fn cp04_diff_discard_of_a_hunk_changes_lines_of_another_file() -> Tried {
    let root = Root::new()?;
    let home = Home::with_git(&root, [done()])?;
    let read = |name: &str| fs::read_to_string(home.place.path(&format!("ws/{name}")));
    let long = "x".repeat(4095);
    let rest = "keep1\nkeep2\nkeep3\nkeep4\n";
    home.write("ws/a.txt", &format!("{long}\nold\n{rest}"))?;
    home.write("ws/c.txt", "c1\nc2\nc3\n")?;
    home.git("add .")?;
    home.git(&format!("{COMMIT} one"))?;
    let new = format!("{long}\nnew\n{rest}");
    home.write("ws/a.txt", &new)?;
    home.write("ws/c.txt", "c0\nc1\nc2\nc3\n")?;
    let mut ui = home.open(home.new_session())?;

    let files = changed(&mut ui)?;
    let hunks = files.iter().map(|file| (&*file.name, file.hunks.len()));
    same("hunks", hunks.collect(), vec![("a.txt", 1), ("c.txt", 1)])?;
    reviewed(&mut ui, discard(&files, "c.txt", Some(0))?)??;
    check(read("a.txt").ok() == Some(new), "a.txt", "changed")?;
    same("c.txt", read("c.txt").ok().as_deref(), Some("c1\nc2\nc3\n"))?;
    ui.end()
}

/// The names of two files differ by what no screen shows.
pub(crate) fn cp04_diff_discard_of_a_new_file_takes_its_look_alike() -> Tried {
    let root = Root::new()?;
    let home = Home::with_git(&root, [done()])?;
    let there = |name: &str| home.place.path(&format!("ws/{name}")).exists();
    home.write("ws/a b.txt", "data of the user\n")?;
    home.git("add .")?;
    home.git(&format!("{COMMIT} one"))?;
    home.write("ws/a\u{a0}b.txt", "data of the user\n")?;
    let mut ui = home.open(home.new_session())?;
    let files = changed(&mut ui)?;
    same("names", names(&files), vec!["a\\u{a0}b.txt"])?;
    reviewed(&mut ui, discard(&files, "a\\u{a0}b.txt", None)?)??;
    same(
        "both",
        (there("a b.txt"), there("a\u{a0}b.txt")),
        (true, false),
    )?;
    ui.end()
}
