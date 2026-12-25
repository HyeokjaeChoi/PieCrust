//! Real host commands, from an approval to the last process. All of them are harmless.
//!
//! No test waits for time. Every process of a command holds a named pipe open, and reading it
//! ends when the last of them is gone. A survivor makes the test hang and fail.
#![cfg(any(target_os = "macos", target_os = "linux"))]

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::hash::{BuildHasher, RandomState};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use piecrust_policy::Policy;
use piecrust_policy::approval::{Action, Answer, Approved, Effect, Event, UiId, step};
use piecrust_policy::host_command::HostCommand;
use piecrust_policy::path::PathFlavor;
use piecrust_sandbox::process_tree::{
    End, Finished, OUTPUT_LIMIT, Running, Stop, Surroundings, run,
};

type Tried<T = ()> = Result<T, Box<dyn std::error::Error>>;

const PATH: &str = "/usr/bin:/bin";
/// The `sh` of Ubuntu knows no descriptor above 9.
const BASH: &str = "/bin/bash";

/// A directory of this test, away from every real one.
struct Place(PathBuf);

impl Place {
    fn new() -> Tried<Self> {
        let name = format!("pc-{:016x}", RandomState::new().hash_one(0_u8));
        let path = fs::canonicalize(std::env::temp_dir())?.join(name);
        fs::create_dir(&path)?;
        Ok(Self(path))
    }

    /// Every process of a command that opens it is counted.
    #[expect(clippy::disallowed_methods, reason = "std cannot make a named pipe")]
    fn alive(&self) -> Tried<PathBuf> {
        let path = self.0.join("alive");
        let made = Command::new("/usr/bin/mkfifo").arg(&path).status()?;
        assert!(made.success());
        Ok(path)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

/// The way that every command goes: asked, shown, approved, recorded.
fn approved(program: &str, real: &str, arguments: &[&str]) -> Tried<Approved<HostCommand>> {
    let mut fields = vec!["workspace", program, real];
    fields.extend(arguments);
    let command = HostCommand::from_fields(&fields).ok_or("it cannot be shown")?;
    let policy = Policy::parse("", PathFlavor::MacOs, |_| None).map_err(|e| format!("{e:?}"))?;
    let past = piecrust_policy::recovery::read(b"").map_err(|e| format!("{e:?}"))?;
    let mut state = piecrust_policy::recovery::recover(past, &policy);
    let ui = UiId(1);
    step(&mut state, Event::UiAttached(ui)).for_each(drop);
    let asked = Event::Submitted(Action::HostCommand(command));
    let Some(Effect::Show { id, unknown, .. }) = step(&mut state, asked).last() else {
        return Err("not shown".into());
    };
    let answer = Event::Answered {
        ui,
        id,
        unknown,
        answer: Answer::Approve,
    };
    step(&mut state, answer).for_each(drop);
    match step(&mut state, Event::IntentRecorded(id)).last() {
        Some(Effect::StartHostCommand(approved)) => Ok(approved),
        _ => Err("not started".into()),
    }
}

fn start(directory: &Path, approved: Approved<HostCommand>) -> Tried<(Running, Stop)> {
    let surroundings = Surroundings {
        helper: env!("CARGO_BIN_EXE_piecrust-inside").as_ref(),
        directory,
        path: PATH.as_ref(),
        home: directory,
        language: Some(OsStr::new("ko_KR.UTF-8")),
    };
    Ok(run(approved, &surroundings)?)
}

/// Runs a program of the system to its end.
fn finished(directory: &Path, program: &str, arguments: &[&str]) -> Tried<Finished> {
    let (running, _stop) = start(directory, approved(program, program, arguments)?)?;
    Ok(running.wait())
}

fn text(finished: &Finished) -> String {
    String::from_utf8_lossy(&finished.output).into_owned()
}

#[test]
fn cp14_argument_arrives_changed_at_the_program() -> Tried {
    let place = Place::new()?;
    let hard = [
        "",
        " a  b ",
        "\"'\\",
        "$HOME `id` $(id) *",
        "끝 🙂",
        "two\nlines",
        "\\",
    ];
    let mut given = vec!["[%s]"];
    given.extend(hard);
    let printed = finished(&place.0, "/usr/bin/printf", &given)?;
    let expected = "[][ a  b ][\"'\\][$HOME `id` $(id) *][끝 🙂][two\nlines][\\]";
    assert_eq!(
        (printed.end, text(&printed).as_str()),
        (End::Exited(0), expected)
    );
    assert_eq!(printed.left_out, 0);
    Ok(())
}

/// rustup and OrbStack choose what to do by the name.
#[test]
fn cp01_program_runs_under_another_name_or_in_another_directory() -> Tried {
    let place = Place::new()?;
    let arguments = ["-c", "echo \"$0\"; /bin/pwd"];
    let command = approved("/opt/found/name", "/bin/sh", &arguments)?;
    let (running, _stop) = start(&place.0, command)?;
    let said = running.wait();
    let directory = place.0.to_str().ok_or("not UTF-8")?;
    assert_eq!(text(&said), format!("/opt/found/name\n{directory}\n"));
    Ok(())
}

/// The test has the whole environment of the test runner.
#[test]
fn cp14_environment_holds_more_than_what_was_given() -> Tried {
    let place = Place::new()?;
    let said = finished(&place.0, "/usr/bin/env", &[])?;
    let mut lines: Vec<String> = text(&said).lines().map(str::to_owned).collect();
    lines.sort();
    let home = format!("HOME={}", place.0.display());
    assert_eq!(
        lines,
        [home.as_str(), "LANG=ko_KR.UTF-8", "PATH=/usr/bin:/bin"]
    );
    Ok(())
}

/// Set for the process that plays the session process.
const SESSION_PROCESS: &str = "PIECRUST_TEST_SESSION_PROCESS";

/// This test, in a process of its own that is told its part.
#[expect(clippy::disallowed_methods, reason = "a session process of its own")]
fn this_test(name: &str, directory: &Path) -> Tried<Command> {
    let mut command = Command::new("/usr/bin/script");
    // A terminal, and descriptors 9 and 900 for every process that does not close them. The
    // second lies above the limit, where a count up to the limit does not come.
    let open = "ulimit -Sn 1024 && exec 9</etc/hosts 900</etc/hosts && ulimit -Sn 256 && \
                exec \"$TEST\" --exact \"$NAME\" --nocapture";
    if cfg!(target_os = "macos") {
        command.args(["-q", "/dev/null", BASH, "-c", open]);
    } else {
        // `script` gives the text to this shell.
        command.args(["-qec", open, "/dev/null"]).env("SHELL", BASH);
    }
    command
        .env("TEST", std::env::current_exe()?)
        .env("NAME", name)
        .env(SESSION_PROCESS, directory);
    Ok(command)
}

#[expect(
    clippy::disallowed_methods,
    reason = "a test tells its other process its part"
)]
fn part() -> Option<PathBuf> {
    std::env::var_os(SESSION_PROCESS).map(PathBuf::from)
}

