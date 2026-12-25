//! CP-15 for a whole session: what the user reads of the surroundings is what the session holds.

use std::fs;

use piecrust_client::approval::{Answer, Event};
use piecrust_client::{Ask, Command, Environment, Found, Update};

use super::fixture::{Root, Tried, bash, check, done, said, same};
use super::ui::{Home, Ui};

pub(crate) fn environment(ui: &mut Ui) -> Tried<Environment> {
    ui.send(Command::Ask(Ask::Environment))?;
    loop {
        if let Update::Found(_, Found::Environment(found)) = ui.next()? {
            return found.map(|found| *found).map_err(said);
        }
    }
}

pub(crate) fn cp15_environment_differs_from_the_session_or_names_a_secret() -> Tried {
    let root = Root::new()?;
    let script = "curl -s https://one.example; curl -s https://two.example; echo $?";
    let home = Home::with_git(&root, [bash(script), done()])?;
    let workspace = home.place.path("ws");
    let policy = home.places.policy(&workspace);
    home.place.private(&policy.display().to_string())?;
    for name in ["write", "read", "closed"] {
        fs::create_dir(home.place.path(name)).map_err(said)?;
    }
    let (write, read) = (home.place.text("write"), home.place.text("read"));
    let text = format!(
        "write_paths = [{write:?}]
        read_paths = [{read:?}]
        denied_paths = [{:?}]
        domains = ['listed.example', '*.wild.example']
        denied_domains = ['secret.example']
        git_repositories = ['github.com/owner/name']
        loopback_ports = [5432]",
        home.place.text("closed"),
    );
    fs::write(policy.join("policy.toml"), text).map_err(said)?;

    let mut ui = home.open(home.new_session())?;
    let first = environment(&mut ui)?;
    let texts = |texts: &[piecrust_core::Text]| -> Vec<String> {
        texts.iter().map(|text| text.as_str().to_owned()).collect()
    };
    same(
        "the workspace",
        first.workspace.as_str(),
        &*home.place.text("ws"),
    )?;
    same("written", texts(&first.write), vec![write])?;
    same("read", texts(&first.read), vec![read])?;
    let mut domains = texts(&first.domains);
    domains.sort_unstable();
    let listed = ["*.wild.example", "listed.example"].map(str::to_owned);
    same("domains", domains, listed.to_vec())?;
    let repository = "github.com/owner/name".to_owned();
    same("repositories", texts(&first.repositories), vec![repository])?;
    same("ports", &first.ports, &vec![5432])?;
    same("approved", &first.approved, &vec![])?;
    let programs: Vec<&str> = first
        .programs
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    same("programs", programs, vec!["node", "pi", "git"])?;
    for (_, version) in &first.programs {
        let version = version.as_str();
        check(
            version.starts_with(|c: char| c.is_ascii_digit()),
            "version",
            version,
        )?;
    }

    // The user opens one host and not the other.
    ui.submit("go on")?;
    for answer in [Answer::Approve, Answer::Deny] {
        let question = ui.asked()?;
        ui.answer(&question, answer)?;
        while !matches!(ui.approval()?, Event::Ended { .. }) {}
    }
    let second = environment(&mut ui)?;
    same(
        "approved",
        texts(&second.approved),
        vec!["one.example".to_owned()],
    )?;
    same(
        "models",
        texts(&second.models),
        vec!["claude-sonnet-5-5".to_owned()],
    )?;
    let same_as_before = Environment {
        approved: Vec::new(),
        models: Vec::new(),
        instead: Vec::new(),
        ..second.clone()
    };
    same("the rest", &same_as_before, &first)?;

    let shown = format!("{second:?}");
    let own = home.places.kept().display().to_string();
    for secret in [
        &*home.place.key,
        &home.place.git_token,
        &own,
        "policy.toml",
        "secret.example",
        "closed",
    ] {
        check(!shown.contains(secret), secret, &shown)?;
    }
    ui.end()
}
