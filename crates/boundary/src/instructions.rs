//! What the model is told beside the conversation. The session process reads the instruction files
//! and hands pi one file of its own with all of it, in place of what pi would load by itself: what
//! the user is shown is then what the model got.
//!
//! The workspace's file is read by the confined reader of the file panel, so a link out of the
//! workspace gives nothing and neither does a file that the sandbox may not read. Only the
//! workspace itself is looked at. pi would also take those of the folders above it, which the
//! sandbox closes.

use std::fs;
use std::io::{self, Read};
use std::path::Path;
use std::time::Duration;

use piecrust_core::{FilePath, Text};
use piecrust_protocol::Environment;
use piecrust_protocol::files::File;
use piecrust_protocol::instructions::{Change, Instruction, Instructions, Origin};
use serde::{Deserialize, Serialize};

use crate::files::{Files, shown};

/// The names that pi 1.10.0 takes, the first that is there.
const NAMES: [&str; 5] = [
    "AGENTS.override.md",
    "AGENTS.md",
    "AGENTS.MD",
    "CLAUDE.md",
    "CLAUDE.MD",
];
/// The user's own file, in the folder where `PieCrust` keeps what stays.
const OWN_NAME: &str = "AGENTS.md";
/// Bytes of one file that the model gets.
const MOST: usize = 64 << 10;
/// Lines of one version times lines of the other that are compared one by one.
const MOST_COMPARED: usize = 4 << 20;
const READ_TIME: Duration = Duration::from_secs(5);

/// What the last session of the workspace got, one file of each origin at most.
#[derive(Default, Serialize, Deserialize)]
struct Last {
    files: Vec<(Origin, Text, Text)>,
}

/// One file as it is now.
struct Found {
    name: Text,
    text: Text,
    cut: Option<Text>,
}

/// `Err` says why a file that is there is not given to the model.
type Looked = Result<Option<Found>, String>;

/// Reads the files, and notes in `last` what the model gets. Returns what the user is shown, and
/// the text for pi. Blocks for a few seconds at most.
pub(crate) fn gather(
    files: &Files,
    own_file: &Path,
    last: &Path,
    environment: &Environment,
    commits_by: Option<&str>,
    began: Option<&str>,
) -> (Instructions, String) {
    let looked = [
        (Origin::User, user_file(own_file)),
        (Origin::Folder, folder_file(files)),
    ];
    // Without a note of an earlier session, nothing is new.
    let before: Option<Last> = fs::read(last)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let mut now = Last::default();
    let mut said = Instructions {
        own: Text::new(&about(environment, commits_by, began)),
        ..Instructions::default()
    };
    let mut prompt = said.own.as_str().to_owned();
    for (origin, looked) in looked {
        let earlier = before
            .as_ref()
            .and_then(|last| last.files.iter().find(|(was, ..)| *was == origin));
        let found = match looked {
            Ok(found) => found,
            Err(why) => {
                said.left_out.push(Text::new(&why));
                // Not read is not gone.
                now.files.extend(earlier.cloned());
                continue;
            }
        };
        let Some(Found { name, text, cut }) = found else {
            if let Some((_, name, _)) = earlier {
                said.files.push(Instruction {
                    origin,
                    name: name.clone(),
                    text: Text::default(),
                    cut: None,
                    change: Change::Gone,
                });
            }
            continue;
        };
        let change = match earlier {
            Some((_, was, old)) if *was == name && *old == text => Change::Same,
            Some((_, _, old)) => {
                Change::Changed(Text::new(&changed_lines(old.as_str(), text.as_str())))
            }
            None if before.is_some() => Change::New,
            None => Change::Same,
        };
        let whose = match origin {
            Origin::User => "the user's own, for every session",
            Origin::Folder => "in the workspace",
        };
        prompt.push_str(&format!(
            "\n\n# Instructions: {} ({whose})\n\n{}",
            name.as_str(),
            text.as_str()
        ));
        now.files.push((origin, name.clone(), text.clone()));
        said.files.push(Instruction {
            origin,
            name,
            text,
            cut,
            change,
        });
    }
    // Another session of the workspace may write it at the same moment. Then one of the two is
    // kept, or for once none.
    if let Ok(json) = serde_json::to_vec(&now) {
        drop(crate::start::replace(last, &mut json.as_slice()));
    }
    (said, prompt)
}

