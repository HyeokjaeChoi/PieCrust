//! Where the user keeps secrets for PieCrust on Linux (ADR 0007): in the Secret Service, or, where
//! none answers, in a file.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::sync_channel;
use std::thread;
use std::time::{Duration, Instant};

use piecrust_policy::display::quoted;
use secrecy::{ExposeSecret, SecretString};

use crate::oauth::Vault;
use crate::repository::answer;
use crate::start::{O_DIRECTORY, O_NOFOLLOW, O_NONBLOCK};
use piecrust_core::keys::SERVICE as KEY_SERVICE;

/// How long the Secret Service gets. It may ask the user for a password. D-Bus gives up on a
/// service that does not start after 25 seconds, and says better what is wrong.
const PATIENCE: Duration = Duration::from_secs(30);
/// No key and no token is as long.
const MAX_SECRET: u64 = 4096;

/// Why there is no secret, for the user.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum NoSecret {
    /// The user has put none anywhere.
    NotThere(String),
    /// There is one that must not be used, or nobody can say.
    Unread(String),
}

/// The user's secret of this name, which is also the name of the file in `directory`, there with
/// `%2F` for each slash.
pub(crate) fn secret(directory: &Path, account: &str) -> Result<SecretString, NoSecret> {
    let user = piecrust_sandbox::user_id();
    let program = Path::new("/usr/bin/secret-tool");
    lookup(program, PATIENCE, directory, user, account)
}

/// Whether there is a secret of this name, without reading it. `None` if nobody can say.
pub(crate) fn there(directory: &Path, account: &str) -> Option<bool> {
    let program = Path::new("/usr/bin/secret-tool");
    look_for(program, PATIENCE, directory, account)
}

/// The Secret Service as the place of sign-ins at MCP servers (ADR 0014). There is no file in its
/// place: `PieCrust` writes no secret in plain text.
pub(crate) struct SecretService {
    program: PathBuf,
    patience: Duration,
}

impl SecretService {
    pub(crate) fn new() -> Self {
        Self {
            program: PathBuf::from("/usr/bin/secret-tool"),
            patience: PATIENCE,
        }
    }

    /// Runs what has no answer but that it is done.
    fn run(&self, what: &[&str], account: &str, input: Stdio) -> Result<(), String> {
        let command = tool(&self.program, what, account);
        let done = answer(command, input, Instant::now() + self.patience);
        match done.map_err(|error| error.to_string())? {
            done if done.code == Some(0) => Ok(()),
            _ => Err("secret-tool did not do it".to_owned()),
        }
    }
}

impl Vault for SecretService {
    fn lasts(&self) -> bool {
        // It finds nothing under this name, and only a service can say so.
        self.run(&["search"], "mcp-oauth", Stdio::null()).is_ok()
    }

    fn read(&self, account: &str) -> Result<Option<SecretString>, String> {
        match service(&self.program, self.patience, account) {
            Service::Has(secret) => Ok(Some(secret)),
            Service::HasNone | Service::Silent { late: false, .. } => Ok(None),
            Service::Refuses(problem) | Service::Silent { said: problem, .. } => Err(problem),
        }
    }

    /// The secret goes through a pipe: every process of this user can list arguments.
    fn write(&self, account: &str, secret: &SecretString) -> Result<(), String> {
        let (input, mut into) = io::pipe().map_err(|error| error.to_string())?;
        let secret = secret.clone();
        // The program may not read it, and then the end of the program ends this.
        thread::spawn(move || into.write_all(secret.expose_secret().as_bytes()));
        self.run(&["store", "--label=PieCrust"], account, input.into())
    }

    fn forget(&self, account: &str) -> Result<(), String> {
        self.run(&["clear"], account, Stdio::null())
    }
}

