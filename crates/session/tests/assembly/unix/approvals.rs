//! The user's yes and no on their way: from a real session to real UIs in other processes, and
//! back.

use std::fs;
use std::sync::{Mutex, mpsc::sync_channel};
use std::time::Duration;

use piecrust_client::approval::{Answer, Ending, Event, Question, RequestId, What};
use piecrust_client::git::Pushed;
use piecrust_client::{Command, Open, Update, connect};
use piecrust_core::{Event as CoreEvent, Session, Turn};
use piecrust_protocol::{SessionId, ToSession, ToUi};
use piecrust_testkit::{FakeGitHub, Fate, GitRequest, Place, Reply, SERVER};

use super::cp08::announced;
use super::fixture::{PATIENCE, Root, Tried, bash, check, done, output, outside, said, same};
use super::git_panel::answered;
use super::served::{COMMIT, signal};
use super::ui::{Home, Played, Raw, Ui};

/// The user may have been looking at a screen that was not true any more.
pub(crate) fn cp11_answer_goes_over_a_link_that_did_not_bring_the_question() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [])?;
    let id = SessionId::new(11);
    let played = Played::new(&home, id.clone())?;
    let question = |number| Question {
        id: RequestId {
            session: id.clone(),
            process: 1,
            number,
        },
        what: What::Host("new.example".to_owned()),
        warnings: Vec::new(),
        unknown: 0,
        unanswered: None,
        expires: 0,
        hold: Duration::ZERO,
    };
    let asks = |number| ToUi::Approval(Event::Asked(question(number)));
    let approves = |number| ToSession::Answer {
        id: question(number).id,
        unknown: 0,
        answer: Answer::Approve,
    };
    let next_is = |ui: &mut Ui, text: &str| -> Tried<ToSession> {
        ui.send(Command::Submit(text.to_owned()))?;
        Ok(ToSession::Submit(text.to_owned()))
    };

    let link = connect(home.config.clone(), Some(Open::Existing(id.to_string())));
    let mut first = played.accept()?;
    first.send(&played.whole(0, Session::default()))?;
    let mut ui = Ui::attached(link)?;
    // Nobody has asked.
    ui.answer(&question(1), Answer::Approve)?;
    first.expect(&next_is(&mut ui, "one")?)?;
    first.send(&asks(1))?;
    same("the question", ui.asked()?, question(1))?;
    // Somebody else was faster.
    first.send(&ToUi::Approval(Event::Approved(question(1).id)))?;
    ui.approval()?;
    ui.answer(&question(1), Answer::Approve)?;
    first.expect(&next_is(&mut ui, "two")?)?;
    // The twin.
    first.send(&asks(2))?;
    ui.asked()?;
    ui.answer(&question(2), Answer::Approve)?;
    first.expect(&approves(2))?;

    // The link is lost, and nobody knows whether the session process has read that.
    drop(first);
    let mut second = played.accept()?;
    ui.answer(&question(2), Answer::Approve)?;
    let next = next_is(&mut ui, "three")?;
    second.send(&played.whole(0, Session::default()))?;
    second.send(&asks(2))?;
    second.expect(&next)?;
    // It is asked again, and answered again.
    loop {
        if let Update::Attached { .. } = ui.next()? {
            break;
        }
    }
    same("the question again", ui.asked()?, question(2))?;

    // The user opens a session, the same one even, and what is on the screen still counts for
    // nothing.
    ui.send(Command::Open(Open::Existing(id.to_string())))?;
    ui.answer(&question(2), Answer::Approve)?;
    let mut third = played.accept()?;
    third.send(&played.whole(0, Session::default()))?;
    third.send(&asks(2))?;
    ui.asked()?;
    third.expect(&next_is(&mut ui, "four")?)?;
    ui.answer(&question(2), Answer::Approve)?;
    third.expect(&approves(2))?;

    // In another session a question with the same numbers waits.
    let elsewhere = SessionId::new(12);
    let other = Played::new(&home, elsewhere.clone())?;
    ui.send(Command::Open(Open::Existing(elsewhere.to_string())))?;
    let mut fourth = other.accept()?;
    fourth.send(&other.whole(0, Session::default()))?;
    let mut there = question(2);
    there.id.session = elsewhere;
    fourth.send(&ToUi::Approval(Event::Asked(there.clone())))?;
    same("the other question", ui.asked()?, there.clone())?;
    ui.answer(&question(2), Answer::Approve)?;
    fourth.expect(&next_is(&mut ui, "five")?)?;
    ui.answer(&there, Answer::Deny)?;
    fourth.expect(&ToSession::Answer {
        id: there.id,
        unknown: 0,
        answer: Answer::Deny,
    })
}

