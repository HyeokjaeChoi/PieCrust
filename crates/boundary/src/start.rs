//! The start and the end of a session.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::num::NonZeroU16;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{ChildStderr, ChildStdin, ChildStdout};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use piecrust_policy::Policy;
use piecrust_policy::cost::Model;
use piecrust_policy::domain::HostDenial;
use piecrust_policy::images::By as Painter;
use piecrust_policy::llm::shown;
use piecrust_policy::makers::{self, Maker, own};
use piecrust_policy::mcp::{self, Address};
use piecrust_policy::path::PathFlavor;
use piecrust_policy::search::By;
use piecrust_protocol::instructions::Instructions;
use piecrust_protocol::{MAX_MODELS_FILE, MODELS_FILE};
use piecrust_proxy::{Config, Makers, Pictures, Proxy, Search, Spending};
use piecrust_sandbox::{Ended, Inputs, Running, Settle};
use secrecy::{ExposeSecret, SecretString};
use serde_json::json;
use tokio::sync::mpsc;
use tokio::task::spawn_blocking;
use tokio::time::timeout;

use crate::apart::{self, Apart};
use crate::approvals::{self, Approvals, BringOut, Driver, Unasked};
use crate::bring_out::{Commits, PRIVATE, denied_in};
use crate::browser::{self, Browser, Launcher, Panel, Seat};
use crate::commits::{Brought, Left, NotBrought};
use crate::costs::{Costs, Division, costs};
use crate::hooks::{self, Hooks};
use crate::host_command::Commands;
use crate::images::images;
use crate::index::{COSTS, PICTURES, SEARCHES};
use crate::mcp::{MCP_FILE, Mcp, mcp_account};
use crate::memory::{self, Notes};
use crate::plugins::Taken;
use crate::points::Points;
use crate::repositories::{DotGit, remember};
#[cfg(target_os = "linux")]
use crate::repository::make as make_directory;
use crate::repository::{Host, Unusable, beside, git_of};
use crate::run_dir::{Directory, RECORD, change_ports, make, ports};
use crate::searches::search;
#[cfg(target_os = "linux")]
use crate::secret::{NoSecret, secret, there};
use crate::skills;
use crate::steps::step;
use crate::terminal::{Terminal, shell};
use crate::versions::versions;
use crate::{
    Attachments, Files, GIT_ACCOUNT, HasLlmKey, LlmKey, NotStarted, POLICY_FILE, Programs, Refusal,
    Servers, Start, Surroundings, WithoutGit, servers, shim,
};
use crate::{agents, instructions, points};
#[cfg(target_os = "macos")]
use piecrust_core::keys::SERVICE as KEY_SERVICE;

/// A policy file is a few lines. This is far beyond any, and keeps a wrong file out of memory.
const MAX_POLICY_FILE: u64 = 1 << 20;
/// The files that tie a worktree to its repository hold one path each.
pub(crate) const MAX_GIT_LINK: u64 = 4096;
/// How long each part of a start may take. All of it takes some 200 ms. Longer than the probe gets,
/// which says better what is wrong.
const PATIENCE: Duration = Duration::from_secs(30);
/// How long it may take at the end of a session to bring out what has to outlive its directory, and
/// to remove that. The next start goes on with it.
const END_PATIENCE: Duration = Duration::from_mins(2);
/// The same for what earlier sessions have left. The user waits for the start, and what such a
/// session holds may have been made to take long.
/// ponytail: about 1 GB of commits at most, or else the directory stays and the user hears of it
/// each time.
pub(crate) const SWEEP_PATIENCE: Duration = Duration::from_secs(25);
/// What the sandbox is like here.
#[cfg(target_os = "macos")]
const HERE: (PathFlavor, DotGit) = (PathFlavor::MacOs, DotGit::Closed);
#[cfg(not(target_os = "macos"))]
const HERE: (PathFlavor, DotGit) = (PathFlavor::Linux, DotGit::Open);
/// Its name for the user.
const SANDBOX: &str = if cfg!(target_os = "macos") {
    "macOS Seatbelt"
} else {
    "Linux bubblewrap"
};
/// What PieCrust adds to pi, below [`EXTENSION`] in the session directory. It is a part of this
/// program, so what runs is what was built, and nothing inside writes there.
const EXTENSION_FILES: &[(&str, &str)] = &[
    (
        "index.ts",
        include_str!("../../../packages/pi-extension/src/index.ts"),
    ),
    (
        "shared/ask-proxy.ts",
        include_str!("../../../packages/pi-extension/src/shared/ask-proxy.ts"),
    ),
    (
        "shared/goal.ts",
        include_str!("../../../packages/pi-extension/src/shared/goal.ts"),
    ),
    (
        "features/aside/index.ts",
        include_str!("../../../packages/pi-extension/src/features/aside/index.ts"),
    ),
    (
        "features/ask-user/index.ts",
        include_str!("../../../packages/pi-extension/src/features/ask-user/index.ts"),
    ),
    (
        "features/host-command/index.ts",
        include_str!("../../../packages/pi-extension/src/features/host-command/index.ts"),
    ),
    (
        "features/image/index.ts",
        include_str!("../../../packages/pi-extension/src/features/image/index.ts"),
    ),
    (
        "features/search/index.ts",
        include_str!("../../../packages/pi-extension/src/features/search/index.ts"),
    ),
    (
        "features/plan/index.ts",
        include_str!("../../../packages/pi-extension/src/features/plan/index.ts"),
    ),
    (
        "features/goal/index.ts",
        include_str!("../../../packages/pi-extension/src/features/goal/index.ts"),
    ),
    (
        "features/todo/index.ts",
        include_str!("../../../packages/pi-extension/src/features/todo/index.ts"),
    ),
    (
        "features/pull-request/index.ts",
        include_str!("../../../packages/pi-extension/src/features/pull-request/index.ts"),
    ),
    (
        "features/remember/index.ts",
        include_str!("../../../packages/pi-extension/src/features/remember/index.ts"),
    ),
    (
        "features/parts/index.ts",
        include_str!("../../../packages/pi-extension/src/features/parts/index.ts"),
    ),
    (
        "features/jobs/index.ts",
        include_str!("../../../packages/pi-extension/src/features/jobs/index.ts"),
    ),
    (
        "features/mcp-tools/index.ts",
        include_str!("../../../packages/pi-extension/src/features/mcp-tools/index.ts"),
    ),
    (
        "features/explore/index.ts",
        include_str!("../../../packages/pi-extension/src/features/explore/index.ts"),
    ),
    (
        "features/browser/index.ts",
        include_str!("../../../packages/pi-extension/src/features/browser/index.ts"),
    ),
    (
        "features/explore/roles.ts",
        include_str!("../../../packages/pi-extension/src/features/explore/roles.ts"),
    ),
    (
        "features/explore/child.ts",
        include_str!("../../../packages/pi-extension/src/features/explore/child.ts"),
    ),
    (
        "features/hooks/index.ts",
        include_str!("../../../packages/pi-extension/src/features/hooks/index.ts"),
    ),
];
const EXTENSION: &str = "ro/extension";
/// There while the session only plans. The extension looks for it, and nothing inside can make or
/// remove it.
const PLANS: &str = "ro/plan";
/// Likewise while the agent may ask a stronger model for advice.
const ADVICE: &str = "ro/advice";
/// Likewise in a session with a folder of its own, which starts no parts (ADR 0025).
const APART: &str = "ro/apart";
/// What the model is told beside the conversation, and where the note of it lies that the next
/// session of the workspace compares with.
const PROMPT: &str = "ro/instructions.md";
const INSTRUCTIONS_GIVEN: &str = "instructions.json";
/// What came of bringing commits out before a push, until somebody reads it. Pushes come one after
/// the other, and seldom.
const WAITING_NEWS: usize = 16;
/// The model of a new session. Without one pi takes a dearer one.
const MODEL: &str = "claude-sonnet-5-5";

/// A running session. Dropping it ends the session like [`end`](Self::end), without waiting, and
/// nobody hears where the last commits are. If the process exits meanwhile, the session directory
/// is left for the next start.
#[derive(Debug)]
pub struct Started {
    /// pi's three pipes. Read `stdout` and `stderr` all the time, or pi stops.
    pub stdin: Option<ChildStdin>,
    pub stdout: Option<ChildStdout>,
    pub stderr: Option<ChildStderr>,
    /// For the UIs, and for whoever stops the work.
    pub approvals: Approvals,
    /// What came of [`Commits::bring_out`] before each push that the user is asked about. Tell the
    /// user, like after a turn.
    pub brought: mpsc::Receiver<Result<Vec<Brought>, NotBrought>>,
    /// The calls that go out without a question. Put each line into the conversation and say so.
    /// Nothing goes out before.
    pub unasked: mpsc::Receiver<Unasked>,
    /// What the session costs. Take it, and show the user what it says all the time.
    pub costs: Option<Costs>,
    /// The repository uses git LFS, and git inside does not. Tell the user when it starts.
    pub uses_lfs: bool,
    /// Why the model was not given the notes that the user keeps. Tell the user when it starts.
    pub no_memory: Option<String>,
    /// The model that the session begins with, as this side knows it and not as pi says it. An error
    /// is why the user has to choose one before anything is sent. Tell them.
    pub model: Result<String, String>,
    /// The user has chosen it, in this session or in the one that it was cut from. Tell pi: its own
    /// record may end with another one.
    pub chosen: bool,
    /// What became of sessions whose processes were killed. Tell the user.
    pub earlier: Vec<Left>,
    surroundings: Surroundings,
    files: Files,
    points: Option<Points>,
    instructions: Instructions,
    notes: Notes,
    hooks: Hooks,
    attachments: Attachments,
    terminal: Terminal,
    servers: Servers,
    spending: Spending,
    opened: Opened,
    search: Search,
    images: Pictures,
    // In the order in which a drop lets them go: the way out first, then what is on its way
    // because of a yes, the files last.
    proxy: Proxy,
    driver: Driver,
    browser: Browser,
    inside: Ending,
}

