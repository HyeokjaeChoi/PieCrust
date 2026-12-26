//! What the program `piecrust-session` does, with a made-up world outside: the test of the
//! assembly is this program itself, and the example `made-up-world` is it for the tests of the UIs.

use std::fs;
use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use piecrust_boundary::Refusal;
use piecrust_core::makers::{ANTHROPIC, MAKERS, Maker};
use piecrust_protocol::Places;
use piecrust_proxy::Fake;
use piecrust_session::World;

const LLM_ADDRESS: [u8; 4] = [160, 79, 104, 10];
const GITHUB_ADDRESS: [u8; 4] = [140, 82, 121, 3];

fn said(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

/// Reads the world from the home: the file `world` has the address of the fake model and the
/// certificate that it is signed with. `world.github` has the address of a fake GitHub.
pub(crate) fn be_the_program(arguments: &[String]) -> Result<ExitCode, String> {
    piecrust_boundary::harden().map_err(|refusal| refusal.to_string())?;
    let home = std::env::home_dir().ok_or("no home")?;
    let own = std::env::current_exe().map_err(said)?;
    let read = |name: &str| fs::read_to_string(home.join(name));
    let time = |name: &str, usual| match read(name) {
        Ok(millis) => millis.parse().map(Duration::from_millis).map_err(said),
        Err(_) => Ok(usual),
    };
    let node = read("world.node");
    // A fake of the credential store: the makers that the user has a key for. `None` is a store that
    // does not answer.
    let keys = home.join("world.keys");
    let has_key = move |maker: &Maker| {
        let keys = fs::read_to_string(&keys).unwrap_or_else(|_| ANTHROPIC.id.to_owned());
        (keys != "locked").then(|| keys.split(' ').any(|id| id == maker.id))
    };
    // Keys that are there and that the system does not give, as when the user says no to it.
    let locked = read("world.locked").unwrap_or_default();
    let unattended = time("world.unattended", piecrust_session::UNATTENDED)?;
    let silence = time("world.silence", piecrust_session::SILENCE)?;
    // The usual one is for a user who waits, and too short for a machine that is busy with tests.
    let recording = time("world.recording", Duration::from_mins(1))?;
    let github = read("world.github").ok();
    let asks = home.join("world.asks");
    // A server of the user's own on this machine, where a connection to it may go.
    let local = read("world.local").ok();
    let model = read("world").map_err(said)?;
    if arguments == ["--doctor"] {
        let programs = piecrust_session::programs(own, Vec::new());
        // Never the real credential store.
        let places = Places::new(&home);
        let has_llm_key = Box::new(has_key);
        return piecrust_session::doctor(&places, programs, has_llm_key);
    }
    let world = move || {
        let (address, root) = model.split_once(' ').ok_or("no world")?;
        let byte = |at| u8::from_str_radix(root.get(at..at + 2)?, 16).ok();
        let mut programs = piecrust_session::programs(own, Vec::new())?;
        if let Ok(node) = node {
            programs.node = node.into();
        }
        let mut outside = world(
            address.parse().map_err(said)?,
            (0..root.len()).step_by(2).filter_map(byte).collect(),
        );
        if let Some(github) = &github {
            outside = with_github(outside, github.parse().map_err(said)?);
        }
        if let Some(local) = &local {
            let local = local.parse().map_err(said)?;
            outside.routes.insert(local, local);
        }
        let token = github.map(|_| "github_pat_MARKER".to_owned());
        Ok(World {
            programs,
            environment: piecrust_session::environment()?,
            has_llm_key: Box::new(has_key.clone()),
            llm_key: Arc::new(move |maker| {
                // The system asks the user, if it is a named pipe: until that has been written.
                if *maker != ANTHROPIC {
                    drop(fs::read(&asks));
                }
                match has_key(maker) {
                    Some(true) if !locked.split(' ').any(|id| id == maker.id) => {
                        Ok(format!("sk-MARKER-{}", maker.id).into())
                    }
                    Some(false) => Err(Refusal::NoKey {
                        maker,
                        problem: "항목이 없습니다".to_owned(),
                    }),
                    Some(true) | None => Err(Refusal::Key {
                        maker,
                        problem: "잠겨 있습니다".to_owned(),
                    }),
                }
            }),
            git_token: Arc::new(move || Ok(token.clone().map(Into::into))),
            mcp_token: Arc::new(|_| Ok(None)),
            sign_ins: Arc::new(piecrust_proxy::Shelf::default()),
            outside: outside.into(),
            unattended,
            silence,
            recording,
        })
    };
    piecrust_session::run(&Places::new(&home), arguments, world)
}

/// A world with nothing in it but the model at this address, as the API of every maker.
pub(crate) fn world(model: SocketAddr, root: Vec<u8>) -> Fake {
    Fake {
        names: MAKERS
            .map(|maker| (format!("{}.", maker.host), vec![LLM_ADDRESS.into()]))
            .into(),
        routes: [((LLM_ADDRESS, 443).into(), model)].into(),
        root,
        ..Fake::default()
    }
}

/// The world has this GitHub in it.
pub(crate) fn with_github(mut world: Fake, github: SocketAddr) -> Fake {
    let address = GITHUB_ADDRESS;
    world
        .names
        .insert("github.com.".to_owned(), vec![address.into()]);
    world.routes.insert((address, 443).into(), github);
    world
}
