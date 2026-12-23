//! Claims about every push, run with a fixed seed and count.
//!
//! The generators write git's format by themselves, apart from the crate.

use std::fmt::Debug;

use piecrust_policy::display::DisplayText;
use piecrust_policy::git::{Advertised, Refusal, Request};
use piecrust_policy::push::Push;
use proptest::collection::vec;
use proptest::prelude::{Just, Strategy, any};
use proptest::sample::{Index, select, subsequence};
use proptest::test_runner::{Config, RngSeed, TestCaseError, TestRunner};
use proptest::{prop_assert, prop_assert_eq, prop_oneof};

use crate::{Fate, Fixture, ZERO, asked, body, fate, packet, policy, read, shown};

fn forall<S: Strategy>(
    strategy: S,
    property: impl Fn(S::Value) -> Result<(), TestCaseError>,
) -> Fixture
where
    S::Value: Debug,
{
    // The same run every time. To search further, raise `PROPTEST_CASES` or set another
    // `PROPTEST_RNG_SEED`; proptest reads both into its default configuration.
    let from_environment = Config::default();
    let config = Config {
        cases: from_environment.cases.max(1024),
        rng_seed: match from_environment.rng_seed {
            RngSeed::Random => RngSeed::Fixed(0x0C01),
            RngSeed::Fixed(seed) => RngSeed::Fixed(seed),
        },
        failure_persistence: None,
        ..from_environment
    };
    TestRunner::new(config)
        .run(&strategy, property)
        .map_err(|failure| failure.to_string())
}

fn id() -> impl Strategy<Value = String> {
    prop_oneof![4 => "[0-9a-f]{40}", 1 => Just(ZERO.to_owned())]
}

fn name() -> impl Strategy<Value = String> {
    prop_oneof![
        6 => "refs/heads/[a-z가-힣][a-zA-Z0-9_+#가-힣-]{0,12}(/[a-z0-9@-]{1,8}){0,2}",
        1 => "refs/(tags|notes|pull)/[a-z]{1,8}",
        1 => "refs/heads/[ -~é]{0,8}",
        1 => "[a-zA-Z/.]{0,12}",
    ]
}

fn capabilities() -> impl Strategy<Value = String> {
    let known = [
        "report-status",
        "report-status-v2",
        "side-band-64k",
        "quiet",
        "atomic",
        "ofs-delta",
        "object-format=sha1",
        "agent=git/2.54.0-Darwin",
        "session-id=0123.abc",
    ];
    let chosen = subsequence(known.to_vec(), 0..=known.len());
    let strange = select(vec![
        "",
        "",
        "",
        "",
        " push-options",
        " delete-refs",
        " x=1",
        " quiet",
    ]);
    (chosen, strange).prop_map(|(chosen, strange)| format!(" {}{strange}", chosen.join(" ")))
}

/// One to three commands, sometimes behind a shallow line. Mostly one.
fn push() -> impl Strategy<Value = Vec<String>> {
    let command =
        || (id(), id(), name()).prop_map(|(old, new, name)| format!("{old} {new} {name}"));
    let more = prop_oneof![6 => vec(command(), 0..=0), 1 => vec(command(), 1..=2)];
    let shallow = prop_oneof![6 => Just(None), 1 => id().prop_map(Some)];
    (shallow, command(), capabilities(), more).prop_map(|(shallow, first, capabilities, more)| {
        let shallow = shallow.map(|id| format!("shallow {id}"));
        let first = format!("{first}\0{capabilities}");
        shallow.into_iter().chain([first]).chain(more).collect()
    })
}

/// A push, or one with some bytes replaced, taken out or put in.
fn bytes() -> impl Strategy<Value = Vec<u8>> {
    let change = (any::<Index>(), 0..3usize, vec(any::<u8>(), 0..3));
    (
        push(),
        prop_oneof![2 => vec(change.clone(), 0..=0), 1 => vec(change, 1..4)],
    )
        .prop_map(|(lines, changes)| {
            let mut bytes = body(lines);
            for (place, removed, put) in changes {
                let start = place.index(bytes.len() + 1);
                let end = bytes.len().min(start + removed);
                bytes.splice(start..end, put);
            }
            bytes
        })
}

fn pieces<'a>(bytes: &'a [u8], cuts: &[Index]) -> Vec<&'a [u8]> {
    let mut places: Vec<usize> = cuts.iter().map(|cut| cut.index(bytes.len() + 1)).collect();
    places.sort_unstable();
    let mut rest = bytes;
    let mut taken = 0;
    let mut pieces = Vec::new();
    for place in places {
        let (piece, after) = rest.split_at(place - taken);
        pieces.push(piece);
        (rest, taken) = (after, place);
    }
    pieces.push(rest);
    pieces
}

#[test]
fn cp01_answer_depends_on_how_the_body_was_cut() -> Fixture {
    forall((bytes(), vec(any::<Index>(), 0..12)), |(bytes, cuts)| {
        let whole = fate(&bytes);
        prop_assert_eq!(&read(pieces(&bytes, &cuts)).0, &whole);
        prop_assert_eq!(&read(bytes.chunks(1)).0, &whole);
        Ok(())
    })
}