/// pi and the user's terminal, and what is left of them when they are gone.
#[derive(Debug)]
struct Inside {
    running: Running,
    slow_end: bool,
    seat: Seat,
    terminal: Terminal,
    directory: Directory,
    port: NonZeroU16,
    commits: Result<Commits, WithoutGit>,
}

/// Ends what is inside when it is dropped, on a thread of its own.
#[derive(Debug)]
struct Ending(Option<Inside>);

impl Inside {
    /// The one order in which a session goes, once its proxy is closed.
    fn end(self) -> (Ended, Left) {
        let _step = step("end, all of it");
        let killing = step("end: nothing runs inside");
        let mut ended = self.running.end().unwrap_or(Ended::SurvivorsPossible);
        // Before the directory goes: the shell works in it too.
        if self.terminal.end() {
            ended = Ended::SurvivorsPossible;
        }
        self.seat.end();
        drop(killing);
        let run_dir = self.directory.path.parent().map(Path::to_owned);
        let until = Instant::now() + END_PATIENCE;
        let left = self.directory.take_away(Ok(self.commits.ok()), until);
        if let (Some(run_dir), true) = (run_dir, ended != Ended::SurvivorsPossible) {
            // If this fails, the port is not given again. There are others.
            drop(change_ports(&run_dir, |ports| {
                ports.remove(&self.port.get());
            }));
        }
        (ended, left)
    }
}

impl Drop for Ending {
    fn drop(&mut self) {
        if let Some(inside) = self.0.take() {
            // Without a thread, pi ends all the same, and the next start removes the directory.
            let end = thread::Builder::new().name("piecrust-end".to_owned());
            drop(end.spawn(move || inside.end()));
        }
    }
}

/// Protects this process and makes room for the proxy's connections. Call it first in `main`,
/// before the runtime and any other thread.
pub fn harden() -> Result<(), Refusal> {
    piecrust_sandbox::harden_process().map_err(|error| Refusal::Process(error.to_string()))
}

/// What [`has_llm_key`] says of each maker. All are asked at once: where the credential store does
/// not answer, each takes until its time is up.
pub(crate) fn who_has_keys(has: &HasLlmKey) -> Vec<(&'static Maker, Option<bool>)> {
    thread::scope(|scope| {
        let ask = |maker: &'static Maker| {
            let ask = move || {
                if maker.is_keyless() {
                    Some(true)
                } else {
                    has(maker)
                }
            };
            (maker, scope.spawn(ask))
        };
        // All of them are asked before the first one is waited for.
        let asked: Vec<_> = makers::all().map(ask).collect();
        let said = asked.into_iter();
        said.map(|(maker, has)| (maker, has.join().ok().flatten()))
            .collect()
    })
}

/// Whether the user has put the key of this maker into the Keychain, `None` if nobody can say. Only
/// the attributes of the item are asked for: the key is not read, and nothing is asked of the user.
#[cfg(target_os = "macos")]
pub fn has_llm_key(_kept: &Path, maker: &Maker) -> Option<bool> {
    use security_framework::item::{ItemClass, ItemSearchOptions};
    /// `errSecItemNotFound`.
    const NOT_FOUND: i32 = -25_300;
    let found = ItemSearchOptions::new()
        .class(ItemClass::generic_password())
        .service(KEY_SERVICE)
        .account(&maker.account())
        .load_attributes(true)
        .search();
    match found {
        Ok(found) => Some(!found.is_empty()),
        Err(error) => (error.code() == NOT_FOUND).then_some(false),
    }
}

/// Whether the user has put the key of this maker where [`llm_key`] looks for it, `None` if nobody
/// can say. The key is not read.
#[cfg(target_os = "linux")]
pub fn has_llm_key(kept: &Path, maker: &Maker) -> Option<bool> {
    there(kept, &maker.account())
}

/// The user's key for the API of this maker, from the Keychain (ADR 0007). The system may ask the
/// user to allow it. Only the session process calls this, as [`LlmKey`] says.
#[cfg(target_os = "macos")]
pub fn llm_key(_kept: &Path, maker: &'static Maker) -> Result<SecretString, Refusal> {
    let unread = |problem| Refusal::Key { maker, problem };
    let key = security_framework::passwords::get_generic_password(KEY_SERVICE, &maker.account())
        .map_err(|error| match error.code() {
            ERR_SEC_ITEM_NOT_FOUND => Refusal::NoKey {
                maker,
                problem: "Keychain에 항목이 없습니다".to_owned(),
            },
            _ => unread(error.to_string()),
        })?;
    let key = String::from_utf8(key).map_err(|_| unread("텍스트가 아닙니다".to_owned()))?;
    Ok(key.into())
}

/// The user's key for the API of this maker, from the Secret Service, or from a file in `kept`
/// where none answers (ADR 0007). The system may ask the user to unlock it. Only the session
/// process calls this, as [`LlmKey`] says.
#[cfg(target_os = "linux")]
pub fn llm_key(kept: &Path, maker: &'static Maker) -> Result<SecretString, Refusal> {
    secret(kept, &maker.account()).map_err(|none| match none {
        NoSecret::NotThere(problem) => Refusal::NoKey { maker, problem },
        NoSecret::Unread(problem) => Refusal::Key { maker, problem },
    })
}

/// What whoever runs git hears if the token cannot be read.
fn unread_token(advice: &str, problem: &str) -> String {
    format!(
        "the token for GitHub cannot be read, and this session does not ask for it again. A new \
         session does. {advice}: {problem}"
    )
}

/// The same for the user's token for GitHub, or `None` if there is none. Only the session process
/// calls this, once, for the first fetch or push. The error is for whoever runs git.
#[cfg(target_os = "linux")]
pub fn git_token(kept: &Path) -> Result<Option<SecretString>, String> {
    match secret(kept, GIT_ACCOUNT) {
        Ok(token) => Ok(Some(token)),
        Err(NoSecret::NotThere(_)) => Ok(None),
        Err(NoSecret::Unread(problem)) => Err(unread_token("Put it right before that", &problem)),
    }
}

/// From `<Security/SecBase.h>`: there is no such entry.
#[cfg(target_os = "macos")]
const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;

/// The user's token for GitHub, from the Keychain (ADR 0007), or `None` if there is none. The
/// system may ask the user to allow it. Only the session process calls this, once, for the first
/// fetch or push. The error is for whoever runs git.
#[cfg(target_os = "macos")]
pub fn git_token(_kept: &Path) -> Result<Option<SecretString>, String> {
    let advice = format!(
        "Allow it there, or remove the entry {GIT_ACCOUNT} of {KEY_SERVICE} from the Keychain"
    );
    in_keychain(GIT_ACCOUNT).map_err(|problem| unread_token(&advice, &problem))
}

/// The user's token for the MCP server at this address, or `None` if there is none. Only the
/// session process calls this, once for each server, when something inside first asks for its
/// tools. The error is for nobody but a log.
#[cfg(target_os = "linux")]
pub fn mcp_token(kept: &Path, address: &Address) -> Result<Option<SecretString>, String> {
    match secret(kept, &mcp_account(address)) {
        Ok(token) => Ok(Some(token)),
        Err(NoSecret::NotThere(_)) => Ok(None),
        Err(NoSecret::Unread(problem)) => Err(problem),
    }
}

/// The user's token for the MCP server at this address, from the Keychain (ADR 0007), or `None` if
/// there is none. The system may ask the user to allow it. Only the session process calls this,
/// once for each server, when something inside first asks for its tools.
#[cfg(target_os = "macos")]
pub fn mcp_token(_kept: &Path, address: &Address) -> Result<Option<SecretString>, String> {
    in_keychain(&mcp_account(address))
}

