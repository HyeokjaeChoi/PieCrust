//! Looks whether a session can start on this machine, and says how to mend what would stop it. It
//! reads no key and leaves nothing behind.

use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use piecrust_core::Text;
use piecrust_policy::makers::ANTHROPIC;
use piecrust_protocol::MODELS_FILE;
use piecrust_protocol::doctor::{Check, Health};

use crate::repository::{answer, git_of, new_enough};
use crate::start::{own_policy, probe, who_has_keys};
use crate::versions::versions;
use crate::{HasLlmKey, Programs, Refusal};

/// How long git gets to say its version. It starts in no time.
const PATIENCE: Duration = Duration::from_secs(10);

/// What is looked at.
pub struct Examined<'a> {
    /// PieCrust's own folder.
    pub kept: &'a Path,
    /// Where the directories of sessions are made.
    pub run_dir: &'a Path,
    /// Where the policy file of the workspace lies, as in [`Start::state_dir`](crate::Start).
    /// `None` without a workspace.
    pub state_dir: Option<&'a Path>,
    /// The programs of a session, or why they were not found.
    pub programs: Result<Programs, String>,
    /// [`crate::has_llm_key`].
    pub has_llm_key: HasLlmKey,
    /// What is wrong with the file of the user's own servers.
    pub own_servers: Result<(), String>,
}

pub fn doctor(examined: Examined<'_>) -> Vec<Check> {
    let Examined {
        kept,
        run_dir,
        state_dir,
        programs,
        has_llm_key,
        own_servers,
    } = examined;
    let mut checks = vec![check(
        "PieCrust",
        Health::Ok,
        &format!(
            "{} · {} {}",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        ),
        None,
    )];
    match &programs {
        Ok(programs) => {
            for (name, version) in versions(&programs.node, &programs.pi_cli, None) {
                checks.push(check(name.as_str(), Health::Ok, version.as_str(), None));
            }
            checks.push(git(&programs.developer_dir));
        }
        Err(problem) => checks.push(check("node · pi", Health::Fail, problem, None)),
    }
    checks.extend([folder("PieCrust 폴더", kept), folder("세션 폴더", run_dir)]);
    checks.extend(state_dir.map(policy));
    checks.push(
        match programs.map(|programs| probe(kept, run_dir, programs)) {
            Ok(Ok(())) => check("샌드박스", Health::Ok, "시험에 통과했습니다", None),
            Ok(Err(refusal)) => check("샌드박스", Health::Fail, &refusal.to_string(), None),
            Err(_) => check(
                "샌드박스",
                Health::Warn,
                "프로그램을 찾지 못해 시험하지 않았습니다",
                None,
            ),
        },
    );
    if let Err(problem) = own_servers {
        checks.push(check(MODELS_FILE, Health::Fail, &problem, None));
    }
    checks.push(keys(&has_llm_key));
    checks
}

/// One key is enough, or a server that needs none. No value is read.
fn keys(has_llm_key: &HasLlmKey) -> Check {
    let has = who_has_keys(has_llm_key);
    let there = |keyless| {
        let there = has
            .iter()
            .filter(|(maker, has)| *has == Some(true) && maker.is_keyless() == keyless);
        let names: Vec<&str> = there.map(|(maker, _)| maker.name).collect();
        (!names.is_empty()).then(|| names.join(", "))
    };
    let keys = there(false).map(|names| format!("{names}: 있습니다. 값은 읽지 않았습니다"));
    let without = there(true).map(|names| format!("{names}: key 없이 씁니다"));
    let said: Vec<String> = keys.into_iter().chain(without).collect();
    if !said.is_empty() {
        return check("API key", Health::Ok, &said.join(". "), None);
    }
    if has.iter().any(|(_, has)| has.is_none()) {
        return check("API key", Health::Warn, "있는지 확인하지 못했습니다", None);
    }
    // The words of a session that does not start for it, which name the command.
    let refusal = Refusal::NoKey {
        maker: &ANTHROPIC,
        problem: "넣어 둔 항목이 없습니다".to_owned(),
    };
    let fix = refusal.to_string();
    check("API key", Health::Fail, "없습니다", Some(&fix))
}

fn check(name: &str, health: Health, said: &str, fix: Option<&str>) -> Check {
    Check {
        name: Text::new(name),
        health,
        said: Text::new(said),
        fix: fix.map(Text::new),
    }
}