/// A second reader, as simple as it can be: the whole body at once, and only what must be
/// true of a push that is asked about.
#[test]
fn cp01_something_is_asked_that_the_bytes_do_not_say() -> Fixture {
    forall(bytes(), |bytes| {
        let Fate::Asked(push, pack) = fate(&bytes) else {
            return Ok(());
        };
        let (repository, branch, old, new) = shown(&push);
        prop_assert_eq!(repository, "github.com/owner/name");
        // The approval screen refuses a field that it would have to change.
        prop_assert!(DisplayText::verbatim(&branch).is_some());
        let old = old.unwrap_or(ZERO.to_owned());
        let start = format!("{old} {new} refs/heads/{branch}\0");
        let (section, _) = bytes.split_at(pack);
        prop_assert!(
            section
                .get(4..)
                .is_some_and(|line| line.starts_with(start.as_bytes()))
        );
        // One packet and the flush packet, so nothing else was in there.
        let line = section.get(4..section.len() - 4).unwrap_or_default();
        prop_assert_eq!([packet(line), b"0000".to_vec()].concat(), section);
        prop_assert_eq!(line.iter().filter(|byte| **byte == 0).count(), 1);
        Ok(())
    })
}

/// GitHub reads the new request as the push that was asked about, and so does the journal.
#[test]
fn cp01_written_and_read_push_disagree() -> Fixture {
    forall(push(), |lines| {
        let (_, Some((_, Ok(upload)))) = read([body(lines).as_slice()]) else {
            return Ok(());
        };
        let push = upload.push().clone();
        let fields = push.fields();
        let restored = Push::from_fields(fields.each_ref().map(String::as_str));
        prop_assert_eq!(restored.as_ref(), Some(&push));
        let sending = crate::approved::send(upload);
        let section = sending.map_err(TestCaseError::fail)?.section;
        prop_assert_eq!(fate(&section), Fate::Asked(push, section.len()));
        Ok(())
    })
}

/// The generator has to reach what the properties above are about.
#[test]
fn cp01_generated_pushes_are_never_asked_about() -> Fixture {
    let asked_about = std::cell::Cell::new(0);
    forall(push(), |lines| {
        asked_about.set(asked_about.get() + usize::from(asked(&body(lines)).is_some()));
        Ok(())
    })?;
    assert!(asked_about.get() > 100, "{}", asked_about.get());
    Ok(())
}

#[test]
fn cp01_any_bytes_stop_the_reader() -> Fixture {
    forall(vec(any::<u8>(), 0..200), |bytes| {
        prop_assert_eq!(asked(&bytes), None);
        Ok(())
    })
}

/// Whatever GitHub offers: git picks from the offer, and its pick is accepted.
#[test]
fn cp02_offer_keeps_a_capability_that_is_refused_later() -> Fixture {
    let word = prop_oneof![
        select(vec![
            "report-status",
            "side-band-64k",
            "atomic",
            "push-options",
            "delete-refs"
        ])
        .prop_map(str::to_owned),
        "[a-z-]{1,12}(=[!-~]{0,12})?",
    ];
    let cuts = vec(any::<Index>(), 0..6);
    forall((vec(word, 0..8), cuts), |(words, cuts)| {
        let first = format!("{ZERO} capabilities^{{}}\0{}\n", words.join(" "));
        let answer = [
            b"001f# service=git-receive-pack\n0000".as_slice(),
            &packet(first.as_bytes()),
            b"0000",
        ]
        .concat();
        let failed = |error: String| TestCaseError::fail(error);
        let policy = policy("'github.com/owner/name'").map_err(failed)?;
        let target = "/git/owner/name/info/refs?service=git-receive-pack";
        let Ok(Request::Refs(mut refs)) = Request::read("GET", target, None, &policy) else {
            return Err(TestCaseError::fail("no refs"));
        };
        let mut head = Vec::new();
        for piece in pieces(&answer, &cuts) {
            let passed = refs.answer.read(piece, &mut Advertised::default());
            head.extend(passed.map_err(|refusal| failed(refusal.to_string()))?);
        }
        let kept = String::from_utf8_lossy(&head).into_owned();
        let kept = kept
            .split_once('\0')
            .and_then(|(_, kept)| kept.split_once('\n'));
        let (kept, end) = kept.ok_or(TestCaseError::fail("no capabilities"))?;
        prop_assert_eq!(end, "0000");
        for word in &words {
            let line = format!(
                "{ZERO} {} refs/heads/x\0report-status-v2 {word}",
                crate::NEW
            );
            let refused = matches!(
                fate(&body([line])),
                Fate::Unreadable(Refusal::Capability(_))
            );
            prop_assert_eq!(
                kept.split(' ').any(|kept| kept == word),
                !refused,
                "{}",
                word
            );
        }
        Ok(())
    })
}
