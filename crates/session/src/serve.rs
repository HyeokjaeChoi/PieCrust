//! `piecrust-session`: one process for one session, which UIs start, leave and come back to.

use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use piecrust_boundary::index::{self, About, Held};
use piecrust_boundary::{Refusal, Start, Started};
use piecrust_core::{Event, Session, step};
use piecrust_protocol::{Hello, MAX_SOCKET_PATH, PROTOCOL, Places, SessionId, TAKEN, build};
use tokio::task::spawn_blocking;
use tokio::time::timeout;

use crate::door::Door;
use crate::uis::{Served, now, refuse};
use crate::{World, begin};

/// How long a process that has no session waits for a UI to tell it so. The one that started it
/// attaches within milliseconds.
const REFUSAL_PATIENCE: Duration = Duration::from_secs(10);

/// Runs `piecrust-session` with these arguments:
///
/// - `serve <id> <workspace>` runs a new session, and `serve <id>` one from the list. It returns
///   when the session is over. An error is for the UI that started the process, which reads it
///   from stderr.
/// - `--list` prints the sessions as a JSON list of
///   [`SessionEntry`](piecrust_protocol::SessionEntry).
///
/// `world` is asked for once, off the runtime: the credential store may ask the user first.
pub fn run(
    places: &Places,
    arguments: &[String],
    world: impl FnOnce() -> Result<World, String> + Send + 'static,
) -> Result<ExitCode, String> {
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let (id, workspace) = match *arguments {
        ["--list"] => return list(places).map(|()| ExitCode::SUCCESS),
        ["serve", id] => (id, None),
        ["serve", id, workspace] => (id, Some(Path::new(workspace))),
        _ => return Err("usage: piecrust-session serve <id> [<workspace>] | --list".to_owned()),
    };
    let id = id
        .parse()
        .map_err(|_| format!("{id}: 세션 ID가 아닙니다"))?;
    serve(places, &id, workspace, world)
}

fn list(places: &Places) -> Result<(), String> {
    let entries = index::list(places).map_err(|refusal| refusal.to_string())?;
    let json = serde_json::to_vec(&entries).map_err(|error| error.to_string())?;
    let written = io::stdout().write_all(&json);
    written.map_err(|error| error.to_string())
}

fn serve(
    places: &Places,
    id: &SessionId,
    workspace: Option<&Path>,
    world: impl FnOnce() -> Result<World, String> + Send + 'static,
) -> Result<ExitCode, String> {
    let refused = |refusal: Refusal| refusal.to_string();
    let unknown = || format!("{id}: 그런 세션이 없습니다");
    if workspace.is_none() && !places.lock(id).exists() {
        return Err(unknown());
    }
    let socket = places.socket(id);
    if socket.as_os_str().len() > MAX_SOCKET_PATH {
        return Err(too_long(&socket));
    }
    let Some(held) = index::hold(places, id).map_err(refused)? else {
        return Ok(ExitCode::from(TAKEN));
    };
    let about = match (held.about(), workspace) {
        (Some(about), _) => about,
        (None, Some(workspace)) => About {
            workspace: fs::canonicalize(workspace)
                .map_err(|error| format!("{}: {error}", workspace.display()))?,
            first_prompt: String::new(),
            last_used: now(),
            directory: None,
        },
        (None, None) => return Err(unknown()),
    };
    if let Some(left) = &about.directory {
        held.recover(places.running(), left);
    }
    // Now, and not when somebody asks: the program may be built anew while this process runs.
    let program = std::env::current_exe().and_then(fs::read);
    let hello = Hello {
        protocol: PROTOCOL,
        build: build(&program.map_err(|error| format!("piecrust-session: {error}"))?),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    runtime.block_on(async {
        // The door opens first, so that a UI knows that the session is on its way.
        let mut door = Door::open(places, id, hello)
            .map_err(|error| format!("{}: {error}", socket.display()))?;
        match start(places, &held, &about, world).await {
            Ok((started, unattended)) => {
                attend(started, unattended, id, about, held, door).await;
                Ok(ExitCode::SUCCESS)
            }
            Err(reason) => {
                if let Ok(Some(first)) = timeout(REFUSAL_PATIENCE, door.arrivals.recv()).await {
                    refuse(first.stream, &reason).await;
                }
                door.close();
                while let Ok(next) = door.arrivals.try_recv() {
                    refuse(next.stream, &reason).await;
                }
                Err(reason)
            }
        }
    })
}

fn too_long(socket: &Path) -> String {
    format!(
        "{}: 소켓의 경로가 {MAX_SOCKET_PATH}바이트보다 길어 세션을 열 수 없습니다. 홈 폴더의 경로가 \
         더 짧은 계정에서 쓰세요",
        socket.display()
    )
}

async fn start(
    places: &Places,
    held: &Held,
    about: &About,
    world: impl FnOnce() -> Result<World, String> + Send + 'static,
) -> Result<(Started, Duration), String> {
    let World {
        programs,
        llm_key,
        outside,
        unattended,
    } = spawn_blocking(world)
        .await
        .map_err(|error| error.to_string())??;
    let start = Start {
        workspace: about.workspace.clone(),
        state_dir: places.policy(&about.workspace),
        run_dir: places.running().to_owned(),
        private: vec![places.kept().to_owned()],
        record: Some(held.record()),
        programs,
        llm_key,
        outside,
    };
    let started = piecrust_boundary::start(start).await;
    let started = started.map_err(|refusal| refusal.to_string())?;
    Ok((started, unattended))
}

/// Runs the session until it is over and everything of it is kept.
async fn attend(
    started: Started,
    unattended: Duration,
    id: &SessionId,
    mut about: About,
    held: Held,
    door: Door,
) {
    let mut session = Session::default();
    if !about.first_prompt.is_empty() {
        let mut problems = Vec::new();
        match held.view::<Session>() {
            Some(view) => {
                session = view.resumed();
                if about.directory.is_some() {
                    problems.push(
                        "지난번에 세션 프로세스가 갑자기 끝났습니다. 그때 하던 일은 여기에 다 보이지 \
                         않을 수 있습니다.",
                    );
                }
            }
            None => problems.push("지난 대화를 화면에 되살리지 못했습니다."),
        }
        if !held.record().exists() {
            problems.push("에이전트의 기록이 남아 있지 않아, 에이전트는 지난 대화를 모릅니다.");
        }
        for problem in problems {
            drop(step(&mut session, Event::Problem(problem.to_owned())));
        }
    }
    let name = started
        .directory()
        .file_name()
        .and_then(|name| name.to_str());
    about.directory = name.and_then(|name| name.parse().ok());
    // Without this the next process does not find what a killed one leaves. It can still run.
    drop(held.write_about(&about));
    let id = id.clone();
    let (handle, ended) = begin(started, session, |handle| {
        Some(Served::new(id, about, held, door, unattended, handle))
    });
    drop(handle);
    // A task that broke has dropped everything it held, the lock last.
    drop(ended.await);
}
