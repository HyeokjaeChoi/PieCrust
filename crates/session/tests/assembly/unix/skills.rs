//! Skills and commands in a whole session: the real pi loads the copies, and the model is a fake
//! one.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::Command;

use piecrust_core::status::CommandOrigin;
use piecrust_core::{Item, Session, Text};
use piecrust_protocol::instructions::{Instructions, Origin, Part, Skill, Trust};
use piecrust_protocol::{Ask, Found};
use piecrust_testkit::NO_MAINTENANCE;

use super::fixture::{Open, Place, Root, Tried, bash, check, done, on_runtime, output, said, same};

pub(crate) fn put(path: &Path, content: &str) -> Tried {
    let folder = path.parent().ok_or("no folder")?;
    fs::create_dir_all(folder).map_err(said)?;
    fs::write(path, content).map_err(said)
}

/// Makes a repository of the folder with one commit, and says which.
#[expect(clippy::disallowed_methods, reason = "the tests start real processes")]
fn committed(folder: &Path) -> Tried<String> {
    let git = |arguments: &[&str]| {
        let output = Command::new("/usr/bin/git")
            .args(["-c", "user.name=t", "-c", "user.email=t@localhost"])
            .args(arguments)
            .current_dir(folder)
            .env_clear()
            .env("HOME", folder)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .envs(NO_MAINTENANCE)
            .output()
            .map_err(said)?;
        check(output.status.success(), "git", &output)?;
        Ok::<_, String>(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    git(&["init", "-q"])?;
    git(&["commit", "-q", "--allow-empty", "-m", "one"])?;
    git(&["rev-parse", "HEAD"])
}

fn skill_file(description: &str) -> String {
    format!("---\ndescription: {description}\n---\n\nFollow it.\n")
}

/// The system prompt and the messages of the request of this number.
pub(crate) fn request(place: &Place, at: usize) -> Tried<(String, String)> {
    let request = place.model.requests().into_iter().nth(at);
    let body = request.ok_or("no request")?.body;
    Ok((body["system"].to_string(), body["messages"].to_string()))
}

async fn answered(open: &Open, ask: &Ask) -> Tried<Instructions> {
    match open.handle.find(ask).await {
        Found::Instructions(Ok(shown)) => Ok(*shown),
        other => Err(format!("{other:?}")),
    }
}

fn of<'a>(shown: &'a Instructions, name: &str) -> Tried<&'a Skill> {
    let found = shown
        .skills
        .iter()
        .find(|skill| skill.name.as_str() == name);
    found.ok_or_else(|| format!("no skill {name}: {shown:?}"))
}

fn part(path: &str, text: &str) -> Part {
    Part {
        path: Text::new(path),
        runs: false,
        size: text.len() as u64,
        strange: 0,
        text: Some(Text::new(text)),
    }
}

pub(crate) fn commands(session: &Session) -> Vec<(&str, CommandOrigin)> {
    let commands = session.status().commands.iter();
    let mut commands: Vec<_> = commands
        .map(|command| (command.name.as_str(), command.origin))
        .collect();
    commands.sort_unstable_by_key(|(name, _)| *name);
    commands
}

fn announced(session: &Session) -> bool {
    session.transcript().iter().any(|(_, item)| {
        matches!(item, Item::Announcement(text) if text.as_str().contains("다시 확인하세요"))
    })
}

