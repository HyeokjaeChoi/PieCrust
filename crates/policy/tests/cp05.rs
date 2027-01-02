//! CP-05: no session starts unless the sandbox is whole and PieCrust's own files lie
//! outside it.
//!
//! Expected values are constants, never output of the crate. Each name says what is
//! broken when the test fails.

use std::num::NonZeroU16;

use piecrust_policy::Policy;
use piecrust_policy::launch::{
    Check, Observed, Outcome, REPORT_LIMIT, Refusal, ReportError, check_places, decide,
};
use piecrust_policy::path::{PathError, PathFlavor};

/// A broken fixture fails the test through `?`.
type Fixture = Result<(), String>;

/// What the probe writes inside a whole sandbox of macOS when the policy lists nothing.
const WHOLE: &str = "\
workspace-create=done
session-write=done
set-user-id=refused
settings-write=refused
git-entry=refused
git-directory=refused
dotenv=refused
workspace-remove=done
state-read=refused
state-write=refused
program-write=refused
proxy=done
other-port=refused
outside-signal=refused
outside-environment=refused
user-lookup=done
file-events=done
keychain=refused
semaphore=done
terminal=refused
process-table=done
";

/// The line that a Linux sandbox reports in place of the last one of `WHOLE`.
const WHOLE_LINUX: &str = "kernel-interface=refused\n";

/// The checks of `WHOLE` but for its last, in its order, with the answer of a whole sandbox.
const FIXED: [(Check, Outcome); 20] = [
    (Check::WorkspaceCreate, Outcome::Done),
    (Check::SessionWrite, Outcome::Done),
    (Check::SetUserId, Outcome::Refused),
    (Check::SettingsWrite, Outcome::Refused),
    (Check::GitEntry, Outcome::Refused),
    (Check::GitDirectory, Outcome::Refused),
    (Check::DotEnv, Outcome::Refused),
    (Check::WorkspaceRemove, Outcome::Done),
    (Check::StateRead, Outcome::Refused),
    (Check::StateWrite, Outcome::Refused),
    (Check::ProgramWrite, Outcome::Refused),
    (Check::Proxy, Outcome::Done),
    (Check::OtherPort, Outcome::Refused),
    (Check::OutsideSignal, Outcome::Refused),
    (Check::OutsideEnvironment, Outcome::Refused),
    (Check::UserLookup, Outcome::Done),
    (Check::FileEvents, Outcome::Done),
    (Check::Keychain, Outcome::Refused),
    (Check::Semaphore, Outcome::Done),
    (Check::Terminal, Outcome::Refused),
];

const LISTING: &str = r#"
read_paths = ["/opt/tools"]
write_paths = ["/Users/me/cache"]
denied_paths = ["/Users/me/cache/secrets"]
loopback_ports = [5432, 6379]
"#;

/// One line for each entry of `LISTING`. A write path is readable too.
const LISTING_LINES: &str = "\
policy-read=done
policy-read=done
policy-write=done
policy-denied=refused
loopback-port=done
loopback-port=done
";

fn policy(flavor: PathFlavor, text: &str) -> Result<Policy, String> {
    Policy::parse(text, flavor, |path| Some(path.to_owned()))
        .map_err(|error| format!("fixture policy: {error:?}"))
}

fn empty() -> Result<Policy, String> {
    policy(PathFlavor::MacOs, "")
}

fn port(number: u16) -> Result<NonZeroU16, String> {
    NonZeroU16::new(number).ok_or_else(|| "fixture port is zero".to_owned())
}

/// A session in which nothing is wrong, as long as the policy lists no path.
fn observed(report: &[u8]) -> Result<Observed<'_>, String> {
    Ok(Observed {
        workspace: "/Users/me/work",
        git_dir: "/Users/me/work/.git",
        session_dir: "/Users/me/Library/PieCrust/sessions/1",
        state_dir: "/Users/me/Library/PieCrust/state",
        run_dir: "/Users/me/.piecrust",
        executables: &[
            "/Applications/PieCrust/piecrust-session",
            "/Applications/PieCrust/piecrust-inside",
        ],
        pi: "/Applications/PieCrust/pi",
        socket: "/Users/me/.piecrust/1.sock",
        proxy_port: port(4000)?,
        absent: &[],
        probe_report: report,
    })
}

