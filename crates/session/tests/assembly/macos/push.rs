//! git in a whole session: the real client in the real sandbox, and git's own server outside.

use std::fs;
use std::path::Path;

use piecrust_boundary::Refusal;
use piecrust_boundary::approvals::{Answer, Ending, Event, Question, Ui, What};
use piecrust_core::Turn;
use piecrust_testkit::{FakeGitHub, Fate, Place as Repositories, SERVER};

use super::cp06::everything;
use super::fixture::{
    Open, Place, Root, Tried, bash, check, done, entries, on_runtime, output, outside, said, same,
};

const GITHUB_ADDRESS: [u8; 4] = [140, 82, 121, 3];

/// A session in a clone of a repository that its policy lists, with a commit that GitHub does
/// not have.
struct Clone {
    place: Place,
    repositories: Repositories,
    github: FakeGitHub,
}

impl Clone {
    fn new(root: &Root, script: &str) -> Tried<Self> {
        let place = Place::new(root, "a", [bash(script), done()])?;
        place.policy("git_repositories = ['github.com/owner/name']")?;
        let repositories = Repositories::new(root.0.join("git"), "sha1");
        let github = FakeGitHub::start(repositories.path("server"), |_| Fate::Answered);
        Ok(Self {
            place,
            repositories,
            github: github.map_err(said)?,
        })
    }

    async fn open(&self) -> Tried<Open> {
        let mut world = self.place.world();
        world
            .names
            .insert("github.com.".to_owned(), vec![GITHUB_ADDRESS.into()]);
        let github = (GITHUB_ADDRESS, 443).into();
        world.routes.insert(github, self.github.address());
        let mut inputs = self.place.inputs()?;
        inputs.workspace = self.repositories.path("work");
        inputs.outside = world.into();
        self.place.open_with(inputs).await
    }

    /// Where `main` is, on the server and in the workspace.
    fn main(&self) -> [String; 2] {
        [SERVER, "work"].map(|at| self.repositories.done(at, &["rev-parse", "main"]))
    }
}

pub(crate) async fn asked(ui: &mut Ui) -> Tried<Question> {
    match ui.next().await {
        Some(Event::Asked(question)) => Ok(question),
        other => Err(format!("no question but {other:?}")),
    }
}

/// The whole way: plain git inside, a question outside, and GitHub gets what was shown. The
/// user's token leaves with it and is nowhere else, not even while the push waits.
pub(crate) fn cp06_push_from_a_session_needs_no_yes_or_shows_the_git_token() -> Tried {
    let root = Root::new()?;
    let script = "env; cat ~/.gitconfig; git fetch origin 2>&1; echo \"fetch $?\"
        git log -1 --format=%H origin/main; git push origin main 2>&1; echo \"push $?\"";
    let clone = Clone::new(&root, script)?;
    let [old, new] = clone.main();
    on_runtime(async {
        let open = clone.open().await?;
        let mut ui = open.handle.approvals().attach().await;
        open.submit("go on").await?;
        let question = asked(&mut ui).await?;
        let What::Push { bytes, .. } = question.what else {
            return Err(format!("{question:?}"));
        };
        let expected = What::Push {
            repository: "github.com/owner/name".to_owned(),
            branch: "main".to_owned(),
            old: Some(old.clone()),
            new: new.clone(),
            bytes,
        };
        same("the question", &question.what, &expected)?;
        same("before the yes", clone.main(), [old.clone(), new.clone()])?;
        let mut seen = look(&clone, &open)?;

        ui.answer(question.id, question.unknown, Answer::Approve)
            .await;
        let events = [ui.next().await, ui.next().await];
        let (id, ending) = (question.id, Ending::Done);
        let expected = [Event::Approved(id), Event::Ended { id, ending }];
        same("events", &events, &expected.map(Some))?;
        same("after the yes", clone.main(), [new.clone(), new.clone()])?;
        let session = open.until(Turn::Idle).await?;
        let said_inside = output(&session)?;
        let fetched = format!("fetch 0\n{old}\n");
        for expected in [&*fetched, "waits for your approval", "push 0"] {
            check(said_inside.contains(expected), expected, &said_inside)?;
        }

        seen.extend(look(&clone, &open)?);
        seen.push(("what git said", said_inside));
        seen.push(("what the user sees", format!("{question:?} {events:?}")));
        let requests = clone.github.requests();
        check(requests.len() > 3, "requests of git", &requests)?;
        for request in &requests {
            // The twin: it was in use all the time.
            let sent = request.header("authorization").unwrap_or_default();
            let encoded = sent.strip_prefix("Basic ").ok_or("no credential")?;
            for (what, text) in &seen {
                let has = text.contains(&clone.place.git_token) || text.contains(encoded);
                check(!has, "the git token is in", what)?;
            }
        }
        open.end().await.map(drop)
    })
}