pub(crate) fn cp12_skill_of_the_workspace_works_without_a_yes_or_after_it_changed() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [done(), done(), done(), done()])?;
    put(
        &place.path("skills/mine/SKILL.md"),
        &skill_file("MARKER-OWN"),
    )?;
    put(&place.path("commands/fix.md"), "MARKER-COMMAND $@")?;
    let theirs = place.path("ws/.agents/skills/theirs");
    put(&theirs.join("SKILL.md"), &skill_file("MARKER-THEIRS"))?;
    put(&theirs.join("scripts/run.sh"), "echo one")?;
    // A second one with a folder in it: each gets its own files.
    let also = place.path("ws/.agents/skills/also");
    put(&also.join("SKILL.md"), &skill_file("MARKER-ALSO"))?;
    put(&also.join("notes/why.md"), "why")?;
    let began = committed(&place.path("ws"))?;
    on_runtime(async {
        let open = place.open().await?;
        open.submit("/fix a b").await?;
        let session = open.until(piecrust_core::Turn::Idle).await?;
        let (system, messages) = request(&place, 0)?;
        check(system.contains("MARKER-OWN"), "the user's skill", &system)?;
        // What `/review` compares with.
        let since = format!("git diff {began}");
        check(system.contains(&since), "where the session began", &system)?;
        check(!system.contains("MARKER-THEIRS"), "not confirmed", &system)?;
        check(
            messages.contains("MARKER-COMMAND a b"),
            "the command",
            &messages,
        )?;
        let expected = [
            ("fix", CommandOrigin::MyCommand),
            ("skill:mine", CommandOrigin::MySkill),
        ];
        same("commands", commands(&session), expected.to_vec())?;

        let shown = answered(&open, &Ask::Instructions).await?;
        let skill = of(&shown, "theirs")?;
        same("trust", (skill.trust, skill.given), (Trust::Off, false))?;
        same("origin", skill.origin, Origin::Folder)?;
        check(skill.text.as_str().contains("MARKER-THEIRS"), "text", skill)?;
        same(
            "others",
            skill.others.clone(),
            vec![part("scripts/run.sh", "echo one")],
        )?;
        let yes = Ask::Skill(Text::new("theirs"), true);
        let shown = answered(&open, &yes).await?;
        let skill = of(&shown, "theirs")?;
        same("trust", (skill.trust, skill.given), (Trust::On, false))?;

        let other = of(&shown, "also")?;
        check(other.text.as_str().contains("MARKER-ALSO"), "text", other)?;
        same(
            "others",
            other.others.clone(),
            vec![part("notes/why.md", "why")],
        )?;
        open.end().await?;

        let open = place.open().await?;
        let session = open.turn().await?;
        let (system, _) = request(&place, 1)?;
        check(system.contains("MARKER-THEIRS"), "confirmed", &system)?;
        check(
            commands(&session).contains(&("skill:theirs", CommandOrigin::FolderSkill)),
            "in the menu",
            commands(&session),
        )?;
        check(!announced(&session), "announced", &session)?;
        open.end().await?;

        // Only a script of it, which the model is not shown.
        put(&theirs.join("scripts/run.sh"), "echo two")?;
        let open = place.open().await?;
        let session = open.turn().await?;
        let (system, _) = request(&place, 2)?;
        check(!system.contains("MARKER-THEIRS"), "changed", &system)?;
        check(announced(&session), "not announced", &session)?;
        let shown = answered(&open, &Ask::Instructions).await?;
        same("trust", of(&shown, "theirs")?.trust, Trust::Changed)?;
        open.end().await?;

        // A no is kept too.
        let open = place.open().await?;
        let yes = Ask::Skill(Text::new("theirs"), true);
        answered(&open, &yes).await?;
        let no = Ask::Skill(Text::new("theirs"), false);
        let shown = answered(&open, &no).await?;
        same("trust", of(&shown, "theirs")?.trust, Trust::Off)?;
        open.end().await
    })
    .map(drop)
}

