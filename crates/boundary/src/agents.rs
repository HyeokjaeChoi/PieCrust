//! The user's own agents, and who gives advice to whom (ADR 0024).
//!
//! An agent is a file of the user's in `PieCrust`'s folder. It is read out here once, when the
//! session begins: the panel shows what came of it, and the extension gets the same as a copy in
//! `ro`, which the sandbox closes for writing. A file of the workspace is what anybody who wrote
//! the repository says. It is named to the user and never used.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use piecrust_core::{FilePath, Text};
use piecrust_policy::agent::{self, Agent};
use piecrust_policy::display::quoted;
use piecrust_policy::makers::{MAKERS, advisor};
use piecrust_protocol::instructions;
use serde_json::{Map, json};

use crate::files::Files;
use crate::skills::{MOST_TEXT, Part, Why, command_file, entries, listed, mine, plain, write};

/// Where the user's own lie, in the folder of what stays.
const OWN: &str = "agents";
/// Where a repository has some for other programs.
const OF_FOLDER: [&str; 2] = [".claude/agents", ".agents/agents"];
/// Below the session directory: what the extension reads, and the prompt of each agent by its
/// number.
const LIST: &str = "ro/agents.json";
const PROMPTS: &str = "ro/agents";

/// The calling model reads the name and the description of each in every request.
const MOST_AGENTS: usize = 32;
/// Names of files of the workspace in one sentence.
const MOST_NAMED: usize = 8;
/// How long the names of the workspace may take at a start.
const READ_TIME: Duration = Duration::from_secs(5);

pub(crate) struct Given {
    pub(crate) agents: Vec<instructions::Agent>,
    /// What is there and is not given to the model, one sentence each.
    pub(crate) left_out: Vec<Text>,
}

/// Reads them and writes what the extension gets. `kept` is the folder of what stays, `writable`
/// what the sandbox may write: no agent comes from there.
pub(crate) fn gather(files: &Files, kept: &Path, writable: &[PathBuf]) -> io::Result<Given> {
    let mut left_out = Vec::new();
    let own = own(&kept.join(OWN), writable, &mut left_out);
    left_out.extend(of_folder(files));

    let prompt = |(at, agent): (usize, &Agent)| Part {
        path: format!("{at}.md"),
        runs: false,
        bytes: agent.prompt.clone().into_bytes(),
    };
    let prompts: Vec<_> = own.iter().enumerate().map(prompt).collect();
    write(&files.session_dir.join(PROMPTS), &prompts)?;
    let list = Part {
        path: LIST.to_owned(),
        runs: false,
        bytes: list(&own).to_string().into_bytes(),
    };
    write(&files.session_dir, &[list])?;

    let shown = |agent: Agent| instructions::Agent {
        name: Text::new(&agent.name),
        about: Text::new(&agent.about),
        model: agent
            .model
            .map(|(maker, id)| Text::new(&maker.name_of(&id).unwrap_or(id))),
        tools: agent.tools.iter().map(|tool| Text::new(tool)).collect(),
    };
    Ok(Given {
        agents: own.into_iter().map(shown).collect(),
        left_out,
    })
}

/// As the extension reads it. A model has the name that pi takes.
fn list(agents: &[Agent]) -> serde_json::Value {
    let agents = agents.iter().map(|agent| {
        let model = agent.model.as_ref();
        json!({
            "name": agent.name,
            "about": agent.about,
            "model": model.map(|(maker, id)| format!("{}/{id}", maker.id)),
            "tools": agent.tools,
            "changes": agent.changes(),
        })
    });
    let agents: Vec<_> = agents.collect();
    let models = MAKERS.iter().flat_map(|maker| {
        let of = |id: &str| format!("{}/{id}", maker.id);
        let row = move |asks: &str| Some((of(asks), json!(of(advisor(asks)?.id))));
        maker.models.iter().filter_map(move |model| row(model.id))
    });
    let advisors: Map<_, _> = models.collect();
    json!({ "agents": agents, "advisors": advisors })
}