/// What the Keychain has under this account, `None` if nothing.
#[cfg(target_os = "macos")]
fn in_keychain(account: &str) -> Result<Option<SecretString>, String> {
    match security_framework::passwords::get_generic_password(KEY_SERVICE, account) {
        Ok(found) => match String::from_utf8(found) {
            Ok(found) => Ok(Some(found.into())),
            Err(_) => Err("it is not text".to_owned()),
        },
        Err(error) if error.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

/// The Keychain as the place of sign-ins at MCP servers (ADR 0014). An entry that this program has
/// made is read by it without a question.
#[cfg(target_os = "macos")]
pub(crate) struct Keychain;

#[cfg(target_os = "macos")]
impl crate::oauth::Vault for Keychain {
    fn lasts(&self) -> bool {
        true
    }

    fn read(&self, account: &str) -> Result<Option<SecretString>, String> {
        in_keychain(account)
    }

    fn write(&self, account: &str, secret: &SecretString) -> Result<(), String> {
        let secret = secret.expose_secret().as_bytes();
        security_framework::passwords::set_generic_password(KEY_SERVICE, account, secret)
            .map_err(|error| error.to_string())
    }

    fn forget(&self, account: &str) -> Result<(), String> {
        match security_framework::passwords::delete_generic_password(KEY_SERVICE, account) {
            Err(error) if error.code() != ERR_SEC_ITEM_NOT_FOUND => Err(error.to_string()),
            _ => Ok(()),
        }
    }
}

/// Runs a part of the start that waits for the disk or for a process, off the runtime and not for
/// ever. What a late part holds is let go when it is done.
async fn part<T: Send + 'static>(
    part: impl FnOnce() -> Result<T, Refusal> + Send + 'static,
) -> Result<T, Refusal> {
    match timeout(PATIENCE, spawn_blocking(part)).await {
        Ok(done) => done.map_err(|error| Refusal::Harness(error.to_string()))?,
        Err(_) => Err(Refusal::TooSlow),
    }
}

/// Starts one session. Call it inside the tokio runtime that the session lives on, and shut that
/// runtime down in the background after [`Refusal::TooSlow`]: something may still hang.
pub async fn start(start: Start) -> Result<Started, NotStarted> {
    let _step = step("start, all of it");
    let mut earlier = Vec::new();
    let mut restored = None;
    match begin(start, &mut earlier, &mut restored).await {
        Ok(started) => Ok(Started { earlier, ..started }),
        Err(refusal) => {
            // Nobody may start a session here again. If a late part still holds the directory, the
            // next start does this.
            if let Some((directory, developer_dir, helper)) = restored {
                let own = part(move || match Directory::unless_locked(directory) {
                    Ok(own) => sweep(vec![own], &developer_dir, &helper),
                    Err(_) => Ok(Vec::new()),
                });
                earlier.extend(own.await.unwrap_or_default());
            }
            Err(NotStarted { earlier, refusal })
        }
    }
}

/// The directory of a session that has put files back, and what [`sweep`] needs for it.
type Restored = Option<(PathBuf, PathBuf, PathBuf)>;

/// `earlier` gets what became of sessions that are over, whatever becomes of this one.
async fn begin(
    start: Start,
    earlier: &mut Vec<Left>,
    restored: &mut Restored,
) -> Result<Started, Refusal> {
    let Start {
        session,
        workspace,
        apart,
        state_dir,
        instructions: own_instructions,
        journal,
        run_dir,
        private,
        record,
        places,
        choice,
        programs,
        environment,
        llm_key,
        has_llm_key,
        git_token,
        mcp_token,
        sign_ins,
        outside,
    } = start;
    // Beside what is kept of the session, so they go with it.
    let kept = record.as_deref().and_then(Path::parent);
    let copies = kept.map(|session| session.join("discarded"));
    let cost_record = kept.map(|session| session.join(COSTS));
    let search_record = kept.map(|session| session.join(SEARCHES));
    let image_record = kept.map(|session| session.join(PICTURES));
    let own_id = session.clone();

    let own = Own {
        private,
        journal: journal.clone(),
    };
    let pi_cli = programs.pi_cli.clone();
    let node_dir = programs.node.clone();
    let node = node_dir.join("bin/node");
    let home = environment.home.clone();
    let first = step("start: directories and policy");
    let (prepared, left) =
        part(move || prepare(&workspace, &apart, &state_dir, &run_dir, &own, programs)).await?;
    let Prepared {
        policy,
        mut inputs,
        own,
        mut directory,
        servers,
        apart,
    } = prepared;
    drop(first);
    let sweeping = step("start: what earlier sessions left");
    // A command whose session process and watcher were killed may still work in the workspace.
    #[cfg(target_os = "linux")]
    part(|| {
        piecrust_sandbox::process_tree::end_leftovers();
        Ok(())
    })
    .await?;
    // First, because the session's git directory begins where the user's branch is then, and
    // because one of them may have held the record that goes in here.
    let (developer_dir, helper) = (inputs.developer_dir.clone(), inputs.helper.clone());
    *earlier = part(move || sweep(left, &developer_dir, &helper)).await?;
    drop(sweeping);
    let writes = [&inputs.git_dir, &inputs.run_dir, &inputs.session_dir];
    let commands = Commands::new(
        &policy,
        environment,
        inputs.helper.clone(),
        inputs.workspace.clone(),
        &writes.map(|path| &**path),
        inputs.state_dir.clone(),
    )
    .map_err(|error| directory_problem(&inputs.workspace, error))?;
    let reach = commands.reach().clone();
    let kept = record.clone();
    let cli = pi_cli.clone();
    let of_folder = own.clone();
    let is_apart = apart.is_some();
    let (goes_on, policy, mut inputs, commits, uses_lfs, commands, asked, programs) =
        part(move || {
            let _step = step("start: git");
            let goes_on = match &kept {
                Some(record) => continue_record(record, &inputs.session_dir)?,
                None => false,
            };
            let git = git_of(&inputs.developer_dir);
            let look = || {
                beside(
                    || commands.author(&git, own.as_deref()),
                    || commands.excludes(&git, own.as_deref()),
                )
            };
            let ((author, excludes), made) = beside(look, || match &own {
                None => {
                    // The sandbox keeps the name taken. What is there before the look at the
                    // repositories counts as the user's, also if they run `git init` meanwhile.
                    #[cfg(target_os = "linux")]
                    make_directory(&inputs.git_dir)
                        .map_err(|problem| directory_problem(&inputs.workspace, problem))?;
                    Ok(Err(WithoutGit::NotTheRoot))
                }
                Some(own) => own_git(own, &mut inputs, &policy, is_apart),
            });
            let (commits, uses_lfs) = match made? {
                Ok((commits, uses_lfs)) => (Ok(commits), uses_lfs),
                Err(why) => (Err(why), false),
            };
            let git = commits.as_ref().ok().map(Commits::git_version);
            let programs = versions(&node_dir, &cli, git);
            Ok((
                goes_on,
                policy,
                inputs,
                commits,
                uses_lfs,
                commands,
                (author, excludes),
                programs,
            ))
        })
        .await?;
    let policy = if apart.as_ref().is_some_and(|apart| !apart.made) {
        let commits = commits.as_ref();
        commits.map_err(|why| Refusal::Apart(why.to_string()))?;
        let inputs = inputs.clone();
        let fill = move || apart::fill(inputs, &policy, of_folder.as_deref()).map(|()| policy);
        // Not as long as the other parts: it may write thousands of files.
        let filled = spawn_blocking(fill).await;
        let filled = filled.map_err(|error| error.to_string()).flatten();
        filled.map_err(Refusal::Apart)?
    } else {
        policy
    };
    let notes = Notes {
        state_dir: inputs.state_dir.clone(),
        session: own_id,
    };
    let attachments = Attachments::new(inputs.session_dir.join("ro").join("attached"));
    let files = Files {
        commits: commits.as_ref().ok().cloned(),
        workspace: inputs.workspace.clone(),
        session_dir: inputs.session_dir.clone(),
        denied: denied_in(&inputs.workspace, &policy),
        developer_dir: inputs.developer_dir.clone(),
        helper: inputs.helper.clone(),
        copies,
        confirmed: inputs.state_dir.join(skills::CONFIRMED),
    };
    let (author, excludes) = asked;
    let points = places.map(|places| {
        let of_host = commits.as_ref().ok().map(Commits::excludes);
        Points {
            files: files.clone(),
            session: session.clone(),
            folder: match apart {
                // Those of another folder are ways back to other files.
                Some(_) => places.policy(&inputs.workspace).join(points::FOLDER),
                None => inputs.state_dir.join(points::FOLDER),
            },
            excludes: excludes.into_iter().chain(of_host).collect(),
            places,
        }
    });
    let mut remembered = false;
    if let (Some(points), Some(kept)) = (&points, record.as_deref().and_then(Path::parent)) {
        let (points, order) = (points.clone(), kept.to_owned());
        if order.join(points::RESTORE).exists() {
            // Before the files come back: a repository among them was made inside, and is not the
            // user's. From here on the directory stays if the start is refused, until what has come
            // back is disarmed.
            let known = (inputs.workspace.clone(), inputs.git_dir.clone());
            let session_dir = inputs.session_dir.clone();
            let known = move || remember(&known.0, Some(&known.1), HERE.1, &session_dir);
            let known = spawn_blocking(known).await;
            known
                .unwrap_or_else(|_| Err("도중에 끊겼습니다".to_owned()))
                .map_err(|problem| directory_problem(&inputs.workspace, problem))?;
            directory.used = true;
            remembered = true;
            *restored = Some((
                inputs.session_dir.clone(),
                inputs.developer_dir.clone(),
                inputs.helper.clone(),
            ));
        }
        // Not as long as the other parts: it may change thousands of files.
        let restoring = spawn_blocking(move || points.restore(&order));
        let done = restoring.await.map_err(|error| error.to_string());
        // What was to be done is still written down, so the next start says it again.
        done.flatten().map_err(Refusal::Harness)?;
    }
    let policy = Arc::new(Mutex::new(policy));
    let (questions, asked) = mpsc::channel(4);
    let shared = Arc::clone(&policy);
    let (tell, brought) = mpsc::channel(WAITING_NEWS);
    let own_commits = commits.as_ref().ok().cloned();
    let (of_terminal, tell_closed) = (own_commits.clone(), tell.clone());
    let closed = move || {
        if let Some(commits) = &of_terminal {
            drop(tell_closed.try_send(commits.bring_out()));
        }
    };
    let bring_out: BringOut = Arc::new(move |commit| {
        let Some(commits) = &own_commits else {
            return false;
        };
        // If nobody listens, the user misses a line about commits that they can find.
        drop(tell.try_send(commits.bring_out()));
        commits.has(commit)
    });
    let (tell, unasked) = mpsc::channel(WAITING_NEWS);
    let lines = tell.clone();
    let (approvals, driver) = part(move || {
        let _step = step("start: journal");
        let approving = Approvals::start(
            session.clone(),
            &journal,
            shared,
            asked,
            (bring_out, tell),
            commands,
            approvals::WAIT,
        );
        approving.map_err(|error| Refusal::Approvals {
            journal,
            problem: error.to_string(),
            unknown: approvals::unknown(&session, &error),
        })
    })
    .await?;

    let chosen = choice.model.is_some();
    let model = choice.model.unwrap_or_else(|| MODEL.to_owned());
    let maker = makers::of(&model);
    let opened = Opened {
        makers: Makers::default(),
        llm_key,
    };
    // Without a limit here: a person may have to answer.
    let refused = match maker {
        Some(maker) => opened.open(maker).await.err(),
        None => None,
    };
    // A conversation can be read without any key, and its model be chosen again when there is one.
    let begins = refused.is_none() || goes_on;
    let offered = part(move || {
        let offered = |(other, has): (&'static Maker, Option<bool>)| {
            let offered = match Some(other) == maker {
                true => begins,
                // Without any key, a new session would begin for nothing.
                false => has.unwrap_or(begins),
            };
            offered.then_some(other)
        };
        let offered = who_has_keys(&has_llm_key).into_iter().filter_map(offered);
        Ok(offered.collect::<Vec<&Maker>>())
    });
    let mut offered = offered.await?;
    // No other maker takes the place of one that cannot be opened, or that has no such model any more
    // after an update: that would send the conversation where the user has not chosen it to go.
    let model = match refused {
        Some(refusal) if offered.is_empty() => return Err(refusal),
        Some(refusal) if goes_on => Err(format!(
            "{refusal}\n그 뒤 이 세션의 모델({})을 다시 고르거나, 다른 모델을 고르세요",
            shown(&model)
        )),
        Some(refusal) => Err(format!(
            "{refusal}\n그 뒤 세션을 다시 열거나, 다른 모델을 고르세요"
        )),
        None if maker.is_none() => Err(format!(
            "이 세션에서 고른 모델이 이 버전의 모델 목록에 없습니다: {}",
            shown(&model)
        )),
        None => Ok(model),
    };
    // pi does not start without a model. No maker is opened by this.
    if offered.is_empty() {
        offered.extend(makers::of(MODEL));
    }
    let remote = servers.remote();
    let remote: Vec<_> = remote
        .map(|(name, remote)| (name.clone(), remote.clone()))
        .collect();
    // They keep their ports until there is a better one, so that it is not one of theirs.
    let mut set_aside = Vec::new();
    let (ask, pages) = mpsc::channel(1);
    let ((spending, costs), search, images) = part(move || {
        let (search, images) = (search(search_record), images(image_record));
        Ok((costs(cost_record), search, images))
    })
    .await?;
    let proxy = loop {
        let config = Config {
            makers: opened.makers.clone(),
            git_token: Arc::clone(&git_token),
            mcp: remote.clone(),
            mcp_token: Arc::clone(&mcp_token),
            sign_ins: Arc::clone(&sign_ins),
            policy: Arc::clone(&policy),
            packs: inputs.state_dir.clone(),
            questions: questions.clone(),
            browser: ask.clone(),
            spending: spending.clone(),
            search: search.clone(),
            images: images.clone(),
            outside: outside.clone(),
        };
        let proxy = Proxy::start(config)
            .await
            .map_err(|error| Refusal::Proxy(error.to_string()))?;
        // Read now: whoever had this port before has put it there before losing it.
        let taken = ports(&inputs.run_dir);
        let taken = taken.map_err(|error| directory_problem(&inputs.run_dir, error))?;
        if !taken.contains(&proxy.port()) {
            break proxy;
        }
        set_aside.push(proxy);
    };
    drop(set_aside);
    let mcp = Mcp {
        file: inputs.state_dir.join(MCP_FILE),
        servers: Arc::new(servers),
        of_plugins: Arc::default(),
        remote: proxy.mcp(),
        home: home.clone(),
    };
    let surroundings = Surroundings {
        sandbox: SANDBOX,
        workspace: inputs.workspace.clone(),
        policy: Arc::clone(&policy),
        programs,
        models: proxy.models(),
        search: search.clone(),
        images: images.clone(),
        mcp: mcp.clone(),
        pulls: proxy.pulls(),
        lines,
    };
    let servers = Servers {
        proxy: proxy.servers(),
        run_dir: inputs.run_dir.clone(),
    };
    let seat = Seat::new(&inputs.session_dir);
    let launcher = Launcher {
        seat: seat.clone(),
        servers: servers.clone(),
        policy: Arc::clone(&policy),
        reach,
        folders: browser::folders(&home),
        reader: files.clone().reader(),
    };
    let browser = Browser::new(launcher, pages);
    let port = NonZeroU16::new(proxy.port())
        .ok_or_else(|| Refusal::Proxy("듣는 포트가 없습니다".to_owned()))?;
    inputs.proxy_port = port;

    let session_dir = &inputs.session_dir;
    // pi's key is the session token, and it comes in a file, not in the arguments that every
    // process of this user can list.
    let settings = |problem: io::Error| directory_problem(session_dir, problem);
    let token = proxy.token().expose_secret();
    let mut for_pi: BTreeMap<String, serde_json::Map<String, serde_json::Value>> =
        serde_json::from_str(makers::FOR_PI).map_err(|error| settings(error.into()))?;
    let provider = |maker: &Maker| {
        let mut provider = for_pi.remove(maker.id).unwrap_or_default();
        if maker.own.is_some() {
            provider = told_of(maker);
        }
        provider.insert("baseUrl".to_owned(), json!(proxy.base_url_of(maker)));
        provider.insert("apiKey".to_owned(), json!(token));
        (maker.id.to_owned(), provider.into())
    };
    let providers: serde_json::Map<_, _> = offered.into_iter().map(provider).collect();
    let models = json!({ "providers": providers }).to_string();
    let settings_file = |name: &str, content: &str| {
        let mut file = private_file(&session_dir.join(name))?;
        file.write_all(content.as_bytes())
    };
    settings_file("agent/models.json", &models).map_err(settings)?;
    // Defaults and not arguments, so that pi goes on with what the conversation has.
    let mut defaults = match (maker, &model) {
        (Some(maker), Ok(model)) => json!({ "defaultProvider": maker.id, "defaultModel": model }),
        _ => json!({}),
    };
    // pi waits for an answer for ever: a request may wait in the proxy until it fits the limit of
    // the costs, and that is no silence. The proxy ends one whose API says nothing for too long.
    if let Some(defaults) = defaults.as_object_mut() {
        defaults.insert("httpIdleTimeoutMs".to_owned(), json!(0));
    }
    if let (Some(effort), Some(defaults)) = (choice.effort, defaults.as_object_mut()) {
        defaults.insert("defaultThinkingLevel".to_owned(), json!(effort));
    }
    settings_file("agent/settings.json", &defaults.to_string()).map_err(settings)?;
    if is_apart {
        settings_file(APART, "").map_err(settings)?;
    }
    let (user, name) = author;
    let git_config = format!("{}{user}", proxy.git_config().expose_secret());
    settings_file("home/.gitconfig", &git_config).map_err(settings)?;

    let (of_files, environment) = (files.clone(), surroundings.environment());
    let environment = environment.map_err(Refusal::Harness)?;
    let given = inputs.state_dir.join(INSTRUCTIONS_GIVEN);
    let by = commits.is_ok().then_some(name);
    let began = commits.as_ref().ok().and_then(Commits::began);
    // The user's skills and commands lie where their instructions do.
    let kept_folder = own_instructions.with_file_name("");
    let problem = |error| directory_problem(session_dir, error);
    let mut writable = surroundings.writable().map_err(Refusal::Harness)?;
    // Code inside writes to the session directory too (tmp/, home/, etc.).
    writable.push(session_dir.to_path_buf());
    let of_notes = inputs.state_dir.clone();
    let names = mcp.servers.iter().map(|(name, _)| name.as_str().to_owned());
    let names: Vec<String> = names.collect();
    let (instructions, prompt, skill_arguments, no_memory, hooks, of_plugins) = part(move || {
        let (mut instructions, mut prompt) = instructions::gather(
            &of_files,
            &own_instructions,
            &given,
            &environment,
            by.as_deref(),
            began.as_deref(),
        );
        // A session goes on without them, and says so.
        let notes = memory::prompt(&of_notes);
        prompt.push_str(notes.as_deref().unwrap_or_default());
        let agents = match agents::gather(&of_files, &kept_folder, &writable) {
            Ok(agents) => agents,
            Err(error) => return Ok(Err(error)),
        };
        let found = skills::gather(&of_files, &kept_folder, &of_files.confirmed, &writable);
        Ok(found.and_then(|found| {
            instructions.skills = found.skills;
            instructions.left_out.extend(found.left_out);
            instructions.agents = agents.agents;
            instructions.left_out.extend(agents.left_out);
            let taken = Taken {
                names: found.own,
                servers: names,
                ..Taken::default()
            };
            let (hooks, plugins) = hooks::gather(&of_files, &kept_folder, &writable, &home, taken)?;
            let arguments = skills::arguments(&of_files.session_dir, &plugins)?;
            let servers = plugins.into_iter().flat_map(|plugin| plugin.servers);
            let servers: Vec<_> = servers.collect();
            Ok((instructions, prompt, arguments, notes.err(), hooks, servers))
        }))
    })
    .await?
    .map_err(problem)?;
    settings_file(PROMPT, &prompt).map_err(settings)?;
    mcp.of_plugins.get_or_init(|| of_plugins);
    if let Some(servers) = mcp.config(&proxy.base_url(), token) {
        settings_file("agent/mcp.json", &servers).map_err(settings)?;
    }

    let text = |path: PathBuf| {
        let not_text = || Refusal::Harness(format!("{} is not UTF-8", path.display()));
        path.to_str().map(str::to_owned).ok_or_else(not_text)
    };
    let mut arguments = vec![
        text(pi_cli)?,
        "--mode".to_owned(),
        "rpc".to_owned(),
        "--offline".to_owned(),
        "--no-approve".to_owned(),
        // Those that pi finds by itself. The next one is ours.
        "--no-extensions".to_owned(),
        "--extension".to_owned(),
        text(session_dir.join(EXTENSION).join("index.ts"))?,
        // `PieCrust` reads them itself, so that what the user is shown is what the model gets.
        "--no-context-files".to_owned(),
        "--append-system-prompt".to_owned(),
        text(session_dir.join(PROMPT))?,
        "--agent-dir".to_owned(),
        text(session_dir.join("agent"))?,
        "--session-dir".to_owned(),
        text(session_dir.join("sessions"))?,
        // Continues what the file holds, and makes the file if it is not there.
        "--session".to_owned(),
        text(session_dir.join(RECORD))?,
    ];
    arguments.extend(skill_arguments);
    let record = record.map(text).transpose()?;
    let helper = text(inputs.helper.clone())?;
    let https_proxy = proxy.https_proxy();
    let on = || SecretString::from("1");
    // For pi and for the shell of the terminal.
    let way_out = vec![
        // Tools read one spelling or the other. Node reads neither without the third.
        ("HTTPS_PROXY", https_proxy.clone()),
        ("https_proxy", https_proxy.clone()),
        ("NODE_USE_ENV_PROXY", on()),
        // The files of the whole machine are closed inside, and git gives up on "not
        // permitted" where it expects "not found".
        ("GIT_CONFIG_NOSYSTEM", on()),
        ("GIT_ATTR_NOSYSTEM", on()),
    ];
    let opens = shell(inputs.clone(), Arc::clone(&policy), way_out.clone());
    let terminal = Terminal::new(opens, closed);
    let of_inside = terminal.clone();

    // The probe and the start of pi block for as long as a process takes.
    let mut inside = part(move || {
        let policy = policy
            .lock()
            .map_err(|_| Refusal::Proxy("정책을 잃었습니다".to_owned()))?;
        let probe = step("start: probe of the sandbox");
        let (cleared, known) = thread::scope(|scope| {
            // In a large workspace this takes longer than the probe.
            let look = scope.spawn(|| {
                if remembered {
                    return Ok(());
                }
                let common = Some(&*inputs.git_dir);
                remember(&inputs.workspace, common, HERE.1, &inputs.session_dir)
            });
            (piecrust_sandbox::clear(&inputs, &policy), look.join())
        });
        drop(probe);
        let https_proxy = https_proxy.expose_secret();
        let for_servers = servers::environment(&inputs.session_dir, https_proxy, &policy);
        drop(policy);
        let cleared = cleared.map_err(Refusal::Sandbox)?;
        known
            .unwrap_or_else(|_| Err("도중에 끊겼습니다".to_owned()))
            .map_err(|problem| directory_problem(&inputs.workspace, problem))?;
        let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
        let way_out = way_out
            .iter()
            .map(|(name, value)| (*name, value.expose_secret()));
        let own = [("PI_OFFLINE", "1"), ("PIECRUST_INSIDE", &*helper)];
        let for_servers = for_servers.iter().map(|(name, value)| (*name, &**value));
        let environment: Vec<_> = way_out.chain(own).chain(for_servers).collect();
        // Before pi can do anything. A process that is killed later leaves it there.
        change_ports(&inputs.run_dir, |ports| {
            ports.insert(port.get());
        })
        .map_err(|error| directory_problem(&inputs.run_dir, error))?;
        // Only now: a start that was refused must not replace what was kept.
        if let Some(record) = record {
            let noted = directory.bring_record_to(&record);
            noted.map_err(|error| directory_problem(&directory.path, error))?;
        }
        let slow_end = cleared.slow_end();
        let running = cleared
            .spawn(&node, &arguments, &environment)
            .map_err(|error| Refusal::Harness(error.to_string()))?;
        directory.used = true;
        Ok(Ending(Some(Inside {
            running,
            slow_end,
            seat,
            terminal: of_inside,
            directory,
            port,
            commits,
        })))
    })
    .await?;
    let mut pipes = inside.0.as_mut().map(|inside| &mut inside.running);

    Ok(Started {
        stdin: pipes.as_mut().and_then(|pipes| pipes.stdin.take()),
        stdout: pipes.as_mut().and_then(|pipes| pipes.stdout.take()),
        stderr: pipes.as_mut().and_then(|pipes| pipes.stderr.take()),
        approvals,
        brought,
        unasked,
        costs: Some(costs),
        spending,
        opened,
        search,
        images,
        surroundings,
        files,
        points,
        instructions,
        attachments,
        terminal,
        servers,
        proxy,
        driver,
        browser,
        inside,
        uses_lfs,
        no_memory,
        model,
        chosen,
        notes,
        hooks,
        earlier: Vec::new(),
    })
}

/// What pi hears of a server that the user has written down: what every API of its kind takes, and
/// nothing that only some do. It thinks as it does by itself.
fn told_of(maker: &Maker) -> serde_json::Map<String, serde_json::Value> {
    let model = |model: &Model| {
        json!({
            "id": model.id,
            "name": model.name,
            "reasoning": false,
            "input": ["text"],
            "contextWindow": model.window,
            "maxTokens": model.longest,
            "compat": {
                "supportsStore": false,
                "supportsReasoningEffort": false,
                "supportsStrictMode": false,
                "maxTokensField": maker.way.maximum(),
            },
        })
    };
    let models: Vec<_> = maker.models.iter().map(model).collect();
    [
        ("api".to_owned(), json!("openai-completions")),
        ("models".to_owned(), models.into()),
    ]
    .into_iter()
    .collect()
}

/// The makers that the conversation may go to, and how one more gets its key.
#[derive(Clone)]
struct Opened {
    makers: Makers,
    llm_key: LlmKey,
}

impl fmt::Debug for Opened {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Opened").field(&self.makers).finish()
    }
}

