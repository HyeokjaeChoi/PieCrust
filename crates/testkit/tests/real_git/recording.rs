//! What git's client sends for a push or a fetch, and what git's server does with it.
//!
//! `crates/policy/tests/fixtures/git_push_2.54.0.json` was written by this file. To record
//! again, run its test and copy `git_push.json` from `CARGO_TARGET_TMPDIR`.

use std::process::Output;
use std::sync::{Arc, Mutex};
use std::{fs, thread};

use serde_json::{Value, json};

use piecrust_testkit::{GITHUB, Place, SERVER};

use crate::harness::{Request, place, serve};

/// Enough of a body to see where its pack begins.
const KEPT: usize = 768;

/// One push or fetch that nobody checks or changes on its way.
pub(crate) struct Scenario {
    pub(crate) name: &'static str,
    push: &'static [&'static str],
    object_format: &'static str,
    prepare: fn(&Place),
    /// Taken out of the server's offer, so that git's client asks for another report.
    withheld: &'static [&'static str],
}

const PLAIN: Scenario = Scenario {
    name: "",
    push: &["push", "origin", "main"],
    object_format: "sha1",
    prepare: |_| {},
    withheld: &[],
};
const DECLINED: Scenario = Scenario {
    push: &["push", "origin", "main", "main:feature"],
    prepare: |place| {
        place.program(
            "server/owner/name.git/hooks/pre-receive",
            "#!/bin/sh\nexit 1\n",
        )
    },
    ..PLAIN
};

const FETCH: Scenario = Scenario {
    prepare: |place| {
        place.done(SERVER, &["tag", "-a", "-m", "tag", "v1", "old"]);
        place.commit_on_the_server();
    },
    ..PLAIN
};

const SCENARIOS: &[Scenario] = &[
    Scenario {
        name: "fetch_protocol_0",
        push: &["-c", "protocol.version=0", "fetch", "--tags", "origin"],
        ..FETCH
    },
    Scenario {
        name: "fetch_protocol_2",
        push: &["-c", "protocol.version=2", "fetch", "--tags", "origin"],
        ..FETCH
    },
    Scenario {
        name: "create_protocol_0",
        push: &["-c", "protocol.version=0", "push", "origin", "main:feature"],
        ..PLAIN
    },
    Scenario {
        name: "create_protocol_1",
        push: &["-c", "protocol.version=1", "push", "origin", "main:feature"],
        ..PLAIN
    },
    Scenario {
        name: "create_protocol_2",
        push: &["-c", "protocol.version=2", "push", "origin", "main:feature"],
        ..PLAIN
    },
    Scenario {
        name: "create_hangul",
        push: &["push", "origin", "main:기능/결제"],
        ..PLAIN
    },
    Scenario {
        name: "update",
        ..PLAIN
    },
    Scenario {
        name: "update_forced",
        push: &["push", "--force", "origin", "main"],
        prepare: |place| {
            place.done("work", &["reset", "-q", "--hard", "main~2"]);
            place.commit("work", "rewritten");
        },
        ..PLAIN
    },
    Scenario {
        name: "update_atomic_with_progress",
        push: &["push", "--atomic", "--progress", "origin", "main"],
        ..PLAIN
    },
    Scenario {
        name: "update_large",
        push: &["-c", "http.postBuffer=65536", "push", "origin", "main"],
        prepare: |place| {
            // Products with an odd constant do not compress to under 64 KiB.
            let products = (1..9_000u64).map(|n| n.wrapping_mul(0x9e37_79b9_7f4a_7c15));
            let bytes: Vec<u8> = products.flat_map(u64::to_le_bytes).collect();
            fs::write(place.path("work/large"), bytes).unwrap();
            place.done("work", &["add", "large"]);
            place.commit("work", "large");
        },
        ..PLAIN
    },
    Scenario {
        name: "refused_deletion",
        push: &["push", "origin", "--delete", "old"],
        ..PLAIN
    },
    Scenario {
        name: "refused_tag",
        push: &["push", "origin", "main:refs/tags/v1"],
        ..PLAIN
    },
    Scenario {
        name: "refused_note",
        push: &["push", "origin", "main:refs/notes/x"],
        ..PLAIN
    },
    Scenario {
        name: "refused_two",
        push: &["push", "origin", "main", "main:feature"],
        ..PLAIN
    },
    Scenario {
        name: "refused_option",
        push: &["push", "-o", "ci.skip", "origin", "main"],
        ..PLAIN
    },
    Scenario {
        name: "refused_signed",
        push: &["push", "--signed", "origin", "main"],
        prepare: |place| {
            // Signs without a key. git reads the status line and takes the rest as it is.
            place.program(
                "home/sign",
                "#!/bin/sh\ncat >/dev/null\necho '\n[GNUPG:] SIG_CREATED ' >&2\n\
                 printf -- '-----BEGIN PGP SIGNATURE-----\\n\\nnone\\n-----END PGP SIGNATURE-----\\n'\n",
            );
            let program = place.path("home/sign");
            place.done(
                "work",
                &["config", "gpg.program", program.to_str().unwrap()],
            );
            place.done(SERVER, &["config", "receive.certNonceSeed", "seed"]);
        },
        ..PLAIN
    },
    Scenario {
        name: "refused_shallow",
        prepare: |place| {
            // Everything after the clone happens in the shallow one.
            fs::remove_dir_all(place.path("work")).unwrap();
            let url = format!("file://{}", place.path(SERVER).display());
            place.done(".", &["clone", "-q", "--depth=1", &url, "work"]);
            place.done("work", &["remote", "set-url", "origin", GITHUB]);
            place.commit("work", "three");
        },
        ..PLAIN
    },
    Scenario {
        name: "refused_sha256",
        object_format: "sha256",
        ..PLAIN
    },
    Scenario {
        name: "declined_v2_band",
        ..DECLINED
    },
    Scenario {
        name: "declined_v1_band",
        withheld: &["report-status-v2"],
        ..DECLINED
    },
    Scenario {
        name: "declined_v2_plain",
        withheld: &["side-band-64k"],
        ..DECLINED
    },
    Scenario {
        name: "declined_v1_plain",
        withheld: &["report-status-v2", "side-band-64k"],
        ..DECLINED
    },
];