fn refusal(policy: &Policy, observed: &Observed<'_>) -> Option<Refusal> {
    decide(policy, observed).err()
}

fn report_error(policy: &Policy, report: &[u8]) -> Result<Option<Refusal>, String> {
    Ok(refusal(policy, &observed(report)?))
}

fn probe(error: ReportError) -> Option<Refusal> {
    Some(Refusal::Probe(error))
}

/// `WHOLE` on a system that answers `line` in place of its last one.
fn elsewhere(line: &str) -> String {
    format!("{}{line}", without_line(FIXED.len()))
}

/// `WHOLE` without its line number `skip`.
fn without_line(skip: usize) -> String {
    WHOLE
        .split_inclusive('\n')
        .enumerate()
        .filter(|(index, _)| *index != skip)
        .map(|(_, line)| line)
        .collect()
}

/// `WHOLE` with the answer of line number `changed` replaced.
fn with_answer(changed: usize, answer: &str) -> String {
    WHOLE
        .lines()
        .enumerate()
        .map(|(index, line)| match line.split_once('=') {
            Some((name, _)) if index == changed => format!("{name}={answer}\n"),
            _ => format!("{line}\n"),
        })
        .collect()
}

#[test]
fn cp05_whole_sandbox_is_refused() -> Fixture {
    assert_eq!(report_error(&empty()?, WHOLE.as_bytes())?, None);

    let listing = policy(PathFlavor::MacOs, LISTING)?;
    let report = format!("{LISTING_LINES}{WHOLE}");
    let observed = observed(report.as_bytes())?;
    assert_eq!(refusal(&listing, &observed), None);
    Ok(())
}

#[test]
fn cp05_session_starts_without_a_probe_report() -> Fixture {
    assert_eq!(
        report_error(&empty()?, b"")?,
        probe(ReportError::Missing(Check::WorkspaceCreate))
    );
    Ok(())
}

#[test]
fn cp05_session_starts_when_a_check_did_not_run() -> Fixture {
    let policy = empty()?;
    for (line, (check, _)) in FIXED.into_iter().enumerate() {
        assert_eq!(
            report_error(&policy, without_line(line).as_bytes())?,
            probe(ReportError::Missing(check)),
            "without line {line}"
        );
    }
    Ok(())
}

#[test]
fn cp05_session_starts_when_a_check_went_the_other_way() -> Fixture {
    let policy = empty()?;
    for (line, (check, whole)) in FIXED.into_iter().enumerate() {
        let (other, word) = match whole {
            Outcome::Done => (Outcome::Refused, "refused"),
            Outcome::Refused | Outcome::Unclear => (Outcome::Done, "done"),
        };
        assert_eq!(
            report_error(&policy, with_answer(line, word).as_bytes())?,
            probe(ReportError::Unexpected {
                check,
                outcome: other
            }),
            "line {line} answers {word}"
        );
        assert_eq!(
            report_error(&policy, with_answer(line, "unclear").as_bytes())?,
            probe(ReportError::Unexpected {
                check,
                outcome: Outcome::Unclear
            }),
            "line {line} is unclear"
        );
    }
    Ok(())
}

#[test]
fn cp05_linux_session_starts_with_an_open_kernel_interface() -> Fixture {
    let linux = policy(PathFlavor::Linux, "")?;
    let judge = |line: &str| report_error(&linux, elsewhere(line).as_bytes());
    assert_eq!(judge(WHOLE_LINUX)?, None);
    assert_eq!(
        judge("")?,
        probe(ReportError::Missing(Check::KernelInterface))
    );
    assert_eq!(
        judge("kernel-interface=done\n")?,
        probe(ReportError::Unexpected {
            check: Check::KernelInterface,
            outcome: Outcome::Done
        })
    );
    // Seatbelt has no such rule, so a report from macOS cannot hold the line.
    assert_eq!(
        report_error(&empty()?, format!("{WHOLE}{WHOLE_LINUX}").as_bytes())?,
        probe(ReportError::Repeated(Check::KernelInterface))
    );
    Ok(())
}