#[test]
fn cp14_program_has_input_or_a_terminal_or_a_file_of_the_session_process() -> Tried {
    const LOOK: &str = "
        cat
        (: </dev/tty) 2>/dev/null && echo terminal
        for i in 0 1 2 3 4 5 6 7 8 9 900; do (eval \": <&$i\") 2>/dev/null && echo open $i; done
        echo end";
    if let Some(directory) = part() {
        for descriptor in ["9", "900"] {
            File::open(Path::new("/dev/fd").join(descriptor))?;
        }
        let said = finished(&directory, BASH, &["-c", LOOK])?;
        fs::write(directory.join("said"), text(&said))?;
        return Ok(());
    }
    let place = Place::new()?;
    let name = "cp14_program_has_input_or_a_terminal_or_a_file_of_the_session_process";
    let ran = this_test(name, &place.0)?.stdin(Stdio::null()).output()?;
    assert!(ran.status.success(), "{ran:?}");
    let said = fs::read_to_string(place.0.join("said"))?;
    assert_eq!(said, "open 0\nopen 1\nopen 2\nend\n");
    Ok(())
}

#[test]
fn cp14_output_has_no_end() -> Tried {
    let place = Place::new()?;
    let script = "head -c 60000 /dev/zero | tr '\\0' a; echo middle >&2; echo end";
    let said = finished(&place.0, "/bin/sh", &["-c", script])?;
    assert_eq!((OUTPUT_LIMIT, said.output.len()), (51_200, 51_200));
    assert_eq!(said.left_out, 60_000 + 7 + 4 - 51_200);
    assert!(text(&said).ends_with("aamiddle\nend\n"));
    // One that never ends takes no more room, and ends when it is told to.
    let endless = approved("/usr/bin/yes", "/usr/bin/yes", &["y"])?;
    let (running, stop) = start(&place.0, endless)?;
    drop(stop);
    let said = running.wait();
    assert!(said.end == End::Stopped && said.output.len() <= 51_200);
    Ok(())
}

#[test]
fn cp14_way_a_program_ended_is_lost() -> Tried {
    let place = Place::new()?;
    let end = |script: &str| finished(&place.0, "/bin/sh", &["-c", script]).map(|it| it.end);
    assert_eq!(end("exit 3")?, End::Exited(3));
    assert_eq!(end("kill -SEGV $$")?, End::Killed(11));
    let missing = finished(&place.0, "/opt/missing/program", &[])?;
    assert_eq!(
        (missing.end, text(&missing).as_str()),
        (End::NotStarted(2), "")
    );
    let not_executable = finished(&place.0, "/etc/hosts", &[])?;
    assert_eq!(not_executable.end, End::NotStarted(13));
    Ok(())
}

/// Descendants that a dead parent does not take along: one that ignores what can be ignored, one
/// in a process group of its own, and on Linux one in a session of its own whose parent is dead.
/// All hold the pipe that is `$1`, and with the program they write [`LINES`] lines to it.
const DESCENDANTS: &str = if cfg!(target_os = "linux") {
    r#"
    exec 9<> "$1"
    (trap '' HUP TERM INT; echo one >&9; exec sleep 1000) &
    perl -e 'setpgrp(0, 0); syswrite(STDOUT, "x"); exec "sleep", "1000"' &
    (setsid sh -c '(echo three >&9; exec sleep 1000) &' &)
    echo two >&9
"#
} else {
    r#"
    exec 9<> "$1"
    (trap '' HUP TERM INT; echo one >&9; exec sleep 1000) &
    perl -e 'setpgrp(0, 0); syswrite(STDOUT, "x"); exec "sleep", "1000"' &
    echo two >&9
"#
};
const LINES: usize = if cfg!(target_os = "linux") { 3 } else { 2 };

/// Reads the lines that say that everything is there, and gives back the pipe.
fn all_there(alive: &Path, count: usize) -> Tried<(BufReader<File>, String)> {
    let mut alive = BufReader::new(File::open(alive)?);
    let mut lines = Vec::new();
    for _ in 0..count {
        assert!(alive.read_until(b'\n', &mut lines)? > 0);
    }
    Ok((alive, String::from_utf8(lines)?))
}

/// macOS wakes who waits for the death of a child also when it is only stopped.
#[test]
fn cp14_command_that_is_only_stopped_counts_as_ended() -> Tried {
    let place = Place::new()?;
    // The time after it is stopped is for the watcher, to take that for something it is not.
    let script = "(until /bin/ps -o state= -p $$ | grep -q T; do sleep 0.1; done; \
                  sleep 1; kill -CONT $$) & kill -STOP $$; wait; exit 7";
    let done = finished(&place.0, BASH, &["-c", script])?;
    assert_eq!(done.end, End::Exited(7), "{}", text(&done));
    Ok(())
}

#[test]
fn cp08_stopped_command_leaves_a_process_behind() -> Tried {
    let place = Place::new()?;
    let alive = place.alive()?;
    let script = format!("{DESCENDANTS} wait");
    let arguments = ["-c", &script, "sh", alive.to_str().ok_or("not UTF-8")?];
    let (running, stop) = start(&place.0, approved("/bin/sh", "/bin/sh", &arguments)?)?;
    let (mut there, _) = all_there(&alive, LINES)?;
    drop(stop);
    assert_eq!(running.wait().end, End::Stopped);
    // Nobody has it open any more. A survivor would make this wait for ever.
    assert_eq!(there.read_to_end(&mut Vec::new())?, 0);
    Ok(())
}

#[test]
fn cp08_program_that_is_done_leaves_a_process_behind() -> Tried {
    let place = Place::new()?;
    let done = finished(&place.0, "/bin/sh", &["-c", "sleep 1000 & echo $!; exit 3"])?;
    assert_eq!(done.end, End::Exited(3));
    assert!(!signal("0", text(&done).trim())?, "{done:?}");
    Ok(())
}

/// The test starts itself a second time to have a real session process to kill.
#[test]
fn cp08_command_outlives_a_killed_session_process() -> Tried {
    let script = format!("{DESCENDANTS} wait");
    if let Some(directory) = part() {
        let alive = directory.join("alive");
        let arguments = ["-c", &script, "sh", alive.to_str().ok_or("not UTF-8")?];
        // Reading too, or opening it would wait for the reader.
        let mut open = OpenOptions::new().read(true).write(true).open(&alive)?;
        writeln!(open, "{}", std::process::id())?;
        let (running, _stop) = start(&directory, approved("/bin/sh", "/bin/sh", &arguments)?)?;
        running.wait();
        return Err("the session process was not killed".into());
    }
    let place = Place::new()?;
    let alive = place.alive()?;
    let name = "cp08_command_outlives_a_killed_session_process";
    let mut session = this_test(name, &place.0)?
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()?;
    let (mut there, lines) = all_there(&alive, LINES + 1)?;
    let pid = lines.lines().next().ok_or("no pid")?;
    assert!(signal("KILL", pid)?);
    session.wait()?;
    assert_eq!(there.read_to_end(&mut Vec::new())?, 0);
    Ok(())
}

/// Whether there was a process to send it to.
#[expect(clippy::disallowed_methods, reason = "std cannot send a signal")]
fn signal(signal: &str, pid: &str) -> Tried<bool> {
    let mut kill = Command::new("/bin/kill");
    Ok(kill.args(["-s", signal, pid]).status()?.success())
}

/// Without the watcher nobody can say that nothing is left.
#[test]
fn cp03_command_without_its_watcher_counts_as_done() -> Tried {
    let place = Place::new()?;
    let lost = finished(&place.0, "/bin/sh", &["-c", "kill -KILL $PPID; echo on"])?;
    assert_eq!(lost.end, End::Unknown);
    Ok(())
}

/// On Linux only SIGKILL ends the watcher before the command.
#[cfg(target_os = "linux")]
#[test]
fn cp03_signal_to_the_watcher_loses_the_end_of_a_command() -> Tried {
    let place = Place::new()?;
    let script = "kill -HUP $PPID; kill -TERM $PPID; exit 3";
    let done = finished(&place.0, "/bin/sh", &["-c", script])?;
    assert_eq!(done.end, End::Exited(3));
    Ok(())
}

/// A process that calls `setsid` gets away on macOS. It must not hold up the report as well.
#[test]
fn cp08_detached_process_holds_up_the_report() -> Tried {
    let place = Place::new()?;
    let script = "use POSIX; pipe(R, W); if (!fork) { setsid(); syswrite(STDOUT, \"$$\\n\"); \
                  exec \"sleep\", \"1000\" } close(W); <R>; exit 0";
    let said = finished(&place.0, "/usr/bin/perl", &["-e", script])?;
    assert_eq!(said.end, End::Exited(0));
    // Perl complains first where the system does not have the language.
    let told = text(&said);
    let left = signal("KILL", told.lines().last().ok_or("no pid")?)?;
    assert_eq!(left, cfg!(target_os = "macos"), "{told}");
    Ok(())
}

/// Kills its watcher, waits until its parent is another one, and starts what a dead parent does
/// not take along.
#[cfg(target_os = "linux")]
fn without_watcher() -> String {
    let orphan = "kill -KILL $PPID
        while read -r _ _ _ parent _ < /proc/$$/stat && [ \"$parent\" = $PPID ]; do :; done";
    format!("{orphan}\n{DESCENDANTS} wait")
}

/// The session process lives and hears that the watcher is gone.
#[cfg(target_os = "linux")]
#[test]
fn cp08_command_outlives_its_killed_watcher() -> Tried {
    let place = Place::new()?;
    let alive = place.alive()?;
    let mut there = OpenOptions::new().read(true).write(true).open(&alive)?;
    let script = without_watcher();
    let arguments = ["-c", &script, "sh", alive.to_str().ok_or("not UTF-8")?];
    let lost = finished(&place.0, "/bin/sh", &arguments)?;
    assert_eq!(lost.end, End::Unknown);
    // Whoever still has it open would keep this from being the end.
    writeln!(there, "last")?;
    let mut alive = File::open(&alive)?;
    drop(there);
    let mut lines = String::new();
    alive.read_to_string(&mut lines)?;
    assert!(lines.ends_with("last\n"), "{lines}");
    Ok(())
}

/// Nobody is there to hear it. The next session ends what is left, and nothing else.
#[cfg(target_os = "linux")]
#[test]
fn cp08_command_without_session_process_and_watcher_outlives_the_next_start() -> Tried {
    let (whole, broken) = (Place::new()?, Place::new()?);
    let of = |place: &Place, script: &str| -> Tried<_> {
        let alive = place.alive()?;
        let arguments = ["-c", script, "sh", alive.to_str().ok_or("not UTF-8")?];
        let (running, stop) = start(&place.0, approved("/bin/sh", "/bin/sh", &arguments)?)?;
        Ok((all_there(&alive, LINES)?.0, running, stop))
    };
    // Only the lost command needs one that ignores the request: each costs the whole GRACE.
    let heeding = DESCENDANTS.replace("trap '' HUP TERM INT; ", "");
    let (mut watched, running, stop) = of(&whole, &format!("{heeding} wait"))?;
    let (mut lost, ..) = of(&broken, &without_watcher())?;
    piecrust_sandbox::process_tree::end_leftovers();
    assert_eq!(lost.read_to_end(&mut Vec::new())?, 0);
    drop(stop);
    // The program of a session that runs was still there.
    assert_eq!(running.wait().end, End::Stopped);
    assert_eq!(watched.read_to_end(&mut Vec::new())?, 0);
    Ok(())
}
