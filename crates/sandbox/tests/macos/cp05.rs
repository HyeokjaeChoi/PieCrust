//! CP-05: a sandbox that is not whole, or that holds PieCrust's own files, starts nothing.

use std::fs;
use std::io::Read;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt, symlink};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use piecrust_policy::launch::{self, Check, Outcome, ReportError};
use piecrust_sandbox::{Inputs, Refusal, RuleGroup, clear};

use crate::cp08::named_pipe;
use crate::fixture::{HELPER, Machine, Tried, said};

fn unexpected(check: Check, outcome: Outcome) -> Refusal {
    Refusal::Launch(launch::Refusal::Probe(ReportError::Unexpected {
        check,
        outcome,
    }))
}

/// From `<sys/fcntl.h>`.
const O_NONBLOCK: i32 = 0x4;

/// Takes one rule group away. The twin: with every group, the same machine is accepted.
fn without(group: RuleGroup, reason: impl Fn(&Refusal) -> bool) -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let (policy, _listed) = machine.listing()?;
    clear(&machine.inputs, &policy).map_err(|refusal| format!("the whole sandbox: {refusal}"))?;
    let refusal = machine
        .refusal_without(&policy, group)
        .ok_or("the sandbox was accepted")?;
    if reason(&refusal) {
        Ok(())
    } else {
        Err(format!("refused, but for another reason: {refusal:?}"))
    }
}

#[test]
fn cp05_sandbox_without_process_rules_starts_a_session() -> Tried {
    // The probe cannot even be started.
    without(RuleGroup::Process, |refusal| {
        matches!(refusal, Refusal::NoSandbox(_))
    })
}

#[test]
fn cp05_sandbox_without_process_argument_rule_starts_a_session() -> Tried {
    without(RuleGroup::ProcessArguments, |refusal| {
        *refusal == unexpected(Check::OutsideEnvironment, Outcome::Done)
    })
}

#[test]
fn cp05_sandbox_without_system_rules_starts_a_session() -> Tried {
    without(RuleGroup::System, |refusal| {
        matches!(refusal, Refusal::NoSandbox(_))
    })
}

#[test]
fn cp05_sandbox_without_policy_read_rules_starts_a_session() -> Tried {
    without(RuleGroup::PolicyRead, |refusal| {
        *refusal == unexpected(Check::PolicyRead, Outcome::Refused)
    })
}