pub(crate) fn cp11_question_or_its_answer_reaches_only_some_uis() -> Tried {
    let root = Root::new()?;
    let script = "curl -s -w '%{http_connect}' https://new.example; true";
    let home = Home::new(&root, [bash(script), done()])?;
    let mut first = home.open(home.new_session())?;
    let id = first.id.clone();
    first.submit("go on")?;
    let question = first.asked()?;
    let what = What::Host("new.example".to_owned());
    same("the question", &question.what, &what)?;
    first.until_listed(&id, 1)?;

    // The only UI goes. The question waits for the next ones.
    drop(first);
    let mut second = home.open(Open::Existing(id.clone()))?;
    let mut third = home.open(Open::Existing(id.clone()))?;
    same("the second UI", second.asked()?, question.clone())?;
    same("the third UI", third.asked()?, question.clone())?;
    second.answer(&question, Answer::Deny)?;
    let (id_, ending) = (question.id, Ending::Refused);
    let ended = Event::Ended { id: id_, ending };
    same("the second UI", second.approval()?, ended.clone())?;
    same("the third UI", third.approval()?, ended)?;
    second.until_listed(&id, 0)?;
    second.until_turn(Turn::Idle)?;
    // The tunnel was refused.
    same("curl", &*output(&second.session)?, "403")?;
    second.send(Command::End)?;
    same("at the end", third.approval()?, Event::Over)?;
    third.until_turn(Turn::Ended)
}

/// How often PieCrust says this in the conversation.
fn lines(session: &Session, start: &str) -> usize {
    let told = announced(session);
    told.iter().filter(|line| line.starts_with(start)).count()
}

/// A home whose workspace is a clone of a repository on GitHub, which the policy lists.
pub(crate) struct Cloned {
    pub(crate) home: Home,
    repositories: Place,
    github: FakeGitHub,
}

impl Cloned {
    pub(crate) fn new(
        root: &Root,
        script: impl IntoIterator<Item = Reply>,
        decide: impl Fn(&GitRequest) -> Fate + Send + Sync + 'static,
    ) -> Tried<Self> {
        let home = Home::new(root, script)?;
        let repositories = Place::new(root.0.join("git"), "sha1");
        let github = FakeGitHub::start(repositories.path("server"), decide).map_err(said)?;
        home.github(&github)?;
        let workspace = home.place.path("ws");
        let server = repositories.path(SERVER).display().to_string();
        outside("/usr/bin/git", &["clone", "-q", &server, "."], &workspace)?;
        let policy = home.places.policy(&workspace);
        home.place.private(&policy.display().to_string())?;
        let listed = "git_repositories = ['github.com/owner/name']";
        fs::write(policy.join("policy.toml"), listed).map_err(said)?;
        Ok(Self {
            home,
            repositories,
            github,
        })
    }

    pub(crate) fn on_github(&self) -> String {
        self.repositories.done(SERVER, &["rev-parse", "main"])
    }

    fn at_the_user(&self) -> Tried<String> {
        let workspace = self.home.place.path("ws");
        let commit = outside("/usr/bin/git", &["rev-parse", "main"], &workspace)?;
        Ok(commit.trim().to_owned())
    }