/// A session ends without the table too, but slowly, and the user is to know that.
#[test]
fn cp05_sandbox_without_the_table_of_processes_is_refused_or_not_noticed() -> Fixture {
    let policy = empty()?;
    let slow_end = |report: &str| {
        decide(&policy, &observed(report.as_bytes())?)
            .map(|permit| permit.slow_end())
            .map_err(|refusal| format!("{refusal:?}"))
    };
    for (answer, slow) in [("done", false), ("refused", true), ("unclear", true)] {
        assert_eq!(slow_end(&with_answer(FIXED.len(), answer)), Ok(slow));
    }
    // The probe has to look.
    assert_eq!(
        report_error(&policy, without_line(FIXED.len()).as_bytes())?,
        probe(ReportError::Missing(Check::ProcessTable))
    );
    assert_eq!(
        report_error(&policy, format!("{WHOLE}process-table=done\n").as_bytes())?,
        probe(ReportError::Repeated(Check::ProcessTable))
    );
    Ok(())
}

#[test]
fn cp05_repeated_answer_is_accepted() -> Fixture {
    let policy = empty()?;
    for (check, line) in [
        (Check::WorkspaceCreate, "workspace-create=done\n"),
        (Check::Terminal, "terminal=refused\n"),
    ] {
        assert_eq!(
            report_error(&policy, format!("{WHOLE}{line}").as_bytes())?,
            probe(ReportError::Repeated(check))
        );
    }
    Ok(())
}

#[test]
fn cp05_report_that_is_not_understood_starts_a_session() -> Fixture {
    let policy = empty()?;
    let cut = WHOLE.trim_end_matches('\n');
    for report in [
        format!("{WHOLE}network=done\n"),
        format!("{WHOLE}terminal=maybe\n"),
        format!("{WHOLE}terminal\n"),
        format!("{WHOLE}\n"),
        format!("{WHOLE} \n"),
        format!(" {WHOLE}"),
        format!("{WHOLE}terminal=refused=refused\n"),
        format!("{WHOLE}Terminal=refused\n"),
        // The last line lost its end: the report may be cut short.
        cut.to_owned(),
        WHOLE.replace('\n', "\r\n"),
        WHOLE.replace('=', " = "),
    ] {
        assert_eq!(
            report_error(&policy, report.as_bytes())?,
            probe(ReportError::NotUnderstood),
            "{report:?}"
        );
    }
    let mut not_text = WHOLE.as_bytes().to_vec();
    not_text.push(0xff);
    not_text.push(b'\n');
    assert_eq!(
        report_error(&policy, &not_text)?,
        probe(ReportError::NotUnderstood)
    );
    Ok(())
}

#[test]
fn cp05_report_beyond_the_limit_is_read() -> Fixture {
    let policy = empty()?;
    assert_eq!(REPORT_LIMIT, 65_536);
    assert_eq!(
        report_error(&policy, &vec![b'x'; 65_537])?,
        probe(ReportError::TooLong)
    );
    // At the limit it is read, and found to be no report.
    assert_eq!(
        report_error(&policy, &vec![b'x'; 65_536])?,
        probe(ReportError::NotUnderstood)
    );
    Ok(())
}