fn own(folder: &Path, writable: &[PathBuf], left_out: &mut Vec<Text>) -> Vec<Agent> {
    let mut agents: Vec<Agent> = Vec::new();
    for (name, path) in entries(folder, left_out) {
        let Some(file) = name.strip_suffix(".md") else {
            continue;
        };
        let read = plain(file).and_then(|()| mine(&path, writable));
        let read = read.and_then(|real| {
            let agent = agent::read(file, &text_of(&real)?)?;
            if agents.iter().any(|other| other.name == agent.name) {
                return Err(format!("{}라는 이름이 이미 있습니다", quoted(&agent.name)));
            }
            if agents.len() == MOST_AGENTS {
                return Err(format!("에이전트는 {MOST_AGENTS}개까지만 줍니다"));
            }
            Ok(agent)
        });
        let mut say = |why: &str| {
            left_out.push(Text::new(&format!("에이전트 {}: {why}", quoted(file))));
        };
        match read {
            Ok(agent) => {
                agent.without.iter().for_each(|why| say(why));
                agents.push(agent);
            }
            Err(why) => say(&format!("주지 않았습니다. {why}")),
        }
    }
    agents
}

fn text_of(real: &Path) -> Result<String, Why> {
    let bytes = command_file(real).map_err(|error| format!("읽지 못했습니다: {error}"))?;
    if bytes.len() > MOST_TEXT {
        return Err("64 KiB보다 큽니다".to_owned());
    }
    String::from_utf8(bytes).map_err(|_| "글이 아닙니다".to_owned())
}

/// Says which ones the workspace has. The confined reader of the file panel looks for them, so no
/// link out of the workspace is followed.
fn of_folder(files: &Files) -> Option<Text> {
    let until = Instant::now() + READ_TIME;
    let there = |folder: &&str| fs::symlink_metadata(files.workspace.join(folder)).is_ok();
    let folders = OF_FOLDER.into_iter().filter(there);
    let folders: Vec<_> = folders.filter_map(FilePath::new).collect();
    if folders.is_empty() {
        return None;
    }
    let found = match listed(files, &folders, until) {
        Ok(found) => found,
        Err(why) => {
            let line = format!("이 폴더의 에이전트를 보지 못했습니다. 쓰지도 않습니다: {why}");
            return Some(Text::new(&line));
        }
    };
    let found = found.iter().map(|(path, _)| path.as_str());
    let found: Vec<_> = found.filter(|path| path.ends_with(".md")).collect();
    let named: Vec<_> = found.iter().take(MOST_NAMED).map(|it| quoted(it)).collect();
    let more = match found.len().saturating_sub(MOST_NAMED) {
        0 => String::new(),
        more => format!(" 외 {more}개"),
    };
    (!named.is_empty()).then(|| {
        Text::new(&format!(
            "이 폴더의 에이전트는 쓰지 않습니다: {}{more}. 쓰려면 읽어 본 뒤 내 에이전트 폴더에 \
             복사하세요.",
            named.join(", ")
        ))
    })
}

#[cfg(test)]
#[expect(clippy::indexing_slicing, reason = "a test may panic")]
mod tests {
    use std::hash::{BuildHasher, RandomState};
    use std::os::unix::fs::symlink;

    use super::*;

    fn folder() -> PathBuf {
        let name = format!("pc-agents-{:016x}", RandomState::new().hash_one(0_u8));
        let folder = fs::canonicalize(std::env::temp_dir()).unwrap().join(name);
        fs::create_dir_all(folder.join("agents")).unwrap();
        folder
    }

    fn file(more: &str) -> String {
        format!("---\ndescription: d\n{more}---\nDo it.\n")
    }

    fn read(root: &Path, writable: &[PathBuf]) -> (Vec<Agent>, Vec<Text>) {
        let mut left_out = Vec::new();
        let agents = own(&root.join("agents"), writable, &mut left_out);
        (agents, left_out)
    }

