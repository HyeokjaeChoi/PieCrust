//! CP-05 where PieCrust has no sandbox: no session starts, and the user learns where one would.
#![cfg(not(any(target_os = "macos", target_os = "linux")))]

use std::num::NonZeroU16;
use std::path::PathBuf;

use piecrust_policy::Policy;
use piecrust_policy::path::PathFlavor;
use piecrust_sandbox::{Inputs, Refusal};

#[test]
fn cp05_session_starts_where_no_sandbox_exists() -> Result<(), String> {
    let policy = Policy::parse("", PathFlavor::Windows, piecrust_sandbox::on_disk)
        .map_err(|error| format!("{error:?}"))?;
    let here = PathBuf::from(".");
    let inputs = Inputs {
        workspace: here.clone(),
        git_dir: here.clone(),
        submodules: Vec::new(),
        session_dir: here.clone(),
        state_dir: here.clone(),
        run_dir: here.clone(),
        pi: here.clone(),
        node: here.clone(),
        developer_dir: here.clone(),
        helper: here.clone(),
        executables: Vec::new(),
        socket: here,
        proxy_port: NonZeroU16::MIN,
    };
    let refusal = piecrust_sandbox::clear(&inputs, &policy).err();
    assert_eq!(refusal, Some(Refusal::Unsupported));
    assert!(refusal.is_some_and(|refusal| refusal.to_string().contains("WSL2")));
    assert!(piecrust_sandbox::harden_process().is_err());
    Ok(())
}
