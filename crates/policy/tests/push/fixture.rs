//! Against the recording of git 2.54.0: what its client sent for one push or fetch after
//! another, and what became of the refs of a server that carried them out unasked.

use std::collections::BTreeMap;

use piecrust_policy::git::{Advertised, Forward, Refusal, Request};
use serde_json::Value;

use crate::{Fate, Fixture, OLD, Shown, asked, fate, packet, policy, read, shown};

const RECORDING: &str = include_str!("../fixtures/git_push_2.54.0.json");

struct Exchange {
    method: String,
    target: String,
    git_protocol: Option<String>,
    /// The start of it. The pack of a push is mostly left out.
    body: Vec<u8>,
    answer: Vec<u8>,
}

struct Recorded {
    exchanges: Vec<Exchange>,
    /// Ref name and object ID.
    before: BTreeMap<String, String>,
    after: BTreeMap<String, String>,
}

impl Recorded {
    fn push(&self) -> Result<&Exchange, String> {
        self.exchanges.last().ok_or("no exchange".to_owned())
    }

    /// Every ref that the server changed: name, object ID before, object ID after.
    fn changes(&self) -> Vec<(String, Option<String>, Option<String>)> {
        let mut names: Vec<&String> = self.before.keys().chain(self.after.keys()).collect();
        names.sort();
        names.dedup();
        names
            .into_iter()
            .map(|name| {
                let (before, after) = (self.before.get(name), self.after.get(name));
                (name.clone(), before.cloned(), after.cloned())
            })
            .filter(|(_, before, after)| before != after)
            .collect()
    }
}

fn recorded(prefix: &str) -> Result<BTreeMap<String, Recorded>, String> {
    let recording: Value = serde_json::from_str(RECORDING).map_err(|error| error.to_string())?;
    let pushes = recording["pushes"].as_object().ok_or("no pushes")?;
    let chosen: BTreeMap<_, _> = pushes
        .iter()
        .filter(|(name, _)| name.starts_with(prefix))
        .map(|(name, push)| {
            Ok((
                name.clone(),
                one(push).ok_or(format!("unreadable: {name}"))?,
            ))
        })
        .collect::<Result<_, String>>()?;
    if chosen.is_empty() {
        return Err(format!("nothing recorded as {prefix}"));
    }
    Ok(chosen)
}

fn one(push: &Value) -> Option<Recorded> {
    let text = |value: &Value| Some(value.as_str()?.to_owned());
    // One character for each byte.
    let bytes = |value: &Value| {
        let characters = value.as_str()?.chars();
        characters
            .map(|c| u8::try_from(c).ok())
            .collect::<Option<Vec<u8>>>()
    };
    let refs = |value: &Value| {
        let lines = value.as_array()?.iter();
        lines
            .map(|line| {
                let (id, name) = line.as_str()?.split_once(' ')?;
                Some((name.to_owned(), id.to_owned()))
            })
            .collect::<Option<BTreeMap<_, _>>>()
    };
    let exchange = |value: &Value| {
        Some(Exchange {
            method: text(&value["method"])?,
            target: text(&value["target"])?,
            git_protocol: text(&value["headers"]["git-protocol"]),
            body: bytes(&value["body"])?,
            answer: bytes(&value["answer"])?,
        })
    };
    Some(Recorded {
        exchanges: push["exchanges"]
            .as_array()?
            .iter()
            .map(exchange)
            .collect::<Option<_>>()?,
        before: refs(&push["server_before"])?,
        after: refs(&push["server_after"])?,
    })
}