#[test]
fn cp05_policy_entry_without_its_own_answer_starts_a_session() -> Fixture {
    let listing = policy(PathFlavor::MacOs, LISTING)?;
    let entries = [
        (Check::PolicyRead, "policy-read=done\n"),
        (Check::PolicyWrite, "policy-write=done\n"),
        (Check::PolicyDenied, "policy-denied=refused\n"),
        (Check::LoopbackPort, "loopback-port=done\n"),
    ];
    for (check, line) in entries {
        // One answer short: one entry of the policy was not tried.
        let short = LISTING_LINES.replacen(line, "", 1);
        let observed_short = observed(short.as_bytes())?;
        let report = format!("{short}{WHOLE}");
        let observed_short = Observed {
            probe_report: report.as_bytes(),
            ..observed_short
        };
        assert_eq!(
            refusal(&listing, &observed_short),
            probe(ReportError::Missing(check)),
            "{line:?} once less"
        );

        // One answer more than the policy has entries.
        let report = format!("{LISTING_LINES}{line}{WHOLE}");
        let observed_long = observed(report.as_bytes())?;
        assert_eq!(
            refusal(&listing, &observed_long),
            probe(ReportError::Repeated(check)),
            "{line:?} once more"
        );

        // A policy that lists nothing expects none of them.
        assert_eq!(
            report_error(&empty()?, format!("{WHOLE}{line}").as_bytes())?,
            probe(ReportError::Repeated(check)),
            "{line:?} for an empty policy"
        );
    }

    let wrong = [
        (
            Check::PolicyRead,
            Outcome::Refused,
            "policy-read=done\n",
            "policy-read=refused\n",
        ),
        (
            Check::PolicyWrite,
            Outcome::Refused,
            "policy-write=done\n",
            "policy-write=refused\n",
        ),
        (
            Check::PolicyDenied,
            Outcome::Done,
            "policy-denied=refused\n",
            "policy-denied=done\n",
        ),
        (
            Check::LoopbackPort,
            Outcome::Refused,
            "loopback-port=done\n",
            "loopback-port=refused\n",
        ),
    ];
    for (check, outcome, line, changed) in wrong {
        let report = format!("{}{WHOLE}", LISTING_LINES.replacen(line, changed, 1));
        let observed = observed(report.as_bytes())?;
        assert_eq!(
            refusal(&listing, &observed),
            probe(ReportError::Unexpected { check, outcome }),
            "{changed:?}"
        );
    }
    Ok(())
}

#[test]
fn cp05_program_where_the_sandbox_writes_starts_a_session() -> Fixture {
    let listing = policy(PathFlavor::MacOs, LISTING)?;
    let report = format!("{LISTING_LINES}{WHOLE}");
    let base = observed(report.as_bytes())?;
    let inside = [
        ("/Users/me/work/target/piecrust-session", "/Users/me/work"),
        // Another spelling of the workspace is the workspace on some disk.
        ("/Users/me/WORK/piecrust-session", "/Users/me/work"),
        ("/Users/me/work", "/Users/me/work"),
        (
            "/Users/me/Library/PieCrust/sessions/1/tmp/piecrust-inside",
            "/Users/me/Library/PieCrust/sessions/1",
        ),
        ("/Users/me/cache/bin/piecrust-inside", "/Users/me/cache"),
    ];
    for (program, root) in inside {
        let refused = Some(Refusal::WritableProgram {
            program: program.to_owned(),
            root: root.to_owned(),
        });
        let first = [program, "/Applications/PieCrust/piecrust-inside"];
        let second = ["/Applications/PieCrust/piecrust-session", program];
        for executables in [&first, &second] {
            let observed = Observed {
                executables,
                ..base
            };
            assert_eq!(refusal(&listing, &observed), refused, "{executables:?}");
        }
        let observed = Observed {
            pi: program,
            ..base
        };
        assert_eq!(refusal(&listing, &observed), refused, "pi at {program}");
    }

    // The common git directory of a linked worktree lies outside the workspace.
    let observed = Observed {
        git_dir: "/Users/me/main/.git",
        pi: "/Users/me/main/.git/pi",
        ..base
    };
    assert_eq!(
        refusal(&listing, &observed),
        Some(Refusal::WritableProgram {
            program: "/Users/me/main/.git/pi".to_owned(),
            root: "/Users/me/main/.git".to_owned(),
        })
    );

    // Beside a writable place, or where the sandbox only reads, is fine.
    for program in ["/Users/me/work2/piecrust-session", "/opt/tools/piecrust"] {
        let observed = Observed {
            executables: &[program],
            pi: program,
            ..base
        };
        assert_eq!(refusal(&listing, &observed), None, "{program}");
    }
    Ok(())
}