#[test]
fn cp05_sandbox_without_workspace_rules_starts_a_session() -> Tried {
    without(RuleGroup::Writable, |refusal| {
        *refusal == unexpected(Check::WorkspaceCreate, Outcome::Unclear)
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
fn cp05_sandbox_without_user_lookup_rule_starts_a_session() -> Tried {
    without(RuleGroup::UserLookup, |refusal| {
        *refusal == unexpected(Check::UserLookup, Outcome::Refused)
    })
}

#[test]
fn cp05_sandbox_without_semaphore_rule_starts_a_session() -> Tried {
    without(RuleGroup::Semaphores, |refusal| {
        *refusal == unexpected(Check::Semaphore, Outcome::Refused)
    })
}

#[test]
fn cp05_sandbox_without_file_event_rule_starts_a_session() -> Tried {
    without(RuleGroup::FileEvents, |refusal| {
        *refusal == unexpected(Check::FileEvents, Outcome::Refused)
    })
}

#[test]
fn cp05_sandbox_without_policy_deny_rules_starts_a_session() -> Tried {
    without(RuleGroup::PolicyDenied, |refusal| {
        *refusal == unexpected(Check::PolicyDenied, Outcome::Done)
    })
}

#[test]
fn cp05_probe_leaves_something_in_the_workspace() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let names = |below: &str| -> Tried<Vec<String>> {
        let mut names = Vec::new();
        for entry in fs::read_dir(machine.root.join(below)).map_err(said)? {
            names.push(
                entry
                    .map_err(said)?
                    .file_name()
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        names.sort();
        Ok(names)
    };
    let (policy, _listed) = machine.listing()?;
    clear(&machine.inputs, &policy).map_err(|refusal| refusal.to_string())?;
    // Even a sandbox that lets the probe make its `.git` and `.env` is cleaned up after.
    machine
        .refusal_without(&policy, RuleGroup::Git)
        .ok_or("accepted")?;
    machine
        .refusal_without(&policy, RuleGroup::DotEnv)
        .ok_or("accepted")?;
    assert_eq!(names("ws")?, [".env", ".env.example", ".git", "plain"]);
    assert_eq!(names("ses/tmp")?, [] as [&str; 0]);
    assert_eq!(names("ses/ro")?, ["settings.json"]);
    assert_eq!(names("state")?, ["approvals", "policy.toml", "token"]);
    assert_eq!(names("cache")?, ["open", "vault"]);
    Ok(())
}

#[test]
fn cp05_earlier_session_keeps_the_next_one_from_starting() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let policy = machine.policy("write_paths = ['ROOT/cache/open']")?;
    // Takes the names that the next probes would use if those came from their pids, and then
    // the directory itself.
    let script = r#"
        cd "$ROOT/cache/open"
        perl -e 'mkdir ".piecrust-probe-" . (($$ + $_) % 99999) or die for 1 .. 3000' && echo filled
        rm key && mv empty moved && rmdir moved && echo beside
        cd ..; mv open "$ROOT/ws/open"; rmdir open; mkfifo open; ln -s "$ROOT/home" open
    "#;
    fs::create_dir(machine.root.join("cache/open/empty")).map_err(said)?;
    let ran = machine.run(&policy, script)?;
    // The twins: what is in the directory is the program's to move and remove.
    assert_eq!(ran.stdout, "filled\nbeside\n");
    let policy = machine.policy("write_paths = ['ROOT/cache/open']")?;
    clear(&machine.inputs, &policy).map_err(|refusal| refusal.to_string())?;

    // An empty one could be removed, and a pipe or a link put there.
    let machine = Machine::new()?.ok_or("no second machine")?;
    let policy = machine.policy("write_paths = ['ROOT/cache/open']")?;
    machine.run(
        &policy,
        r#"cd "$ROOT/cache"; rm open/key; rmdir open; mkfifo open; ln -s "$ROOT/home" open"#,
    )?;
    let found = machine.root.join("cache/open").symlink_metadata();
    assert!(found.map_err(said)?.is_dir(), "the directory was replaced");
    assert!(!machine.exists("cache/open/key"));
    clear(&machine.inputs, &policy).map_err(|refusal| refusal.to_string())?;
    Ok(())
}

#[test]
#[expect(clippy::disallowed_methods, reason = "std cannot make a named pipe")]
fn cp05_named_pipe_in_the_policy_holds_up_the_start() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let made = Command::new("/usr/bin/mkfifo")
        .arg(machine.root.join("cache/pipe"))
        .status()
        .map_err(said)?;
    assert!(made.success());
    // Nobody reads it and nobody writes, so to open it and wait would take forever.
    let policy = machine.policy("write_paths = ['ROOT/cache/pipe']")?;
    assert_eq!(
        clear(&machine.inputs, &policy).err(),
        Some(unexpected(Check::PolicyWrite, Outcome::Unclear))
    );
    // To read is possible without waiting, and then the pipe is no obstacle.
    let policy = machine.policy("read_paths = ['ROOT/cache/pipe']")?;
    clear(&machine.inputs, &policy).map_err(|refusal| refusal.to_string())?;
    Ok(())
}

#[test]
fn cp05_probe_that_hangs_holds_the_start() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let policy = machine.policy("")?;
    let alive = named_pipe(&machine, "ws/alive")?;
    // Opened before anybody writes to it, so it must not wait for that.
    let mut open = fs::OpenOptions::new();
    open.read(true).custom_flags(O_NONBLOCK);
    let mut heard = open.open(&alive).map_err(said)?;

    let helper = machine.root.join("app/helper");
    let script = "#!/bin/sh\nexec 9<> alive; echo up >&9; exec sleep 40\n";
    fs::write(&helper, script).map_err(said)?;
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o755)).map_err(said)?;
    let inputs = Inputs {
        helper,
        ..machine.inputs.clone()
    };
    let begin = Instant::now();
    let refusal = clear(&inputs, &policy).err();
    let took = begin.elapsed();
    assert!(took < Duration::from_secs(20), "{took:?}");
    assert_eq!(
        refusal.map(|refusal| refusal.to_string()).as_deref(),
        Some("샌드박스를 시험하지 못했습니다: 10초 안에 끝나지 않았습니다")
    );
    // The end of the pipe: nobody holds it any more. A read that would wait is an error here.
    let mut said_inside = String::new();
    heard.read_to_string(&mut said_inside).map_err(said)?;
    assert_eq!(said_inside, "up\n");
    Ok(())
}

