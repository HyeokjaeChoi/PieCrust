//! Skills and commands in a whole session: the real pi loads the copies, and the model is a fake
//! one.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::Command;

use piecrust_core::status::CommandOrigin;
use piecrust_core::{Item, Session, Text};
use piecrust_protocol::instructions::{Instructions, Origin, Skill, Trust};
use piecrust_protocol::{Ask, Found};

use super::fixture::{Open, Place, Root, Tried, bash, check, done, on_runtime, output, said, same};

fn put(path: &Path, content: &str) -> Tried {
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
fn request(place: &Place, at: usize) -> Tried<(String, String)> {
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

fn commands(session: &Session) -> Vec<(&str, CommandOrigin)> {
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
            vec![Text::new("scripts/run.sh")],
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
            vec![Text::new("notes/why.md")],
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
    let script = format!(
        "cd \"$HOME/../ro/skills/own/mine\" || exit; echo changed >> SKILL.md; rm -f SKILL.md; \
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
            let start = format!("스킬 {name}: ");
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
