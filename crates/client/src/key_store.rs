//! Puts the key of a maker into the credential store of the system, which is a program of the
//! system that reads it from a pipe (ADR 0028). The process of the window does it: no session
//! process, no sandbox and no message ever has the key.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::sync_channel;
use std::thread;
use std::time::Duration;

use piecrust_core::credential::{Secret, is_account, put, take_out};
use piecrust_core::keys::SERVICE;
use piecrust_core::makers::Maker;

/// Puts the key of this maker in the place of an older one, or says why it did not. It takes as
/// long as the system asks the user for something.
pub type KeyStore = Arc<dyn Fn(&Maker, &Secret) -> Result<(), String> + Send + Sync>;

/// The user may have to find the password of their Keychain.
const PATIENCE: Duration = Duration::from_secs(120);
/// More than either program says.
const MAX_SAID: u64 = 4096;
/// Another window may put a key in at the same time. The last one wins.
const TRIES: usize = 3;

/// What `security` calls the results that have words of their own here.
const THERE: &str = "-25299";
const NOT_THERE: &str = "-25300";

/// The store of this system, or none if it has none that a key can be put into. **Only the
/// program of the window asks for it, by its name**: a test, an example and every other program
/// get none, so none of them can reach the keys of the user.
pub fn system_keys() -> Option<KeyStore> {
    let own = std::env::current_exe().and_then(std::fs::canonicalize);
    if own.ok()?.file_name()? != "piecrust-gui" {
        return None;
    }
    let program = match std::env::consts::OS {
        "macos" => "/usr/bin/security",
        "linux" => "/usr/bin/secret-tool",
        _ => return None,
    };
    let tool = Tool {
        program: program.into(),
        patience: PATIENCE,
    };
    let in_keychain = cfg!(target_os = "macos");
    tool.program.is_file().then(|| -> KeyStore {
        Arc::new(move |maker, key| {
            let account = maker.account();
            match in_keychain {
                true => tool.keychain(&account, key),
                false => tool.secret_service(&account, key, session_bus()),
            }
        })
    })
}

/// Where the Secret Service is found.
#[expect(
    clippy::disallowed_methods,
    reason = "the one place that reads where the D-Bus of the user is, for secret-tool"
)]
fn session_bus() -> Vec<(&'static str, OsString)> {
    let names = ["DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR"];
    let value = |name| std::env::var_os(name).map(|value| (name, value));
    names.into_iter().filter_map(value).collect()
}

/// A program of the system that keeps secrets.
struct Tool {
    program: PathBuf,
    patience: Duration,
}

/// What became of one line for `security`.
enum Did {
    It,
    There,
    NotThere,
}

impl Tool {
    /// Adds the key, and only if there is an old one takes that out first: what is added new has
    /// an empty list of who reads it, and what is changed would keep the old list. Once it has
    /// said that there is one, its file is not locked any more.
    fn keychain(&self, account: &str, key: &Secret) -> Result<(), String> {
        let no_name = || format!("'{account}'이라는 이름으로는 저장할 수 없습니다.");
        let add = put(account, key).ok_or_else(no_name)?;
        let delete = take_out(account).ok_or_else(no_name)?;
        let mut gone = false;
        let lost = |why: String, gone| match gone {
            true => format!("{why} 전에 넣은 key는 이미 지워졌습니다. 다시 저장하세요."),
            false => why,
        };
        for _ in 0..TRIES {
            match self.security(&add).map_err(|why| lost(why, gone))? {
                Did::It => return Ok(()),
                Did::There | Did::NotThere => {}
            }
            if let Did::It = self.security(&delete).map_err(|why| lost(why, gone))? {
                gone = true;
            }
        }
        let why = "다른 창이 같은 key를 바꾸고 있어 저장하지 못했습니다.";
        Err(lost(why.to_owned(), gone))
    }

    /// One process for each line, so that what it says is about this line.
    fn security(&self, line: &Secret) -> Result<Did, String> {
        let (code, said) = self.run(&["-i"], Vec::new(), line)?;
        let status = said.lines().find_map(|line| {
            let (_, status) = line.split_once("-generic-password: returned ")?;
            Some(status.trim().to_owned())
        });
        match status.as_deref() {
            None if code == Some(0) => Ok(Did::It),
            Some(THERE) => Ok(Did::There),
            Some(NOT_THERE) => Ok(Did::NotThere),
            Some("-128") => Err("Keychain의 잠금을 풀지 않아 저장하지 않았습니다.".to_owned()),
            Some("-25293") => Err("Keychain의 암호가 맞지 않아 저장하지 않았습니다.".to_owned()),
            Some("-25308") => Err(
                "Keychain이 잠겨 있는데 macOS가 암호를 물을 수 없어 저장하지 않았습니다."
                    .to_owned(),
            ),
            // A number, and nothing else of what it has said.
            Some(status) if status.parse::<i32>().is_ok() => Err(format!(
                "Keychain이 저장하지 않았습니다(macOS의 상태 {status})."
            )),
            _ => Err("Keychain이 저장하지 않았습니다.".to_owned()),
        }
    }