/// The user's own file. A link is followed: nobody but the user writes there.
fn user_file(path: &Path) -> Looked {
    let problem = |error: io::Error| format!("내 전역 지침을 읽지 못했습니다: {error}");
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(problem(error)),
    };
    let about = file.metadata().map_err(problem)?;
    if !about.is_file() {
        return Err(problem(io::Error::other("일반 파일이 아닙니다")));
    }
    let mut bytes = Vec::new();
    let room = MOST as u64 + 1;
    file.take(room).read_to_end(&mut bytes).map_err(problem)?;
    let size = about.len().max(bytes.len() as u64);
    given(OWN_NAME, shown(&bytes, size))
}

fn folder_file(files: &Files) -> Looked {
    let there = |name: &&str| fs::symlink_metadata(files.workspace.join(name)).is_ok();
    let Some(name) = NAMES.into_iter().find(there) else {
        return Ok(None);
    };
    let read = |path: &str| {
        let path = FilePath::new(path).ok_or_else(|| "워크스페이스 밖을 가리킵니다".to_owned())?;
        files.file(&path, READ_TIME)
    };
    let problem = |why: String| format!("{name}을 읽지 못했습니다: {why}");
    let mut file = read(name).map_err(problem)?;
    // One link within the workspace, as `CLAUDE.md` often is. The reader follows none itself.
    if let File::Link(target) = &file {
        let target = target.as_str();
        file = read(target.strip_prefix("./").unwrap_or(target)).map_err(problem)?;
    }
    given(name, file)
}

/// What of a file the model gets.
fn given(name: &str, file: File) -> Looked {
    let not = |why: &str| Err(format!("{name}: {why}"));
    let (text, cut) = match file {
        File::Text { text, cut } => (text, cut),
        File::Binary(_) => return not("글이 아닌 파일이라 주지 않았습니다"),
        File::Link(_) | File::Other => return not("일반 파일이 아니라 주지 않았습니다"),
    };
    let whole = text.as_str();
    let (text, cut) = match whole.split_at_checked(whole.floor_char_boundary(MOST)) {
        Some((first, rest)) if !rest.is_empty() => {
            let end = first.rfind('\n').map_or(first.len(), |end| end + 1);
            let first = first.get(..end).unwrap_or(first);
            let cut = Text::new("파일이 커서 처음 64 KiB까지만 주었습니다");
            (Text::new(first), Some(cut))
        }
        _ => (text, cut),
    };
    Ok(Some(Found {
        name: Text::new(name),
        text,
        cut,
    }))
}