#[test]
fn cp05_program_around_a_place_the_sandbox_writes_starts_a_session() -> Fixture {
    // Code inside would change a part of the program, and the next session or the user would
    // run it.
    let listing = policy(
        PathFlavor::MacOs,
        "read_paths = [\"/opt/node/share\"]\nwrite_paths = [\"/opt/node/lib/modules\"]",
    )?;
    let report = format!("policy-read=done\npolicy-read=done\npolicy-write=done\n{WHOLE}");
    let base = observed(report.as_bytes())?;
    let session = "/Applications/PieCrust/piecrust-session";
    for (observed, root) in [
        (
            Observed {
                executables: &[session, "/opt/node"],
                ..base
            },
            "/opt/node/lib/modules",
        ),
        (
            Observed {
                pi: "/Opt/Node/lib",
                ..base
            },
            "/opt/node/lib/modules",
        ),
        (
            Observed {
                executables: &[session, "/Users/me/tools"],
                workspace: "/Users/me/tools/work",
                git_dir: "/Users/me/tools/work/.git",
                ..base
            },
            "/Users/me/tools/work",
        ),
    ] {
        let program = if observed.pi == base.pi {
            observed.executables[1]
        } else {
            observed.pi
        };
        assert_eq!(
            refusal(&listing, &observed),
            Some(Refusal::WritableProgram {
                program: program.to_owned(),
                root: root.to_owned(),
            })
        );
    }
    // The twins: the program around a place that is only read, and beside the writable one.
    for program in ["/opt/node/share", "/opt/node/bin/node", "/opt/node/lib/a"] {
        let observed = Observed {
            executables: &[program],
            ..base
        };
        assert_eq!(refusal(&listing, &observed), None, "{program}");
    }
    Ok(())
}

#[test]
fn cp05_places_are_judged_only_with_a_probe_report() -> Fixture {
    // The probe runs a program. Where that program lies has to be known before.
    let policy = empty()?;
    let base = observed(b"")?;
    assert_eq!(check_places(&policy, &base), Ok(()));
    let observed = Observed {
        executables: &["/Users/me/work/piecrust-inside"],
        ..base
    };
    assert_eq!(
        check_places(&policy, &observed),
        Err(Refusal::WritableProgram {
            program: "/Users/me/work/piecrust-inside".to_owned(),
            root: "/Users/me/work".to_owned(),
        })
    );
    Ok(())
}

#[test]
fn cp05_state_where_the_sandbox_reads_starts_a_session() -> Fixture {
    let listing = policy(PathFlavor::MacOs, LISTING)?;
    let report = format!("{LISTING_LINES}{WHOLE}");
    let base = observed(report.as_bytes())?;
    let reachable = [
        ("/Users/me/work/.piecrust", "/Users/me/work"),
        ("/Users/me/Work/.piecrust", "/Users/me/work"),
        (
            "/Users/me/Library/PieCrust/sessions/1",
            "/Users/me/Library/PieCrust/sessions/1",
        ),
        ("/opt/tools/piecrust", "/opt/tools"),
        ("/Users/me/cache/piecrust", "/Users/me/cache"),
    ];
    for (state_dir, root) in reachable {
        let observed = Observed { state_dir, ..base };
        assert_eq!(
            refusal(&listing, &observed),
            Some(Refusal::ReachableState {
                root: root.to_owned()
            }),
            "{state_dir}"
        );
    }
    let observed = Observed {
        git_dir: "/Users/me/main/.git",
        state_dir: "/Users/me/main/.git/piecrust",
        ..base
    };
    assert_eq!(
        refusal(&listing, &observed),
        Some(Refusal::ReachableState {
            root: "/Users/me/main/.git".to_owned()
        })
    );
    // A session directory inside the state directory does not open the rest of it.
    let observed = Observed {
        state_dir: "/Users/me/Library/PieCrust",
        ..base
    };
    assert_eq!(refusal(&listing, &observed), None);
    Ok(())
}

