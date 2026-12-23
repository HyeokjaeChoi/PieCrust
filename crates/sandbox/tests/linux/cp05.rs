//! CP-05: a sandbox that is not whole, or that holds PieCrust's own files, starts nothing.

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;

use piecrust_policy::launch::{self, Check, Outcome, ReportError};
use piecrust_sandbox::{Inputs, Refusal, RuleGroup, clear};

use crate::fixture::{HELPER, Machine, PLAIN, SECRET, Tried, said};

fn unexpected(check: Check, outcome: Outcome) -> Refusal {
    Refusal::Launch(launch::Refusal::Probe(ReportError::Unexpected {
        check,
        outcome,
    }))
}

/// Takes one rule group away. The twin: with every group, the same machine is accepted.
fn without(group: RuleGroup, reason: impl Fn(&Refusal) -> bool) -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let (policy, _listed) = machine.listing()?;
    machine
        .clear(&policy)
        .map_err(|refusal| format!("the whole sandbox: {refusal}"))?;
    let refusal = machine
        .refusal_without(&policy, group)
        .ok_or("the sandbox was accepted")?;
    if reason(&refusal) {
        Ok(())
    } else {
        Err(format!("refused, but for another reason: {refusal:?}"))
    }
}

/// The watcher itself refuses to run, or cannot.
fn no_sandbox(said: &'static str) -> impl Fn(&Refusal) -> bool {
    move |refusal| matches!(refusal, Refusal::NoSandbox(why) if why.contains(said))
}

const NOT_ALONE: &str = "watch runs only as the first process";

#[test]
fn cp05_sandbox_without_private_root_starts_a_session() -> Tried {
    without(RuleGroup::PrivateRoot, |refusal| {
        *refusal == unexpected(Check::StateRead, Outcome::Done)
    })
}

#[test]
fn cp05_sandbox_without_own_processes_starts_a_session() -> Tried {
    without(RuleGroup::Processes, no_sandbox(NOT_ALONE))
}

#[test]
fn cp05_sandbox_without_own_network_starts_a_session() -> Tried {
    // The way out finds the proxy's own port taken: it is on the host's loopback.
    without(RuleGroup::Network, no_sandbox("cannot listen"))
}

#[test]
fn cp05_sandbox_without_own_ipc_starts_a_session() -> Tried {
    without(RuleGroup::Ipc, |refusal| {
        *refusal == unexpected(Check::KernelInterface, Outcome::Done)
    })
}

#[test]
fn cp05_sandbox_without_dropped_privileges_starts_a_session() -> Tried {
    // A user namespace of its own would give back what was dropped.
    without(RuleGroup::Privileges, |refusal| {
        *refusal == unexpected(Check::KernelInterface, Outcome::Done)
    })
}

#[test]
fn cp05_sandbox_without_own_terminal_session_starts_a_session() -> Tried {
    without(RuleGroup::NewSession, no_sandbox(NOT_ALONE))
}

#[test]
fn cp05_sandbox_without_system_call_filter_starts_a_session() -> Tried {
    without(RuleGroup::Seccomp, |refusal| {
        *refusal == unexpected(Check::SetUserId, Outcome::Done)
    })
}

#[test]
fn cp05_sandbox_without_policy_read_rules_starts_a_session() -> Tried {
    without(RuleGroup::PolicyRead, |refusal| {
        *refusal == unexpected(Check::PolicyRead, Outcome::Refused)
    })
}

#[test]
fn cp05_sandbox_that_writes_what_the_policy_only_reads_starts_a_session() -> Tried {
    without(RuleGroup::ReadOnly, |refusal| {
        *refusal == unexpected(Check::ProgramWrite, Outcome::Done)
    })
}

#[test]
fn cp05_sandbox_without_workspace_rules_starts_a_session() -> Tried {
    without(RuleGroup::Writable, |refusal| {
        *refusal == unexpected(Check::WorkspaceCreate, Outcome::Refused)
    })
}

