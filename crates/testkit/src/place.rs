//! A real repository on the server's side and one on the client's, for the installed git.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use crate::github::git_backend;

/// The server's repository in a [`Place`].
pub const SERVER: &str = "server/owner/name.git";
/// The same repository as the user knows it.
pub const GITHUB: &str = "https://github.com/Owner/Name.git";

/// The environment of every git that a test runs outside the sandbox. A commit would start git's
/// maintenance in the background, and that changes the repository while a test compares it.
pub const NO_MAINTENANCE: [(&str, &str); 5] = [
    ("GIT_CONFIG_COUNT", "2"),
    ("GIT_CONFIG_KEY_0", "maintenance.auto"),
    ("GIT_CONFIG_VALUE_0", "false"),
    ("GIT_CONFIG_KEY_1", "gc.auto"),
    ("GIT_CONFIG_VALUE_1", "0"),
];

/// A directory with the server's repositories in `server` and the client's beside it.
#[derive(Debug, Clone)]
pub struct Place(PathBuf);

impl Place {
    /// `server/owner/name.git` has the branches `main` and `old`. `work` has a clone with one
    /// more commit on `main`, and its `origin` is GitHub's address of that repository.
    ///
    /// `root` is this place's own directory. What an earlier run left there is removed.
    pub fn new(root: PathBuf, object_format: &str) -> Self {
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        fs::create_dir_all(root.join("home")).unwrap();
        let place = Self(root);
        let format = format!("--object-format={object_format}");
        place.done(
            ".",
            &["init", "-q", "--bare", "-b", "main", &format, SERVER],
        );
        place.done(".", &["init", "-q", "-b", "main", &format, "work"]);
        for message in ["one", "two"] {
            place.commit("work", message);
        }
        let server = format!("../{SERVER}");
        place.done(
            "work",
            &["push", "-q", &server, "main", "main~1:refs/heads/old"],
        );
        place.commit("work", "three");
        place.done("work", &["remote", "add", "origin", GITHUB]);
        place
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// The same content, dates and parents always give the same object ID.
    pub fn commit(&self, directory: &str, message: &str) {
        self.done(directory, &["commit", "-q", "--allow-empty", "-m", message]);
    }

    pub fn done(&self, directory: &str, arguments: &[&str]) -> String {
        let output = self.git(directory, arguments).output().unwrap();
        assert!(output.status.success(), "git {arguments:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    pub fn program(&self, path: &str, script: &str) {
        fs::write(self.path(path), script).unwrap();
        fs::set_permissions(self.path(path), fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Runs git in `work` with GitHub's addresses led to the server at `url`, as in a session.
    pub fn push(&self, url: &str, arguments: &[&str]) -> Output {
        self.push_command(url, arguments).output().unwrap()
    }

    pub fn push_command(&self, url: &str, arguments: &[&str]) -> Command {
        let instead = format!("url.{url}/git/.insteadOf=https://github.com/");
        let mut git = self.git("work", &["-c", &instead]);
        git.args(arguments);
        git
    }

    /// What git's own HTTP server answers. `target` starts at `server`.
    pub fn backend(
        &self,
        method: &str,
        target: &str,
        header: Option<&str>,
        body: &[u8],
    ) -> (u16, String, Vec<u8>) {
        git_backend(&self.path("server"), method, target, header, body).unwrap()
    }

    /// git without this machine's configuration, credentials or repositories.
    #[expect(clippy::disallowed_methods, reason = "the tests start the real git")]
    pub fn git(&self, directory: &str, arguments: &[&str]) -> Command {
        let mut git = Command::new("git");
        git.args(arguments)
            .current_dir(self.0.join(directory))
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", self.0.join("home"))
            .env("GIT_CEILING_DIRECTORIES", &self.0)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .envs(NO_MAINTENANCE)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C")
            .env("TZ", "UTC")
            .stdin(Stdio::null());
        for who in ["AUTHOR", "COMMITTER"] {
            git.env(format!("GIT_{who}_NAME"), "Test")
                .env(format!("GIT_{who}_EMAIL"), "test@example.com")
                .env(format!("GIT_{who}_DATE"), "2026-01-01T00:00:00Z");
        }
        git
    }

    /// Adds a commit to `main` on the server that `work` does not have.
    pub fn commit_on_the_server(&self) {
        let commit = [
            "commit-tree",
            "main^{tree}",
            "-p",
            "main",
            "-m",
            "elsewhere",
        ];
        let commit = self.done(SERVER, &commit);
        self.done(SERVER, &["update-ref", "refs/heads/main", &commit]);
    }

    /// Every ref of the server's repository, as `<object ID> <name>`.
    pub fn refs(&self) -> Vec<String> {
        self.refs_of(SERVER)
    }

    pub fn refs_of(&self, repository: &str) -> Vec<String> {
        let format = "--format=%(objectname) %(refname)";
        let refs = self.done(repository, &["for-each-ref", format]);
        refs.lines().map(str::to_owned).collect()
    }
}