    fn pushes(&self) -> usize {
        let requests = self.github.requests();
        requests.iter().filter(|request| is_push(request)).count()
    }
}

/// The agent makes a commit and pushes it.
fn pushes(subject: &str) -> Reply {
    let push = "git push origin main 2>&1; echo \"push $?\"";
    bash(&format!("{COMMIT} {subject}; {push}"))
}

fn is_push(request: &GitRequest) -> bool {
    request.method == "POST" && request.path.ends_with("/git-receive-pack")
}

/// The whole way: the agent's commit is in the user's repository when they are asked, another UI
/// than the first one says yes, and GitHub gets it once.
pub(crate) fn cp01_push_is_asked_about_unseen_or_lost_with_the_ui_or_sent_twice() -> Tried {
    let root = Root::new()?;
    let cloned = Cloned::new(&root, [pushes("three"), done()], |_| Fate::Answered)?;
    let old = cloned.on_github();
    same("before", cloned.at_the_user()?, old.clone())?;
    let mut first = cloned.home.open(cloned.home.new_session())?;
    let id = first.id.clone();
    first.submit("go on")?;
    let question = first.asked()?;
    let new = cloned.at_the_user()?;
    check(new != old, "the commit is not at the user", &question)?;
    let What::Push { bytes, .. } = question.what else {
        return Err(said(question));
    };
    let what = What::Push {
        repository: "github.com/owner/name".to_owned(),
        branch: "main".to_owned(),
        old: Some(old.clone()),
        new: new.clone(),
        bytes,
    };
    same("the question", &question.what, &what)?;
    let unseen = question
        .warnings
        .iter()
        .any(|line| line.contains("git log"));
    check(!unseen, "a warning", &question.warnings)?;
    same(
        "before the yes",
        (cloned.on_github(), cloned.pushes()),
        (old, 0),
    )?;

    drop(first);
    let mut second = cloned.home.open(Open::Existing(id))?;
    same("the next UI", second.asked()?, question.clone())?;
    second.answer(&question, Answer::Approve)?;
    same(
        "the yes",
        second.approval()?,
        Event::Approved(question.id.clone()),
    )?;
    let (id, ending) = (question.id, Ending::Done);
    same("the end", second.approval()?, Event::Ended { id, ending })?;
    same(
        "after it",
        (cloned.on_github(), cloned.pushes()),
        (new.clone(), 1),
    )?;
    second.until_turn(Turn::Idle)?;
    let said_inside = output(&second.session)?;
    check(said_inside.contains("push 0"), "git inside", said_inside)?;
    // The user was told of the commit, and not once more when the turn ended.
    second.end()?;
    let commit = new.get(..12).ok_or("no commit")?;
    let told = announced(&second.session);
    let told = told.iter().filter(|line| line.contains(commit)).count();
    same("lines about the commit", told, 1)?;
    // Also for a UI that comes later.
    let sent = "승인함 · git push · main · github.com/owner/name. 보냈습니다.";
    same("lines about the push", lines(&second.session, sent), 1)?;
    same("pushes", cloned.pushes(), 1)
}