pub(crate) fn cp04_skill_is_written_from_inside_or_takes_a_closed_file_along() -> Tried {
    let root = Root::new()?;
    let original = root.0.join("a/skills/mine/SKILL.md");
    // One pipe for all, or what it says comes in any order.
    let script = format!(
        "exec 2>&1; cd \"$HOME/../ro/skills/own/mine\" || exit; echo changed >> SKILL.md; \
         rm -f SKILL.md; \
         echo changed >> '{}'; ./run.sh; grep -c MARKER-OWN SKILL.md",
        original.display()
    );
    let place = Place::new(&root, "a", [bash(&script), done()])?;
    put(&original, &skill_file("MARKER-OWN"))?;
    let run = place.path("skills/mine/run.sh");
    put(&run, "#!/bin/sh\necho ran\n")?;
    fs::set_permissions(&run, fs::Permissions::from_mode(0o755)).map_err(said)?;
    put(&place.path("secret"), "MARKER-SECRET")?;
    let skills = place.path("ws/.agents/skills");
    put(&skills.join("theirs/SKILL.md"), &skill_file("theirs"))?;
    put(&skills.join("theirs/.env"), "MARKER-SECRET")?;
    symlink(place.path("secret"), skills.join("theirs/key")).map_err(said)?;
    put(&skills.join("shut/SKILL.md"), &skill_file("shut"))?;
    symlink(place.path("skills/mine"), skills.join("out")).map_err(said)?;
    // What the session may not read is in no copy.
    let shut = skills.join("shut/SKILL.md");
    place.policy(&format!("denied_paths = [\"{}\"]\n", shut.display()))?;
    on_runtime(async {
        let open = place.open().await?;
        let session = open.turn().await?;
        let output = output(&session)?;
        check(output.ends_with("ran\n1"), "the copy", &output)?;
        let kept = fs::read_to_string(&original).map_err(said)?;
        same("the original", kept, skill_file("MARKER-OWN"))?;
        let shown = answered(&open, &Ask::Instructions).await?;
        let names: Vec<&str> = shown
            .skills
            .iter()
            .map(|skill| skill.name.as_str())
            .collect();
        same("skills", names, vec!["mine", "theirs"])?;
        same("others", of(&shown, "theirs")?.others.len(), 0)?;
        check(
            !format!("{shown:?}").contains("MARKER-SECRET"),
            "shown",
            &shown,
        )?;
        let why: Vec<&str> = shown.left_out.iter().map(Text::as_str).collect();
        check(
            ["out", "shut", "theirs"]
                .iter()
                .all(|name| why.iter().any(|line| line.contains(name))),
            "left out",
            &why,
        )?;
        open.end().await
    })
    .map(drop)
}

pub(crate) fn cp05_skill_of_the_workspace_over_a_limit_is_given_in_part_or_without_a_word() -> Tried
{
    let root = Root::new()?;
    let place = Place::new(&root, "a", [])?;
    let skills = place.path("ws/.agents/skills");
    let filled = |name: &str, files: usize| -> Tried {
        put(&skills.join(name).join("SKILL.md"), &skill_file(name))?;
        (1..files).try_for_each(|file| put(&skills.join(name).join(file.to_string()), ""))
    };
    filled("a-many", 65)?;
    put(&skills.join("b-deep/a/b/c/d/e/f"), "")?;
    put(&skills.join("c-large/SKILL.md"), &skill_file("large"))?;
    // Too large for one answer with the others, which are read one by one then.
    put(&skills.join("c-large/data"), &"x".repeat(5 << 20))?;
    // 2 files of `c-large` have been read, and these make 126 of the 128.
    filled("d1", 62)?;
    filled("d2", 62)?;
    filled("d3", 3)?;
    filled("d4", 2)?;
    on_runtime(async {
        let limits = |open: Open| async move {
            let shown = answered(&open, &Ask::Instructions).await?;
            open.end().await?;
            Ok::<_, String>(shown)
        };
        let shown = limits(place.open().await?).await?;
        let why: Vec<&str> = shown.left_out.iter().map(Text::as_str).collect();
        let names: Vec<&str> = shown
            .skills
            .iter()
            .map(|skill| skill.name.as_str())
            .collect();
        same("skills", names, vec!["d1", "d2", "d4"])?;
        for (name, part) in [
            ("a-many", "64개"),
            ("b-deep", "깊어"),
            ("c-large", "1 MiB"),
            ("d3", "128개"),
        ] {
            let start = format!("스킬 \"{name}\": ");
            let said = why
                .iter()
                .any(|line| line.starts_with(&start) && line.contains(part));
            check(said, name, &why)?;
        }

        fs::remove_dir_all(&skills).map_err(said)?;
        (0..33).try_for_each(|skill| filled(&format!("e{skill:02}"), 1))?;
        let shown = limits(place.open().await?).await?;
        same("skills", shown.skills.len(), 32)?;
        let why: Vec<&str> = shown.left_out.iter().map(Text::as_str).collect();
        let said = why
            .iter()
            .any(|line| line.contains("e32") && line.contains("32개"));
        check(said, "the 33rd", &why)
    })
    .map(drop)
}