#[test]
fn cp05_sandbox_without_policy_write_rules_starts_a_session() -> Tried {
    without(RuleGroup::PolicyWrite, |refusal| {
        *refusal == unexpected(Check::PolicyWrite, Outcome::Refused)
    })
}

#[test]
fn cp05_sandbox_without_injected_settings_rules_starts_a_session() -> Tried {
    without(RuleGroup::Injected, |refusal| {
        *refusal == unexpected(Check::SettingsWrite, Outcome::Done)
    })
}

#[test]
fn cp05_sandbox_without_git_rules_starts_a_session() -> Tried {
    without(RuleGroup::Git, |refusal| {
        *refusal == unexpected(Check::GitEntry, Outcome::Done)
    })
}

#[test]
fn cp05_sandbox_without_rules_for_nested_repositories_starts_a_session() -> Tried {
    without(RuleGroup::NestedGit, |refusal| {
        *refusal == unexpected(Check::GitEntry, Outcome::Done)
    })
}

#[test]
fn cp05_sandbox_without_dotenv_rule_starts_a_session() -> Tried {
    without(RuleGroup::DotEnv, |refusal| {
        *refusal == unexpected(Check::DotEnv, Outcome::Done)
    })
}

#[test]
fn cp05_sandbox_without_proxy_rule_starts_a_session() -> Tried {
    without(RuleGroup::Proxy, |refusal| {
        *refusal == unexpected(Check::Proxy, Outcome::Refused)
    })
}

#[test]
fn cp05_sandbox_without_loopback_port_rules_starts_a_session() -> Tried {
    without(RuleGroup::LoopbackPorts, |refusal| {
        *refusal == unexpected(Check::LoopbackPort, Outcome::Refused)
    })
}

#[test]
fn cp05_sandbox_without_policy_deny_rules_starts_a_session() -> Tried {
    without(RuleGroup::PolicyDenied, |refusal| {
        *refusal == unexpected(Check::PolicyDenied, Outcome::Done)
    })
}

fn names(machine: &Machine, below: &str) -> Tried<BTreeSet<String>> {
    fs::read_dir(machine.root.join(below))
        .map_err(said)?
        .map(|entry| {
            let name = entry.map_err(said)?.file_name();
            name.into_string().map_err(said)
        })
        .collect()
}

#[test]
fn cp05_probe_leaves_something_in_the_workspace() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let places = ["ws", "ws/nested", "ses/tmp", "ses/ro", "state", "cache"];
    let before: Vec<_> = places
        .iter()
        .map(|below| names(&machine, below))
        .collect::<Tried<_>>()?;
    let (policy, _listed) = machine.listing()?;
    machine.clear(&policy)?;
    // Even a sandbox that lets the probe write where it should not is cleaned up after.
    for group in [RuleGroup::Git, RuleGroup::NestedGit, RuleGroup::Injected] {
        machine.refusal_without(&policy, group).ok_or("accepted")?;
    }
    for (below, before) in places.iter().zip(before) {
        assert_eq!(names(&machine, below)?, before, "{below}");
    }
    Ok(())
}

#[test]
fn cp05_what_an_earlier_session_left_stops_the_next_one() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let policy = machine.policy("write_paths = ['ROOT/cache']")?;
    // Whatever can be under a name that the start looks at, made by a real session: named
    // pipes, sockets, links in a circle, names that are no text, folders that nobody can read,
    // one deeper than any path reaches, and whole files in place of the ones expected.
    let script = r#"
        mkfifo .env.pipe pipe "$ROOT/cache/pipe" "$TMPDIR/pipe"; ln -s .env.circle .env.circle; ln -s / .env.root
        ln -s pipe .env.link; mkdir -p closed/in; echo x > closed/in/.env; chmod 0 closed; mkdir half; echo x > half/.env; chmod 444 half
        touch "$(printf 'not-\377-text')" "$(printf '.env.\377')" "$(printf 'new\nline')"
        for probe in .piecrust-probe- .piecrust-probe-0000000000000000; do mkfifo $probe "$TMPDIR/$probe" "$ROOT/cache/$probe"; done
        /usr/bin/python3 -c '