    #[test]
    fn cp04_agent_of_the_user_comes_from_where_the_agent_writes() {
        let root = folder();
        fs::create_dir(root.join("ws")).unwrap();
        fs::write(root.join("ws/theirs.md"), file("tools: Bash\n")).unwrap();
        fs::write(root.join("elsewhere.md"), file("")).unwrap();
        let agents = root.join("agents");
        symlink(root.join("ws/theirs.md"), agents.join("theirs.md")).unwrap();
        symlink(root.join("elsewhere.md"), agents.join("linked.md")).unwrap();
        fs::write(agents.join(".hidden.md"), file("")).unwrap();

        let (found, left_out) = read(&root, &[root.join("ws")]);
        let names: Vec<&str> = found.iter().map(|agent| agent.name.as_str()).collect();
        assert_eq!(names, ["linked"]);
        assert_eq!(left_out.len(), 1, "{left_out:?}");
        let why = left_out[0].as_str();
        assert!(why.starts_with("에이전트 \"theirs\": ") && why.contains("쓸 수 있는 곳"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cp05_agent_over_a_limit_or_unreadable_is_given_in_part_or_without_a_word() {
        let root = folder();
        let agents = root.join("agents");
        let write = |name: &str, bytes: &[u8]| fs::write(agents.join(name), bytes).unwrap();
        let large = format!("{}{}", file(""), "x".repeat(MOST_TEXT));
        write("a-large.md", large.as_bytes());
        write(
            "a-other.md",
            &[b"---\ndescription: d\n---\n", &[0xff][..]].concat(),
        );
        write("a-plain.md", b"Do it.");
        write("a-model.md", file("model: gpt-x\n").as_bytes());
        write("a-twice.md", file("name: b-00\n").as_bytes());
        write(
            "a-half.md",
            file("tools: Read, Task\ncolor: red\n").as_bytes(),
        );
        for agent in 0..MOST_AGENTS {
            write(&format!("b-{agent:02}.md"), file("").as_bytes());
        }
        let (found, left_out) = read(&root, &[]);
        assert_eq!(found.len(), MOST_AGENTS);
        assert_eq!(found[0].tools, ["read"]);
        // The first of a name counts, whatever its file is called.
        assert_eq!(found[1].name, "b-00");
        let said = |name: &str, why: &str| {
            let start = format!("에이전트 \"{name}\": ");
            let mut said = left_out.iter().map(Text::as_str);
            assert!(
                said.any(|line| line.starts_with(&start) && line.contains(why)),
                "{name}: {left_out:?}"
            );
        };
        said("a-large", "64 KiB");
        said("a-other", "글이 아닙니다");
        said("a-plain", "머리말");
        said("a-model", "gpt-x");
        said("a-half", "Task");
        said("a-half", "color");
        said("b-00", "이미 있습니다");
        said("b-31", "32개까지만");
        assert_eq!(left_out.len(), 8, "{left_out:?}");
        fs::remove_dir_all(root).unwrap();
    }

    /// The extension takes this list for true, so what is in it is held against the policy here.
    #[test]
    fn cp30_list_for_the_extension_names_a_model_of_another_maker() {
        let agent = agent::read("a", &file("model: MiniMax-M4\ntools: Read, Edit\n")).unwrap();
        let list = list(&[agent]);
        assert_eq!(
            list["agents"],
            json!([{
                "name": "a", "about": "d", "model": "minimax/MiniMax-M4",
                "tools": ["read", "edit"], "changes": true,
            }])
        );
        let advisors = list["advisors"].as_object().unwrap();
        assert!(advisors.len() > 10);
        for (asks, asked) in advisors {
            let maker = |name: &str| name.split_once('/').unwrap().0.to_owned();
            assert_eq!(maker(asks), maker(asked.as_str().unwrap()), "{asks}");
        }
        assert_eq!(
            advisors["anthropic/claude-sonnet-5-5"],
            "anthropic/claude-opus-5-5"
        );
    }
}