impl Opened {
    async fn open(&self, maker: &'static Maker) -> Result<(), Refusal> {
        self.open_in(&self.makers, maker).await
    }

    /// Reads the key of a maker, if the conversation has none for it yet, and puts it there.
    async fn open_in(&self, makers: &Makers, maker: &'static Maker) -> Result<(), Refusal> {
        let refused = |problem: String| Refusal::Key { maker, problem };
        let key = match self.makers.key(maker) {
            Some(key) => key,
            None if maker.is_keyless() => SecretString::default(),
            None => {
                let llm_key = Arc::clone(&self.llm_key);
                let key = spawn_blocking(move || llm_key(maker)).await;
                // What a panic says is not for a screen: it happened with the key at hand.
                key.map_err(|_| refused("도중에 끊겼습니다".to_owned()))??
            }
        };
        let opened = makers.open(maker, key);
        // It is no value of a header.
        opened.map_err(|_| refused("줄 바꿈처럼 key에 있을 수 없는 글자가 있습니다".to_owned()))
    }
}

/// What a start has judged before it touches anything but its own directories.
struct Prepared {
    policy: Policy,
    inputs: Inputs,
    /// The git directory of the workspace itself, if it has one.
    own: Option<PathBuf>,
    directory: Directory,
    servers: mcp::Servers,
    apart: Option<Apart>,
}