/// The first questions of two sessions have the same numbers. The user says yes to the one of A,
/// a host, just when they open B, whose question is a push that no screen of theirs has shown.
pub(crate) fn cp01_yes_to_one_session_sends_the_push_of_another() -> Tried {
    let root = Root::new()?;
    let script = [
        bash("curl -s https://one.example; echo $?"),
        pushes("three"),
        done(),
        done(),
    ];
    let cloned = Cloned::new(&root, script, |_| Fate::Answered)?;
    let before = (cloned.on_github(), 0);
    let home = &cloned.home;
    let mut ui = home.open(home.new_session())?;
    let a = ui.id.clone();
    ui.submit("go on")?;
    let on_screen = ui.asked()?;
    let host = What::Host("one.example".to_owned());
    same("the question of A", &on_screen.what, &host)?;
    let mut second = home.open(home.new_session())?;
    let b = second.id.clone();
    second.submit("go on")?;
    let push = second.asked()?;
    check(
        matches!(push.what, What::Push { .. }),
        "the question of B",
        &push,
    )?;
    let numbers = |question: &Question| (question.id.process, question.id.number);
    same("the numbers", numbers(&on_screen), numbers(&push))?;
    drop(second);

    // Before the UI has heard of B, and after it has.
    ui.send(Command::Open(Open::Existing(b.clone())))?;
    ui.answer(&on_screen, Answer::Approve)?;
    same("the question in B", ui.asked()?, push.clone())?;
    ui.answer(&on_screen, Answer::Approve)?;
    // A UI that does not look what it sends where.
    let mut careless = Raw::attach(home, &b)?;
    careless.send(&ToSession::Answer {
        id: on_screen.id,
        unknown: on_screen.unknown,
        answer: Answer::Approve,
    })?;
    careless.send(&ToSession::Submit("later".to_owned()))?;
    // It has read the answer when it has taken the prompt.
    let taken = |message: &ToUi| match message {
        ToUi::Events { events, .. } => events.contains(&CoreEvent::Submit("later".to_owned())),
        _ => false,
    };
    while !taken(&careless.receive()?.ok_or("the careless UI was cut")?) {}
    // The first answer that counts is the one to this question.
    ui.answer(&push, Answer::Deny)?;
    let (id, ending) = (push.id, Ending::Refused);
    same("the end", ui.approval()?, Event::Ended { id, ending })?;
    ui.until_turn(Turn::Idle)?;
    same("GitHub", (cloned.on_github(), cloned.pushes()), before)?;
    ui.end()?;
    home.open(Open::Existing(a))?.end()
}

/// The process dies between the intent and the answer of GitHub. Nobody can know what became of
/// the push, so the user is told, and it is not done again.
pub(crate) fn cp03_killed_session_process_hides_a_push_or_repeats_it() -> Tried {
    let root = Root::new()?;
    let (tell, arrived) = sync_channel(1);
    let (go_on, gate) = sync_channel::<()>(1);
    let gate = Mutex::new(Some(gate));
    // The first turn does not come to its second answer.
    let script = [pushes("three"), pushes("four"), done()];
    let cloned = Cloned::new(&root, script, move |request| {
        // The first one lies there until the end of the test.
        let gate = gate.lock().ok().filter(|_| is_push(request));
        if let Some(gate) = gate.and_then(|mut gate| gate.take())
            && tell.send(()).is_ok()
            && gate.recv().is_err()
        {
            return Fate::Lost;
        }
        Fate::Answered
    })?;
    let id = SessionId::new(3);
    let existing = || Open::Existing(id.to_string());
    let mut process = cloned.home.serve(&id, true)?;
    let mut ui = cloned.home.open(existing())?;
    ui.submit("go on")?;
    let first = ui.asked()?;
    same("at first", first.unknown, 0)?;
    ui.answer(&first, Answer::Approve)?;
    arrived.recv_timeout(PATIENCE).map_err(said)?;
    signal(&mut process, "-KILL")?;
    drop(ui);

    let mut ui = cloned.home.open(existing())?;
    let unknown = Event::Unknown(vec![(first.id.clone(), first.what.clone())]);
    same("the next process", ui.approval()?, unknown)?;
    same("pushes", cloned.pushes(), 1)?;
    ui.submit("go on")?;
    let second = ui.asked()?;
    check(second.id != first.id, "the ID", &second.id)?;
    same("unknown results", second.unknown, 1)?;
    let unknown = "결과 알 수 없음 · git push · main · github.com/owner/name.";
    same("lines about it", lines(&ui.session, unknown), 1)?;
    ui.answer(&second, Answer::Approve)?;
    same(
        "the yes",
        ui.approval()?,
        Event::Approved(second.id.clone()),
    )?;
    let (id_, ending) = (second.id, Ending::Done);
    same("the end", ui.approval()?, Event::Ended { id: id_, ending })?;
    same("after it", cloned.on_github(), cloned.at_the_user()?)?;
    same("pushes", cloned.pushes(), 2)?;
    drop(go_on);
    ui.end()?;
    // The result stays unknown, and a third process does not say so again.
    let mut ui = cloned.home.open(existing())?;
    let Event::Unknown(unknowns) = ui.approval()? else {
        return Err("the third process does not know it".to_owned());
    };
    same("unknown results", unknowns.len(), 1)?;
    same("lines about it", lines(&ui.session, unknown), 1)?;
    // The panel for git reads all of it in the journal, and never calls the first one done.
    let ended = answered(&mut ui)?.pushes.into_iter().map(|push| push.ended);
    let expected = vec![Pushed::Done, Pushed::Unknown];
    same("the panel", ended.collect(), expected)?;
    ui.end()
}