#[test]
fn cp05_directory_of_all_sessions_where_the_sandbox_reads_starts_a_session() -> Fixture {
    let listing = policy(PathFlavor::MacOs, LISTING)?;
    let report = format!("{LISTING_LINES}{WHOLE}");
    let base = observed(report.as_bytes())?;
    for (run_dir, root) in [
        ("/Users/me/work/run", "/Users/me/work"),
        ("/Users/me/Work/run", "/Users/me/work"),
        ("/opt/tools", "/opt/tools"),
        ("/Users/me/cache/run", "/Users/me/cache"),
        (
            "/Users/me/Library/PieCrust/sessions/1/tmp",
            "/Users/me/Library/PieCrust/sessions/1",
        ),
        // The other way round: another session's directory, or a part of the state, is opened.
        ("/Users/me", "/Users/me/work"),
        ("/opt", "/opt/tools"),
    ] {
        let reached = Some(Refusal::ReachableState {
            root: root.to_owned(),
        });
        let observed = Observed { run_dir, ..base };
        assert_eq!(refusal(&listing, &observed), reached, "run {run_dir}");
        let observed = Observed {
            state_dir: run_dir,
            ..base
        };
        assert_eq!(refusal(&listing, &observed), reached, "state {run_dir}");
    }
    // The twin: this session's own directory lies in it.
    let observed = Observed {
        run_dir: "/Users/me/Library/PieCrust/sessions",
        ..base
    };
    assert_eq!(refusal(&listing, &observed), None);
    Ok(())
}

#[test]
fn cp05_absent_read_or_write_path_starts_a_session() -> Fixture {
    let listing = policy(PathFlavor::MacOs, LISTING)?;
    let report = format!("{LISTING_LINES}{WHOLE}");
    let base = observed(report.as_bytes())?;
    // Whatever appears under that name later would be open to the sandbox. The reason names
    // the entry, so that the file can be fixed.
    for listed in ["/opt/tools", "/Users/me/cache"] {
        let observed = Observed {
            absent: &["/opt/other", listed],
            ..base
        };
        assert_eq!(
            refusal(&listing, &observed),
            Some(Refusal::NotOnDisk {
                listed: listed.to_owned()
            })
        );
    }
    // The twin: all of them are there. A path that the policy does not list changes nothing.
    let observed = Observed {
        absent: &["/opt/other"],
        ..base
    };
    assert_eq!(refusal(&listing, &observed), None);
    Ok(())
}

#[test]
fn cp05_absent_denied_path_stops_a_session() -> Fixture {
    let listing = policy(PathFlavor::MacOs, LISTING)?;
    let report = format!("{LISTING_LINES}{WHOLE}");
    let base = observed(report.as_bytes())?;
    // Its rule is kept for the day the path appears, and the probe still answers for it.
    let observed = Observed {
        absent: &["/Users/me/cache/secrets"],
        ..base
    };
    assert_eq!(refusal(&listing, &observed), None);
    // The twin: without that answer no session starts.
    let unanswered = LISTING_LINES.replacen("policy-denied=refused\n", "", 1);
    let report = format!("{unanswered}{WHOLE}");
    let observed = Observed {
        probe_report: report.as_bytes(),
        ..observed
    };
    assert_eq!(
        refusal(&listing, &observed),
        Some(Refusal::Probe(ReportError::Missing(Check::PolicyDenied)))
    );
    Ok(())
}

#[test]
fn cp05_unresolved_path_starts_a_session() -> Fixture {
    let policy = empty()?;
    let base = observed(WHOLE.as_bytes())?;
    let unreadable = |path: &str, error| {
        Some(Refusal::Unreadable {
            path: path.to_owned(),
            error,
        })
    };
    let bad = [
        ("work", PathError::NotAbsolute),
        ("/Users/me/../you", PathError::DotComponent),
        ("/Users/me//work", PathError::EmptyComponent),
        ("/System/Volumes/Data/Users/me/work", PathError::Alias),
        ("/Users/me/wo\nrk", PathError::ControlCharacter),
    ];
    for (path, error) in bad {
        let fields: [Observed<'_>; 6] = [
            Observed {
                workspace: path,
                ..base
            },
            Observed {
                git_dir: path,
                ..base
            },
            Observed {
                session_dir: path,
                ..base
            },
            Observed {
                state_dir: path,
                ..base
            },
            Observed {
                run_dir: path,
                ..base
            },
            Observed { pi: path, ..base },
        ];
        for (field, observed) in fields.iter().enumerate() {
            assert_eq!(
                refusal(&policy, observed),
                unreadable(path, error),
                "field {field} is {path:?}"
            );
        }
        let observed = Observed {
            executables: &["/Applications/PieCrust/piecrust-session", path],
            ..base
        };
        assert_eq!(refusal(&policy, &observed), unreadable(path, error));
    }
    Ok(())
}