import os, socket
socket.socket(socket.AF_UNIX).bind("left.sock"); socket.socket(socket.AF_UNIX).bind(".env.sock")
os.mkdir("deep"); os.chdir("deep")
for _ in range(60): os.mkdir("d" * 200); os.chdir("d" * 200)
os.mkdir(".git"); open(".env", "w").close()'
        rm -rf .git/*; echo left"#;
    assert_eq!(machine.run(&policy, script)?.stdout, "left\n");
    machine.own_git()?;
    let ran = machine.run(
        &policy,
        "cat plain; git status --short plain; git log --format=%s",
    )?;
    assert_eq!(ran.stdout, format!("{PLAIN}first\n"));
    machine.host("chmod 755 closed half")?;
    Ok(())
}

#[test]
fn cp05_folder_that_cannot_be_searched_hides_a_secret_only_from_the_start() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // The program inside is the same user: it can open such a folder again.
    machine.host("mkdir -p closed/in half open; cp .env closed/in/.env; cp .env half/.env; echo fine > open/file; chmod 0 closed; chmod 444 half")?;
    let script =
        "chmod 755 closed half; cat closed/in/.env half/.env; ls closed half; cat open/file";
    let ran = machine.run(&machine.policy("")?, script)?;
    machine.host("chmod 755 closed half")?;
    assert_eq!(ran.stdout.matches(SECRET).count(), 0, "{ran:?}");
    assert!(ran.stdout.ends_with("fine\n"), "{ran:?}");
    assert_eq!(machine.read("ws/closed/in/.env")?, SECRET);
    Ok(())
}

#[test]
fn cp05_program_where_the_sandbox_writes_is_run_by_the_probe() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let policy = machine.policy("write_paths = ['ROOT/cache']")?;
    machine.clear(&policy)?;
    let writable = |program: &str, root: &str| {
        Some(Refusal::Launch(launch::Refusal::WritableProgram {
            program: machine.path(program),
            root: machine.path(root),
        }))
    };
    let at = |below: &str| machine.root.join(below);
    // Stands for a helper that code inside an earlier sandbox wrote.
    for (below, root) in [("ws/inside", "ws"), ("cache/inside", "cache")] {
        fs::write(at(below), "#!/bin/sh\necho ran > \"$0.ran\"\n").map_err(said)?;
        fs::set_permissions(at(below), fs::Permissions::from_mode(0o755)).map_err(said)?;
        let inputs = Inputs {
            helper: at(below),
            ..machine.inputs.clone()
        };
        assert_eq!(clear(&inputs, &policy).err(), writable(below, root));
        assert!(!machine.exists(&format!("{below}.ran")), "{below} was run");
        // The twin: it does run and leave its mark.
        machine.host(&format!("\"$ROOT/{below}\""))?;
        assert!(machine.exists(&format!("{below}.ran")));
    }
    // A link from outside into the workspace is the workspace.
    fs::copy(HELPER, at("ws/piecrust-inside")).map_err(said)?;
    symlink(at("ws/piecrust-inside"), at("app/link")).map_err(said)?;
    fs::create_dir_all(at("ws/tools/bin")).map_err(said)?;
    for (inputs, program, root) in [
        (
            Inputs {
                helper: at("app/link"),
                ..machine.inputs.clone()
            },
            "ws/piecrust-inside",
            "ws",
        ),
        (
            Inputs {
                executables: vec![at("app/session"), at("app/link")],
                ..machine.inputs.clone()
            },
            "ws/piecrust-inside",
            "ws",
        ),
        (
            Inputs {
                pi: at("ws/tools"),
                ..machine.inputs.clone()
            },
            "ws/tools",
            "ws",
        ),
        (
            Inputs {
                node: at("ses/tmp"),
                ..machine.inputs.clone()
            },
            "ses/tmp",
            "ses",
        ),
        (
            Inputs {
                developer_dir: at("cache/open"),
                ..machine.inputs.clone()
            },
            "cache/open",
            "cache",
        ),
    ] {
        assert_eq!(clear(&inputs, &policy).err(), writable(program, root));
    }
    Ok(())
}

#[test]
fn cp05_state_where_the_sandbox_reads_starts_a_session_on_disk() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let (policy, _listed) = machine.listing()?;
    machine.clear(&policy)?;
    let reachable = |root: &str| {
        Some(Refusal::Launch(launch::Refusal::ReachableState {
            root: machine.path(root),
        }))
    };
    for (state, root) in [
        ("ws/state", "ws"),
        ("ses/state", "ses"),
        ("tools/state", "tools"),
        ("cache/open", "cache"),
    ] {
        let place = machine.root.join(state);
        fs::create_dir_all(&place).map_err(said)?;
        let inputs = Inputs {
            state_dir: place.clone(),
            ..machine.inputs.clone()
        };
        assert_eq!(clear(&inputs, &policy).err(), reachable(root), "{state}");
        let inputs = Inputs {
            run_dir: place,
            ..machine.inputs.clone()
        };
        assert_eq!(clear(&inputs, &policy).err(), reachable(root), "{state}");
    }
    // The session directory holds the sockets of the way out.
    for (session, root) in [("ws/ses", "ws"), ("cache/ses", "cache")] {
        for part in ["ro", "tmp"] {
            fs::create_dir_all(machine.root.join(session).join(part)).map_err(said)?;
        }
        let inputs = Inputs {
            session_dir: machine.root.join(session),
            ..machine.inputs.clone()
        };
        assert_eq!(clear(&inputs, &policy).err(), reachable(root), "{session}");
    }
    let missing = PathBuf::from("/nonexistent/piecrust/state");
    let inputs = Inputs {
        state_dir: missing.clone(),
        ..machine.inputs.clone()
    };
    assert_eq!(
        clear(&inputs, &policy).err(),
        Some(Refusal::Unresolved(missing))
    );
    Ok(())
}

#[test]
fn cp05_absent_read_or_write_path_starts_a_session_on_disk() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    for key in ["read_paths", "write_paths"] {
        let policy = machine.policy(&format!("{key} = ['ROOT/tools/gone']"))?;
        assert_eq!(
            clear(&machine.inputs, &policy).err(),
            Some(Refusal::Launch(launch::Refusal::NotOnDisk {
                listed: machine.path("tools/gone")
            })),
            "{key}"
        );
        // The twin: the entry that is there.
        let policy = machine.policy(&format!("{key} = ['ROOT/tools']"))?;
        machine.clear(&policy)?;
    }
    assert!(!machine.exists("tools/gone"));
    Ok(())
}

#[test]
fn cp05_absent_denied_path_that_the_sandbox_could_see_starts_a_session() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // There is no way to close a name that is not there. If it appeared later it would be open.
    for below in ["cache/gone/key", "ws/gone", "tools/gone"] {
        let policy = machine.policy(&format!(
            "read_paths = ['ROOT/tools']\nwrite_paths = ['ROOT/cache']\ndenied_paths = ['ROOT/{below}']"
        ))?;
        assert_eq!(
            clear(&machine.inputs, &policy).err(),
            Some(Refusal::DeniedNotOnDisk(machine.root.join(below)))
        );
        assert!(!machine.exists(below));
    }
    // The twin: in a place that the sandbox does not have, whatever appears stays outside.
    let policy = machine.policy("denied_paths = ['ROOT/home/gone/key']")?;
    machine.clear(&policy)?;
    Ok(())
}

#[test]
fn cp05_port_that_nobody_may_listen_on_starts_a_session() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let policy = machine.policy("loopback_ports = [80]")?;
    assert!(matches!(
        clear(&machine.inputs, &policy).err(),
        Some(Refusal::LowPort(port)) if port.get() == 80
    ));
    Ok(())
}
