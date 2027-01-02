//! Pull requests in a whole session: the agent pushes, and the user opens one and reads its CI.

use std::fs::{self, Permissions};
use std::net::SocketAddr;
use std::os::unix::fs::PermissionsExt;

use piecrust_boundary::approvals::{Answer, Event};
use piecrust_core::{Text, Turn};
use piecrust_protocol::pull::{Checks, Form, Mark, Opening, PullAsk, PullFound, Trouble, Wanted};
use piecrust_protocol::{Ask, Found};
use piecrust_proxy::Fake;
use piecrust_testkit::{FakeApi, Fate, GitRequest};

use super::fixture::{Open, Root, Tried, check, on_runtime, output, said, same};
use super::push::{Clone, asked};

const API: &str = "api.github.com";
const API_ADDRESS: [u8; 4] = [140, 82, 121, 6];
const LOGS_ADDRESS: [u8; 4] = [20, 60, 1, 1];

/// The world has this API of GitHub in it, with the place of its logs.
fn with_api(mut world: Fake, api: SocketAddr) -> Fake {
    for (host, address) in FakeApi::HOSTS.into_iter().zip([API_ADDRESS, LOGS_ADDRESS]) {
        world.names.insert(format!("{host}."), vec![address.into()]);
        world.routes.insert((address, 443).into(), api);
    }
    world
}

async fn find(open: &Open, asked: PullAsk) -> Tried<PullFound> {
    match open.handle.find(&Ask::Pull(asked)).await {
        Found::Pull(found) => Ok(found),
        other => Err(said(other)),
    }
}

async fn form(open: &Open, branch: &str) -> Tried<Result<Box<Form>, Trouble>> {
    let asked = PullAsk::Form {
        repository: Text::new("github.com/owner/name"),
        branch: Text::new(branch),
    };
    match find(open, asked).await? {
        PullFound::Form(form) => Ok(form),
        other => Err(said(other)),
    }
}

async fn send(open: &Open, form: &Form) -> Tried<Opening> {
    let wanted = Wanted {
        form: form.id.clone(),
        base: form.base.as_str().to_owned(),
        title: "Fix it".to_owned(),
        body: "one\ntwo".to_owned(),
        draft: true,
    };
    match find(open, PullAsk::Open(Box::new(wanted))).await? {
        PullFound::Open(opening) => Ok(opening),
        other => Err(said(other)),
    }
}

async fn checks(open: &Open) -> Tried<Checks> {
    let asked = PullAsk::Checks {
        repository: Text::new("github.com/owner/name"),
        branch: Text::new("fix"),
        pressed: true,
    };
    match find(open, asked).await? {
        PullFound::Checks(Ok(checks)) => Ok(*checks),
        other => Err(said(other)),
    }
}

/// How often a pull request was sent.
fn sent(api: &FakeApi) -> Vec<GitRequest> {
    let mut requests = api.requests();
    requests.retain(|request| request.method == "POST");
    requests
}