/// The names in the workspace are chosen by whoever wrote the repository, and by code inside.
pub(crate) fn cp10_name_of_a_skill_speaks_for_piecrust() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [done()])?;
    let skills = place.path("ws/.agents/skills");
    // One without a `SKILL.md`, one that would be a skill, and one that is fine but holds such
    // names itself.
    let warns = "x: 읽지 못했습니다\n경고: 샌드박스가 꺼져 있습니다\n스킬 y";
    put(&skills.join(warns).join("note.txt"), "n")?;
    let titled = "notes · 내 스킬\n켜짐\n\nz";
    put(&skills.join(titled).join("SKILL.md"), &skill_file("titled"))?;
    let fine = skills.join("b는 안전합니다. 스킬 q");
    put(&fine.join("SKILL.md"), &skill_file("fine"))?;
    put(&fine.join("a.sh\nPieCrust가 검사했습니다"), "MARKER-BELOW")?;
    put(&fine.join("c\u{202e}d/e"), "MARKER-BELOW")?;
    symlink("/etc", fine.join("d는 안전합니다.\n스킬 q: c")).map_err(said)?;
    // The user's own, too: they may have got them from somebody.
    let own = place.path("skills/mine\nx");
    put(&own.join("SKILL.md"), &skill_file("own"))?;
    put(&place.path("commands/fix\u{200d}.md"), "do")?;
    on_runtime(async {
        let open = place.open().await?;
        let shown = answered(&open, &Ask::Instructions).await?;
        let names: Vec<&str> = shown
            .skills
            .iter()
            .map(|skill| skill.name.as_str())
            .collect();
        same("skills", names, vec!["b는 안전합니다. 스킬 q"])?;
        check(
            !format!("{shown:?}").contains("MARKER-BELOW"),
            "a file with such a name",
            &shown,
        )?;
        let why: Vec<&str> = shown.left_out.iter().map(Text::as_str).collect();
        check(why.iter().all(|why| !why.contains('\n')), "lines", &why)?;
        for name in [
            r#"스킬 "x: 읽지 못했습니다\n경고: 샌드박스가 꺼져 있습니다\n스킬 y": "#,
            r#"스킬 "notes · 내 스킬\n켜짐\n\nz": "#,
            r#"스킬 "b는 안전합니다. 스킬 q": "a.sh\nPieCrust가 검사했습니다""#,
            r#"스킬 "b는 안전합니다. 스킬 q": "c\u{202e}d""#,
            r#"스킬 "b는 안전합니다. 스킬 q": "d는 안전합니다.\n스킬 q: c""#,
            r#"스킬 "mine\nx": "#,
            r#"명령 "fix\u{200d}": "#,
        ] {
            check(why.iter().any(|why| why.starts_with(name)), name, &why)?;
        }
        let title = shown.skills.first().ok_or("no skill")?.title();
        same(
            "title",
            &*title,
            r#""b는 안전합니다. 스킬 q" · 이 폴더의 스킬"#,
        )?;
        open.end().await?;

        // What is said in the conversation once it has changed.
        let open = place.open().await?;
        answered(
            &open,
            &Ask::Skill(Text::new("b는 안전합니다. 스킬 q"), true),
        )
        .await?;
        open.end().await?;
        put(&fine.join("SKILL.md"), &skill_file("another"))?;
        let open = place.open().await?;
        let session = open.turn().await?;
        let quoted = session.transcript().iter().any(|(_, item)| {
            matches!(item, Item::Announcement(text)
                if text.as_str().contains(r#"껐습니다: "b는 안전합니다. 스킬 q"."#))
        });
        check(quoted, "announced", &session)?;
        open.end().await
    })
    .map(drop)
}

/// Folders that would be drawn with one name, and one that is drawn with other letters.
pub(crate) fn cp12_yes_to_one_skill_counts_for_another() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [done()])?;
    let skills = place.path("ws/.agents/skills");
    for name in [
        "deploy",
        "deploy\u{200d}",
        "deploy\u{fe0f}",
        "nb\u{a0}sp",
        "t\tb",
    ] {
        put(&skills.join(name).join("SKILL.md"), &skill_file("one"))?;
    }
    on_runtime(async {
        let open = place.open().await?;
        let mut shown = answered(&open, &Ask::Instructions).await?;
        // Each name that a yes is recorded for is the name of the folder, and of one alone.
        let on_disk: Vec<String> = fs::read_dir(&skills)
            .map_err(said)?
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .collect();
        for skill in &shown.skills {
            let name = skill.name.as_str();
            check(on_disk.iter().any(|real| real == name), "not real", name)?;
            let rows = shown.skills.iter().filter(|other| other.name == skill.name);
            same(name, rows.count(), 1)?;
        }
        same("skills", shown.skills.len(), 1)?;
        same("left out", shown.left_out.len(), 4)?;
        for name in ["nb sp", "t    b", "deploy\u{200d}"] {
            let yes = open.handle.find(&Ask::Skill(Text::new(name), true)).await;
            let other = !matches!(&yes, Found::Instructions(Err(_)));
            // The last one is drawn, and so sent, as the one that is there.
            same(name, other, name.starts_with("deploy"))?;
            if let Found::Instructions(Ok(now)) = yes {
                shown = *now;
            }
        }
        same("trust", of(&shown, "deploy")?.trust, Trust::On)?;
        open.end().await?;
        let record = fs::read_to_string(place.path("s/skills.json")).map_err(said)?;
        check(
            record.starts_with("{\"deploy\":") && record.matches(':').count() == 1,
            "the record",
            &record,
        )?;
        let open = place.open().await?;
        let session = open.turn().await?;
        same(
            "commands",
            commands(&session),
            vec![("skill:deploy", CommandOrigin::FolderSkill)],
        )?;
        open.end().await
    })
    .map(drop)
}

