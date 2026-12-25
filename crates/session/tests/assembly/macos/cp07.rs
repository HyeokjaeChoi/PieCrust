//! CP-07 for a whole session: the policy file, and the hosts it opens.

use std::fs;
use std::io::Read;
use std::os::unix::fs::symlink;
use std::thread;

use piecrust_boundary::Refusal;
use piecrust_boundary::approvals::{Answer, Event, What};

use super::fixture::{
    Place, Root, Tried, arrived, bash, check, done, listener, named_pipe, on_runtime, output, said,
    same,
};

pub(crate) fn cp07_policy_file_that_is_not_understood_starts_a_session() -> Tried {
    let root = Root::new()?;
    let elsewhere = root.0.join("elsewhere.toml");
    fs::write(&elsewhere, "").map_err(said)?;
    type Prepare<'a> = &'a dyn Fn(&Place) -> Tried;
    let cases: [(&str, Prepare<'_>); 7] = [
        ("broken TOML", &|place| place.policy("read_paths = [")),
        ("a key that does not exist", &|place| {
            place.policy("allowed_domains = ['example.com']")
        }),
        ("a path that is not on disk", &|place| {
            place.policy("read_paths = ['/nonexistent/tool']")
        }),
        ("more than a policy file ever holds", &|place| {
            place.policy(&"#\n".repeat((1 << 19) + 1))
        }),
        // An empty policy file is a good one, but a link may lead to where an agent writes.
        ("a link", &|place| {
            symlink(&elsewhere, place.path("s/policy.toml")).map_err(said)
        }),
        ("a link to nowhere", &|place| {
            symlink("/nonexistent", place.path("s/policy.toml")).map_err(said)
        }),
        ("a named pipe", &|place| {
            named_pipe(&place.path("s/policy.toml"))
        }),
    ];
    for (number, (what, prepare)) in cases.into_iter().enumerate() {
        let place = Place::new(&root, &number.to_string(), [])?;
        place.private("s")?;
        prepare(&place)?;
        on_runtime(async {
            let refusal = place.refusal().await?;
            // The user learns which file it is, whatever is wrong with it.
            let named = match &refusal {
                Refusal::Policy { .. } | Refusal::PolicyFile { .. } => {
                    refusal.to_string().contains(&place.text("s/policy.toml"))
                }
                Refusal::Sandbox(_) => refusal.to_string().contains("/nonexistent/tool"),
                _ => false,
            };
            check(named, what, &refusal)
        })?;
        let left = fs::read_dir(place.path("r")).map_or(0, Iterator::count);
        same(what, left, 0)?;
    }
    Ok(())
}

pub(crate) fn cp07_host_outside_the_policy_file_is_reached_from_a_session() -> Tried {
    let root = Root::new()?;
    let (listed, listed_port) = listener()?;
    let (new, new_port) = listener()?;
    let (other, other_port) = listener()?;
    // curl finds the proxy and its token in the environment. 35 is a broken TLS handshake: the
    // tunnel was open. 56 is a refused tunnel.
    let script = "for host in open new closed; do curl -s https://$host.example; echo $?; done";
    let place = Place::new(&root, "a", [bash(script), done()])?;
    place.policy("domains = ['open.example']\n")?;
    let mut world = place.world();
    for (name, address, port) in [
        ("open.example.", [93, 184, 215, 14], listed_port),
        ("new.example.", [93, 184, 215, 15], new_port),
        ("closed.example.", [93, 184, 215, 16], other_port),
    ] {
        world.names.insert(name.to_owned(), vec![address.into()]);
        let here = ([127, 0, 0, 1], port).into();
        world.routes.insert((address, 443).into(), here);
    }
    let answering = [listed, new].map(|host| {
        thread::spawn(move || {
            let mut first = [0];
            let (mut client, _) = host.accept()?;
            client.read_exact(&mut first).map(|()| first)
        })
    });
    on_runtime(async {
        let mut inputs = place.inputs()?;
        inputs.outside = world.into();
        let open = place.open_with(inputs).await?;
        let mut ui = open.handle.approvals().attach().await;
        // The user is asked about the two that the policy does not name, and opens one of them.
        let user = async {
            for (host, answer) in [
                ("new.example", Answer::Approve),
                ("closed.example", Answer::Deny),
            ] {
                let question = loop {
                    match ui.next().await {
                        Some(Event::Asked(question)) => break question,
                        Some(_) => {}
                        None => return Err("the UI was cut off".to_owned()),
                    }
                };
                same("asked", &question.what, &What::Host(host.to_owned()))?;
                ui.answer(question.id, question.unknown, answer).await;
            }
            Ok(())
        };
        let (session, answered) = tokio::join!(open.turn(), user);
        same("curl", &*output(&session?)?, "35\n35\n56")?;
        answered?;
        open.end().await.map(drop)
    })?;
    for host in answering {
        // The first byte of a TLS handshake.
        let first = host.join().map_err(said)?.map_err(said)?;
        same("sent to an open host", first, [22])?;
    }
    same("connections to the other host", arrived(&other)?, 0)
}
