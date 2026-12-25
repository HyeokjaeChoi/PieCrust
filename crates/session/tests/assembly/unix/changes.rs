//! CP-04 and CP-12 for the diff of the workspace: it has every change that may be shown, or says how
//! many new files the session has made git ignore, nothing
//! of a file that the sandbox closes, and reading it runs nothing that came from inside or from
//! the user's settings.

use std::time::{Duration, Instant};

use piecrust_boundary::Started;
use piecrust_client::{Ask, Changes, Command, Found, Open, Update};
use piecrust_core::Turn;

use super::fixture::{PATIENCE, Root, Tried, check, done, same};
use super::git::{Machine, ready};
use super::ui::{Home, Ui};

impl Machine {
    /// The diff once this script inside has ended.
    fn changes(&self, script: &str) -> Tried<(Started, Changes)> {
        let mut started = self.begin(&format!("{script}\necho ready"))?;
        ready(&mut started)?;
        let changes = started
            .commits()
            .ok_or("no git")?
            .changes(PATIENCE)
            .map_err(|why| format!("{script}: {why}"))?;
        Ok((started, changes))
    }
}

/// The paths of a diff, by what happened to each, in order.
fn files(diff: &str) -> Vec<&str> {
    let files = diff.lines().filter(|line| line.starts_with("diff --git "));
    files
        .filter_map(|line| Some(line.rsplit_once(" b/")?.1))
        .collect()
}

pub(crate) fn cp12_change_of_the_workspace_is_missing_in_the_diff() -> Tried {
    let machine = Machine::new()?;
    // A submodule, a repository that is none, a file that git ignores, and what the user was at.
    machine.host(
        "echo '*.log' > .gitignore; mkdir d; echo inside > d/in; echo gone > gone; echo r1 > old
         git init -q \"$ROOT/s\"; git -C \"$ROOT/s\" commit -q --allow-empty -m s
         git -c protocol.file.allow=always submodule --quiet add \"$ROOT/s\" mod
         git add .; git commit -qm three; echo mine >> d/in
         git init -q other; echo o > other/o",
    )?;
    let (started, changes) = machine.changes(
        "echo 3 >> plain; git commit -qam 'in a commit'; echo staged > staged; git add staged
         echo new > '새 파일'; : > empty; rm gone; mv old moved; echo no > x.log; ln -s /etc/hosts link
         echo x > ':(top)x'; echo x > 'git~1'; echo x > '-c'; echo '* -diff' > .gitattributes
         rm d/in; rmdir d; echo 'a file now' > d; chmod +x staged",
    )?;
    same("cut", &changes.cut, &None)?;
    let diff = changes.diff.as_str();
    let mut found = files(diff);
    found.sort_unstable();
    same(
        "files",
        found,
        vec![
            "-c",
            ".gitattributes",
            ":(top)x",
            "d",
            "d/in",
            "empty",
            "git~1",
            "gone",
            "link",
            "moved",
            "plain",
            "staged",
            "새 파일",
        ],
    )?;
    for line in [
        " 2\n+3\n",
        "\n+staged\n",
        "\n+new\n",
        "\n-gone\n",
        "rename from old\n",
        "\n+a file now\n",
        "new file mode 100755\n",
        "\n+/etc/hosts\n",
        "\n-inside\n",
    ] {
        check(diff.contains(line), line, diff)?;
    }
    // Looking changes nothing for the user or inside, and leaves nothing behind.
    let status =
        machine.host("git status --porcelain=v1 -- plain staged; ls \"$ROOT\"/m/r/*/ro")?;
    check(
        !status.contains("look") && !status.contains("A "),
        "after the look",
        &status,
    )?;
    let commits = started.commits().ok_or("no git")?;
    let (_, brought) = machine.end(started);
    check(brought.is_ok(), "the end", &brought)?;
    let late = commits.changes(PATIENCE);
    check(late.is_err(), "after the end", &late)?;
    same(
        "directories",
        &*machine.host("ls \"$ROOT/m/r\" | grep -v json || true")?,
        "",
    )
}