impl Scenario {
    pub(crate) fn all(prefix: &str) -> Vec<&'static Self> {
        let all = SCENARIOS.iter();
        all.filter(|scenario| scenario.name.starts_with(prefix))
            .collect()
    }

    pub(crate) fn place(&self, test: &str) -> Place {
        let place = place(&format!("{test}_{}", self.name), self.object_format);
        place.done(SERVER, &["config", "receive.advertisePushOptions", "true"]);
        (self.prepare)(&place);
        place
    }

    pub(crate) fn push(&self, place: &Place, url: &str) -> Output {
        place.push(url, self.push)
    }

    /// Makes the server offer less.
    pub(crate) fn withhold(&self, offer: &mut [u8]) {
        for word in self.withheld {
            let found = offer
                .windows(word.len())
                .position(|window| window == word.as_bytes());
            if let Some(start) = found {
                // As long as before, so that the length of the packet stays right.
                offer[start..start + word.len()].fill(b'x');
            }
        }
    }

    fn record(&'static self) -> Value {
        let place = self.place("record");
        let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
        let url = serve({
            let (place, seen) = (place.clone(), Arc::clone(&seen));
            move |request| {
                let target = request.target.replacen("/git/Owner/Name", "/owner/name", 1);
                let protocol = request.header("git-protocol");
                let mut answer = place.backend(&request.method, &target, protocol, &request.body);
                self.withhold(&mut answer.2);
                seen.lock().unwrap().push(exchange(&request, &answer.2));
                answer
            }
        });
        let before = place.refs();
        let output = self.push(&place, &url);
        let success = !self.name.starts_with("declined");
        assert_eq!(
            output.status.success(),
            success,
            "{}: {output:?}",
            self.name
        );
        let exchanges = seen.lock().unwrap().clone();
        json!({
            "command": format!("git {}", self.push.join(" ")),
            "exchanges": exchanges,
            "server_before": before,
            "server_after": place.refs(),
        })
    }
}

fn exchange(request: &Request, answer: &[u8]) -> Value {
    const HEADERS: [&str; 5] = [
        "accept",
        "content-type",
        "git-protocol",
        "content-encoding",
        "transfer-encoding",
    ];
    let headers: serde_json::Map<_, _> = HEADERS
        .iter()
        .filter_map(|name| Some(((*name).to_owned(), json!(request.header(name)?))))
        .collect();
    json!({
        "method": request.method,
        "target": request.target,
        "headers": headers,
        "body": text(&request.body),
        "body_length": request.body.len(),
        "answer": text(answer),
    })
}

/// One character for each byte.
fn text(bytes: &[u8]) -> String {
    let kept = bytes.iter().take(KEPT);
    kept.map(|byte| char::from(*byte)).collect()
}

/// Every scenario, side by side.
pub(crate) fn record() -> Value {
    let pushes: serde_json::Map<_, _> = thread::scope(|scope| {
        let running: Vec<_> = SCENARIOS
            .iter()
            .map(|scenario| (scenario.name, scope.spawn(|| scenario.record())))
            .collect();
        let done = running
            .into_iter()
            .map(|(name, push)| (name.to_owned(), push.join().unwrap()));
        done.collect()
    });
    let git = place("version", "sha1").done(".", &["version"]);
    json!({ "git": git, "pushes": pushes })
}

/// JSON in ASCII, so that the bytes of a pack are not taken for text.
pub(crate) fn ascii(recording: &Value) -> String {
    let json = serde_json::to_string_pretty(recording).unwrap();
    let json = json.chars().map(|c| match u32::from(c) {
        code @ 0x7f..=0xffff => format!("\\u{code:04x}"),
        _ => c.to_string(),
    });
    json.collect::<String>() + "\n"
}