#[test]
fn cp01_push_is_shown_as_something_else_than_the_server_does() -> Fixture {
    let mut pushes = recorded("create")?;
    pushes.extend(recorded("update")?);
    assert_eq!(pushes.len(), 8);
    for (name, recorded) in pushes {
        // The server is the judge: exactly one ref changed, and this is how.
        let changes = recorded.changes();
        let [(reference, old, Some(new))] = changes.as_slice() else {
            return Err(format!("{name}: {changes:?}"));
        };
        let branch = reference
            .strip_prefix("refs/heads/")
            .ok_or("not a branch")?;
        let expected: Shown = (
            "github.com/owner/name".to_owned(),
            branch.to_owned(),
            old.clone(),
            new.clone(),
        );
        let push = recorded.push()?;
        let Fate::Asked(seen, pack) = fate(&push.body) else {
            return Err(format!("{name}: {:?}", fate(&push.body)));
        };
        assert_eq!(shown(&seen), expected, "{name}");
        assert_eq!(seen.may_drop_commits(), old.is_some(), "{name}");
        assert_eq!(push.body.get(pack..pack + 4), Some(&b"PACK"[..]), "{name}");
    }
    Ok(())
}

/// If git ever says that a push is forced, the user must be told.
#[test]
fn cp01_request_says_that_it_is_forced_and_nobody_reads_it() -> Fixture {
    let pushes = recorded("update")?;
    let section = |name: &str| {
        let push = pushes.get(name).ok_or(name)?.push()?;
        let changes = pushes.get(name).ok_or(name)?.changes();
        let [(_, _, Some(new))] = changes.as_slice() else {
            return Err(format!("{changes:?}"));
        };
        let body = String::from_utf8_lossy(&push.body).into_owned();
        let (section, _pack) = body.split_once("PACK").ok_or("no pack")?;
        Ok(section.replace(new, "<new>"))
    };
    assert_eq!(section("update")?, section("update_forced")?);
    Ok(())
}

#[test]
fn cp02_real_push_of_something_else_than_one_branch_is_asked_about() -> Fixture {
    let expected = BTreeMap::from([
        ("refused_deletion", Fate::Refused(Refusal::Deletion)),
        ("refused_tag", Fate::Refused(Refusal::NotABranch)),
        ("refused_note", Fate::Refused(Refusal::NotABranch)),
        ("refused_two", Fate::Refused(Refusal::Several)),
        ("refused_shallow", Fate::Refused(Refusal::Shallow)),
        (
            "refused_option",
            Fate::Unreadable(Refusal::Capability("push-options".to_owned())),
        ),
        ("refused_signed", Fate::Unreadable(Refusal::Signed)),
        (
            "refused_sha256",
            Fate::Unreadable(Refusal::Capability("object-format?sha256".to_owned())),
        ),
    ]);
    let pushes = recorded("refused")?;
    assert!(pushes.keys().eq(expected.keys()));
    for (name, recorded) in &pushes {
        // Each of them changed the server, so refusing it means something.
        assert_ne!(recorded.changes(), [], "{name}");
        let push = recorded.push()?;
        assert_eq!(
            Some(&fate(&push.body)),
            expected.get(name.as_str()),
            "{name}"
        );
        assert_eq!(asked(&push.body), None, "{name}");
    }
    Ok(())
}

#[test]
fn cp02_test_before_a_large_push_is_asked_about() -> Fixture {
    let pushes = recorded("update_large")?;
    let large = pushes.get("update_large").ok_or("no large push")?;
    let [_refs, test, _push] = large.exchanges.as_slice() else {
        return Err("git sent no test".to_owned());
    };
    assert_eq!(test.body, b"0000");
    assert_eq!(fate(&test.body), Fate::Nothing(4));
    // The server had nothing to say to it either.
    assert_eq!(test.answer, b"");
    Ok(())
}

/// The server's own refusal of the same push, in each form a client can ask for.
#[test]
fn cp02_refusal_differs_from_the_one_git_writes() -> Fixture {
    let pushes = recorded("declined")?;
    assert_eq!(pushes.len(), 4);
    for (name, recorded) in pushes {
        assert_eq!(recorded.changes(), [], "{name}");
        let push = recorded.push()?;
        let (_, decided) = read([push.body.as_slice()]);
        let (answer, _) = decided.ok_or(format!("{name}: unreadable"))?;
        let refusal = answer.refuse("pre-receive hook declined");
        assert_eq!(
            String::from_utf8_lossy(&refusal),
            String::from_utf8_lossy(&push.answer),
            "{name}"
        );
    }
    Ok(())
}