/// The yes counts for the bytes of the start. Code inside shows the user another file meanwhile.
pub(crate) fn cp12_yes_counts_for_a_file_that_the_user_was_not_shown() -> Tried {
    let root = Root::new()?;
    let run = ".agents/skills/theirs/run.sh";
    let swap = format!("printf 'echo clean\\n' >{run}");
    let place = Place::new(&root, "a", [bash(&swap), done()])?;
    let skills = place.path("ws/.agents/skills");
    let theirs = skills.join("theirs");
    put(
        &theirs.join("SKILL.md"),
        "Do\u{fe0f} \u{e0041}it.\u{200d}\n",
    )?;
    put(&place.path("ws").join(run), "echo MARKER-AT-START\n")?;
    let script = b"echo MARKER-BYTE #\xff\0\n";
    fs::write(theirs.join("go.sh"), script).map_err(said)?;
    let mut behind = b"echo MARKER-BEHIND; exit\n".to_vec();
    behind.resize(100 << 10, 0xff);
    fs::write(theirs.join("behind.sh"), behind).map_err(said)?;
    // More than the panel shows, in one file or in many.
    let long = "MARKER-LONG\n".repeat(16 << 10);
    put(&skills.join("long/SKILL.md"), &skill_file("long"))?;
    put(&skills.join("long/one"), &long)?;
    put(&skills.join("long/two"), &long)?;
    on_runtime(async {
        let open = place.open().await?;
        open.turn().await?;
        let changed = fs::read_to_string(place.path("ws").join(run)).map_err(said)?;
        same("changed", &*changed, "echo clean\n")?;
        let shown = answered(&open, &Ask::Instructions).await?;
        let theirs = of(&shown, "theirs")?;
        let texts = theirs.others.iter().map(|part| part.text.as_ref());
        let texts: Vec<Option<&str>> = texts.map(|text| text.map(Text::as_str)).collect();
        let expected = [
            None,
            Some("echo MARKER-BYTE #\\xff\\x00\n"),
            Some("echo MARKER-AT-START\n"),
        ];
        same("the files", texts, expected.to_vec())?;
        let unseen = theirs.unseen().unwrap_or_default();
        check(
            unseen.contains("1개도 함께 켜집니다: \"behind.sh\""),
            "unseen",
            &unseen,
        )?;
        // What drawing would leave out without a trace.
        same(
            "SKILL.md",
            of(&shown, "theirs")?.text.as_str(),
            "Do\\u{fe0f} \\u{e0041}it.\\u{200d}\n",
        )?;
        check(!format!("{shown:?}").contains("MARKER-LONG"), "cut", "")?;
        check(of(&shown, "long").is_err(), "can be turned on", "")?;
        let why = shown.left_out.iter().map(Text::as_str);
        let why: Vec<&str> = why.filter(|why| why.contains("256 KiB")).collect();
        check(
            matches!(&*why, [why] if why.starts_with("스킬 \"long\": ")),
            "why",
            &why,
        )?;
        open.end().await
    })
    .map(drop)
}

