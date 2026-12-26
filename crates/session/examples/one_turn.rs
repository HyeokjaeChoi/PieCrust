//! One turn of a session against a fake model: the answer as it streams, and the result of a
//! `bash` call that ran inside the sandbox. Exits 0.
//!
//! ```text
//! cargo run -p piecrust-session --example one_turn
//! ```
//!
//! Linux and Windows have no sandbox yet. There it says so and exits with an error.

use std::error::Error;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;
use std::{env, fs, process};

use piecrust_boundary::{SessionId, Start};
use piecrust_core::Turn;
use piecrust_core::makers::ANTHROPIC;
use piecrust_proxy::Fake;
use piecrust_testkit::{Block, FakeAnthropic, Reply};

/// Not a key. The real one would come from the Keychain.
const KEY: &str = "sk-ant-MARKER-OF-THE-REAL-KEY";
const LLM_ADDRESS: [u8; 4] = [160, 79, 104, 10];

/// 192.0.2.1 is an address for documentation, where nobody ever answers.
const COMMAND: &str = r#"echo "running in $PWD as $(id -un)"
echo written > file && echo "in the workspace: $(cat file)"
echo x > ../outside || echo "outside the workspace: refused"
curl -sS --noproxy '*' --max-time 5 http://192.0.2.1 || echo "around the proxy: refused"
true"#;

fn main() -> ExitCode {
    // The sandbox starts this program again as its helper: cargo does not build the binary
    // `piecrust-inside` of another package for an example.
    if matches!(
        env::args().nth(1).as_deref(),
        Some("try" | "watch" | "read" | "put")
    ) {
        return piecrust_sandbox::inside();
    }
    // Before any thread exists.
    if let Err(refusal) = piecrust_boundary::harden() {
        return failed(&refusal);
    }
    let root = env::temp_dir().join(format!("pc-{}", process::id()));
    let done = run(&root);
    drop(fs::remove_dir_all(&root));
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => failed(&*problem),
    }
}

fn failed(problem: &dyn std::fmt::Display) -> ExitCode {
    drop(writeln!(io::stderr(), "one_turn: {problem}"));
    ExitCode::FAILURE
}

fn run(root: &Path) -> Result<(), Box<dyn Error>> {
    let input = format!(r#"{{"command":{}}}"#, json_string(COMMAND));
    let model = FakeAnthropic::start_tls([
        Reply::Message(vec![
            Block::Text("I will look around in here."),
            Block::tool("bash", input),
        ]),
        Reply::Message(vec![Block::Text("That is all a command in here can do.")]),
    ])?;
    let fake = Fake {
        names: [("api.anthropic.com.".to_owned(), vec![LLM_ADDRESS.into()])].into(),
        routes: [((LLM_ADDRESS, 443).into(), model.address())].into(),
        root: model.root().to_vec(),
        ..Fake::default()
    };
    let workspace = root.join("ws");
    fs::create_dir_all(&workspace)?;
    let start = Start {
        session: SessionId::new(1),
        workspace,
        #[cfg(unix)]
        apart: None,
        state_dir: root.join("state"),
        instructions: root.join("state/AGENTS.md"),
        journal: root.join("state/approvals"),
        run_dir: root.join("run"),
        private: Vec::new(),
        record: None,
        #[cfg(unix)]
        places: None,
        choice: Default::default(),
        programs: piecrust_session::programs(env::current_exe()?, Vec::new())?,
        environment: piecrust_session::environment()?,
        llm_key: Arc::new(|_| Ok(KEY.to_owned().into())),
        has_llm_key: Box::new(|maker| Some(*maker == ANTHROPIC)),
        git_token: Arc::new(|| Ok(None)),
        mcp_token: Arc::new(|_| Ok(None)),
        sign_ins: Arc::new(piecrust_proxy::Shelf::default()),
        outside: fake.into(),
    };

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let begin = Instant::now();
        let started = piecrust_boundary::start(start).await;
        let (handle, ended) =
            piecrust_session::open(started.map_err(|refusal| refusal.to_string())?);
        let cleared = begin.elapsed();
        let mut session = handle.session();
        let prompt = "What can you do in here?".to_owned();
        let mut out = io::stdout();
        let (written, answered) = tokio::join!(
            piecrust_session::one_turn(&handle, prompt, &mut out),
            async {
                // pi has taken the prompt.
                let seen = session.wait_for(|session| session.turn() == Turn::Running);
                seen.await.map(|_| begin.elapsed())
            }
        );
        handle.end().await;
        let ended = ended.await?;
        written?;
        writeln!(
            io::stdout(),
            "the session is over: {ended:?}. From the call: sandbox proven and pi started after \
             {} ms, first answer of pi after {} ms",
            cleared.as_millis(),
            answered?.as_millis()
        )?;
        if model.unused() != 0 {
            return Err("the turn ended early".into());
        }
        Ok(())
    })
}

/// Enough JSON for the command above.
fn json_string(text: &str) -> String {
    let escaped = text
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n");
    format!("\"{escaped}\"")
}
