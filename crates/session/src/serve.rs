//! `piecrust-session`: one process for one session, which UIs start, leave and come back to.

use std::cell::LazyCell;
use std::ffi::OsStr;
use std::fs;
use std::future::Future;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use piecrust_boundary::doctor::Examined;
use piecrust_boundary::index::{self, About, Held};
use piecrust_boundary::{Choice, HasLlmKey, Left, Programs, Refusal, Start, Started, kept};
use piecrust_core::{Event, Session, Text, step};
use piecrust_protocol::{
    Hello, Kept, KeptAnswer, MAX_KEPT, MAX_SOCKET_PATH, PROTOCOL, Places, SessionId, TAKEN, build,
};
use tokio::task::spawn_blocking;

mod branch;
mod import;

use crate::door::Door;
use crate::uis::{Served, now};
use crate::{World, begin, told_to_stop};

/// How long a search reads. The user waits for it.
const SEARCH_TIME: Duration = Duration::from_secs(10);

/// Runs `piecrust-session` with these arguments:
///
/// - `serve <id> <workspace>` runs a new session, and `serve <id>` one from the list. It returns
///   when the session is over. An error is for the UI that started the process, which reads it
///   from stderr. INT, TERM and HUP end the session as a UI would.
/// - `--list` prints the sessions as a JSON list of
///   [`SessionEntry`](piecrust_protocol::SessionEntry).
/// - `--kept` does what a [`Kept`] on stdin says, and prints the [`KeptAnswer`].
///
/// `world` is asked for once, off the runtime: looking for the programs starts some.
pub fn run(
    places: &Places,
    arguments: &[String],
    world: impl FnOnce() -> Result<World, String> + Send + 'static,
) -> Result<ExitCode, String> {
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let (id, workspace) = match *arguments {
        ["--list"] => return list(places).map(|()| ExitCode::SUCCESS),
        ["--kept"] => return do_with_kept(places, world).map(|()| ExitCode::SUCCESS),
        ["serve", id] => (id, None),
        ["serve", id, workspace] => (id, Some(Path::new(workspace))),
        _ => {
            let usage = "usage: piecrust-session serve <id> [<workspace>] | --list | --kept";
            return Err(usage.to_owned());
        }
    };
    let id = id
        .parse()
        .map_err(|_| format!("{id}: 세션 ID가 아닙니다"))?;
    serve(places, &id, workspace, world)
}

/// A path is no longer.
const MAX_FOLDER: u64 = 4096;

/// `piecrust-session --doctor`, with the folder on stdin: prints what
/// [`doctor`](piecrust_boundary::doctor) finds, as a JSON list of
/// [`Check`](piecrust_protocol::doctor::Check). `has_llm_key` reads no key.
pub fn doctor(
    places: &Places,
    programs: Result<Programs, String>,
    has_llm_key: HasLlmKey,
) -> Result<ExitCode, String> {
    let mut folder = Vec::new();
    let read = io::stdin().take(MAX_FOLDER).read_to_end(&mut folder);
    read.map_err(|error| error.to_string())?;
    // The policy that a session in it would read. A folder that is not there has none.
    let workspace = fs::canonicalize(OsStr::from_bytes(&folder)).ok();
    let state_dir = workspace.map(|workspace| places.policy(&workspace));
    let checks = piecrust_boundary::doctor::doctor(Examined {
        kept: places.kept(),
        run_dir: places.running(),
        state_dir: state_dir.as_deref(),
        programs,
        has_llm_key,
    });
    print(serde_json::to_vec(&checks)).map(|()| ExitCode::SUCCESS)
}

fn list(places: &Places) -> Result<(), String> {
    let entries = index::list(places).map_err(|refusal| refusal.to_string())?;
    print(serde_json::to_vec(&entries))
}

fn print(json: serde_json::Result<Vec<u8>>) -> Result<(), String> {
    let json = json.map_err(|error| error.to_string())?;
    let written = io::stdout().write_all(&json);
    written.map_err(|error| error.to_string())
}

/// What the user typed comes over stdin, because everybody on this machine can read arguments.
fn do_with_kept(
    places: &Places,
    world: impl FnOnce() -> Result<World, String>,
) -> Result<(), String> {
    let mut json = Vec::new();
    let read = io::stdin().take(MAX_KEPT as u64).read_to_end(&mut json);
    read.map_err(|error| error.to_string())?;
    let kept = serde_json::from_slice(&json).map_err(|error| error.to_string())?;
    let programs = LazyCell::new(|| Ok(world()?.programs));
    let programs = || (*programs).clone();
    let done = match kept {
        Kept::Rename { id, name } => kept::rename(places, &id, &name).map(|()| KeptAnswer::Renamed),
        Kept::Weigh(id) => kept::weigh(places, &id, programs).map(KeptAnswer::Weighed),
        Kept::Delete { id, told } => kept::delete(places, &id, told, programs),
        Kept::Search(words) => {
            let found = kept::search(places, &words, Instant::now() + SEARCH_TIME);
            found.map(|(hits, unread)| KeptAnswer::Hits { hits, unread })
        }
        Kept::Export { id, file } => kept::export(places, &id, &from_home(&file))
            .map(|file| KeptAnswer::Exported(Text::new(&file.to_string_lossy()))),
        Kept::Import { workspace, file } => {
            import::import(places, &workspace, &from_home(&file)).map(KeptAnswer::Imported)
        }
    };
    let answer = done.unwrap_or_else(|why| KeptAnswer::Refused(Text::new(&why)));
    print(serde_json::to_vec(&answer))
}