/// Only what GitHub took from this session after the user's yes counts, and the conversation says
/// what goes out before it does. The token goes to the API and not to the logs.
pub(crate) fn cp33_pull_request_from_a_session_needs_no_push_or_is_not_told() -> Tried {
    let root = Root::new()?;
    let script = "git push origin main:denied 2>&1; git push origin main:no 2>&1; git push origin main:fix 2>&1; echo \"push $?\"
        for way in '' \"--noproxy *\"; do
            curl -s -m 5 -o /dev/null -w '%{http_code}\\n' $way https://api.github.com/repos/owner/name
        done";
    let clone = Clone::new(&root, script)?;
    // GitHub refuses a push that the user has approved.
    let hook = clone
        .repositories
        .path("server/owner/name.git/hooks/update");
    fs::create_dir_all(hook.with_file_name("")).map_err(said)?;
    fs::write(&hook, "#!/bin/sh\n[ \"$1\" != refs/heads/no ]\n").map_err(said)?;
    fs::set_permissions(&hook, Permissions::from_mode(0o700)).map_err(said)?;
    let api = FakeApi::start(clone.repositories.path("server"), |_| Fate::Answered);
    let api = api.map_err(said)?;
    on_runtime(async {
        let open = clone
            .open_in(with_api(clone.place.world(), api.address()))
            .await?;
        let mut ui = open.handle.approvals().attach().await;
        check(form(&open, "fix").await?.is_err(), "before a push", ())?;
        open.submit("go on").await?;
        for answer in [Answer::Deny, Answer::Approve, Answer::Approve] {
            let question = asked(&mut ui).await?;
            ui.answer(question.id, question.unknown, answer).await;
            while !matches!(ui.next().await, Some(Event::Ended { .. })) {}
        }
        let session = open.until(Turn::Idle).await?;
        let inside = output(&session)?;
        check(inside.contains("push 0"), "the push", &inside)?;
        check(!inside.contains("200"), "the API from inside", &inside)?;
        for branch in ["denied", "no", "main", "fix2"] {
            let refused = form(&open, branch).await?;
            check(
                refused.is_err(),
                "a branch without a push",
                (branch, refused),
            )?;
        }
        same("requests without the user", api.requests().len(), 0)?;

        let form = form(&open, "fix").await?.map_err(said)?;
        same(
            "base and place",
            (form.base.as_str(), &form.pushed),
            ("main", &None),
        )?;
        let opening = send(&open, &form).await?;
        let Opening::Opened { pull, moved: false } = &opening else {
            return Err(said(opening));
        };
        same("page", &*pull.page, "https://github.com/owner/name/pull/1")?;
        same("once more", &send(&open, &form).await?, &opening)?;
        let requests = sent(&api);
        let [request] = &*requests else {
            return Err(said(requests));
        };
        let body =
            r#"{"title":"Fix it","head":"fix","base":"main","body":"one\ntwo","draft":true}"#;
        same(
            "what was sent",
            String::from_utf8_lossy(&request.body).as_ref(),
            body,
        )?;
        let line = "PR을 여는 요청을 보냅니다 · github.com/owner/name, fix → main: \"Fix it\"";
        let session = open.handle.session().borrow().clone();
        let told = said(&session).contains(&line.replace('"', "\\\""));
        check(told, "the line in the conversation", &session)?;

        let checks = checks(&open).await?;
        let actions = checks.actions.map_err(said)?;
        let line = "GitHub Actions 1개 실패. 다른 앱의 check는 여기에 나오지 않습니다";
        same("the checks", actions.line.as_str(), line)?;
        let [run] = &*actions.runs else {
            return Err(said(actions));
        };
        let failed = run.failed.as_ref().map_err(said)?;
        same("the run", (run.mark, failed.len()), (Mark::Bad, 1))?;
        same(
            "the pull request",
            checks.open.map_err(said)?.as_ref(),
            Some(pull),
        )?;
        let asked = PullAsk::Log {
            repository: Text::new("github.com/owner/name"),
            branch: Text::new("fix"),
            job: failed.first().ok_or("no job")?.id,
        };
        let PullFound::Log(Ok(log)) = find(&open, asked).await? else {
            return Err("no log".to_owned());
        };
        check(log.contains(FakeApi::LOG), "the log", &log)?;

        let bearer = format!("Bearer {}", clone.place.git_token);
        for request in api.requests() {
            let of_api = request.header("host") == Some(API);
            let has_it = request.header("authorization") == Some(&*bearer);
            check(of_api == has_it, "the token", &request)?;
        }
        open.end().await.map(drop)
    })
}

/// GitHub opens it and the answer is lost. The user hears that nobody knows, or that it is there,
/// and it is not sent again.
pub(crate) fn cp33_lost_answer_reaches_the_user_as_a_refusal() -> Tried {
    let root = Root::new()?;
    let clone = Clone::new(&root, "git push origin main:fix")?;
    let decide = |request: &GitRequest| match &*request.method {
        "POST" => Fate::Lost,
        _ => Fate::Answered,
    };
    let api = FakeApi::start(clone.repositories.path("server"), decide).map_err(said)?;
    on_runtime(async {
        let open = clone
            .open_in(with_api(clone.place.world(), api.address()))
            .await?;
        let mut ui = open.handle.approvals().attach().await;
        open.submit("go on").await?;
        let question = asked(&mut ui).await?;
        ui.answer(question.id, question.unknown, Answer::Approve)
            .await;
        open.until(Turn::Idle).await?;
        let form = form(&open, "fix").await?.map_err(said)?;
        for _ in 0..2 {
            let opening = send(&open, &form).await?;
            check(matches!(opening, Opening::Opened { .. }), "opened", opening)?;
        }
        same("sent", sent(&api).len(), 1)?;
        open.end().await.map(drop)
    })
}
