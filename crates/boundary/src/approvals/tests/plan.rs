//! Nothing leaves while the session only plans, whatever the extension inside does about it.

use super::commands::{BODY, install, told, wants};
use super::*;

#[tokio::test]
async fn cp19_push_host_or_command_is_asked_about_while_the_session_only_plans() {
    let outer = Outer::new("plan", at_once);
    install(&outer);
    let session = outer.session().await;
    let mut ui = session.approvals.attach().await;
    // Opened before, by the user and by the policy.
    let opened = connect(&session, "new.example");
    let question = asked(&mut ui).await;
    ui.answer(question.id, 0, Answer::Approve).await;
    assert_eq!(refusal(opened).await, None);
    drop(heard(&mut ui, &session.approvals).await);

    // One waits for the user already. A yes that comes now is too late.
    let waits = wants(&session, BODY);
    let question = asked(&mut ui).await;
    session.approvals.plan(true).await;
    ui.answer(question.id, 0, Answer::Approve).await;
    assert_eq!(ended(&mut ui).await, Ending::Aborted);
    assert!(told(waits).await.1.contains(STOPPED));

    let (failed, text) = told(wants(&session, BODY)).await;
    assert!(failed && text.contains(PLANS), "{text}");
    let refused = refusal(connect(&session, "other.example")).await;
    assert!(refused.unwrap().contains(PLANS));
    let (succeeded, said) = outer.git(&PUSH).end().await;
    assert!(!succeeded && said.contains("plan mode"), "{said}");
    assert_eq!((outer.sent(), outer.ran()), (0, String::new()));
    // Nobody was asked, and what was open stays so.
    assert_eq!(heard(&mut ui, &session.approvals).await, []);
    for host in ["new.example", "open.example"] {
        assert_eq!(refusal(connect(&session, host)).await, None, "{host}");
    }

    // It is asked about again, and none of it was a no of the user.
    session.approvals.plan(false).await;
    let _tool = connect(&session, "other.example");
    assert_eq!(
        asked(&mut ui).await.what,
        What::Host("other.example".into())
    );
}

/// The commit is still on its way out when the user switches the mode on.
#[tokio::test]
async fn cp19_push_that_nobody_saw_is_asked_about_after_the_switch() {
    let outer = Outer::new("plan-late", at_once);
    let (go, wait) = sync_channel::<()>(0);
    let wait = Mutex::new(wait);
    let (begun, begins) = sync_channel::<()>(1);
    let session = outer
        .bringing(Arc::new(move |_| {
            begun.send(()).unwrap();
            wait.lock().unwrap().recv().is_ok()
        }))
        .await;
    let mut ui = session.approvals.attach().await;
    let git = outer.git(&PUSH);
    spawn_blocking(move || begins.recv().unwrap())
        .await
        .unwrap();
    session.approvals.plan(true).await;
    spawn_blocking(move || go.send(()).unwrap()).await.unwrap();
    assert!(!git.end().await.0);
    assert_eq!(heard(&mut ui, &session.approvals).await, []);
    assert_eq!(outer.sent(), 0);
}