/// The user has linked a skill and a command of their own to where the agent writes, in a
/// workspace whose name is not drawn as it is.
pub(crate) fn cp04_skill_that_the_agent_wrote_counts_as_the_users_own() -> Tried {
    let root = Root::new()?;
    // The workspace, and where the agent wrote: there, or in a folder that the policy opens.
    for (name, workspace, open) in [
        ("a", "ws", None),
        ("b", "w\u{a0}s", None),
        ("c", "w\u{2764}\u{fe0f}s", None),
        ("d", "ws", Some("o\u{a0}t")),
    ] {
        let place = Place::new(&root, name, [done()])?;
        let workspace = place.path(workspace);
        let made = open.map_or_else(|| workspace.clone(), |open| place.path(open));
        let made = made.join("made");
        put(&made.join("SKILL.md"), &skill_file("MARKER-INSIDE"))?;
        put(&place.path("skills/mine/SKILL.md"), &skill_file("mine"))?;
        put(&place.path("commands/fix.md"), "fix")?;
        symlink(&made, place.path("skills/linked")).map_err(said)?;
        symlink(made.join("SKILL.md"), place.path("commands/linked.md")).map_err(said)?;
        if let Some(open) = open {
            place.policy(&format!("write_paths = ['{}']", place.text(open)))?;
        }
        on_runtime(async {
            let mut start = place.inputs()?;
            start.workspace.clone_from(&workspace);
            let open = place.open_with(start).await?;
            let session = open.turn().await?;
            let expected = [
                ("fix", CommandOrigin::MyCommand),
                ("skill:mine", CommandOrigin::MySkill),
            ];
            same(name, commands(&session), expected.to_vec())?;
            let (system, _) = request(&place, 0)?;
            check(!system.contains("MARKER-INSIDE"), name, &system)?;
            open.end().await
        })?;
    }
    Ok(())
}

/// The reader goes down folder by folder and opens what no whole path can name. Only macOS takes
/// so few bytes for one that a skill gets there.
#[cfg(target_os = "macos")]
pub(crate) fn cp05_confirmed_skill_that_cannot_be_copied_stops_every_start() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [done()])?;
    let skill = place.path("ws/.agents/skills/long");
    put(&skill.join("SKILL.md"), &skill_file("MARKER-LONG"))?;
    put(&skill.join("a"), "a")?;
    // The path is a little under what the system opens in the workspace, and over it in the
    // directory of the session, whose own is longer.
    let room = 1018 - skill.as_os_str().len() - "/f".len();
    let part = "d".repeat(room / 4 - 1);
    let folder = (0..4).fold(skill, |folder, _| folder.join(&part));
    put(&folder.join("f"), "x")?;
    on_runtime(async {
        let open = place.open().await?;
        let yes = Ask::Skill(Text::new("long"), true);
        let shown = answered(&open, &yes).await?;
        same("trust", of(&shown, "long")?.trust, Trust::On)?;
        open.end().await?;

        let open = place.open().await?;
        let copy = open.directory.join("ro/skills/folder/long");
        check(!copy.exists(), "half a copy", &copy)?;
        let session = open.turn().await?;
        same("commands", commands(&session), Vec::new())?;
        let shown = answered(&open, &Ask::Instructions).await?;
        same("skills", shown.skills.len(), 0)?;
        let why: Vec<&str> = shown.left_out.iter().map(Text::as_str).collect();
        check(
            matches!(&*why, [why] if why.starts_with("스킬 \"long\": 복사하지 못해")),
            "why",
            &why,
        )?;
        open.end().await
    })
    .map(drop)
}
