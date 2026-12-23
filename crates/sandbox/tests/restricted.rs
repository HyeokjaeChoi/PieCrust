//! CP-05 on a Linux where `bwrap` is missing, blocked, or allowed: the session starts only in
//! the last case, and otherwise the user learns what to do. The test asks the system which case
//! it is, so CI runs it on one machine in each state (`sandbox-linux-restricted` in ci.yml).
#![cfg(target_os = "linux")]

use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::net::TcpListener;
use std::num::NonZeroU16;
use std::path::{Path, PathBuf};
use std::process::Command;

use piecrust_policy::Policy;
use piecrust_policy::path::PathFlavor;
use piecrust_sandbox::{Inputs, Refusal};

fn said(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

#[expect(clippy::disallowed_methods, reason = "the test starts real processes")]
fn succeeds(program: &str, arguments: &[&str], directory: &Path) -> bool {
    Command::new(program)
        .args(arguments)
        .current_dir(directory)
        .status()
        .is_ok_and(|status| status.success())
}

#[test]
fn cp05_session_starts_where_bwrap_is_missing_or_blocked() -> Result<(), String> {
    let root = fs::canonicalize(env!("CARGO_TARGET_TMPDIR"))
        .map_err(said)?
        .join(format!("pc-{:x}", RandomState::new().hash_one(0_u8)));
    let at = |below: &str| root.join(below);
    for directory in [
        "ws", "ses/ro", "ses/home", "ses/tmp", "state", "run", "pi", "node",
    ] {
        fs::create_dir_all(at(directory)).map_err(said)?;
    }
    assert!(succeeds("/usr/bin/git", &["init", "-q", "."], &at("ws")));
    let proxy = TcpListener::bind("127.0.0.1:0").map_err(said)?;
    let port = proxy.local_addr().map_err(said)?.port();
    let inputs = Inputs {
        workspace: at("ws"),
        git_dir: at("ws/.git"),
        submodules: Vec::new(),
        session_dir: at("ses"),
        state_dir: at("state"),
        run_dir: at("run"),
        pi: at("pi"),
        node: at("node"),
        developer_dir: PathBuf::from("/usr"),
        helper: PathBuf::from(env!("CARGO_BIN_EXE_piecrust-inside")),
        executables: Vec::new(),
        socket: at("u.sock"),
        proxy_port: NonZeroU16::new(port).ok_or("port 0")?,
    };
    let policy = Policy::parse("", PathFlavor::Linux, piecrust_sandbox::on_disk).map_err(said)?;
    let refusal = piecrust_sandbox::clear(&inputs, &policy).err();
    fs::remove_dir_all(&root).map_err(said)?;

    let smallest = [
        "--unshare-user",
        "--unshare-net",
        "--ro-bind",
        "/",
        "/",
        "/usr/bin/true",
    ];
    if !Path::new("/usr/bin/bwrap").exists() {
        assert_eq!(refusal, Some(Refusal::NoBwrap));
    } else if succeeds("/usr/bin/bwrap", &smallest, Path::new("/")) {
        assert_eq!(refusal, None);
        return Ok(());
    } else {
        assert!(
            matches!(&refusal, Some(Refusal::BwrapBlocked(why)) if why.contains("bwrap")),
            "{refusal:?}"
        );
    }
    let told = refusal
        .map(|refusal| refusal.to_string())
        .unwrap_or_default();
    for part in ["bubblewrap", "apparmor-profiles", "bwrap-userns-restrict"] {
        assert!(told.contains(part), "{told}");
    }
    Ok(())
}