/// What a start does up to the probe, with an empty workspace, no policy and no proxy. Leaves
/// nothing behind. `kept` and `run_dir` are those of a session.
pub(crate) fn probe(kept: &Path, run_dir: &Path, programs: Programs) -> Result<(), Refusal> {
    let name = format!("piecrust-doctor-{:016x}", RandomState::new().hash_one(0_u8));
    let base = std::env::temp_dir().join(name);
    let cleared = probe_in(&base, kept, run_dir, programs);
    drop(fs::remove_dir_all(&base));
    cleared
}

fn probe_in(base: &Path, kept: &Path, run_dir: &Path, programs: Programs) -> Result<(), Refusal> {
    let [workspace, journal] = ["workspace", "journal"].map(|part| base.join(part));
    own_directory(&workspace)?;
    own_directory(&journal)?;
    let own = Own {
        private: kept.exists().then(|| kept.to_owned()).into_iter().collect(),
        journal: journal.join("doctor"),
    };
    let state = base.join("state");
    // What dead sessions have left stays for the next start of a session.
    let (prepared, _left) = prepare(&workspace, &None, &state, run_dir, &own, programs)?;
    let Prepared {
        policy,
        mut inputs,
        directory: _unused,
        ..
    } = prepared;
    #[cfg(target_os = "linux")]
    make_directory(&inputs.git_dir)
        .map_err(|problem| directory_problem(&inputs.workspace, problem))?;
    let _proxy = no_proxy(&mut inputs).map_err(|error| Refusal::Proxy(error.to_string()))?;
    let cleared = piecrust_sandbox::clear(&inputs, &policy);
    cleared.map(drop).map_err(Refusal::Sandbox)
}

/// For a sandbox without a proxy: nobody answers at the port as long as this is held.
pub(crate) fn no_proxy(inputs: &mut Inputs) -> io::Result<TcpListener> {
    let proxy = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    inputs.proxy_port = NonZeroU16::new(proxy.local_addr()?.port()).unwrap_or(NonZeroU16::MIN);
    Ok(proxy)
}

/// What nothing inside may reach, beside the directories that every session has.
struct Own {
    private: Vec<PathBuf>,
    journal: PathBuf,
}

