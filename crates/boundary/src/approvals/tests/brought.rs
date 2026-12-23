//! What happens to a push before anybody is asked about it: its commits go to the user.

use super::*;

/// The user looks at the commit with their own git before they approve it.
#[tokio::test]
async fn cp01_question_comes_before_the_commit_or_hides_that_it_is_missing() {
    for has_it in [true, false] {
        let outer = Outer::new(&format!("brought-{has_it}"), at_once);
        let (asked_for, mut commits) = mpsc::channel(1);
        let (gate, open) = sync_channel::<()>(1);
        let open = Mutex::new(open);
        let session = outer.bringing(Arc::new(move |commit| {
            asked_for.blocking_send(commit.to_owned()).unwrap();
            open.lock().unwrap().recv().unwrap();
            has_it
        }));
        let session = session.await;
        let mut ui = session.approvals.attach().await;
        let git = outer.git(&PUSH);
        let commit = timeout(PATIENCE, commits.recv()).await.unwrap();
        assert_eq!(commit, Some(outer.head()));
        // Meanwhile the user can be asked about something else.
        let tool = connect(&session, "new.example");
        let host = asked(&mut ui).await;
        assert_eq!(host.what, What::Host("new.example".to_owned()));
        assert_eq!(*session.approvals.waiting().borrow(), 1);
        ui.answer(host.id, 0, Answer::Deny).await;
        assert_eq!(ended(&mut ui).await, Ending::Refused);
        drop(tool);

        gate.send(()).unwrap();
        let question = asked(&mut ui).await;
        let missing = question.warnings.iter().any(|one| one == NOT_BROUGHT);
        assert_eq!(missing, !has_it, "{question:?}");
        assert_eq!(question.warnings.len(), if has_it { 3 } else { 4 });
        ui.answer(question.id, 0, Answer::Approve).await;
        assert_eq!(ended(&mut ui).await, Ending::Done);
        assert!(git.end().await.0);
        assert_eq!(outer.sent(), 1);
    }
}

/// "Stop" also reaches a push that nobody is asked about yet.
#[tokio::test]
async fn cp08_push_whose_commits_come_out_is_asked_about_after_an_abort() {
    let outer = Outer::new("brought-late", at_once);
    let (begun, mut begins) = mpsc::channel(1);
    let (gate, open) = sync_channel::<()>(1);
    let open = Mutex::new(open);
    let bring_out: BringOut = Arc::new(move |_| {
        begun.blocking_send(()).unwrap();
        open.lock().unwrap().recv().unwrap();
        true
    });
    let session = outer.bringing(bring_out).await;
    let mut ui = session.approvals.attach().await;
    let git = outer.git(&PUSH);
    timeout(PATIENCE, begins.recv()).await.unwrap().unwrap();
    session.approvals.abort().await;
    let (succeeded, said) = git.end().await;
    assert!(!succeeded && said.contains(STOPPED), "{said}");
    gate.send(()).unwrap();
    // The driver has heard of the end of it when it asks about the next.
    let git = outer.git(&PUSH);
    timeout(PATIENCE, begins.recv()).await.unwrap().unwrap();
    gate.send(()).unwrap();
    let question = asked(&mut ui).await;
    assert_eq!(question.id.number, 1, "another one was asked about before");
    session.approvals.abort().await;
    assert!(!git.end().await.0);
    assert_eq!(outer.sent(), 0);
}