    /// It takes the place of an old one by itself.
    fn secret_service(
        &self,
        account: &str,
        key: &Secret,
        bus: Vec<(&'static str, OsString)>,
    ) -> Result<(), String> {
        if !is_account(account) {
            return Err(format!("'{account}'이라는 이름으로는 저장할 수 없습니다."));
        }
        let label = format!("--label={SERVICE}");
        let what = ["store", &label, "service", SERVICE, "account", account];
        match self.run(&what, bus, key)? {
            (Some(0), _) => Ok(()),
            _ => Err(
                "Secret Service가 저장하지 않았습니다. 잠겨 있거나, 답하는 Secret Service가 \
                      없습니다."
                    .to_owned(),
            ),
        }
    }

    /// Runs it with nothing of this process but these variables and the pipe. Returns its code and
    /// what it wrote to stderr, **which is not for the user**: nobody promises that none of its
    /// input is in it.
    fn run(
        &self,
        arguments: &[&str],
        variables: Vec<(&'static str, OsString)>,
        input: &Secret,
    ) -> Result<(Option<i32>, String), String> {
        let program = self.program.display();
        #[expect(
            clippy::disallowed_methods,
            reason = "the system's own program for its credential store, with no secret in an argument"
        )]
        let mut command = Command::new(&self.program);
        let mut child = command
            .args(arguments)
            .env_clear()
            .envs(variables)
            .current_dir(Path::new("/"))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("{program}이 시작되지 않았습니다: {error}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            // It fits into the pipe. If the program has not read it, its code says so.
            drop(stdin.write_all(input.bytes()));
        }
        let (told, said) = sync_channel(1);
        let stderr = child.stderr.take();
        thread::spawn(move || {
            let mut words = Vec::new();
            if let Some(stderr) = stderr {
                drop(stderr.take(MAX_SAID).read_to_end(&mut words));
            }
            drop(told.send(String::from_utf8_lossy(&words).into_owned()));
        });
        let said = said.recv_timeout(self.patience).ok();
        if said.is_none() {
            drop(child.kill());
        }
        let status = child
            .wait()
            .map_err(|error| format!("{program}: {error}"))?;
        match said {
            Some(said) => Ok((status.code(), said)),
            None => Err(format!(
                "{}초 안에 끝나지 않아 멈췄습니다. 저장됐는지 알 수 없으니 다시 저장하세요.",
                self.patience.as_secs()
            )),
        }
    }
}

#[cfg(unix)]
#[cfg(test)]
mod tests {
    use std::fs::{self, Permissions};
    use std::hash::{BuildHasher, RandomState};
    use std::os::unix::fs::PermissionsExt;
    use std::time::Instant;

    use piecrust_core::credential::key;
    use piecrust_core::makers::MAKERS;

    use super::*;

    const KEY: &str = "FAKE-0123456789";

    /// A program in the place of that of the system. It writes down how it was called, and `does`
    /// with `$n`, the number of the call, and `$line`, what it read.
    struct Fake(PathBuf, Tool);

    impl Fake {
        fn new(does: &str) -> Self {
            let name = format!("pc-{:016x}", RandomState::new().hash_one(0_u8));
            let home = std::env::temp_dir().join(name);
            fs::create_dir(&home).unwrap();
            let program = home.join("program");
            let at = home.display();
            let script = format!(
                "#!/bin/sh\nline=$(/bin/cat)\nprintf x >> {at}/calls\nn=$(/usr/bin/wc -c < {at}/calls)\n\
                 n=$((n))\nprintf '%s\\n' \"$line\" >> {at}/read\n{{ printf '%s|' \"$@\"; echo; \
                 /usr/bin/env; echo \"in $(pwd)\"; }} >> {at}/told\n{does}\n"
            );
            fs::write(&program, script).unwrap();
            fs::set_permissions(&program, Permissions::from_mode(0o700)).unwrap();
            let patience = Duration::from_secs(20);
            Self(home, Tool { program, patience })
        }

        fn says(&self, file: &str) -> String {
            fs::read_to_string(self.0.join(file)).unwrap_or_default()
        }

        fn puts(&self) -> Result<(), String> {
            let secret = key(KEY, MAKERS[0]).unwrap();
            self.1.keychain("anthropic-api-key", &secret)
        }

        /// The first word of each line that it got.
        fn heard(&self) -> Vec<String> {
            let read = self.says("read");
            let first = |line: &str| line.split(' ').next().unwrap_or_default().to_owned();
            read.lines().map(first).collect()
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            drop(fs::remove_dir_all(&self.0));
        }
    }

    fn hex() -> String {
        KEY.bytes().map(|byte| format!("{byte:02x}")).collect()
    }

