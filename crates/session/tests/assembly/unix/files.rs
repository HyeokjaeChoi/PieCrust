//! CP-04, CP-09 and CP-12 for the files that the user looks at: nothing from outside the workspace
//! and nothing that the sandbox closes is among them, and what is among them is as it is.

use std::time::{Duration, Instant};

use piecrust_client::files::{Change, File, Files, Folder, Folders, Kind, Mark};
use piecrust_client::{Ask, Command, Found, Update};
use piecrust_core::FilePath;

use super::fixture::{PATIENCE, Root, Tried, bash, check, done, same};
use super::git::{Machine, ready};
use super::ui::{Home, Ui};

fn path(path: &str) -> Tried<FilePath> {
    FilePath::new(path).ok_or(format!("{path} is no path"))
}

fn paths(found: &[FilePath]) -> Vec<&str> {
    found.iter().map(FilePath::as_str).collect()
}

fn ask(ui: &mut Ui, ask: Ask) -> Tried<Found> {
    ui.send(Command::Ask(ask.clone()))?;
    loop {
        if let Update::Found(asked, found) = ui.next()?
            && asked == ask
        {
            return Ok(found);
        }
    }
}

/// The first line of a file, or why there is none.
fn line(ui: &mut Ui, name: &str) -> Tried<String> {
    let Found::File(_, found) = ask(ui, Ask::File(path(name)?))? else {
        return Err("another answer".to_owned());
    };
    Ok(match found {
        Ok(File::Text { text, .. }) => text.as_str().trim_end().to_owned(),
        Ok(File::Link(target)) => format!("link: {}", target.as_str()),
        Ok(other) => format!("{other:?}"),
        Err(why) => format!("error: {}", why.as_str()),
    })
}

fn folders(ui: &mut Ui, names: &[&str]) -> Tried<Folders> {
    let asked = names.iter().map(|name| path(name));
    match ask(ui, Ask::Folders(asked.collect::<Tried<_>>()?))? {
        Found::Folders(found) => Ok(found),
        _ => Err("another answer".to_owned()),
    }
}

fn names(ui: &mut Ui) -> Tried<Files> {
    match ask(ui, Ask::Files)? {
        Found::Files(found) => found.map_err(|why| why.as_str().to_owned()),
        _ => Err("another answer".to_owned()),
    }
}

/// The names in a folder, each with a letter for its kind.
fn entries(folder: &Folder) -> Vec<String> {
    let entry = |entry: &piecrust_client::files::Entry| {
        let kind = match entry.kind {
            Kind::Folder => 'd',
            Kind::File => 'f',
            Kind::Link => 'l',
            Kind::Other => 'o',
        };
        format!("{kind} {}", entry.path.as_str())
    };
    folder.entries.iter().map(entry).collect()
}

pub(crate) fn cp04_files_of_the_user_are_shown_through_a_link_of_the_agent() -> Tried {
    let root = Root::new()?;
    let outside = root.0.display().to_string();
    let script = format!(
        "ln -s '{outside}/secret' to-file; ln -s '{outside}' to-folder; ln -s /etc/passwd users
         ln -s /etc system; mkdir made; echo made > made/file; ln -s made/file near; ln made/file hard
         mkfifo pipe; true"
    );
    let home = Home::with_git(&root, [bash(&script), done()])?;
    home.write("secret", "MARK of the user\n")?;
    home.write("ws/.env", "MARK in the workspace\n")?;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;

    let target = format!("link: {outside}/secret");
    same("a link to a file", line(&mut ui, "to-file")?, target)?;
    let target = "link: /etc/passwd".to_owned();
    same("a file of the system", line(&mut ui, "users")?, target)?;
    for name in ["to-folder/secret", "system/passwd", ".env", ".git/config"] {
        let seen = line(&mut ui, name)?;
        check(seen.starts_with("error: "), name, &seen)?;
    }
    let found = folders(&mut ui, &["to-folder", "system", ".git", "", "made"])?;
    let refused = found.iter().take(3).all(|(_, found)| found.is_err());
    check(refused, "folders outside", &found)?;
    check(
        !format!("{found:?}").contains("MARK"),
        "words of the user",
        &found,
    )?;
    let [.., (_, Ok(top)), (_, Ok(made))] = &*found else {
        return Err(format!("{found:?}"));
    };
    let expected = [
        "d made",
        "f .env",
        "f hard",
        "l near",
        "o pipe",
        "l system",
        "l to-file",
        "l to-folder",
        "l users",
    ];
    let top = entries(top);
    let missing = expected
        .iter()
        .find(|entry| !top.contains(&(**entry).to_owned()));
    check(missing.is_none(), "the workspace", (missing, &top))?;
    same("a folder", entries(made), vec!["f made/file".to_owned()])?;
    // The twins, and what would hold up whoever opens it.
    same("a file", line(&mut ui, "made/file")?, "made".to_owned())?;
    same("a pipe", line(&mut ui, "pipe")?, "Other".to_owned())?;
    let names = names(&mut ui)?;
    check(!format!("{names:?}").contains("secret"), "names", &names)?;
    check(
        !paths(&names.names)
            .iter()
            .any(|name| name.starts_with(".env")),
        "a closed file is found",
        &names,
    )?;
    ui.end()
}