/// Finds and judges everything that the user's machine brings. The second value is what earlier
/// sessions have left.
fn prepare(
    workspace: &Path,
    apart: &Option<Apart>,
    state_dir: &Path,
    run_dir: &Path,
    own_files: &Own,
    programs: Programs,
) -> Result<(Prepared, Vec<Directory>), Refusal> {
    let state_dir = own_directory(state_dir)?;
    let mut policy = read_policy(&state_dir)?;
    let servers = read_servers(&state_dir)?;
    let closed = Err(HostDenial::DeniedByPolicy);
    if let Some((name, remote)) = servers
        .remote()
        .find(|(_, remote)| policy.check_host(remote.address.host()) == closed)
    {
        let host = remote.address.host();
        let problem = format!("서버 {name}: 정책의 denied_domains가 {host}를 막습니다");
        let file = state_dir.join(MCP_FILE);
        return Err(Refusal::Mcp { file, problem });
    }
    // Resolved once: the rules, the objects that are read and the way out are all about the
    // repository that is judged here.
    let unresolved =
        |_| Refusal::Sandbox(piecrust_sandbox::Refusal::Unresolved(workspace.to_owned()));
    let workspace = fs::canonicalize(workspace).map_err(unresolved)?;
    if let Some(apart) = apart {
        let moved = apart.policy_in(&workspace, &mut policy);
        moved.map_err(Refusal::Apart)?;
        #[cfg(target_os = "linux")]
        if !apart.made {
            apart.cover(&workspace, &policy).map_err(Refusal::Apart)?;
        }
    }
    let (own, git_dir) = match git_dir(&workspace)? {
        Some((own, common)) => (Some(own), common),
        None => (None, workspace.join(".git")),
    };
    let run_dir = own_directory(run_dir)?;
    let reached = [&workspace, &git_dir, &programs.pi, &programs.node];
    keep_apart(&own_files.private, &reached, &policy)?;
    // Sessions write in `run_dir`, those before this one too.
    let journal = own_files.journal.parent().map(Path::to_owned);
    let reached = [&reached[..], &[&run_dir]].concat();
    keep_apart(journal.as_slice(), &reached, &policy)?;
    let made = make(&run_dir).map_err(|error| directory_problem(&run_dir, error))?;
    let (directory, left) = made;
    fill(&directory.path, &run_dir, &state_dir)?;
    let inputs = Inputs {
        git_dir,
        workspace,
        submodules: Vec::new(),
        session_dir: directory.path.clone(),
        state_dir,
        pi: programs.pi,
        node: programs.node,
        developer_dir: programs.developer_dir,
        helper: programs.helper,
        executables: programs.executables,
        socket: directory.path.with_extension("sock"),
        run_dir,
        // The proxy's, once it listens. `check` does not look at it.
        proxy_port: NonZeroU16::MIN,
    };
    piecrust_sandbox::check(&inputs, &policy).map_err(Refusal::Sandbox)?;
    let prepared = Prepared {
        policy,
        inputs,
        own,
        directory,
        servers,
        apart: apart.clone(),
    };
    Ok((prepared, left))
}

/// Takes away the directories that dead sessions have left. Their commits go into the repositories
/// that they belong to before.
pub(crate) fn sweep(
    left: Vec<Directory>,
    developer_dir: &Path,
    helper: &Path,
) -> Result<Vec<Left>, Refusal> {
    if left.is_empty() {
        return Ok(Vec::new());
    }
    let developer_dir =
        fs::canonicalize(developer_dir).map_err(|error| directory_problem(developer_dir, error))?;
    let until = Instant::now() + SWEEP_PATIENCE;
    let mut waiting = u32::try_from(left.len()).unwrap_or(u32::MAX);
    let sweep = |old: Directory| {
        let commits = Commits::left_in(&old.path, &developer_dir, helper);
        let cut_short = commits.as_ref().ok().and_then(Option::as_ref);
        let cut_short = cut_short.map(Commits::repository);
        // None of them can use up the time of those after it.
        let now = Instant::now();
        let share = until.saturating_duration_since(now) / waiting;
        waiting -= 1;
        Left {
            cut_short,
            ..old.take_away(commits, now + share)
        }
    };
    Ok(left.into_iter().map(sweep).collect())
}

/// Puts what is kept of a conversation into the directory of the session that continues it, and
/// says whether there was one.
fn continue_record(record: &Path, session_dir: &Path) -> Result<bool, Refusal> {
    let kept = match fs::File::open(record) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        kept => kept,
    };
    kept.and_then(|mut kept| io::copy(&mut kept, &mut private_file(&session_dir.join(RECORD))?))
        .map(|_| true)
        .map_err(|error| directory_problem(record, error))
}

/// Gives the session a git directory of its own and a `git` that uses it. `own` is the
/// repository's directory, or that of a linked worktree.
fn own_git(
    own: &Path,
    inputs: &mut Inputs,
    policy: &Policy,
    is_apart: bool,
) -> Result<Result<(Commits, bool), WithoutGit>, Refusal> {
    let git_dir = inputs.git_dir.clone();
    let mut make = || {
        let developer_dir = fs::canonicalize(&inputs.developer_dir)
            .map_err(|error| format!("{}: {error}", inputs.developer_dir.display()))?;
        let host = Host::ask(&developer_dir, own, &git_dir)?;
        let stores = host.stores(policy)?;
        let session = inputs.session_dir.join(PRIVATE);
        // What the repository says of itself does not wait for the session's own.
        let asked = || beside(|| host.submodules(&inputs.workspace), || host.uses_lfs());
        let ((submodules, uses_lfs), made) = beside(asked, || {
            host.private(&session, &alternates(&git_dir, &stores), policy)?;
            if is_apart {
                let list = inputs.session_dir.join("ro/closed");
                host.leave_closed(&session, &denied_in(&inputs.workspace, policy), &list)?;
            }
            Ok::<_, Unusable>(())
        });
        made?;
        inputs.submodules = submodules?;

        let word = |path: &Path| {
            let not_text = || format!("{} is not UTF-8", path.display());
            path.to_str().map(str::to_owned).ok_or_else(not_text)
        };
        // On Linux it has the name of the workspace's.
        let named = if cfg!(target_os = "macos") {
            word(&session)?
        } else {
            String::new()
        };
        let shim = shim::text(
            &word(&git_of(&developer_dir))?,
            &word(&inputs.workspace)?,
            &named,
            &inputs.submodules,
        );
        let programs = inputs.session_dir.join("ro/bin");
        let mut private = DirBuilder::new();
        private
            .mode(0o700)
            .create(&programs)
            .and_then(|()| {
                let mut options = OpenOptions::new();
                options.write(true).create_new(true).mode(0o700);
                options.open(programs.join("git"))
            })
            .and_then(|mut file| file.write_all(shim.as_bytes()))
            .map_err(|error| format!("{}: {error}", programs.display()))?;
        let commits = Commits::new(
            host,
            &inputs.workspace,
            policy,
            &inputs.session_dir,
            stores,
            &developer_dir,
            &inputs.helper,
        )?;
        Ok((commits, uses_lfs))
    };
    match make() {
        Ok(commits) => Ok(Ok(commits)),
        Err(Unusable::Without(why)) => Ok(Err(why)),
        Err(Unusable::Broken(problem)) => Err(Refusal::Repository { git_dir, problem }),
    }
}