/// The lines that are gone and that came, in the order of the file, with `…` between two places.
fn changed_lines(old: &str, new: &str) -> String {
    let old: Vec<&str> = old.lines().collect();
    let new: Vec<&str> = new.lines().collect();
    let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let rest = |lines: &[_]| lines.get(start..).unwrap_or_default().to_vec();
    let (old, new): (Vec<&str>, Vec<&str>) = (rest(&old), rest(&new));
    let same = old.iter().rev().zip(new.iter().rev());
    let end = same.take_while(|(a, b)| a == b).count();
    let old = old.get(..old.len() - end).unwrap_or_default();
    let new = new.get(..new.len() - end).unwrap_or_default();

    // The longest run of lines that both have, from each pair of places to the end.
    let width = new.len() + 1;
    let compared = (old.len() + 1).saturating_mul(width) <= MOST_COMPARED;
    let mut common = vec![0_u32; if compared { (old.len() + 1) * width } else { 0 }];
    let longest = |common: &[u32], a: usize, b: usize| {
        let cell = common.get(a * width + b);
        cell.copied().unwrap_or_default()
    };
    if compared {
        for (a, one) in old.iter().enumerate().rev() {
            for (b, other) in new.iter().enumerate().rev() {
                let run = if one == other {
                    longest(&common, a + 1, b + 1) + 1
                } else {
                    longest(&common, a + 1, b).max(longest(&common, a, b + 1))
                };
                if let Some(cell) = common.get_mut(a * width + b) {
                    *cell = run;
                }
            }
        }
    }
    let (mut a, mut b) = (0, 0);
    let mut out = String::new();
    let mut apart = false;
    loop {
        let (mark, line) = match (old.get(a), new.get(b)) {
            (Some(one), Some(other)) if compared && one == other => {
                (a, b) = (a + 1, b + 1);
                apart = !out.is_empty();
                continue;
            }
            (Some(one), other)
                if other.is_none()
                    || !compared
                    || longest(&common, a + 1, b) >= longest(&common, a, b + 1) =>
            {
                a += 1;
                ("- ", one)
            }
            (_, Some(other)) => {
                b += 1;
                ("+ ", other)
            }
            _ => break,
        };
        if apart {
            out.push_str("…\n");
            apart = false;
        }
        out.push_str(mark);
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// What `PieCrust` says to the model about this session, from the rules that hold it.
fn about(environment: &Environment, commits_by: Option<&str>, began: Option<&str>) -> String {
    let began = began.map_or_else(String::new, |commit| {
        format!(
            "\n- This session began at commit {commit}. `git diff {commit}` shows what has changed \
             since, committed or not; new files show in `git status`."
        )
    });
    // The name is the user's own setting, without what a commit cannot hold.
    let commits = commits_by.map_or_else(String::new, |name| {
        format!("\n- Your commits carry the user's git name, {name}. Do not set another author.")
    });
    let list = |values: &[Text], none: &str| {
        let values: Vec<&str> = values.iter().map(Text::as_str).collect();
        match values.is_empty() {
            true => none.to_owned(),
            false => values.join(", "),
        }
    };
    let mut ports = environment.ports.iter().map(u16::to_string);
    let ports = ports.next().map_or_else(String::new, |first| {
        let all = ports.fold(first, |all, port| format!("{all}, {port}"));
        format!("\n- Of this computer you reach these ports on 127.0.0.1: {all}.")
    });
    // The hosts of macOS let only Node listen, by the file that it loads first.
    let servers = if cfg!(target_os = "macos") {
        "Node servers can listen on localhost. Other servers (Python, Go, esbuild --serve, workerd) \
cannot on this system. Call them as localhost, not 127.0.0.1. If Next.js fails with \"binding to a \
port\", use `next dev --webpack` and `next build --webpack`. If you set NODE_OPTIONS yourself, keep \
its present value.\n- "
    } else {
        ""
    };
    format!(
        "# Where you work (from PieCrust)

You run in a sandbox on the user's computer. What it closes stays closed; do not look for a way \
around it.
- Workspace: {workspace}. You can also write: {write}. You can also read: {read}. `.env` files and \
the user's other files are closed.
- The network goes through a proxy. Hosts open without asking: {domains}. Any other host asks the \
user, and the connection waits for the answer.
- git reaches only these repositories: {repositories}. A push asks the user and waits.
- For what the sandbox cannot do, such as docker, use the host_command tool. It asks every time.
- An answer can take long. A refusal or no answer means no: do not ask for the same again.
- {servers}The user sees the servers that you start in a list and can open one in their own browser; \
you cannot do that for them.
- git LFS does not work here.{commits}{began}{ports}
- A command that takes long, such as a build or a watcher, goes into the background with the \
job_start tool. It ends with the session.",
        workspace = environment.workspace.as_str(),
        write = list(&environment.write, "nothing else"),
        read = list(&environment.read, "nothing else of the user's"),
        domains = list(&environment.domains, "none"),
        repositories = list(&environment.repositories, "none"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cp12_model_is_told_another_name_than_that_of_its_commits() {
        let environment = piecrust_testkit::fixtures::environment();
        let said = about(&environment, Some("Kim"), Some("abc123"));
        assert!(said.contains("git name, Kim.") && said.contains("job_start"));
        assert!(said.contains("git diff abc123"));
        let said = about(&environment, None, None);
        assert!(!said.contains("git name") && !said.contains("began at"));
    }

    #[test]
    fn cp12_model_is_told_another_thing_of_servers_than_holds() {
        let said = about(&piecrust_testkit::fixtures::environment(), None, None);
        assert!(
            said.contains("The user sees the servers that you start in a list"),
            "{said}"
        );
        let node_only = [
            "Node servers can listen on localhost.",
            "workerd) cannot on this system.",
            "as localhost, not 127.0.0.1.",
            "`next dev --webpack`",
            "If you set NODE_OPTIONS yourself",
        ];
        for words in node_only {
            assert_eq!(
                said.contains(words),
                cfg!(target_os = "macos"),
                "{words}: {said}"
            );
        }
        // What held before there was a list of servers.
        assert!(
            !said.contains("start none") && !said.contains("not by the user"),
            "{said}"
        );
    }

    #[test]
    fn cp12_changed_lines_of_a_file_are_shown_as_others() {
        let changed = changed_lines("a\nb\nc\nd\ne\n", "a\nB\nc\nd\nf\ne\n");
        assert_eq!(changed, "- b\n+ B\n…\n+ f\n");
        assert_eq!(changed_lines("a\n", "a\n"), "");
        assert_eq!(changed_lines("", "x\ny\n"), "+ x\n+ y\n");
        assert_eq!(changed_lines("x\ny\n", ""), "- x\n- y\n");
        // Too large to compare line by line: all that differ.
        let old = "o\n".repeat(3000);
        let new = "n\n".repeat(3000);
        let changed = changed_lines(&old, &new);
        assert_eq!(changed, "- o\n".repeat(3000) + &"+ n\n".repeat(3000));
    }
}