/// What GitHub said, byte for byte, to a push with a file under `.github/workflows/` and a token
/// that may not change workflows, on 2027-01-02. It was the token of an Actions run
/// (docs/evidence, S4).
const NO_WORKFLOWS: &[u8] = b"0006\x02\x000013\x01000eunpack ok\n00b4\x0100afng refs/heads/check/\
    workflow-push-target refusing to allow a GitHub App to create or update workflow \
    `.github/workflows/piecrust-check.yml` without `workflows` permission\n0009\x0100000000";

/// The user says yes, and GitHub says no because the token may not change workflows. Everybody
/// hears GitHub's reason, nobody hears that the commit arrived, and nothing is sent again.
pub(crate) fn cp03_refusal_of_a_workflow_by_github_is_called_done_or_loses_its_reason() -> Tried {
    let root = Root::new()?;
    let write = "mkdir -p .github/workflows; \
                 echo 'on: workflow_dispatch' > .github/workflows/piecrust-check.yml; git add .github";
    let push = "git push origin main:check/workflow-push-target 2>&1; echo \"push $?\"";
    let script = [bash(&format!("{write}; {COMMIT} three; {push}")), done()];
    let cloned = Cloned::new(&root, script, |request| match is_push(request) {
        true => Fate::Refused(NO_WORKFLOWS),
        false => Fate::Answered,
    })?;
    let mut ui = cloned.home.open(cloned.home.new_session())?;
    ui.submit("go on")?;
    let question = ui.asked()?;
    ui.answer(&question, Answer::Approve)?;
    let id = question.id;
    same("the yes", ui.approval()?, Event::Approved(id.clone()))?;
    let why = "refusing to allow a GitHub App to create or update workflow \
               `.github/workflows/piecrust-check.yml` without `workflows` permission";
    let ending = Ending::Failed(why.to_owned());
    same("the end", ui.approval()?, Event::Ended { id, ending })?;
    ui.until_turn(Turn::Idle)?;
    // The agent reads what git prints.
    let inside = output(&ui.session)?;
    let rejected = format!("! [remote rejected] main -> check/workflow-push-target ({why})");
    for expected in [&*rejected, "push 1"] {
        check(inside.contains(expected), expected, &inside)?;
    }
    let failed = format!(
        "승인했지만 실패함 · git push · check/workflow-push-target · github.com/owner/name: {why}"
    );
    same("lines about it", lines(&ui.session, &failed), 1)?;
    let git = answered(&mut ui)?;
    let pushed = git.commits.iter().any(|commit| commit.pushed);
    check(!pushed, "a commit counts as pushed", &git.commits)?;
    let ended = git.pushes.into_iter().map(|push| push.ended);
    same("the panel", ended.collect(), vec![Pushed::Refused])?;
    same("pushes", cloned.pushes(), 1)?;
    ui.end()
}