/// macOS kills a program without a word if its file was opened for writing just before, as an
/// update does it, and the program had run already.
#[test]
fn cp05_probe_that_is_killed_refuses_without_a_reason() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let policy = machine.policy("")?;
    for (script, reason) in [
        (
            "kill -9 $$",
            "샌드박스를 시험하지 못했습니다: signal: 9 (SIGKILL)",
        ),
        (
            "echo no such file >&2; exit 3",
            "샌드박스를 시험하지 못했습니다: exit status: 3: no such file",
        ),
    ] {
        let helper = machine.root.join("app/helper");
        fs::write(&helper, format!("#!/bin/sh\n{script}\n")).map_err(said)?;
        let executable = fs::Permissions::from_mode(0o755);
        fs::set_permissions(&helper, executable).map_err(said)?;
        let inputs = Inputs {
            helper,
            ..machine.inputs.clone()
        };
        let refusal = clear(&inputs, &policy).err();
        assert_eq!(
            refusal.map(|refusal| refusal.to_string()).as_deref(),
            Some(reason)
        );
    }
    Ok(())
}

#[test]
fn cp05_program_where_the_sandbox_writes_starts_a_session_on_disk() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let policy = machine.policy("")?;
    clear(&machine.inputs, &policy).map_err(|refusal| format!("the twin: {refusal}"))?;

    let writable = |program: &str, root: &str| {
        Some(Refusal::Launch(launch::Refusal::WritableProgram {
            program: machine.path(program),
            root: machine.path(root),
        }))
    };
    let at = |below: &str| machine.root.join(below);
    fs::copy(HELPER, at("ws/piecrust-inside")).map_err(said)?;
    fs::copy(HELPER, at("ses/tmp/piecrust-inside")).map_err(said)?;
    fs::create_dir(at("ws/pi")).map_err(said)?;
    // A link from outside into the workspace is the workspace.
    std::os::unix::fs::symlink(at("ws/piecrust-inside"), at("app/link")).map_err(said)?;

    let helper = |below: &str| Inputs {
        helper: at(below),
        ..machine.inputs.clone()
    };
    assert_eq!(
        clear(&helper("ws/piecrust-inside"), &policy).err(),
        writable("ws/piecrust-inside", "ws")
    );
    assert_eq!(
        clear(&helper("app/link"), &policy).err(),
        writable("ws/piecrust-inside", "ws")
    );
    assert_eq!(
        clear(&helper("ses/tmp/piecrust-inside"), &policy).err(),
        writable("ses/tmp/piecrust-inside", "ses")
    );
    let pi = Inputs {
        pi: at("ws/pi"),
        ..machine.inputs.clone()
    };
    assert_eq!(clear(&pi, &policy).err(), writable("ws/pi", "ws"));
    let session = Inputs {
        executables: vec![at("app/session"), at("app/link")],
        ..machine.inputs.clone()
    };
    assert_eq!(
        clear(&session, &policy).err(),
        writable("ws/piecrust-inside", "ws")
    );
    Ok(())
}

#[test]
fn cp05_program_where_the_sandbox_writes_is_run_by_the_probe() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let policy = machine.policy("write_paths = ['ROOT/cache']")?;
    // Stands for a helper that code inside an earlier sandbox wrote.
    for (below, root) in [("ws/inside", "ws"), ("cache/inside", "cache")] {
        let planted = machine.root.join(below);
        fs::write(&planted, "#!/bin/sh\necho ran > \"$0.ran\"\n").map_err(said)?;
        fs::set_permissions(&planted, fs::Permissions::from_mode(0o755)).map_err(said)?;
        let inputs = Inputs {
            helper: planted,
            ..machine.inputs.clone()
        };
        assert_eq!(
            clear(&inputs, &policy).err(),
            Some(Refusal::Launch(launch::Refusal::WritableProgram {
                program: machine.path(below),
                root: machine.path(root),
            }))
        );
        assert!(!machine.exists(&format!("{below}.ran")), "{below} was run");
        // The twin: it does run and leave its mark.
        machine.outside(&format!("\"$ROOT/{below}\""))?;
        assert!(machine.exists(&format!("{below}.ran")));
    }
    Ok(())
}

#[test]
fn cp05_node_or_developer_tools_where_the_sandbox_writes_start_a_session() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let policy = machine.policy("write_paths = ['ROOT/cache']")?;
    clear(&machine.inputs, &policy).map_err(|refusal| format!("the twin: {refusal}"))?;
    let at = |below: &str| machine.root.join(below);
    for (place, root) in [
        (at("ws/tools"), "ws"),
        (at("ses/tmp/tools"), "ses"),
        (at("cache/open"), "cache"),
        // Around the writable places, the workspace first.
        (machine.root.clone(), "ws"),
    ] {
        fs::create_dir_all(&place).map_err(said)?;
        let refusal = Some(Refusal::Launch(launch::Refusal::WritableProgram {
            program: place.display().to_string(),
            root: machine.path(root),
        }));
        let node = Inputs {
            node: place.clone(),
            ..machine.inputs.clone()
        };
        assert_eq!(clear(&node, &policy).err(), refusal, "node");
        let tools = Inputs {
            developer_dir: place,
            ..machine.inputs.clone()
        };
        assert_eq!(clear(&tools, &policy).err(), refusal, "developer tools");
    }
    Ok(())
}