/// `secret-tool search` writes the path of an item first, between `[` and `]`, and the secret
/// further down. One byte of it says whether there is an item, and no more of it is read.
fn look_for(program: &Path, patience: Duration, directory: &Path, account: &str) -> Option<bool> {
    #[expect(
        clippy::disallowed_methods,
        reason = "libsecret's own program, instead of a client for D-Bus in this process"
    )]
    let spawned = Command::new(program)
        .args(["search", "service", KEY_SERVICE, "account", account])
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        // The attributes of the item.
        .stderr(Stdio::null())
        .spawn();
    let in_file = || in_file(directory, account).is_file();
    let Ok(mut child) = spawned else {
        return Some(in_file());
    };
    let stdout = child.stdout.take();
    let (first, heard) = sync_channel(1);
    thread::spawn(move || {
        let mut byte = Vec::new();
        let read = stdout.map(|stdout| stdout.take(1).read_to_end(&mut byte));
        drop(first.send(read.and_then(Result::ok).map(|_| byte)));
    });
    let heard = heard.recv_timeout(patience).ok().flatten();
    // It has said what was asked, or nothing will come of it.
    let found = heard.as_deref().is_some_and(|byte| byte == b"[");
    if found || heard.is_none() {
        drop(child.kill());
    }
    let status = child.wait().ok()?;
    match heard {
        None => None,
        Some(_) if found => Some(true),
        // It answered that there is none, or no service answered: then the file counts.
        Some(byte) => Some(!(byte.is_empty() && status.success()) && in_file()),
    }
}

/// What the Secret Service says of a secret.
enum Service {
    Has(SecretString),
    HasNone,
    /// It is there, or nobody can say.
    Refuses(String),
    /// Nobody has answered. If it is late, the user may still have been typing the password.
    Silent {
        said: String,
        late: bool,
    },
}

/// A program that does this with the secret of this name.
fn tool(program: &Path, what: &[&str], account: &str) -> Command {
    #[expect(
        clippy::disallowed_methods,
        reason = "libsecret's own program, instead of a client for D-Bus in this process"
    )]
    let mut command = Command::new(program);
    command
        .args(what)
        .args(["service", KEY_SERVICE, "account", account])
        // So that all of it ends when the time is up.
        .process_group(0)
        .stdout(Stdio::piped());
    command
}

fn service(program: &Path, patience: Duration, account: &str) -> Service {
    let until = Instant::now() + patience;
    let ask = |what: &str| answer(tool(program, &[what], account), Stdio::null(), until);
    match ask("lookup") {
        Ok(answer) if answer.code == Some(0) && !answer.stdout.is_empty() => {
            match String::from_utf8(answer.stdout) {
                Ok(secret) => Service::Has(secret.into()),
                Err(_) => {
                    Service::Refuses("Secret Service에 있는 것이 텍스트가 아닙니다".to_owned())
                }
            }
        }
        // This is how it says that there is none, and also that the user did not unlock it. It has
        // words for everything else. The search unlocks nothing, and writes only what it finds.
        Ok(answer) if answer.code.is_some() && answer.said == quoted("") => {
            let found = ask("search");
            let none = found.is_ok_and(|found| found.code == Some(0) && found.stdout.is_empty());
            if none {
                Service::HasNone
            } else {
                Service::Refuses("Secret Service가 잠겨 있어 내주지 않습니다".to_owned())
            }
        }
        Ok(answer) => Service::Silent {
            said: answer.said,
            late: false,
        },
        Err(error) => Service::Silent {
            late: error.kind() == io::ErrorKind::TimedOut,
            said: error.to_string(),
        },
    }
}

/// The file counts only if nobody has answered: what the user has taken out of the Secret Service
/// must not come back from an old file.
fn lookup(
    program: &Path,
    patience: Duration,
    directory: &Path,
    user: u32,
    account: &str,
) -> Result<SecretString, NoSecret> {
    let (silence, late) = match service(program, patience, account) {
        Service::Has(secret) => return Ok(secret),
        Service::HasNone => {
            let none = "Secret Service에 없습니다".to_owned();
            return Err(NoSecret::NotThere(none));
        }
        Service::Refuses(problem) => return Err(NoSecret::Unread(problem)),
        Service::Silent { said, late } => (said, late),
    };
    from_file(directory, user, account).map_err(|problem| {
        let program = program.display();
        let whole =
            |problem| format!("답하는 Secret Service가 없고({program}: {silence}), {problem}");
        match problem {
            // The user may still have been typing the password.
            NoSecret::NotThere(problem) if !late => NoSecret::NotThere(whole(problem)),
            NoSecret::NotThere(problem) | NoSecret::Unread(problem) => {
                NoSecret::Unread(whole(problem))
            }
        }
    })
}