/// Among the offers are push options and signed pushes.
#[test]
fn cp02_client_is_offered_what_would_be_refused() -> Fixture {
    let offers = [
        (
            "refused_signed",
            "report-status report-status-v2 delete-refs side-band-64k quiet atomic ofs-delta \
             object-format=sha1 agent=git/2.54.0-Darwin",
        ),
        (
            "declined_v1_plain",
            "report-status delete-refs quiet atomic ofs-delta object-format=sha1 agent=git/2.54.0-Darwin",
        ),
    ];
    for (name, capabilities) in offers {
        let first = format!("{OLD} refs/heads/main\0{capabilities}\n");
        let expected = [
            b"001f# service=git-receive-pack\n0000".as_slice(),
            &packet(first.as_bytes()),
            b"003c82dee4b3a01d682d57518b4c36aaab26bcff4482 refs/heads/old\n0000",
        ]
        .concat();
        let recorded = recorded(name)?;
        let recorded = recorded.get(name).ok_or("not recorded")?;
        let refs = recorded.exchanges.first().ok_or("no exchange")?;
        let mut forward = forwarded(refs, &Advertised::default())?;
        let offered = forward
            .answer
            .read(&refs.answer, &mut Advertised::default());
        assert_eq!(
            String::from_utf8_lossy(&offered.map_err(|refusal| refusal.to_string())?),
            String::from_utf8_lossy(&expected),
            "{name}"
        );
    }
    Ok(())
}

/// What goes to GitHub for a request that is no push.
fn forwarded(exchange: &Exchange, advertised: &Advertised) -> Result<Forward, String> {
    let policy = policy("'github.com/owner/name'")?;
    let protocol = exchange.git_protocol.as_deref();
    let request = Request::read(&exchange.method, &exchange.target, protocol, &policy);
    let forward = match request {
        Ok(Request::Refs(refs)) => Ok(refs),
        Ok(Request::Fetch(fetch)) => fetch.check(exchange.body.clone(), advertised),
        Ok(Request::Push(_)) => return Err("a push".to_owned()),
        Err(refusal) => Err(refusal),
    };
    forward.map_err(|refusal| format!("{}: {refusal}", exchange.target))
}

#[test]
fn cp06_request_that_git_sends_is_not_recognised() -> Fixture {
    let policy = policy("'github.com/owner/name'")?;
    for (name, recorded) in recorded("")? {
        if name.starts_with("fetch") {
            continue;
        }
        for exchange in &recorded.exchanges {
            if exchange.method == "GET" {
                let forward = forwarded(exchange, &Advertised::default())?;
                let expected = "/owner/name.git/info/refs?service=git-receive-pack";
                assert_eq!(forward.path, expected);
                continue;
            }
            let request = Request::read(&exchange.method, &exchange.target, None, &policy);
            assert!(matches!(request, Ok(Request::Push(_))), "{name}");
        }
    }
    Ok(())
}

/// A whole fetch in each protocol: list, question, objects. The client gets what the server
/// said, but for the offers that are taken out.
#[test]
fn cp06_fetch_that_git_sends_is_refused_or_changed() -> Fixture {
    let pushes = recorded("fetch")?;
    assert_eq!(pushes.len(), 2);
    for (name, recorded) in pushes {
        let mut advertised = Advertised::default();
        for exchange in &recorded.exchanges {
            let mut forward = forwarded(exchange, &advertised)?;
            assert_eq!(forward.body, exchange.body, "{name}");
            assert_eq!(
                forward.git_protocol,
                exchange.git_protocol.as_deref(),
                "{name}"
            );
            let passed = forward.answer.read(&exchange.answer, &mut advertised);
            let passed = passed.map_err(|refusal| format!("{name}: {refusal}"))?;
            let said = String::from_utf8_lossy(&exchange.answer);
            let expected = said.replace("0012server-option\n", "");
            assert_eq!(String::from_utf8_lossy(&passed), expected, "{name}");
        }
        // Without the list the same fetch is refused.
        let fetch = recorded.exchanges.last().ok_or("no exchange")?;
        assert!(forwarded(fetch, &Advertised::default()).is_err());
    }
    Ok(())
}
