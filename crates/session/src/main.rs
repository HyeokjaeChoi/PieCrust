//! `piecrust-session <workspace> <prompt>`: one session, one prompt, the answer on stdout.
//! Until a UI can connect (M2a) this is all it does.
//!
//! What is the user's own lies outside every sandbox:
//!
//! - `~/Library/Application Support/PieCrust/workspaces/<path of the workspace>/policy.toml`:
//!   the policy of that workspace. No file is the empty policy.
//! - `~/.piecrust`: the directories of running sessions. Short, because the path of a socket in
//!   it may have 104 bytes at most.
#![forbid(unsafe_code)]

use std::error::Error;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use piecrust_boundary::{Outside, Start};
use piecrust_core::Item;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            drop(writeln!(io::stderr(), "piecrust-session: {problem}"));
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    // First: it protects this process, and it refuses once a second thread exists.
    piecrust_boundary::harden().map_err(|refusal| refusal.to_string())?;

    let mut arguments = std::env::args_os().skip(1);
    let (Some(workspace), Some(prompt), None) =
        (arguments.next(), arguments.next(), arguments.next())
    else {
        return Err("usage: piecrust-session <workspace> <prompt>".into());
    };
    let prompt = prompt.into_string().map_err(|_| "the prompt is not text")?;
    let workspace = std::fs::canonicalize(PathBuf::from(workspace))?;
    let home = std::env::home_dir().ok_or("this user has no home directory")?;
    let state_dir = home
        .join("Library/Application Support/PieCrust/workspaces")
        .join(workspace.strip_prefix("/").unwrap_or(&workspace));

    let own = std::env::current_exe()?;
    let helper = own.with_file_name("piecrust-inside");
    let programs = piecrust_session::programs(helper, vec![own])?;
    let start = Start {
        workspace,
        state_dir,
        run_dir: home.join(".piecrust"),
        programs,
        llm_key: Box::new(piecrust_boundary::llm_key),
        outside: Outside::real(),
    };

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let done = runtime.block_on(async {
        let started = piecrust_boundary::start(start).await;
        let (handle, ended) =
            piecrust_session::open(started.map_err(|refusal| refusal.to_string())?);
        let written = piecrust_session::one_turn(&handle, prompt, &mut io::stdout()).await;
        handle.end().await;
        ended.await?;
        // On stderr and last, when nothing from inside can follow.
        for (_, item) in handle.session().borrow().transcript().iter() {
            if let Item::Announcement(text) = item {
                writeln!(io::stderr(), "piecrust-session: {}", text.as_str())?;
            }
        }
        Ok(written?)
    });
    // A start that hung may still wait for the disk, and nobody waits for it.
    runtime.shutdown_background();
    done
}