/// The version of the git that a session uses.
fn git(developer_dir: &Path) -> Check {
    let program = git_of(developer_dir);
    #[expect(
        clippy::disallowed_methods,
        reason = "git is asked for its version, and for nothing about a repository"
    )]
    let mut command = Command::new(&program);
    command
        .arg("--version")
        .process_group(0)
        .stdout(Stdio::piped());
    let said = answer(command, Stdio::null(), Instant::now() + PATIENCE)
        .ok()
        .filter(|answer| answer.code == Some(0))
        .and_then(|answer| String::from_utf8(answer.stdout).ok());
    let install = if cfg!(target_os = "macos") {
        "Command Line Tools를 설치하거나 업데이트하세요: xcode-select --install"
    } else {
        "git 2.34 이상을 설치하세요. Ubuntu에서는: sudo apt install git"
    };
    match said.as_deref().map(str::trim) {
        Some(version) if new_enough(version) => check("git", Health::Ok, version, None),
        Some(version) => check("git", Health::Warn, version, Some(install)),
        None => {
            let said = format!("{}를 실행할 수 없습니다", program.display());
            check("git", Health::Fail, &said, Some(install))
        }
    }
}

/// A folder that only its owner gets into, or none yet. Whose it is shows in the probe.
fn folder(name: &str, path: &Path) -> Check {
    let at = path.display();
    match fs::metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let said = format!("{at}: 아직 없습니다. 첫 세션이 만듭니다");
            check(name, Health::Ok, &said, None)
        }
        Err(error) => check(name, Health::Fail, &format!("{at}: {error}"), None),
        Ok(found) if !found.is_dir() => {
            let said = format!("{at}: 폴더가 아닙니다");
            check(name, Health::Fail, &said, Some("그 파일을 옮기세요"))
        }
        Ok(found) if found.mode() & 0o077 != 0 => {
            let said = format!("{at}: 다른 사용자가 들어올 수 있습니다");
            let fix = format!("chmod 700 '{at}'");
            check(name, Health::Fail, &said, Some(&fix))
        }
        Ok(_) => check(name, Health::Ok, &at.to_string(), None),
    }
}

/// Whether the policy file of the workspace is understood.
fn policy(state_dir: &Path) -> Check {
    match own_policy(state_dir) {
        Ok(true) => check("정책 파일", Health::Ok, "읽었습니다", None),
        Ok(false) => check(
            "정책 파일",
            Health::Ok,
            "없습니다. 빈 정책으로 시작합니다",
            None,
        ),
        Err(refusal) => check("정책 파일", Health::Fail, &refusal.to_string(), None),
    }
}

#[cfg(test)]
mod tests {
    use std::hash::{BuildHasher, RandomState};
    use std::sync::{Arc, Condvar, Mutex};

    use piecrust_policy::makers::{MAKERS, MINIMAX};

    use super::*;

    #[test]
    fn cp05_doctor_calls_the_sandbox_well_where_no_session_can_start() {
        let name = format!("piecrust-ill-{:016x}", RandomState::new().hash_one(0_u8));
        let base = std::env::temp_dir().join(name);
        let gone = |name: &str| base.join(name);
        let programs = Programs {
            pi: gone("pi"),
            pi_cli: gone("pi/cli.js"),
            node: gone("node"),
            developer_dir: gone("developer"),
            helper: gone("helper"),
            executables: Vec::new(),
        };
        let checks = doctor(Examined {
            kept: &gone("kept"),
            run_dir: &gone("run"),
            state_dir: None,
            programs: Ok(programs),
            has_llm_key: Box::new(|_| Some(true)),
            own_servers: Ok(()),
        });
        drop(fs::remove_dir_all(&base));
        let sandbox = checks
            .iter()
            .find(|check| check.name.as_str() == "샌드박스");
        assert_eq!(sandbox.map(|check| check.health), Some(Health::Fail));
    }

    /// A store that does not answer takes its whole time for each, and no session would start.
    #[test]
    fn cp30_silent_credential_store_is_asked_for_one_maker_after_the_other() {
        let waiting = Arc::new((Mutex::new(0), Condvar::new()));
        let all = MAKERS.len();
        let has: HasLlmKey = Box::new(move |maker| {
            let (count, more) = &*waiting;
            let mut count = count.lock().ok()?;
            *count += 1;
            more.notify_all();
            let patience = Duration::from_secs(20);
            let few = more.wait_timeout_while(count, patience, |count| *count < all);
            assert!(!few.ok()?.1.timed_out(), "not all at once");
            (*maker != ANTHROPIC).then_some(*maker == MINIMAX)
        });
        let said = who_has_keys(&has);
        let expected = MAKERS.map(|maker| match maker.id {
            "anthropic" => (maker, None),
            id => (maker, Some(id == "minimax")),
        });
        assert_eq!(said, expected);
    }
}
