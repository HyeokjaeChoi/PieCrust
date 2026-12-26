//! `doctor` of the real program that a UI starts: it finds what would stop a session, reads no key
//! and leaves nothing behind.

use std::fs::{self, DirBuilder, Permissions};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

use piecrust_client::{Check, Command, Health, Update, connect};

use super::fixture::{PATIENCE, Root, Tried, check, entries, said};
use super::ui::Home;

/// Over a link without a session, as a UI asks.
fn diagnosis(home: &Home) -> Tried<Vec<Check>> {
    let link = connect(home.config.clone(), None);
    let folder = home.place.text("ws");
    let asked = link.commands.try_send(Command::Diagnose(folder));
    asked.map_err(said)?;
    match link.updates.recv_timeout(PATIENCE).map_err(said)? {
        Update::Diagnosis(checks) => Ok(checks),
        other => Err(format!("no diagnosis but {other:?}")),
    }
}

fn of<'a>(checks: &'a [Check], name: &str) -> Tried<&'a Check> {
    let found = checks.iter().find(|found| found.name.as_str() == name);
    found.ok_or_else(|| format!("nothing about {name}: {checks:?}"))
}

pub(crate) fn cp06_doctor_says_more_of_the_key_than_whether_it_is_there() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [])?;
    let checks = diagnosis(&home)?;
    let well = checks.iter().all(|found| found.health != Health::Fail);
    check(well, "something is said to be wrong", &checks)?;
    for name in ["API key", "샌드박스", "git"] {
        let found = of(&checks, name)?;
        check(found.health == Health::Ok, "not found to be well", found)?;
    }
    let whole = format!("{checks:?}");
    check(!whole.contains("MARKER"), "a secret is shown", &checks)?;
    check(
        home.place.model.requests().is_empty(),
        "the model was asked",
        &checks,
    )?;
    // What the probe made is gone again.
    let left = entries(home.places.running())?;
    check(
        left.iter().all(|path| !path.is_dir()),
        "a directory stays",
        &left,
    )?;
    home.write("world.no-key", "")?;
    let checks = diagnosis(&home)?;
    let key = of(&checks, "API key")?;
    let remedy = if cfg!(target_os = "linux") {
        "secret-tool store"
    } else {
        "security add-generic-password"
    };
    let named = key
        .fix
        .as_ref()
        .is_some_and(|fix| fix.as_str().contains(remedy));
    check(
        key.health == Health::Fail && named,
        "no key, no remedy",
        key,
    )
}

pub(crate) fn cp12_doctor_finds_nothing_where_a_session_cannot_start() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [])?;
    let policy = home.places.policy(&home.place.path("ws"));
    let mut private = DirBuilder::new();
    private.recursive(true).mode(0o700);
    private.create(&policy).map_err(said)?;
    fs::write(policy.join("policy.toml"), "nonsense = 1").map_err(said)?;
    fs::set_permissions(home.places.kept(), Permissions::from_mode(0o755)).map_err(said)?;
    let checks = diagnosis(&home)?;
    let broken = of(&checks, "정책 파일")?;
    check(
        broken.health == Health::Fail,
        "a broken policy file",
        broken,
    )?;
    // The MCP servers are read at the start too.
    fs::remove_file(policy.join("policy.toml")).map_err(said)?;
    fs::write(policy.join("mcp.toml"), "nonsense = 1").map_err(said)?;
    let again = diagnosis(&home)?;
    let servers = of(&again, "정책 파일")?;
    check(
        servers.health == Health::Fail && servers.said.as_str().contains("mcp.toml"),
        "a broken list of servers",
        servers,
    )?;
    let folder = of(&checks, "PieCrust 폴더")?;
    let closes = |fix: &str| fix.starts_with("chmod 700");
    let named = folder.fix.as_ref().is_some_and(|fix| closes(fix.as_str()));
    check(
        folder.health == Health::Fail && named,
        "a folder that others get into",
        folder,
    )
}