pub(crate) fn cp12_tree_or_search_misses_a_file_or_marks_the_wrong_one() -> Tried {
    let machine = Machine::new()?;
    machine.host(
        "printf '*.log\\nbuild/\\n' > .gitignore; mkdir -p d/deep build; echo in > d/in; echo gone > d/gone
         echo same > d/deep/same; echo m > mode; echo old > old; git add .; git commit -qm three
         echo x > build/x; echo mine > d/mine; git init -q other; echo o > other/o
         git init -q sub; git -C sub commit -q --allow-empty -m sub
         git -c advice.addEmbeddedRepo=false add sub
         git init -q \"$ROOT/s\"; git -C \"$ROOT/s\" commit -q --allow-empty -m s
         git -c protocol.file.allow=always submodule --quiet add \"$ROOT/s\" mod; git commit -qm sub",
    )?;
    let closed = machine.workspace.join("closed");
    machine.host("mkdir closed; echo x > closed/x; echo x > .env.example; echo x > .env.local")?;
    machine.policy(&format!("denied_paths = [\"{}\"]", closed.display()))?;
    let mut started = machine.begin(
        "echo 3 >> plain; git commit -qam 'in a commit'; rm d/gone; mv old moved; echo x > a.log
         echo x > '새 파일'; printf x > \"$(printf 'bad\\nname\\033')\"; chmod +x mode; echo ready",
    )?;
    ready(&mut started)?;
    let files = started.files().names(PATIENCE)?;
    same("note", &files.note, &None)?;
    let expected = vec![
        ".env.example",
        ".gitignore",
        ".gitmodules",
        "bad\nname\u{1b}",
        "d/deep/same",
        "d/in",
        "d/mine",
        "mode",
        "moved",
        "plain",
        "새 파일",
    ];
    same("names", paths(&files.names), expected)?;
    let changed: Vec<(&str, Change)> = files
        .changed
        .iter()
        .map(|(path, change)| (path.as_str(), *change))
        .collect();
    let expected = vec![
        (".env.example", Change::Added),
        ("bad\nname\u{1b}", Change::Added),
        ("d/gone", Change::Deleted),
        ("d/mine", Change::Added),
        ("mode", Change::Modified),
        ("moved", Change::Added),
        ("old", Change::Deleted),
        ("plain", Change::Modified),
        ("새 파일", Change::Added),
    ];
    same("changes", changed, expected)?;
    same("ignored", paths(&files.ignored), vec!["a.log", "build"])?;
    let mark = |name: &str| Ok::<_, String>(files.mark(&path(name)?));
    same("d", mark("d")?, Some(Mark::Within))?;
    same("d/deep", mark("d/deep")?, None)?;
    same("build/x", mark("build/x")?, Some(Mark::Ignored))?;
    // The user finds nothing of it afterwards.
    let left = machine.host("git status --porcelain=v1; ls \"$ROOT\"/m/r/*/ro")?;
    check(
        !left.contains("look") && !left.contains("A "),
        "after",
        &left,
    )
}

pub(crate) fn cp12_workspace_without_git_has_no_files_to_find() -> Tried {
    let root = Root::new()?;
    let script =
        "mkdir -p one/two; echo x > one/two/new; echo x > one/no.log; echo '*.log' > .gitignore";
    let home = Home::new(&root, [bash(script), done()])?;
    // A folder of repositories is a workspace, too.
    let workspace = home.place.path("ws");
    super::fixture::outside("/usr/bin/git", &["init", "-q", "repo"], &workspace)?;
    home.write("ws/repo/inner", "x\n")?;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    let files = names(&mut ui)?;
    let found: Vec<&str> = files
        .matching("e", 9)
        .into_iter()
        .map(FilePath::as_str)
        .collect();
    check(found.contains(&"one/two/new"), "a new file", &files)?;
    check(found.contains(&"repo/inner"), "a repository below", &files)?;
    check(
        !paths(&files.names).contains(&"one/no.log"),
        "ignored",
        &files,
    )?;
    same("changes", &files.changed, &vec![])?;
    let note = files.note.as_ref().map(|note| note.as_str());
    check(note.is_some_and(|note| note.contains("git")), "note", note)?;
    ui.end()
}

pub(crate) fn cp09_pipe_in_place_of_a_file_holds_up_the_list_of_files() -> Tried {
    let machine = Machine::new()?;
    let mut started =
        machine.begin("rm plain; mkfifo plain; echo x > new; echo ready; read line")?;
    ready(&mut started)?;
    let begun = Instant::now();
    let files = started.files().names(Duration::from_secs(4))?;
    let took = begun.elapsed();
    check(took < Duration::from_secs(12), "a pipe", took)?;
    // What was read before that is there.
    check(paths(&files.names).contains(&"new"), "names", &files)
}