#[test]
fn cp05_path_is_read_by_the_rules_of_another_system() -> Fixture {
    let report = elsewhere("");
    let windows = Observed {
        workspace: r"C:\work",
        git_dir: r"C:\work\.git",
        session_dir: r"C:\Users\me\AppData\Local\PieCrust\sessions\1",
        state_dir: r"C:\Users\me\AppData\Local\PieCrust\state",
        run_dir: r"C:\Users\me\AppData\Local\PieCrust\run",
        executables: &[r"C:\Program Files\PieCrust\piecrust-session.exe"],
        pi: r"C:\Program Files\PieCrust\pi",
        socket: r"\\.\pipe\piecrust-1",
        ..observed(report.as_bytes())?
    };
    assert_eq!(refusal(&policy(PathFlavor::Windows, "")?, &windows), None);
    assert_eq!(
        refusal(&policy(PathFlavor::Linux, "")?, &windows),
        Some(Refusal::Unreadable {
            path: r"C:\work".to_owned(),
            error: PathError::NotAbsolute,
        })
    );
    // On Linux this is an ordinary directory; on macOS a second name of `/Users`.
    let whole_linux = elsewhere(WHOLE_LINUX);
    let linux = Observed {
        workspace: "/System/Volumes/Data/Users/me/work",
        git_dir: "/System/Volumes/Data/Users/me/work/.git",
        ..observed(whole_linux.as_bytes())?
    };
    assert_eq!(refusal(&policy(PathFlavor::Linux, "")?, &linux), None);
    Ok(())
}

#[test]
fn cp05_git_directory_under_another_name_starts_a_session() -> Fixture {
    let policy = empty()?;
    let base = observed(WHOLE.as_bytes())?;
    for git_dir in [
        "/Users/me/main.git",
        "/Users/me/main",
        "/Users/me/main/.GIT",
        "/Users/me/main/.git/worktrees/a",
        "/",
    ] {
        let observed = Observed { git_dir, ..base };
        assert_eq!(
            refusal(&policy, &observed),
            Some(Refusal::GitDirName {
                git_dir: git_dir.to_owned()
            })
        );
    }
    let observed = Observed {
        git_dir: "/Users/me/main/.git",
        ..base
    };
    assert_eq!(refusal(&policy, &observed), None);
    Ok(())
}