    /// Every process of the user can list arguments and, on Linux, the environment of this one's
    /// children. And an item with a program on its list is read by it unasked.
    #[test]
    fn cp10_key_is_in_an_argument_or_others_read_it_unasked() {
        let fake = Fake::new("");
        assert_eq!(fake.puts(), Ok(()));
        let told = fake.says("told");
        assert!(
            told.starts_with("-i|\n") && told.contains("\nin /\n"),
            "{told}"
        );
        assert!(!told.contains(KEY) && !told.contains(&hex()), "{told}");
        // What the shell that plays the program sets by itself.
        let names = told.lines().filter_map(|line| line.split_once('='));
        let names: Vec<_> = names.map(|(name, _)| name).collect();
        let own = ["PWD", "SHLVL", "_", "OLDPWD", "__CF_USER_TEXT_ENCODING"];
        assert!(names.iter().all(|name| own.contains(name)), "{names:?}");
        let line = format!(
            "add-generic-password -s \"PieCrust\" -a \"anthropic-api-key\" -T \"\" -X {}\n",
            hex()
        );
        assert_eq!(fake.says("read"), line);

        let secret = key(KEY, MAKERS[0]).unwrap();
        let fake = Fake::new("");
        let bus = vec![("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nowhere".into())];
        let put = |account: &str| fake.1.secret_service(account, &secret, bus.clone());
        assert_eq!(put("anthropic-api-key"), Ok(()));
        assert!(put("a b").is_err());
        let told = fake.says("told");
        let arguments = "store|--label=PieCrust|service|PieCrust|account|anthropic-api-key|\n";
        assert!(told.starts_with(arguments), "{told}");
        assert!(told.contains("DBUS_SESSION_BUS_ADDRESS=unix:path=/nowhere"));
        assert!(!told.contains(KEY) && !told.contains("HOME="), "{told}");
        assert_eq!(fake.says("read"), format!("{KEY}\n"));
    }

    /// The old key goes before the store takes a new one, or the new one gets the old one's list
    /// of readers, which a change keeps.
    #[test]
    fn cp10_replaced_key_is_lost_or_keeps_its_old_readers() {
        const THERE: &str = "echo 'add-generic-password: returned -25299' >&2; exit 45";
        const LOCKED: &str = "echo 'add-generic-password: returned -128' >&2; exit 128";
        let fake = Fake::new(&format!("[ $n = 1 ] || exit 0; {THERE}"));
        assert_eq!(fake.puts(), Ok(()));
        let (add, delete) = ("add-generic-password", "delete-generic-password");
        assert_eq!(fake.heard(), [add, delete, add]);
        assert!(!fake.says("read").contains("-U"));
        // Whoever does not unlock it keeps the old one.
        let fake = Fake::new(LOCKED);
        let why = fake.puts().unwrap_err();
        assert!(why.contains("잠금") && !why.contains("지워졌"), "{why}");
        assert_eq!(fake.heard(), [add]);
        // And if it is gone, this is said.
        let fake = Fake::new(&format!(
            "[ $n = 2 ] && exit 0; [ $n = 1 ] || {{ {LOCKED}; }}; {THERE}"
        ));
        let why = fake.puts().unwrap_err();
        assert!(why.contains("잠금") && why.contains("지워졌"), "{why}");
        // The same byte of an exit code is no reason to take anything out.
        let fake = Fake::new("echo 'add-generic-password: returned -50899' >&2; exit 45");
        assert!(fake.puts().unwrap_err().contains("-50899"));
        assert_eq!(fake.heard(), [add]);
        // Another window puts one in each time.
        let fake = Fake::new(&format!("[ $((n % 2)) = 0 ] && exit 0; {THERE}"));
        assert!(fake.puts().unwrap_err().contains("다른 창"));
        assert_eq!(fake.heard().len(), 2 * TRIES);
    }

    /// The window says that the key is stored, and it is not. Or the program repeats the key, and
    /// the window shows it.
    #[test]
    fn cp10_refusal_of_the_store_is_taken_for_a_yes_or_shows_the_key() {
        for does in [
            "echo \"unknown command $line\" >&2; exit 1",
            "echo \"add-generic-password: returned $line\" >&2; exit 1",
            // `security -i` can end with 0 after a command that went wrong.
            "echo 'add-generic-password: returned -61' >&2; exit 0",
            "exit 1",
            "kill -9 $$",
        ] {
            let why = Fake::new(does).puts().unwrap_err();
            assert!(why.contains("저장하지 않았습니다"), "{does}: {why}");
            assert!(!why.contains(KEY) && !why.contains(&hex()), "{why}");
        }
        // It is ended then, or the window would wait for as long as it lives.
        let mut fake = Fake::new("exec /bin/sleep 9");
        fake.1.patience = Duration::from_millis(300);
        let began = Instant::now();
        assert!(fake.puts().unwrap_err().contains("끝나지 않아"));
        assert!(began.elapsed() < Duration::from_secs(6));
        fake.1.program = "/nowhere/security".into();
        assert!(fake.puts().unwrap_err().contains("시작되지"));
    }

    /// A test would write into the Keychain of whoever runs it.
    #[test]
    fn cp10_test_gets_the_store_of_the_system() {
        assert!(system_keys().is_none());
    }
}