/// Where the file of a secret lies. An address has slashes, and no percent sign.
fn in_file(directory: &Path, account: &str) -> PathBuf {
    directory.join(account.replace('/', "%2F"))
}

/// Everything is judged by what has been opened, and no link is followed.
fn from_file(directory: &Path, user: u32, account: &str) -> Result<SecretString, NoSecret> {
    let open = |path: &Path, flags: i32, mode: u32| -> Result<File, NoSecret> {
        let said = |problem: &dyn std::fmt::Display| format!("{}: {problem}", path.display());
        let problem = |problem: &dyn std::fmt::Display| NoSecret::Unread(said(problem));
        let mut options = OpenOptions::new();
        options
            .read(true)
            .custom_flags(flags | O_NOFOLLOW | O_NONBLOCK);
        let file = options.open(path).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => NoSecret::NotThere(said(&error)),
            _ => problem(&error),
        })?;
        let found = file.metadata().map_err(|error| problem(&error))?;
        if flags == 0 && !found.is_file() {
            return Err(problem(&"일반 파일이 아닙니다"));
        }
        if found.uid() != user {
            return Err(problem(&"다른 사용자의 것입니다"));
        }
        if found.mode() & 0o777 != mode {
            return Err(problem(&format!(
                "다른 사용자가 닿을 수 있습니다. 이 명령으로 닫으세요: chmod {mode:o}"
            )));
        }
        Ok(file)
    };
    open(directory, O_DIRECTORY, 0o700)?;
    let path = in_file(directory, account);
    let file = open(&path, 0, 0o600)?;
    let mut secret = String::new();
    file.take(MAX_SECRET + 1)
        .read_to_string(&mut secret)
        .map_err(|error| NoSecret::Unread(format!("{}: {error}", path.display())))?;
    let length = secret.len() as u64;
    // An editor and `echo` put an end of line behind it.
    secret.truncate(secret.trim_end().len());
    if secret.is_empty() || length > MAX_SECRET {
        let said = format!("{}: 비어 있거나 너무 깁니다", path.display());
        return Err(NoSecret::Unread(said));
    }
    Ok(secret.into())
}