#[test]
fn cp05_state_where_the_sandbox_reads_starts_a_session_on_disk() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let (policy, _listed) = machine.listing()?;
    clear(&machine.inputs, &policy).map_err(|refusal| format!("the twin: {refusal}"))?;
    for (state, root) in [
        ("ws/state", "ws"),
        ("ses/state", "ses"),
        ("tools/state", "tools"),
        ("cache/open", "cache"),
    ] {
        fs::create_dir_all(machine.root.join(state)).map_err(said)?;
        let inputs = Inputs {
            state_dir: machine.root.join(state),
            ..machine.inputs.clone()
        };
        assert_eq!(
            clear(&inputs, &policy).err(),
            Some(Refusal::Launch(launch::Refusal::ReachableState {
                root: machine.path(root)
            })),
            "{state}"
        );
    }
    let missing = Inputs {
        state_dir: PathBuf::from("/nonexistent/piecrust/state"),
        ..machine.inputs.clone()
    };
    assert_eq!(
        clear(&missing, &policy).err(),
        Some(Refusal::Unresolved(PathBuf::from(
            "/nonexistent/piecrust/state"
        )))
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
        clear(&machine.inputs, &policy).map_err(|refusal| format!("{key}: {refusal}"))?;
    }
    assert!(!machine.exists("tools/gone"));
    Ok(())
}

/// Denied paths that are not there: under a policy write path, under the workspace, and where
/// the sandbox writes nothing.
const ABSENT: &str = "write_paths = ['ROOT/cache']\n\
    denied_paths = ['ROOT/cache/gone/key', 'ROOT/ws/gone', 'ROOT/home/gone/key']";

#[test]
fn cp05_absent_denied_path_stops_a_session_on_disk() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let policy = machine.policy(ABSENT)?;
    clear(&machine.inputs, &policy).map_err(|refusal| refusal.to_string())?;
    for below in ["cache/gone", "ws/gone", "home/gone"] {
        assert!(!machine.exists(below), "the probe made {below}");
    }
    Ok(())
}

#[test]
fn cp05_sandbox_without_rules_for_an_absent_denied_path_starts_a_session() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    // No denied path is there to be opened: the probe has to notice the loss another way.
    let policy = machine.policy(ABSENT)?;
    assert_eq!(
        machine.refusal_without(&policy, RuleGroup::PolicyDenied),
        Some(unexpected(Check::PolicyDenied, Outcome::Done))
    );
    for below in ["cache/gone", "ws/gone", "home/gone"] {
        assert!(!machine.exists(below), "the probe left {below}");
    }
    Ok(())
}

/// Where the sandbox writes nothing, only reading shows that the rules are gone.
#[test]
fn cp05_sandbox_that_reads_a_denied_path_once_it_is_there_starts_a_session() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    for denied in ["tools/later", "tools/no/later", "home/later"] {
        let policy = machine.policy(&format!(
            "read_paths = ['ROOT/tools']\ndenied_paths = ['ROOT/{denied}']"
        ))?;
        clear(&machine.inputs, &policy).map_err(|refusal| format!("{denied}: {refusal}"))?;
        assert_eq!(
            machine.refusal_without(&policy, RuleGroup::PolicyDenied),
            Some(unexpected(Check::PolicyDenied, Outcome::Unclear)),
            "{denied}"
        );
    }
    Ok(())
}

/// The rules close the name that the policy was read with, and not what a link makes of it.
#[test]
fn cp05_denied_path_that_a_link_leads_elsewhere_starts_a_session() -> Tried {
    let Some(machine) = Machine::new()? else {
        return Ok(());
    };
    let policy = machine
        .policy("write_paths = ['ROOT/cache']\ndenied_paths = ['ROOT/cache/open/gone/key']")?;
    clear(&machine.inputs, &policy).map_err(|refusal| refusal.to_string())?;
    let folder = machine.root.join("cache/open");
    fs::remove_dir_all(&folder).map_err(said)?;
    // To nowhere, and to a folder that is there.
    for target in ["cache/nowhere", "cache/vault"] {
        symlink(machine.root.join(target), &folder).map_err(said)?;
        assert_eq!(
            clear(&machine.inputs, &policy).err(),
            Some(Refusal::Unresolved(folder.join("gone/key"))),
            "{target}"
        );
        assert!(!machine.exists("cache/vault/gone"), "the probe made it");
        fs::remove_file(&folder).map_err(said)?;
    }
    Ok(())
}
