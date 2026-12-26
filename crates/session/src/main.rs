//! `piecrust-session`: the process of one session. A UI starts it with `piecrust-client`, leaves
//! and comes back; nobody types this. `--list` prints the sessions as JSON,
//! `--kept` names, deletes or searches them, and `--doctor` says what would stop a session.
//!
//! Where its files lie is in `piecrust_protocol::Places`. The policy of a workspace is
//! `workspaces/<path of the workspace>/policy.toml` in `~/Library/Application Support/PieCrust` on
//! macOS and in `~/.local/share/piecrust` on Linux, with
//! `%2F` for every `/` in the path. No file is the empty policy.
#![forbid(unsafe_code)]

use std::io::{self, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    run().unwrap_or_else(|problem| {
        // The UI that started this process shows it.
        drop(writeln!(io::stderr(), "{problem}"));
        ExitCode::FAILURE
    })
}

#[cfg(unix)]
fn run() -> Result<ExitCode, String> {
    use std::sync::Arc;

    use piecrust_boundary::Outside;
    use piecrust_protocol::Places;
    use piecrust_session::{RECORDING, SILENCE, UNATTENDED, World};

    // First: it protects this process, and it refuses once a second thread exists.
    piecrust_boundary::harden().map_err(|refusal| refusal.to_string())?;

    let arguments: Result<Vec<String>, _> = std::env::args_os()
        .skip(1)
        .map(|argument| argument.into_string())
        .collect();
    let arguments =
        arguments.map_err(|argument| format!("{}: UTF-8이 아닙니다", argument.display()))?;
    let home = std::env::home_dir().ok_or("이 사용자에게 홈 폴더가 없습니다")?;
    let places = Places::new(&home);
    let kept = places.kept().to_owned();
    if arguments == ["--doctor"] {
        let own = std::env::current_exe().map_err(|error| error.to_string())?;
        let helper = own.with_file_name("piecrust-inside");
        let programs = piecrust_session::programs(helper, vec![own]);
        let has_llm_key = Box::new(move |maker| piecrust_boundary::has_llm_key(&kept, maker));
        return piecrust_session::doctor(&places, programs, has_llm_key);
    }
    let [looked, same, again] = [(); 3].map(|()| kept.clone());
    let world = || {
        let own = std::env::current_exe().map_err(|error| error.to_string())?;
        let helper = own.with_file_name("piecrust-inside");
        Ok(World {
            programs: piecrust_session::programs(helper, vec![own])?,
            environment: piecrust_session::environment()?,
            sign_ins: piecrust_boundary::sign_ins(&same),
            llm_key: Arc::new(move |maker| piecrust_boundary::llm_key(&kept, maker)),
            has_llm_key: Box::new(move |maker| piecrust_boundary::has_llm_key(&looked, maker)),
            git_token: Arc::new(move || piecrust_boundary::git_token(&same)),
            mcp_token: Arc::new(move |address| piecrust_boundary::mcp_token(&again, address)),
            outside: Outside::real(),
            unattended: UNATTENDED,
            silence: SILENCE,
            recording: RECORDING,
        })
    };
    piecrust_session::run(&places, &arguments, world)
}

/// Refuses: this system has no sandbox yet.
#[cfg(not(unix))]
fn run() -> Result<ExitCode, String> {
    let refused = piecrust_boundary::harden().map(|()| ExitCode::FAILURE);
    refused.map_err(|refusal| refusal.to_string())
}