#[cfg(test)]
mod tests {
    use std::fs::{self, DirBuilder, Permissions};
    use std::hash::{BuildHasher, RandomState};
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt, symlink};
    use std::path::{Path, PathBuf};
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    use piecrust_policy::makers::{MAKERS, Maker};
    use piecrust_sandbox::user_id;
    use secrecy::ExposeSecret;

    use super::{NoSecret, SecretService, look_for, lookup};
    use crate::Refusal;
    use crate::oauth::Vault;

    type Tried<T = ()> = Result<T, Box<dyn std::error::Error>>;

    const KEY_ACCOUNT: &str = "anthropic-api-key";

    /// A home of nobody.
    struct Home(PathBuf);

    impl Home {
        fn new() -> Tried<Self> {
            let name = format!("pc-{:016x}", RandomState::new().hash_one(0_u8));
            let home = std::env::temp_dir().join(name);
            DirBuilder::new().mode(0o700).create(&home)?;
            Ok(Self(home))
        }

        fn file(&self, name: &str, text: &str, mode: u32) -> Tried<PathBuf> {
            let path = self.0.join(name);
            fs::write(&path, text)?;
            fs::set_permissions(&path, Permissions::from_mode(mode))?;
            Ok(path)
        }

        /// A `secret-tool` that does this when it is asked for the key, and has none.
        fn tool(&self, does: &str) -> Tried<PathBuf> {
            self.tool_that_finds(does, "exit 0")
        }

        fn tool_that_finds(&self, does: &str, finds: &str) -> Tried<PathBuf> {
            self.tool_for(KEY_ACCOUNT, does, finds)
        }

        fn tool_for(&self, account: &str, does: &str, finds: &str) -> Tried<PathBuf> {
            let entry = format!("service PieCrust account {account}");
            let text = format!(
                "#!/bin/sh\ncase \"$*\" in\n'lookup {entry}') {does} ;;\n'search {entry}') {finds} ;;\n\
                 *) echo \"$*\" >&2; exit 9 ;;\nesac\n"
            );
            self.file("secret-tool", &text, 0o700)
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            drop(fs::remove_dir_all(&self.0));
        }
    }

    fn asked(program: &Path, patience: Duration, directory: &Path) -> Result<String, NoSecret> {
        lookup(program, patience, directory, user_id(), KEY_ACCOUNT)
            .map(|secret| secret.expose_secret().to_owned())
    }

    /// What the user hears of a secret that is there and was not taken.
    fn refused(asked: Result<String, NoSecret>) -> Tried<String> {
        match asked {
            Err(NoSecret::Unread(problem)) => Ok(problem),
            other => Err(format!("{other:?}").into()),
        }
    }

    #[test]
    fn cp06_key_file_counts_although_the_secret_service_answers() -> Tried {
        let home = Home::new()?;
        home.file(KEY_ACCOUNT, "from the file\n", 0o600)?;
        let has = |does: &str| -> Tried<_> {
            Ok(asked(&home.tool(does)?, Duration::from_mins(1), &home.0))
        };
        assert_eq!(
            has("printf 'from the service'")?,
            Ok("from the service".to_owned())
        );
        assert_eq!(
            has("exit 1")?,
            Err(NoSecret::NotThere("Secret Service에 없습니다".to_owned()))
        );

        // The twins: nobody answers.
        let file = || Ok("from the file".to_owned());
        let absent = "echo 'secret-tool: The name org.freedesktop.secrets was not provided by any \
                      .service files' >&2; exit 1";
        assert_eq!(has(absent)?, file());
        assert_eq!(has("kill -KILL $$")?, file());
        let nowhere = home.0.join("nowhere");
        assert_eq!(asked(&nowhere, Duration::from_mins(1), &home.0), file());
        // A service that asks where nobody sees it.
        let asks = home.tool("sleep 600 & sleep 600")?;
        let start = Instant::now();
        assert_eq!(asked(&asks, Duration::from_millis(300), &home.0), file());
        assert!(start.elapsed() < Duration::from_mins(5));
        Ok(())
    }

    /// The reason goes to the screen and into the diagnosis.
    #[test]
    fn cp06_reason_for_an_unread_key_shows_some_of_it() -> Tried {
        let home = Home::new()?;
        let nowhere = home.0.join("nowhere");
        let minute = Duration::from_mins(1);
        for account in MAKERS.map(Maker::account) {
            let reason =
                |program: &Path| match lookup(program, minute, &home.0, user_id(), &account) {
                    Err(NoSecret::NotThere(said) | NoSecret::Unread(said)) => Ok(said),
                    Ok(_) => Err("it was taken"),
                };
            // It cannot be in a header, it is too long, or its program fails after it has said it.
            let long = "Key42".repeat(1000);
            for key in [b"Key42\xff".as_slice(), long.as_bytes()] {
                fs::write(home.file(&account, "", 0o600)?, key)?;
                assert!(!reason(&nowhere)?.contains("Key42"));
            }
            fs::remove_file(home.0.join(&account))?;
            for does in [
                "printf 'Key42\\377'",
                "printf Key42; exit 1",
                "printf Key42; kill -KILL $$",
            ] {
                let tool = home.tool_for(&account, does, "exit 0")?;
                assert!(!reason(&tool)?.contains("Key42"), "{account}: {does}");
            }
        }
        Ok(())
    }

    #[test]
    fn cp06_key_file_that_others_can_get_at_is_used() -> Tried {
        let home = Home::new()?;
        let nowhere = home.0.join("nowhere");
        let read = |directory: &Path| asked(&nowhere, Duration::from_mins(1), directory);
        let key = home.file(KEY_ACCOUNT, "key", 0o600)?;
        let good = || Ok("key".to_owned());
        assert_eq!(read(&home.0), good());

        for mode in [0o640, 0o604, 0o620, 0o602, 0o610, 0o644, 0o666] {
            home.file(KEY_ACCOUNT, "key", mode)?;
            let refused = refused(read(&home.0))?;
            assert!(refused.contains("chmod 600"), "{mode:o}: {refused}");
        }
        home.file(KEY_ACCOUNT, "key", 0o600)?;
        for mode in [0o750, 0o705, 0o770, 0o711, 0o755] {
            fs::set_permissions(&home.0, Permissions::from_mode(mode))?;
            let refused = refused(read(&home.0))?;
            assert!(refused.contains("chmod 700"), "{mode:o}: {refused}");
        }
        fs::set_permissions(&home.0, Permissions::from_mode(0o700))?;
        assert_eq!(read(&home.0), good());

        let another = user_id().wrapping_add(1);
        let others = lookup(
            &nowhere,
            Duration::from_mins(1),
            &home.0,
            another,
            KEY_ACCOUNT,
        );
        let others = others.map(|secret| secret.expose_secret().to_owned());
        assert!(refused(others)?.contains("다른 사용자"));

        // Links, of the directory and of the file.
        let links = Home::new()?;
        let link = links.0.join("directory");
        symlink(&home.0, &link)?;
        refused(read(&link))?;
        symlink(&key, links.0.join(KEY_ACCOUNT))?;
        refused(read(&links.0))?;

        for text in ["", "\n", &*"k".repeat(4097)] {
            home.file(KEY_ACCOUNT, text, 0o600)?;
            refused(read(&home.0))?;
        }
        fs::remove_file(&key)?;
        // Nobody writes to it, and the start does not wait for that.
        #[expect(clippy::disallowed_methods, reason = "std cannot make a named pipe")]
        let mut pipe = std::process::Command::new("mkfifo");
        assert!(pipe.args(["-m", "600"]).arg(&key).status()?.success());
        refused(read(&home.0))?;
        Ok(())
    }

    /// Each address has a file of its own beside the key, and none is a folder.
    #[test]
    fn cp06_mcp_token_of_one_address_is_used_for_another() -> Tried {
        let home = Home::new()?;
        let nowhere = home.0.join("nowhere");
        let read = |address: &str| {
            let account = format!("mcp {address}");
            let minute = Duration::from_mins(1);
            lookup(&nowhere, minute, &home.0, user_id(), &account)
                .map(|secret| secret.expose_secret().to_owned())
        };
        home.file("mcp https:%2F%2Fa.example%2Fmcp", "token", 0o600)?;
        assert_eq!(read("https://a.example/mcp"), Ok("token".to_owned()));
        for other in [
            "https://a.example/",
            "https://a.example/mcp/",
            "https://b.example/mcp",
        ] {
            assert!(matches!(read(other), Err(NoSecret::NotThere(_))), "{other}");
        }
        Ok(())
    }

    /// Whoever has no token for GitHub is told that, and whoever has one hears what is wrong.
    #[test]
    fn cp06_secret_that_nobody_could_read_counts_as_none() -> Tried {
        let home = Home::new()?;
        let none = |asked: Result<String, NoSecret>| match asked {
            Err(NoSecret::NotThere(_)) => Ok(()),
            other => Err(format!("{other:?}")),
        };
        let ask = |program: &Path, directory: &Path| {
            asked(program, Duration::from_millis(300), directory)
        };
        let nowhere = home.0.join("nowhere");
        none(ask(&nowhere, &home.0))?;
        none(ask(&nowhere, &nowhere))?;
        // The user may have been typing the password.
        let asks = home.tool("exec sleep 600")?;
        refused(ask(&asks, &home.0))?;
        refused(ask(&asks, &nowhere))?;
        // The user closed the window that asked for it.
        for finds in [
            "echo '[/org/freedesktop/secrets/collection/login/1]'",
            "exit 1",
        ] {
            let locked = home.tool_that_finds("exit 1", finds)?;
            let problem = refused(asked(&locked, Duration::from_mins(1), &home.0))?;
            assert!(problem.contains("잠겨 있어"), "{problem}");
        }
        Ok(())
    }

    #[test]
    fn cp06_advice_for_the_key_file_leaves_one_that_is_refused() -> Tried {
        let home = Home::new()?;
        let advice = Refusal::NoKey {
            maker: &piecrust_policy::makers::ANTHROPIC,
            problem: "it is not there".to_owned(),
        };
        let advice = advice.to_string();
        let command = advice.lines().find(|line| line.starts_with("(umask"));
        #[expect(clippy::disallowed_methods, reason = "the user's shell runs it")]
        let mut shell = std::process::Command::new("/bin/bash");
        shell.args(["-c", command.ok_or("no command")?]);
        let typed = home.file("typed", "the key\n", 0o600)?;
        shell.env("HOME", &home.0).stdin(fs::File::open(typed)?);
        assert!(shell.stdout(Stdio::null()).status()?.success());

        let nowhere = home.0.join("nowhere");
        let directory = piecrust_protocol::Places::new(&home.0).kept().to_owned();
        let read = asked(&nowhere, Duration::from_mins(1), &directory);
        assert_eq!(read, Ok("the key".to_owned()));
        Ok(())
    }

    #[test]
    fn cp06_key_is_read_to_say_whether_it_is_there() -> Tried {
        let home = Home::new()?;
        let there = |finds: &str| -> Tried<Option<bool>> {
            let tool = home.tool_that_finds("exit 3", finds)?;
            Ok(look_for(
                &tool,
                Duration::from_secs(10),
                &home.0,
                KEY_ACCOUNT,
            ))
        };
        // As `secret-tool search` writes an item, and then goes on for as long as it likes.
        let item = "printf '[/org/x/1]\\nsecret = sk-ant-MARKER\\n'; exec sleep 30";
        let began = Instant::now();
        assert_eq!(there(item)?, Some(true));
        assert!(
            began.elapsed() < Duration::from_secs(10),
            "it waited for the rest"
        );
        assert_eq!(there("exit 0")?, Some(false));
        // No service answers: the file counts.
        assert_eq!(there("exit 1")?, Some(false));
        home.file(KEY_ACCOUNT, "sk-ant-MARKER\n", 0o600)?;
        assert_eq!(there("exit 1")?, Some(true));
        // A service that answers has the say.
        assert_eq!(there("exit 0")?, Some(false));
        Ok(())
    }

    /// The whole program is this script, and what it keeps lies in the home of nobody.
    #[test]
    fn cp06_sign_in_is_an_argument_or_a_file_of_its_own() -> Tried {
        let home = Home::new()?;
        let at = home.0.display();
        let script = format!(
            "#!/bin/sh\necho \"$*\" >> '{at}/arguments'\ncase \"$1\" in\n\
             store) cat > '{at}/kept' ;;\nclear) rm -f '{at}/kept' ;;\n\
             lookup) cat '{at}/kept' 2>/dev/null || exit 1 ;;\nesac\n"
        );
        let service = |program| SecretService {
            program,
            patience: Duration::from_mins(1),
        };
        let vault = service(home.file("secret-tool", &script, 0o700)?);
        let account = "mcp-oauth https://a.example/mcp";
        assert!(vault.lasts());
        assert!(vault.read(account)?.is_none());
        // More than an argument or one read of a pipe holds.
        let secret = format!("REFRESH-MARKER{}", "x".repeat(16 << 10));
        vault.write(account, &secret.clone().into())?;
        let read = vault.read(account)?.ok_or("it is not there")?;
        assert_eq!(read.expose_secret(), secret);
        vault.forget(account)?;
        assert!(vault.read(account)?.is_none());
        let arguments = fs::read_to_string(home.0.join("arguments"))?;
        assert!(!arguments.contains("MARKER"));
        let of = "service PieCrust account mcp-oauth https://a.example/mcp";
        for what in ["store --label=PieCrust", "lookup", "clear"] {
            assert!(arguments.contains(&format!("{what} {of}\n")), "{arguments}");
        }

        // Nobody answers: then there is no place, and no file is made.
        let absent = home.file(
            "absent",
            "#!/bin/sh\necho 'no service' >&2; exit 1\n",
            0o700,
        )?;
        for program in [absent, home.0.join("nowhere")] {
            let vault = service(program);
            assert!(!vault.lasts());
            assert!(vault.read(account)?.is_none());
            assert!(vault.write(account, &"MARKER".into()).is_err());
            assert!(vault.forget(account).is_err());
        }
        assert_eq!(fs::read_dir(&home.0)?.count(), 3);
        Ok(())
    }
}