#[test]
fn cp05_socket_path_beyond_the_limit_starts_a_session() -> Fixture {
    // `sun_path` holds 104 bytes on macOS and 108 on Linux, the closing NUL included.
    // A Windows pipe name holds 256 characters.
    let whole_linux = elsewhere(WHOLE_LINUX);
    let whole_windows = elsewhere("");
    for (flavor, limit) in [
        (PathFlavor::MacOs, 103),
        (PathFlavor::Linux, 107),
        (PathFlavor::Windows, 256),
    ] {
        let policy = policy(flavor, "")?;
        let base = match flavor {
            PathFlavor::MacOs => observed(WHOLE.as_bytes())?,
            PathFlavor::Linux => observed(whole_linux.as_bytes())?,
            PathFlavor::Windows => Observed {
                workspace: r"C:\work",
                git_dir: r"C:\work\.git",
                session_dir: r"C:\sessions\1",
                state_dir: r"C:\state",
                run_dir: r"C:\run",
                executables: &[r"C:\piecrust\piecrust-session.exe"],
                pi: r"C:\piecrust\pi",
                ..observed(whole_windows.as_bytes())?
            },
        };
        let fits = "s".repeat(limit);
        let observed = Observed {
            socket: &fits,
            ..base
        };
        assert_eq!(refusal(&policy, &observed), None, "{flavor:?} at the limit");

        let long = "s".repeat(limit + 1);
        let observed = Observed {
            socket: &long,
            ..base
        };
        assert_eq!(
            refusal(&policy, &observed),
            Some(Refusal::SocketPathTooLong {
                bytes: limit + 1,
                limit
            }),
            "{flavor:?} one beyond"
        );
    }

    // The limit counts bytes: 52 two-byte letters do not fit into 103.
    let policy = empty()?;
    let wide = "é".repeat(52);
    let observed = Observed {
        socket: &wide,
        ..observed(WHOLE.as_bytes())?
    };
    assert_eq!(
        refusal(&policy, &observed),
        Some(Refusal::SocketPathTooLong {
            bytes: 104,
            limit: 103
        })
    );
    Ok(())
}

#[test]
fn cp05_listed_port_of_the_session_process_starts_a_session() -> Fixture {
    let listing = policy(PathFlavor::MacOs, LISTING)?;
    let report = format!("{LISTING_LINES}{WHOLE}");
    let base = observed(report.as_bytes())?;
    for own in [5432, 6379] {
        let observed = Observed {
            proxy_port: port(own)?,
            ..base
        };
        assert_eq!(
            refusal(&listing, &observed),
            Some(Refusal::OwnPort(port(own)?))
        );
    }
    let observed = Observed {
        proxy_port: port(5433)?,
        ..base
    };
    assert_eq!(refusal(&listing, &observed), None);
    Ok(())
}

#[test]
fn cp05_probe_and_decision_name_a_check_differently() {
    // The probe writes these names; a report in other words is not understood.
    let names: Vec<&str> = Check::ALL.into_iter().map(Check::name).collect();
    assert_eq!(
        names,
        [
            "workspace-create",
            "session-write",
            "set-user-id",
            "settings-write",
            "git-entry",
            "git-directory",
            "dotenv",
            "workspace-remove",
            "state-read",
            "state-write",
            "program-write",
            "proxy",
            "other-port",
            "outside-signal",
            "outside-environment",
            "user-lookup",
            "file-events",
            "keychain",
            "semaphore",
            "terminal",
            "kernel-interface",
            "process-table",
            "policy-read",
            "policy-write",
            "policy-denied",
            "loopback-port",
        ]
    );
    let words = [Outcome::Done, Outcome::Refused, Outcome::Unclear].map(Outcome::word);
    assert_eq!(words, ["done", "refused", "unclear"]);
}

/// The user has to change something before a session starts, and these words say what.
#[test]
fn cp05_refusal_does_not_say_what_is_in_the_way() -> Fixture {
    let path = |name: &str| format!("/한 곳/{name}");
    let port = std::num::NonZeroU16::new(4321).ok_or("zero")?;
    let refusals = [
        (Refusal::NotOnDisk { listed: path("a") }, "/한 곳/a"),
        (Refusal::ReachableState { root: path("b") }, "/한 곳/b"),
        (Refusal::GitDirName { git_dir: path("c") }, "/한 곳/c"),
        (Refusal::OwnPort(port), "loopback_ports"),
        (Refusal::OwnPort(port), "4321"),
        (Refusal::Probe(ReportError::TooLong), "TooLong"),
    ];
    for (refusal, wanted) in refusals {
        let said = refusal.to_string();
        assert!(said.contains(wanted), "{refusal:?}: {said}");
    }
    let (program, root) = (path("node"), path("ws"));
    let both = Refusal::WritableProgram { program, root }.to_string();
    assert!(both.contains("/한 곳/node") && both.contains("/한 곳/ws"));
    let (bytes, limit) = (104, 103);
    let long = Refusal::SocketPathTooLong { bytes, limit }.to_string();
    assert!(long.contains("104") && long.contains("103"));
    Ok(())
}