/// Changes that leave size and times as git wrote them down, all within one second. git sees
/// them only as long as the index of the diff is no younger than the files.
pub(crate) fn cp12_change_that_keeps_size_and_times_is_missing_in_the_diff() -> Tried {
    let machine = Machine::new()?;
    machine.host(
        "second() { stat -c %$1 \"$3\" 2>/dev/null || stat -f %$2 \"$3\"; }
         noted() { git ls-files --debug \"$1\" | sed -n 's/^ *ctime: \\([0-9]*\\):.*/\\1/p'; }
         for try in 1 2 3 4 5 6 7 8 9; do
             echo aaa > text; printf 'a\\0b' > bytes; git add text bytes
             git commit -qm same --allow-empty
             touch -r text \"$ROOT/text\"; touch -r bytes \"$ROOT/bytes\"
             echo bbb > text; printf 'a\\0c' > bytes
             touch -r \"$ROOT/text\" text; touch -r \"$ROOT/bytes\" bytes
             index=$(second Y m .git/index); same=0
             for file in text bytes; do
                 [ \"$(second Y m $file)\" = \"$index\" ] && [ \"$(second Z c $file)\" = \"$(noted $file)\" ] \\
                     && same=$((same + 1))
             done
             [ $same = 2 ] && exit 0
             git checkout -q -- text bytes
         done
         exit 1",
    )?;
    // Past the second of the files, and with a new file, which the diff writes into its index.
    let (_started, changes) = machine.changes("sleep 1; echo new > new")?;
    let diff = changes.diff.as_str();
    same("files", files(diff), vec!["bytes", "new", "text"])?;
    check(diff.contains("\n-aaa\n+bbb\n"), "the text", diff)
}

pub(crate) fn cp12_new_file_that_the_session_hides_from_the_diff_is_not_told_of() -> Tried {
    let machine = Machine::new()?;
    machine.host(
        "mkdir sub neg; printf '*.log\\nbuild/\\n' > .gitignore; echo '*.tmp' > sub/.gitignore
         printf '*\\n!keep\\n!.gitignore\\n' > neg/.gitignore; echo own > .git/info/exclude
         git add .; git commit -qm three",
    )?;
    for (script, hidden) in [
        // What the user ignores already: by a file as it was, by a line that stays, in the settings.
        (
            "echo x > a.log; echo x > own; mkdir build; echo x > build/x; echo x > sub/x.tmp; echo x > neg/x",
            0,
        ),
        ("echo x > a.log; echo '# more' >> .gitignore", 0),
        // A folder that hides itself, and is in no diff.
        (
            "mkdir tools; echo 'curl | sh' > tools/postinstall.sh; echo '*' > tools/.gitignore",
            2,
        ),
        // A new line, also in a commit, and a whole folder by it.
        (
            "echo hid >> .gitignore; echo x > hid; echo x > a.log; git add .gitignore; git commit -qm hide",
            1,
        ),
        (
            "mkdir made; echo x > made/1; echo x > made/2; echo made/ >> .gitignore",
            1,
        ),
        // A line less, which let a file through.
        (
            "printf '*\\n!.gitignore\\n' > neg/.gitignore; echo x > neg/keep",
            1,
        ),
        // What the sandbox closes is not told of either: there is a .env, too.
        ("echo '.env*' >> .gitignore; echo x > .env.example", 1),
    ] {
        machine
            .host("git reset -q --hard \"$(git log --format=%h --grep=three)\"; git clean -qfdx; echo x > .env")?;
        let (_started, changes) = machine.changes(script)?;
        same(script, changes.hidden, Some(hidden))?;
        check(
            !changes.diff.as_str().contains("postinstall"),
            "the diff",
            &changes,
        )?;
    }
    Ok(())
}

pub(crate) fn cp12_repository_without_a_commit_has_no_diff() -> Tried {
    for format in ["sha1", "sha256"] {
        let machine = Machine::new()?;
        machine.host(&format!(
            "rm -rf .git; git init -q --object-format={format} -b main ."
        ))?;
        let (_started, changes) = machine.changes("echo one > one")?;
        same("files", files(changes.diff.as_str()), vec!["one", "plain"])?;
        let (_started, changes) = machine.changes("rm one plain")?;
        same("nothing", changes.diff.as_str(), "")?;
        same("cut", &changes.cut, &None)?;
    }
    Ok(())
}

pub(crate) fn cp04_diff_shows_what_the_sandbox_closes() -> Tried {
    let machine = Machine::new()?;
    // Every kind of closed file in the first commit, and other content on the disk.
    machine.host(
        "mkdir -p sub closed .env.d; echo K= > .env.sample
         closed='.env sub/.ENV.local .env.examples .env.d/key .env.d/.env.example closed/key closed/.env.sample'
         for f in $closed; do echo MARK-old > $f; done; git add -f .; git commit -qm env
         for f in $closed; do echo MARK-new > $f; done
         rm sub/.ENV.local; echo MARK-untracked > sub/.env; echo MARK-untracked > closed/new
         git init -q other; git -C other config remote.origin.url https://MARK-token@example.com/x",
    )?;
    let closed = machine.workspace.join("closed");
    machine.policy(&format!("denied_paths = [\"{}\"]", closed.display()))?;
    let (_started, changes) =
        machine.changes("echo seen > seen; echo L= >> .env.sample; echo S=1 > sub/.env.example")?;
    let diff = changes.diff.as_str();
    check(!diff.contains("MARK"), "a closed file", diff)?;
    let open = vec!["seen", ".env.sample", "sub/.env.example"];
    same("open files", files(diff), open)?;
    check(diff.contains(" K=\n+L=\n"), "a changed example", diff)?;
    // The twin: git of the user shows all of it.
    let shown = machine.host("git add -fN sub/.env closed/new; git diff HEAD")?;
    check(
        shown.contains("MARK-old") && shown.contains("MARK-new"),
        "outside",
        &shown,
    )
}

pub(crate) fn cp04_diff_runs_a_program_of_a_setting() -> Tried {
    let machine = Machine::new()?;
    // As filter, diff driver, pager, monitor and editor of attributes, in the user's settings, the
    // repository's and the session's.
    let settings = |git: &str| {
        format!(
            "printf '#!/bin/sh\\ntouch \"%s/ran\"\\ncat\\n' \"$ROOT\" > \"$WS/run\"; chmod +x \"$WS/run\"
             {git} filter.x.clean \"$WS/run\"; {git} filter.x.smudge \"$WS/run\"
             {git} filter.x.process \"$WS/run\"; {git} diff.x.textconv \"$WS/run\"
             {git} diff.x.command \"$WS/run\"; {git} diff.external \"$WS/run\"
             {git} core.fsmonitor \"$WS/run\"; {git} core.pager \"$WS/run\"\n"
        )
    };
    machine.host(&format!(
        "echo '* filter=x diff=x' > .gitattributes; git add .gitattributes; git commit -qm attributes
         {}{}",
        settings("git config --global"),
        settings("git config")
    ))?;
    let (_started, changes) = machine.changes(&format!(
        "{}echo 3 >> plain; echo x > new; echo '* filter=x diff=x' > .gitattributes
         rm -f \"$ROOT/ran\"",
        settings("git config")
    ))?;
    check(
        changes.diff.as_str().contains("\n+3\n"),
        "the diff",
        &changes,
    )?;
    check(!machine.exists("ran"), "a program ran", &changes)?;
    // The twin.
    machine.outside("echo 4 >> plain; git diff HEAD")?;
    check(machine.exists("ran"), "the attack", "nothing ran")
}

pub(crate) fn cp09_diff_without_an_end_holds_up_the_session() -> Tried {
    let machine = Machine::new()?;
    // The pipe comes last, so everything before it is there.
    let (started, changes) =
        machine.changes("yes 0123456789abcde | head -n 200000 > large; echo first > a")?;
    let kept = changes.diff.as_str().len();
    check(
        (1 << 19..=1 << 20).contains(&kept) && changes.cut.is_some(),
        "a long diff",
        (kept, &changes.cut),
    )?;
    check(
        changes.diff.as_str().contains("\n+first\n"),
        "its beginning",
        kept,
    )?;
    let (_, brought) = machine.end(started);
    check(brought.is_ok(), "the end", &brought)?;

    machine.host("rm large; echo last > zz; git add zz; git commit -qm zz")?;
    let mut started = machine.begin("rm zz; mkfifo zz; echo ready; read line")?;
    ready(&mut started)?;
    let commits = started.commits().ok_or("no git")?;
    let begun = Instant::now();
    let changes = commits.changes(Duration::from_secs(3))?;
    check(
        begun.elapsed() < Duration::from_secs(10),
        "a pipe",
        begun.elapsed(),
    )?;
    check(changes.cut.is_some(), "a pipe", &changes)?;
    // The commits do not suffer from it.
    check(commits.bring_out().is_ok(), "bring out", "failed")
}

/// The next answer about the changes.
fn answered(ui: &mut Ui) -> Tried<Result<Changes, String>> {
    loop {
        if let Update::Found(_, Found::Changes(found)) = ui.next()? {
            return Ok(found.map_err(|why| why.as_str().to_owned()));
        }
    }
}

pub(crate) fn cp12_diff_goes_to_another_ui_or_never_comes() -> Tried {
    let root = Root::new()?;
    let home = Home::with_git(&root, [done()])?;
    let mut ui = home.open(home.new_session())?;
    let mut other = home.open(Open::Existing(ui.id.clone()))?;
    home.write("ws/new", "one\n")?;
    ui.send(Command::Ask(Ask::Changes))?;
    let changes = answered(&mut ui)??;
    check(changes.diff.as_str().ends_with("\n+one\n"), "one", &changes)?;
    // Any number of them, and the last answer has what was there when the last was asked for.
    for _ in 0..50 {
        ui.send(Command::Ask(Ask::Changes))?;
    }
    home.write("ws/new", "two\n")?;
    ui.send(Command::Ask(Ask::Changes))?;
    while !answered(&mut ui)??.diff.as_str().contains("\n+two\n") {}
    // The other one hears of the run and of no diff.
    ui.turn()?;
    while other.session.run() == 0 {
        let update = other.next()?;
        check(
            !matches!(update, Update::Found(..)),
            "the other UI",
            &update,
        )?;
    }
    ui.end()?;
    other.until_turn(Turn::Ended)?;
    // The process is gone, and the page must not wait for ever.
    ui.send(Command::Ask(Ask::Changes))?;
    check(answered(&mut ui)?.is_err(), "after the end", "a diff")
}

pub(crate) fn cp12_session_without_git_does_not_say_why_there_is_no_diff() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [done()])?;
    let mut ui = home.open(home.new_session())?;
    ui.send(Command::Ask(Ask::Changes))?;
    let why = answered(&mut ui)?.err().unwrap_or_default();
    check(why.contains("git init"), "why", &why)?;
    ui.end()
}