/// `~/` as a shell writes it, for a path that the user typed.
fn from_home(file: &str) -> String {
    match (file.strip_prefix("~/"), std::env::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest).to_string_lossy().into_owned(),
        _ => file.to_owned(),
    }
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
            choice: Choice::default(),
            approvals: 0,
            from: None,
        },
        (None, None) => return Err(unknown()),
    };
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
    let sockets = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    let done = runtime.block_on(async {
        let mut stop = Box::pin(told_to_stop().map_err(|error| error.to_string())?);
        // The door opens first, so that a UI knows that the session is on its way.
        let door = Door::open(places, id, hello, sockets.handle().clone())
            .map_err(|error| format!("{}: {error}", socket.display()))?;
        let held = Arc::new(held);
        let begun = tokio::select! {
            started = start(places, id, &held, &about, world) => started?,
            // What the start holds goes with it. The next one removes what this process cannot.
            () = &mut stop => return Err("세션이 시작되기 전에 멈췄습니다".to_owned()),
        };
        attend(begun, (places, id), about, held, door, stop).await;
        Ok(ExitCode::SUCCESS)
    });
    if done.is_err() {
        // A start that hung may still wait for the disk, and nobody waits for it.
        runtime.shutdown_background();
    }
    done
}

fn too_long(socket: &Path) -> String {
    format!(
        "{}: 소켓의 경로가 {MAX_SOCKET_PATH}바이트보다 길어 세션을 열 수 없습니다. 홈 폴더의 경로가 \
         더 짧은 계정에서 쓰세요",
        socket.display()
    )
}

struct Begun {
    started: Started,
    unattended: Duration,
    silence: Duration,
    recording: Duration,
    /// What became of the files of the last process of this session, if it was killed.
    earlier: Vec<String>,
}

async fn start(
    places: &Places,
    id: &SessionId,
    held: &Arc<Held>,
    about: &About,
    world: impl FnOnce() -> Result<World, String> + Send + 'static,
) -> Result<Begun, String> {
    let World {
        programs,
        environment,
        llm_key,
        has_llm_key,
        git_token,
        mcp_token,
        sign_ins,
        outside,
        unattended,
        silence,
        recording,
    } = spawn_blocking(world)
        .await
        .map_err(|error| error.to_string())??;
    let of_places = places.clone();
    let finished = spawn_blocking(move || kept::finish_deletions(&of_places)).await;
    let mut earlier = finished.map_err(|error| error.to_string())?;
    if let Some(left) = about.directory.clone() {
        let (held, programs) = (Arc::clone(held), programs.clone());
        let run_dir = places.running().to_owned();
        let recovered = spawn_blocking(move || held.recover(&run_dir, &left, &programs)).await;
        let recovered = recovered.map_err(|error| error.to_string())?;
        let recovered = recovered.map_err(|refusal| refusal.to_string())?;
        earlier.extend(recovered.iter().flat_map(Left::lines));
        if recovered.iter().any(|left| left.not_removed.is_some()) {
            return Err(earlier.join("\n"));
        }
    }
    let start = Start {
        session: id.clone(),
        workspace: about.workspace.clone(),
        state_dir: places.policy(&about.workspace),
        instructions: places.kept().join("AGENTS.md"),
        journal: held.approvals(),
        run_dir: places.running().to_owned(),
        private: vec![places.kept().to_owned()],
        record: Some(held.record()),
        places: Some(places.clone()),
        choice: about.choice.clone(),
        programs,
        environment,
        llm_key,
        has_llm_key,
        git_token,
        mcp_token,
        sign_ins,
        outside,
    };
    let started = piecrust_boundary::start(start).await;
    let started = started.map_err(|refused| {
        // Nobody else knows of the commits that are out by now.
        let mut lines = vec![refused.to_string()];
        lines.extend(earlier.iter().cloned());
        lines.join("\n")
    })?;
    Ok(Begun {
        started,
        unattended,
        silence,
        recording,
        earlier,
    })
}

/// Runs the session until it is over and everything of it is kept. `stop` ends it.
async fn attend(
    begun: Begun,
    (places, id): (&Places, &SessionId),
    mut about: About,
    held: Arc<Held>,
    door: Door,
    stop: impl Future<Output = ()>,
) {
    let Begun {
        started,
        unattended,
        silence,
        recording,
        earlier,
    } = begun;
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
            drop(step(&mut session, Event::Announced(problem.to_owned())));
        }
    }
    for line in earlier {
        drop(step(&mut session, Event::Announced(line)));
    }
    let restored = held.restored();
    if !restored.is_empty() {
        for line in restored {
            drop(step(&mut session, Event::Announced(line)));
        }
        // It is the only word about it, so it is there twice rather than never.
        if held.write_view(&session).is_ok() {
            held.forget_restored();
        }
    }
    let name = started.directory().and_then(Path::file_name);
    let name = name.and_then(|name| name.to_str());
    about.directory = name.and_then(|name| name.parse().ok());
    about.approvals = 0;
    // Without this the next process does not find what a killed one leaves. It can still run.
    drop(held.write_about(&about));
    let id = id.clone();
    let kept = (places.clone(), id.clone());
    let (handle, mut ended) = begin(started, session, |mut handle| {
        handle.kept = Some(kept);
        if let Some(recorder) = &mut handle.recorder {
            recorder.patience = recording;
        }
        Some(Served::new(
            id, about, held, door, unattended, silence, handle,
        ))
    });
    // A task that broke has dropped everything it held, the lock last.
    tokio::select! {
        _ = &mut ended => {}
        () = stop => {
            handle.end().await;
            drop(ended.await);
        }
    }
}