/// The object stores that the session's git directory borrows from, under the names that they have
/// inside.
#[cfg(target_os = "macos")]
pub(crate) fn alternates(git_dir: &Path, _stores: &[PathBuf]) -> Vec<u8> {
    [git_dir.join("objects").as_os_str().as_bytes(), b"\n"].concat()
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn alternates(_git_dir: &Path, stores: &[PathBuf]) -> Vec<u8> {
    // The first is the repository's own.
    let others = stores.iter().skip(1).map(|store| store.as_os_str());
    let all = std::iter::once(piecrust_sandbox::HOST_OBJECTS.as_ref()).chain(others);
    all.flat_map(|store| [store.as_bytes(), b"\n"].concat())
        .collect()
}

impl Started {
    /// The session directory, for [`index::Held::recover`](crate::index::Held::recover) should
    /// this process be killed.
    pub fn directory(&self) -> Option<&Path> {
        let inside = self.inside.0.as_ref()?;
        Some(&inside.directory.path)
    }

    /// Returns when the proxy, or on Linux what lies before it, takes no more connections, so the
    /// sandbox has lost its way out. End the session then.
    pub async fn way_out_lost(&self) {
        let relay = async {
            #[cfg(target_os = "linux")]
            if let Some(inside) = &self.inside.0 {
                return inside.running.way_out_lost().await;
            }
            std::future::pending().await
        };
        tokio::select! {
            () = self.proxy.stalled() => {}
            () = relay => {}
        }
    }

    /// Call it whenever pi has come to rest, before pi gets anything new to do. `ends` says what
    /// must be gone then. pi alone does not see to that on macOS when the user stops it.
    ///
    /// Fails when what watches the sandbox does not answer in time. End the session then.
    pub async fn settle(&self, ends: Settle) -> io::Result<()> {
        let Some(inside) = &self.inside.0 else {
            return Err(io::Error::other("세션이 끝났습니다"));
        };
        spawn_blocking(inside.running.settle(ends)).await?
    }

    /// Whether the session only plans from now on. When this returns with `true`, no push, new
    /// host or host command is asked about or starts any more: see [`Approvals::plan`]. No
    /// description of an image leaves any more either.
    ///
    /// That the agent changes no file is only what the extension sees to. The rules of the sandbox
    /// are fixed when it starts. Fails if the extension could not be told, and the rest holds
    /// all the same.
    pub async fn plan(&self, plans: bool) -> io::Result<()> {
        self.images.plan(plans);
        self.approvals.plan(plans).await;
        self.mark(PLANS, plans).await
    }

    /// Gives the agent the tool with which it asks a stronger model, or takes it away. Nothing is
    /// held back by that: code inside can ask any model of the chosen maker, and the limit of the
    /// costs holds for it as for the rest.
    pub async fn advice(&self, on: bool) -> io::Result<()> {
        self.mark(ADVICE, on).await
    }

    /// Makes or removes a file for the extension.
    async fn mark(&self, name: &str, there: bool) -> io::Result<()> {
        let Some(directory) = self.directory() else {
            return Err(io::Error::other("세션이 끝났습니다"));
        };
        let mark = directory.join(name);
        spawn_blocking(move || match there {
            true => fs::write(&mark, ""),
            false => fs::remove_file(&mark),
        })
        .await?
        .or_else(|error| match error.kind() {
            io::ErrorKind::NotFound if !there => Ok(()),
            _ => Err(error),
        })
    }

    /// What the model was told beside the conversation when the session began.
    pub fn instructions(&self) -> &Instructions {
        &self.instructions
    }

    /// See [`piecrust_policy::launch::Permit::slow_end`]. Tell the user when it starts.
    pub fn slow_end(&self) -> bool {
        self.inside.0.as_ref().is_some_and(|inside| inside.slow_end)
    }

    /// Why the session has no git, if it has none. Tell the user when it starts.
    pub fn without_git(&self) -> Option<&WithoutGit> {
        self.inside.0.as_ref()?.commits.as_ref().err()
    }

    /// What the sandbox opens, for the user to see.
    pub fn surroundings(&self) -> Surroundings {
        self.surroundings.clone()
    }

    /// Keeps the files that the user attaches.
    pub fn attachments(&self) -> Attachments {
        self.attachments.clone()
    }

    /// Reads the workspace for the user.
    pub fn files(&self) -> Files {
        self.files.clone()
    }

    /// Takes the files of the workspace before and after each run, if the session is kept.
    pub fn points(&self) -> Option<Points> {
        self.points.clone()
    }

    /// The notes that the user keeps for the workspace.
    pub fn notes(&self) -> Notes {
        self.notes.clone()
    }

    /// The terminal of the user. Nothing runs there until somebody opens it.
    pub fn terminal(&self) -> Terminal {
        self.terminal.clone()
    }

    /// The hooks that run in the sandbox.
    pub fn hooks(&self) -> Hooks {
        self.hooks.clone()
    }

    /// `None` if the maker of this model is open already. Else what opens it, once the user has
    /// chosen the model: it reads the key of that maker, for which the system may ask the user, so
    /// it takes any time. Never do this for what pi says of its model.
    pub fn opening(
        &self,
        model: &str,
    ) -> Option<impl Future<Output = Result<(), Refusal>> + Send + use<>> {
        let maker = makers::of(model).filter(|maker| !self.opened.makers.is_open(maker))?;
        let opened = self.opened.clone();
        Some(async move { opened.open(maker).await })
    }

    /// The user has chosen this model, and its maker is open. From now on the conversation goes
    /// there and to no other maker. With `None`, and before the first call, it goes nowhere.
    pub fn choose(&self, model: Option<&str>) {
        self.opened.makers.choose(model.and_then(makers::of));
    }

    /// `None` if [`search`](Self::search) can turn the web search on already. Else what lets it,
    /// once the user has asked for it: it reads the key of the maker that searches, for which the
    /// system may ask the user. That opens the maker to no conversation.
    pub fn opening_search(
        &self,
        by: &'static By,
    ) -> Option<impl Future<Output = Result<(), Refusal>> + Send + use<>> {
        let (search, opened) = (self.search.clone(), self.opened.clone());
        (!search.keys().is_open(by.maker)).then_some(async move {
            if search.is_lost() {
                return Err(Refusal::Searches);
            }
            opened.open_in(search.keys(), by.maker).await
        })
    }

    /// Who searches the web for the agent from now on. Only the user says so. With `None` nobody
    /// does, and a search that has left already is answered.
    pub fn search(&self, by: Option<&'static By>) {
        self.search.switch(by);
    }

    /// For the parts that the session starts.
    pub fn division(&self) -> Division {
        Division(self.spending.clone())
    }

    /// The same for the images, with [`images`](Self::images).
    pub fn opening_images(
        &self,
        by: &'static Painter,
    ) -> Option<impl Future<Output = Result<(), Refusal>> + Send + use<>> {
        let (images, opened) = (self.images.clone(), self.opened.clone());
        (!images.keys().is_open(by.maker)).then_some(async move {
            if images.is_lost() {
                return Err(Refusal::Images);
            }
            opened.open_in(images.keys(), by.maker).await
        })
    }

    /// Who makes images for the agent from now on. Only the user says so. With `None` nobody does,
    /// and one that was asked for already still comes.
    pub fn images(&self, by: Option<&'static Painter>) {
        self.images.switch(by);
    }

    /// The servers that run in the sandbox.
    pub fn servers(&self) -> Servers {
        self.servers.clone()
    }

    /// The browser, for the panel of a UI.
    pub fn panel(&self) -> Panel {
        self.browser.panel()
    }

    /// The commits of the session, if it has git. They are in the user's repository only after
    /// [`Commits::bring_out`]: call it when a turn has ended. Before a push is shown it has been
    /// called already, see [`brought`](Self::brought).
    pub fn commits(&self) -> Option<Commits> {
        self.inside.0.as_ref()?.commits.as_ref().ok().cloned()
    }

    /// Ends the session and returns when nothing of it is left: the proxy is closed, what waits
    /// for an approval or was approved is cut off, every process inside is killed, the last commits
    /// are brought out, repositories that the session has left in the workspace are disarmed, and
    /// the session directory is removed. If something of that does not work, the directory stays
    /// and the next start tries again: the second value has it all. It blocks for as long as this
    /// takes, so call it off the runtime.
    ///
    /// After [`Ended::SurvivorsPossible`] something may live on inside the sandbox. It has no
    /// proxy: no other session gets that port or that token.
    pub fn end(self) -> (Ended, Left) {
        let Self {
            stdin,
            proxy,
            driver,
            browser,
            mut inside,
            spending,
            ..
        } = self;
        drop(stdin);
        // What runs now breaks off because the session ends.
        spending.stopped();
        // First, so that whatever holds the killing up has no way out meanwhile.
        drop(proxy);
        drop(driver);
        drop(browser);
        let inside = inside.0.take();
        let ended = inside.map_or((Ended::SurvivorsPossible, Left::default()), Inside::end);
        spending.finish();
        ended
    }
}

pub(crate) fn directory_problem(path: &Path, problem: impl ToString) -> Refusal {
    Refusal::Directory {
        path: path.to_owned(),
        problem: problem.to_string(),
    }
}

/// Makes the directory if it is not there, and returns it as the disk spells it. Refuses one
/// that another user may enter.
pub(crate) fn own_directory(path: &Path) -> Result<PathBuf, Refusal> {
    let problem = |error: io::Error| directory_problem(path, error);
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(problem)?;
    let resolved = fs::canonicalize(path).map_err(problem)?;
    let found = fs::metadata(&resolved).map_err(problem)?;
    if found.mode() & 0o077 != 0 {
        return Err(directory_problem(
            path,
            "다른 사용자가 이 폴더에 들어올 수 있습니다. 이 명령으로 닫으세요: chmod 700",
        ));
    }
    Ok(resolved)
}

/// Refuses when code inside could reach one of these directories: one of the roots that the
/// sandbox opens holds it, or lies in it. `piecrust_sandbox::check` does the same for the
/// directories that it knows.
fn keep_apart(own: &[PathBuf], reached: &[&PathBuf], policy: &Policy) -> Result<(), Refusal> {
    let listed = policy.read_paths().iter().chain(policy.write_paths());
    let listed: Vec<PathBuf> = listed.map(|path| path.to_string().into()).collect();
    let roots: Vec<&PathBuf> = reached.iter().copied().chain(&listed).collect();
    for own in own {
        for root in &roots {
            // A repository that is not made yet. Its parent is judged too.
            if !root.exists() {
                continue;
            }
            let apart = holds(own, root).and_then(|holds_root| Ok(holds_root || holds(root, own)?));
            if apart.map_err(|error| directory_problem(root, error))? {
                return Err(Refusal::Private {
                    own: own.clone(),
                    reached: root.to_path_buf(),
                });
            }
        }
    }
    Ok(())
}

/// Whether `below` is `above` or lies under it. The files are compared and not the names, which
/// a disk can spell in several ways.
pub(crate) fn holds(above: &Path, below: &Path) -> io::Result<bool> {
    let identity = |path: &Path| fs::metadata(path).map(|found| (found.dev(), found.ino()));
    let above = identity(above)?;
    for ancestor in fs::canonicalize(below)?.ancestors() {
        if identity(ancestor)? == above {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Puts a file of PieCrust's own in place at once: whoever reads it finds the old content or the
/// new. Only one may do so at a time: the holder of the lock that guards the file.
pub(crate) fn replace(path: &Path, content: &mut impl Read) -> io::Result<()> {
    put(path, content, |_| Ok(()))
}

/// As [`replace`], and after it a power failure takes nothing back, as [`File::sync_all`] promises:
/// on macOS with `F_FULLFSYNC`.
pub(crate) fn replace_on_disk(path: &Path, content: &mut impl Read) -> io::Result<()> {
    put(path, content, File::sync_all)?;
    // The new name is in the folder.
    path.parent()
        .map_or(Ok(()), |folder| File::open(folder)?.sync_all())
}

fn put(
    path: &Path,
    content: &mut impl Read,
    sync: impl Fn(&File) -> io::Result<()>,
) -> io::Result<()> {
    let new = path.with_extension("new");
    match fs::remove_file(&new) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut file = private_file(&new)?;
    io::copy(content, &mut file)?;
    sync(&file)?;
    fs::rename(new, path)
}

/// Fills the directory of a new session with what the sandbox expects in it.
fn fill(directory: &Path, run_dir: &Path, state_dir: &Path) -> Result<(), Refusal> {
    let problem = |error: io::Error| directory_problem(directory, error);
    // `git init` and `git clone` fail inside, because no `.git` can be made. This is where a
    // volume of its own for `tmp` would go, a disk image mounted here, with an exception for it
    // in the profile's rule about that name: what is made there cannot be renamed or linked into
    // the workspace (`EXDEV`), and the user's git never comes upon it.
    for part in ["ro", "agent", "home", "tmp", "sessions"] {
        DirBuilder::new()
            .mode(0o700)
            .create(directory.join(part))
            .map_err(problem)?;
    }
    for (name, content) in EXTENSION_FILES {
        let path = directory.join(EXTENSION).join(name);
        let above = path.parent().unwrap_or(directory);
        let mut private = DirBuilder::new();
        let made = private.recursive(true).mode(0o700).create(above);
        made.and_then(|()| private_file(&path)?.write_all(content.as_bytes()))
            .map_err(problem)?;
    }
    if let Some((name, content)) = servers::file() {
        private_file(&directory.join(name))
            .and_then(|mut file| file.write_all(content.as_bytes()))
            .map_err(problem)?;
    }
    // What this process makes is its user's. A directory of someone else's is not ours to use.
    let owner = fs::metadata(directory).map_err(problem)?.uid();
    for own in [run_dir, state_dir] {
        if fs::metadata(own).map_err(problem)?.uid() != owner {
            return Err(directory_problem(own, "다른 사용자의 폴더입니다"));
        }
    }
    Ok(())
}

/// Makes a file that only this user can read. Fails if the name is taken.
pub(crate) fn private_file(path: &Path) -> io::Result<fs::File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

/// Flags of `open` that std has no names for.
#[cfg(target_os = "linux")]
mod flags {
    pub(crate) use piecrust_sandbox::{O_DIRECTORY, O_NOFOLLOW, O_NONBLOCK};
    /// Linux has none that goes for the whole path. There every folder of the session directory
    /// that the sandbox writes is a mount of its own, so nothing inside can put a link in its
    /// place.
    pub(crate) const O_NOFOLLOW_ANY: i32 = O_NOFOLLOW;
}
/// Flags of `open` that std has no names for, from `<sys/fcntl.h>`.
#[cfg(target_os = "macos")]
mod flags {
    pub(crate) const O_NONBLOCK: i32 = 0x4;
    pub(crate) const O_NOFOLLOW: i32 = 0x100;
    /// Fails on a link anywhere in the path, not only at its end.
    pub(crate) const O_NOFOLLOW_ANY: i32 = 0x2000_0000;
    pub(crate) const O_DIRECTORY: i32 = 0x10_0000;
}
pub(crate) use flags::{O_DIRECTORY, O_NOFOLLOW, O_NOFOLLOW_ANY, O_NONBLOCK};

/// The text of a regular file of at most `limit` bytes. Some of these files lie where code in a
/// sandbox writes, so what is judged is the file that was opened: no link is followed, and a
/// named pipe does not hold up the start.
pub(crate) fn small_text(path: &Path, limit: u64) -> io::Result<String> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK | O_NOFOLLOW)
        .open(path)?;
    text_of(file, limit)
}

/// The same of a file that is open. It must not wait for a pipe.
pub(crate) fn text_of(file: fs::File, limit: u64) -> io::Result<String> {
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("일반 파일이 아닙니다"));
    }
    let mut text = String::new();
    file.take(limit + 1).read_to_string(&mut text)?;
    if text.len() as u64 > limit {
        return Err(io::Error::other(format!("more than {limit} bytes")));
    }
    Ok(text)
}

