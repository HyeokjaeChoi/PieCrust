//! Who makes the commits of a session: the user, as the user's own git would say it in this
//! workspace.
//!
//! Outside, git reads the user's settings, and only these two values go inside. Settings can
//! include other files, and a session may have written one of those before. From there git would
//! go on to whatever file it names. So this looks first at every file that the settings could
//! lead to, and git follows none of them if code inside can write one.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use piecrust_policy::host_command::Reach;

use crate::UserEnvironment;
use crate::host_command::way;
use crate::repository::{answer, command};

/// For who has not told git. By itself git would make up a name on macOS, from the account and
/// the machine.
const NAME: &str = "PieCrust";
const EMAIL: &str = "piecrust@localhost";
/// The files that settings may include.
const FILES: usize = 64;
/// In bytes. What is longer is no name.
const LONGEST: usize = 256;
/// For all of it. A start waits meanwhile, and one git takes some milliseconds.
const PATIENCE: Duration = Duration::from_secs(5);

/// The user's git, asked about the user.
pub(crate) struct Asked<'a> {
    pub(crate) program: &'a Path,
    /// The workspace's own repository, if it has one.
    pub(crate) git_dir: Option<&'a Path>,
    pub(crate) user: &'a UserEnvironment,
    /// Where code inside can write.
    pub(crate) reach: &'a Reach,
}

struct Setting {
    /// The file that it is from.
    file: PathBuf,
    key: Vec<u8>,
    value: Vec<u8>,
}

impl Asked<'_> {
    /// The settings that tell the session's git who makes a commit, and the name in them.
    pub(crate) fn settings(&self) -> (String, String) {
        let until = Instant::now() + PATIENCE;
        let said = self.said("--no-type", "^user\\.(name|email)$", until);
        let said = said.unwrap_or_default();
        let value = |key: &[u8], otherwise: &str| {
            // As for git, the last one counts.
            let said = said.iter().rfind(|setting| setting.key == key);
            let value = said.and_then(|setting| clean(&setting.value));
            value.unwrap_or_else(|| otherwise.to_owned())
        };
        let quoted = |value: &str| value.replace('\\', "\\\\").replace('"', "\\\"");
        let name = value(b"user.name", NAME);
        let settings = format!(
            "[user]\n\tname = \"{}\"\n\temail = \"{}\"\n",
            quoted(&name),
            quoted(&value(b"user.email", EMAIL)),
        );
        (settings, name)
    }

    /// `None` if git does not say it, or not without a file that code inside can write.
    fn said(&self, kind: &str, names: &str, until: Instant) -> Option<Vec<Setting>> {
        let files = [
            self.user.home.join(".gitconfig"),
            self.config_home().join("git/config"),
        ];
        let mut barred = !files.iter().all(|file| self.is_out_of_reach(file));
        let mut waiting = self.included(None, until)?;
        let mut others = Vec::new();
        while let Some(file) = waiting.pop() {
            if !self.is_out_of_reach(&file) {
                barred = true;
            } else if !others.contains(&file) {
                waiting.extend(self.included(Some(&file), until)?);
                others.push(file);
            }
            if others.len() > FILES {
                return None;
            }
        }
        // ponytail: git follows all of them or none. With none it could say another name than the
        // user expects, such as the private address at work, so then it is not asked.
        if barred && !others.is_empty() {
            return None;
        }
        let includes = if barred {
            "--no-includes"
        } else {
            "--includes"
        };
        self.config(&[includes, kind], names, until)
    }

    /// The file with what the user keeps out of all repositories, as git finds it. `None` if code
    /// inside can write it.
    pub(crate) fn excludes(&self) -> Option<PathBuf> {
        let until = Instant::now() + PATIENCE;
        let said = self.said("--type=path", "^core\\.excludesfile$", until)?;
        let file = match said.last() {
            Some(setting) => PathBuf::from(OsStr::from_bytes(&setting.value)),
            None => self.config_home().join("git/ignore"),
        };
        (file.is_absolute() && self.is_out_of_reach(&file)).then_some(file)
    }

    fn config_home(&self) -> PathBuf {
        match &self.user.config_home {
            Some(config_home) => PathBuf::from(config_home),
            None => self.user.home.join(".config"),
        }
    }

    /// Whether code inside can neither write this file nor decide where a link on the way leads.
    fn is_out_of_reach(&self, file: &Path) -> bool {
        let way = file.to_str().and_then(|file| way(Path::new("/"), file));
        way.is_some_and(|way| way.places.iter().all(|place| self.reach.spares(place)))
    }

    /// The files that this one includes, or those that the user's settings include, also where
    /// git would not follow them in this workspace.
    fn included(&self, file: Option<&Path>, until: Instant) -> Option<Vec<PathBuf>> {
        let mut options = vec!["--no-includes", "--type=path"];
        if let Some(file) = file {
            options.extend(["--file", file.to_str()?]);
        }
        let found = self.config(&options, "^include(if\\..*)?\\.path$", until)?;
        let path = |setting: Setting| {
            let path = OsStr::from_bytes(&setting.value);
            // An absolute one stays as it is.
            Some(setting.file.parent()?.join(path))
        };
        found.into_iter().map(path).collect()
    }

    /// The settings with these names, in the order in which git reads them.
    fn config(&self, options: &[&str], names: &str, until: Instant) -> Option<Vec<Setting>> {
        let mut arguments = vec!["config", "--null", "--show-origin"];
        arguments.extend(options);
        arguments.extend(["--get-regexp", names]);
        // Without a repository only the user's settings are left.
        let git_dir = self.git_dir.unwrap_or(Path::new("/dev/null"));
        let mut command = command(self.program, Path::new("/"), git_dir, &arguments);
        command
            .env_remove("GIT_CONFIG_NOSYSTEM")
            .env_remove("GIT_CONFIG_GLOBAL")
            .env("HOME", &self.user.home);
        if let Some(config_home) = &self.user.config_home {
            command.env("XDG_CONFIG_HOME", config_home);
        }
        let answer = answer(command, Stdio::null(), until).ok()?;
        // 1: there is none.
        if !matches!(answer.code, Some(0 | 1)) {
            return None;
        }
        let mut parts = answer.stdout.split(|byte| *byte == 0);
        let mut settings = Vec::new();
        while let (Some(origin), Some(setting)) = (parts.next(), parts.next()) {
            let mut setting = setting.splitn(2, |byte| *byte == b'\n');
            settings.push(Setting {
                file: PathBuf::from(OsStr::from_bytes(origin.strip_prefix(b"file:")?)),
                key: setting.next()?.to_vec(),
                value: setting.next()?.to_vec(),
            });
        }
        Some(settings)
    }
}

/// The value without what no commit can hold. `None` if git would find nothing in the rest.
fn clean(value: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(value).ok()?;
    let left_out = |c: char| c.is_control() || matches!(c, '<' | '>');
    let text = text.replace(left_out, "");
    let says_nothing = |c: char| matches!(c, ' ' | '.' | ',' | ':' | ';' | '"' | '\\' | '\'');
    (text.len() <= LONGEST && !text.chars().all(says_nothing)).then_some(text)
}