/// Every place where the token could turn up.
fn look(clone: &Clone, open: &Open) -> Tried<Vec<(&'static str, String)>> {
    let mut files = String::new();
    let work = clone.repositories.path("work");
    for path in [&open.directory, &work, &clone.place.path("s")] {
        for file in everything(path)?.iter().filter(|path| path.is_file()) {
            files.push_str(&String::from_utf8_lossy(&fs::read(file).map_err(said)?));
        }
    }
    check(files.contains(&open.token), "the search misses", "a token")?;
    let processes = outside("/bin/ps", &["-axEww", "-o", "command"], Path::new("/"))?;
    Ok(vec![
        ("the files of the session", files),
        ("arguments and environments of all processes", processes),
    ])
}

/// "Stop" reaches a push that waits too. Nothing of it is left, and it cannot be approved.
pub(crate) fn cp08_push_waits_on_after_an_abort() -> Tried {
    let root = Root::new()?;
    let clone = Clone::new(&root, "git push origin main")?;
    let before = clone.main();
    on_runtime(async {
        let open = clone.open().await?;
        let mut ui = open.handle.approvals().attach().await;
        open.submit("go on").await?;
        let id = asked(&mut ui).await?.id;
        open.handle.abort().await;
        let ending = Ending::Aborted;
        same("event", ui.next().await, Some(Event::Ended { id, ending }))?;
        open.until(Turn::Idle).await?;
        ui.answer(id, 0, Answer::Approve).await;
        open.end().await?;
        same("after the end", ui.next().await, None)?;
        same("the repositories", clone.main(), before)
    })
}

/// `piecrust-session` with a prompt and no UI refuses, and says what.
pub(crate) fn cp02_push_without_anybody_to_ask_is_sent_or_waits() -> Tried {
    let root = Root::new()?;
    let clone = Clone::new(&root, "git push origin main")?;
    let before = clone.main();
    on_runtime(async {
        let open = clone.open().await?;
        let mut out = Vec::new();
        piecrust_session::one_turn(&open.handle, "go on".to_owned(), &mut out)
            .await
            .map_err(said)?;
        let out = String::from_utf8(out).map_err(said)?;
        for expected in [
            "! refused, because nobody can be asked here: git push to github.com/owner/name, main",
            "the user refused it",
        ] {
            check(out.contains(expected), expected, &out)?;
        }
        open.end().await?;
        same("the repositories", clone.main(), before)
    })
}

/// A journal that cannot be read may hide a push whose result nobody knows.
pub(crate) fn cp03_session_starts_without_knowing_what_was_done() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [])?;
    place.private("s")?;
    let damaged = "not a journal\nat all\n";
    fs::write(place.path("s/approvals"), damaged).map_err(said)?;
    on_runtime(async {
        let mut inputs = place.inputs()?;
        inputs.journal = place.path("s/approvals");
        let refused = piecrust_boundary::start(inputs).await;
        let refusal = refused.err().ok_or("the session started")?.refusal;
        let told = refusal.to_string();
        let named = told.contains(&place.text("s/approvals"));
        let is_ours = matches!(refusal, Refusal::Approvals { .. });
        check(named && is_ours, "the refusal", told)
    })?;
    same("what is left", entries(&place.path("r"))?, vec![])?;
    let after = fs::read_to_string(place.path("s/approvals")).map_err(said)?;
    same("the journal", &*after, damaged)
}