/// Whether there is a policy file, which a start would accept, beside the MCP servers.
pub(crate) fn own_policy(state_dir: &Path) -> Result<bool, Refusal> {
    read_policy(state_dir)?;
    read_servers(state_dir)?;
    Ok(state_dir.join(POLICY_FILE).exists())
}

/// The MCP servers of this session. No file is none.
fn read_servers(state_dir: &Path) -> Result<mcp::Servers, Refusal> {
    let file = state_dir.join(MCP_FILE);
    let text = match small_text(&file, MAX_POLICY_FILE) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        read => read.map_err(|error| format!("link가 아닌 텍스트 파일이어야 합니다: {error}")),
    };
    text.and_then(|text| mcp::parse(&text).map_err(|error| error.to_string()))
        .map_err(|problem| Refusal::Mcp { file, problem })
}

/// Puts the servers of the user's own into the table of makers of this process, for as long as it
/// lives. `kept` is where everything of PieCrust stays, and no file there is no server. The error is
/// a sentence for the user, and then the table is as it was.
pub fn add_own_servers(kept: &Path) -> Result<(), String> {
    let file = kept.join(MODELS_FILE);
    let text = match small_text(&file, MAX_MODELS_FILE) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        text => text.map_err(|error| error.to_string()),
    };
    text.and_then(|text| own::add(&text).map_err(|error| error.to_string()))
        .map_err(|problem| format!("{}: {problem}", file.display()))
}

/// The policy of this session: the file as it is now, compared with the disk as it is now.
/// No file is the empty policy.
pub(crate) fn read_policy(state_dir: &Path) -> Result<Policy, Refusal> {
    let file = state_dir.join(POLICY_FILE);
    let text = match small_text(&file, MAX_POLICY_FILE) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        read => read.map_err(|error| Refusal::PolicyFile {
            file: file.clone(),
            problem: error.to_string(),
        })?,
    };
    Policy::parse(&text, HERE.0, piecrust_sandbox::on_disk)
        .map_err(|error| Refusal::Policy { file, error })
}

/// The repository of the workspace: its own directory or that of the linked worktree, and the
/// common one, both resolved. `None` if the workspace has no `.git`, or an empty folder of that
/// name, which git does not see either: a session on Linux leaves one.
///
/// `.git` is part of the workspace, so a link is not followed: it could name any repository of
/// the user, and the session's commits go into the one that is returned here.
pub(crate) fn git_dir(workspace: &Path) -> Result<Option<(PathBuf, PathBuf)>, Refusal> {
    let dot_git = workspace.join(".git");
    let found = match fs::symlink_metadata(&dot_git) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Ok(found) if found.is_dir() && is_empty(&dot_git) => return Ok(None),
        // It may have become a link since.
        Ok(found) if found.is_dir() => fs::canonicalize(&dot_git)
            .ok()
            .filter(|resolved| *resolved == dot_git)
            .map(|resolved| (resolved.clone(), resolved)),
        Ok(found) if found.is_file() => linked_worktree(&dot_git),
        _ => None,
    };
    found.map(Some).ok_or(Refusal::Git(dot_git))
}

pub(crate) fn is_empty(directory: &Path) -> bool {
    fs::read_dir(directory).is_ok_and(|mut entries| entries.next().is_none())
}

/// The repository of a linked worktree, from the worktree's `.git` file: the worktree's
/// directory in it and the common one.
///
/// The file is part of the workspace, so it may say anything. It is believed only if the
/// directory it names lies in a repository's `worktrees` and names this file in turn: only
/// who can write that repository can have made that note. The common directory is then the
/// one that holds `worktrees`, and `commondir` must say so too.
fn linked_worktree(dot_git: &Path) -> Option<(PathBuf, PathBuf)> {
    let line = |file: &Path| {
        let text = small_text(file, MAX_GIT_LINK).ok()?;
        let line = text.strip_suffix('\n').unwrap_or(&text);
        (!line.contains('\n')).then(|| line.to_owned())
    };
    let link = line(dot_git)?;
    let private = fs::canonicalize(dot_git.parent()?.join(link.strip_prefix("gitdir: ")?)).ok()?;
    let back = fs::canonicalize(private.join(line(&private.join("gitdir"))?)).ok()?;
    if back != fs::canonicalize(dot_git).ok()? {
        return None;
    }
    let worktrees = private.parent()?;
    let common = worktrees.parent()?.to_owned();
    let said = fs::canonicalize(private.join(line(&private.join("commondir"))?)).ok()?;
    (worktrees.file_name()? == "worktrees" && said == common).then_some((private, common))
}

#[cfg(test)]
mod tests {
    use piecrust_policy::makers::MAKERS;

    use super::*;

    /// The reason goes to the screen, and into the conversation that chose the model.
    #[tokio::test]
    async fn cp06_reason_for_a_key_that_opens_no_maker_shows_some_of_it() -> Result<(), Refusal> {
        let good: LlmKey = Arc::new(|_| Ok("Key42".into()));
        let broken: LlmKey = Arc::new(|_| Ok("Key42\nx-more: Key42".into()));
        // The store may do so with the key at hand.
        let panics: LlmKey = Arc::new(|_| panic!("Key42"));
        for maker in MAKERS {
            for (llm_key, why) in [
                (&broken, "줄 바꿈처럼 key에 있을 수 없는 글자가 있습니다"),
                (&panics, "도중에 끊겼습니다"),
            ] {
                let opened = Opened {
                    makers: Makers::default(),
                    llm_key: Arc::clone(llm_key),
                };
                // Those of the web search are others.
                let others = Makers::default();
                for refused in [
                    opened.open(maker).await,
                    opened.open_in(&others, maker).await,
                ] {
                    let Err(refused) = refused else {
                        return Err(Refusal::Harness("it was taken".to_owned()));
                    };
                    assert!(matches!(refused, Refusal::Key { .. }), "{refused:?}");
                    let said = format!("{refused:?} {refused}");
                    assert!(said.contains(&maker.account()), "{said}");
                    assert!(!said.contains("Key42"), "{said}");
                    // It is about this key, and in the language of the rest.
                    assert!(refused.to_string().contains(why), "{said}");
                }
                assert!(!opened.makers.is_open(maker) && !others.is_open(maker));
            }
            // The twin: one that is well.
            let opened = Opened {
                makers: Makers::default(),
                llm_key: Arc::clone(&good),
            };
            opened.open(maker).await?;
            assert!(opened.makers.is_open(maker));
        }
        Ok(())
    }
}
