//! The Seatbelt profile of one session: the profile that passed the M0 spike (S3), the
//! semaphore and file-event rules of ADR 0006, and the policy's own entries.
//!
//! Every path and port reaches the profile as a parameter. The text holds no value that came
//! from outside this file except the numbers that tell the parameters apart.

use std::fmt::Display;
use std::num::NonZeroU16;
use std::path::Path;

use piecrust_policy::Policy;

use crate::RuleGroup;

/// Resolved paths, as the disk spells them.
pub(crate) struct Places<'a> {
    pub(crate) workspace: &'a str,
    pub(crate) git_dir: &'a str,
    /// Whether the workspace has a `.git` of its own.
    pub(crate) has_git: bool,
    pub(crate) submodules: &'a [String],
    pub(crate) session_dir: &'a str,
    pub(crate) pi: &'a str,
    pub(crate) node: &'a str,
    pub(crate) developer_dir: &'a str,
    pub(crate) helper: &'a str,
    pub(crate) proxy_port: NonZeroU16,
    /// The device of the terminal that the program gets, if it gets one.
    pub(crate) terminal: Option<&'a str>,
}

/// The arguments for `sandbox-exec`, up to the program to run.
pub(crate) fn arguments(
    places: &Places<'_>,
    policy: &Policy,
    without: Option<RuleGroup>,
) -> Vec<String> {
    let mut text = [HEAD, UNSEEN].concat();
    let mut parameters = vec![
        format!("-DWS={}", places.workspace),
        format!("-DGIT={}", places.git_dir),
        format!("-DSES={}", places.session_dir),
        format!("-DPI={}", places.pi),
        format!("-DNODE={}", places.node),
        format!("-DDEV={}", places.developer_dir),
        format!("-DHELPER={}", places.helper),
        format!("-DPROXY=localhost:{}", places.proxy_port),
    ];
    if let Some(device) = places.terminal {
        parameters.push(format!("-DTTY={device}"));
        text.push_str(TERMINAL);
    }
    for group in RuleGroup::ALL {
        if without == Some(group) {
            continue;
        }
        let mut each = |key: &str, values: &mut dyn Iterator<Item = String>, rules: &str| {
            for (index, value) in values.enumerate() {
                parameters.push(format!("-D{key}_{index}={value}"));
                text.push_str(&rules.replace('@', &format!("{key}_{index}")));
            }
        };
        let shown = |item: &dyn Display| item.to_string();
        match group {
            RuleGroup::Process => text.push_str(PROCESS),
            RuleGroup::ProcessArguments => text.push_str(PROCESS_ARGUMENTS),
            RuleGroup::System => text.push_str(SYSTEM),
            RuleGroup::PolicyRead => each(
                "READ",
                &mut policy.read_paths().iter().map(|path| shown(path)),
                POLICY_READ,
            ),
            RuleGroup::Writable => text.push_str(WRITABLE),
            RuleGroup::PolicyWrite => each(
                "WRITE",
                &mut policy.write_paths().iter().map(|path| shown(path)),
                POLICY_WRITE,
            ),
            RuleGroup::Injected => text.push_str(INJECTED),
            RuleGroup::Git => {
                // git asks for a bare repository only where it finds no `.git`.
                let bare = Path::new(places.workspace)
                    .ancestors()
                    .filter(|_| !places.has_git)
                    .map(|above| above.join("HEAD").display().to_string());
                each("HEAD", &mut { bare }, NO_BARE_REPOSITORY);
                each("SUB", &mut places.submodules.iter().cloned(), SUBMODULE);
                text.push_str(GIT);
            }
            RuleGroup::DotEnv => text.push_str(DOT_ENV),
            RuleGroup::Proxy => text.push_str(PROXY),
            RuleGroup::LoopbackPorts => each(
                "PORT",
                &mut policy
                    .loopback_ports()
                    .iter()
                    .map(|port| format!("localhost:{port}")),
                LOOPBACK_PORT,
            ),
            RuleGroup::UserLookup => text.push_str(USER_LOOKUP),
            RuleGroup::Semaphores => text.push_str(SEMAPHORES),
            RuleGroup::FileEvents => text.push_str(FILE_EVENTS),
            RuleGroup::PolicyDenied => each(
                "DENY",
                &mut policy.denied_paths().iter().map(|path| shown(path)),
                POLICY_DENIED,
            ),
        }
    }
    let mut arguments = vec!["-p".to_owned(), text];
    arguments.append(&mut parameters);
    arguments
}

/// The same for a program that only reads: git with one git directory and, if it is to compare
/// files, the workspace without what is closed in it. Nothing else of the session is there, nothing can be written
/// and nothing can be reached.
pub(crate) fn for_reading(
    git_dir: Option<&str>,
    work: Option<(&str, &[String], bool)>,
    stores: &[String],
    developer_dir: &str,
    helper: &str,
) -> Vec<String> {
    let mut text = [HEAD, PROCESS, PROCESS_ARGUMENTS, SYSTEM, NO_ENDLESS_FILE].concat();
    let root = work.map(|(root, ..)| root).or(git_dir).unwrap_or("/");
    // Of these, `SYSTEM` shows the way to the first two and the content of the others.
    let mut parameters = vec![
        format!("-DWS={root}"),
        format!("-DSES={}", git_dir.unwrap_or(root)),
        format!("-DPI={developer_dir}"),
        format!("-DNODE={developer_dir}"),
        format!("-DDEV={developer_dir}"),
        format!("-DHELPER={helper}"),
    ];
    let mut each = |key: &str, values: &mut dyn Iterator<Item = &str>, rules: &str| {
        for (index, value) in values.enumerate() {
            parameters.push(format!("-D{key}_{index}={value}"));
            text.push_str(&rules.replace('@', &format!("{key}_{index}")));
        }
    };
    each("GITDIR", &mut git_dir.into_iter(), SHOWN);
    if let Some((root, _, repositories)) = work {
        each("WORK", &mut std::iter::once(root), WORK);
        if !repositories {
            each("BARE", &mut std::iter::once(root), NO_GIT);
        }
    }
    // One of them can lie in the `.git` of the workspace.
    each("STORE", &mut stores.iter().map(String::as_str), SHOWN);
    if let Some((_, denied, _)) = work {
        each(
            "DENY",
            &mut denied.iter().map(String::as_str),
            POLICY_DENIED,
        );
    }
    let mut arguments = vec!["-p".to_owned(), text];
    arguments.append(&mut parameters);
    arguments
}

/// Turns the arguments of [`for_reading`], for a workspace without its repositories and with so
/// many denied paths, into those of [`write_files`](crate::write_files): the workspace can be
/// written too, and nothing but the helper can be run.
pub(crate) fn also_writes(arguments: &mut [String], denied: usize) {
    let Some(text) = arguments.get_mut(1) else {
        return;
    };
    text.push_str(&WRITES.replace('@', "WORK_0"));
    // Below the rules that allow writing: the last one wins.
    for index in 0..denied {
        text.push_str(&POLICY_DENIED.replace('@', &format!("DENY_{index}")));
    }
}

/// The same for [`record_repository`](crate::record_repository): the git directory can be written
/// too, and nothing but git can be run, whatever the workspace names.
pub(crate) fn also_records(arguments: &mut [String]) {
    if let Some(text) = arguments.get_mut(1) {
        text.push_str(RECORDS);
    }
}

const RECORDS: &str = r###"(deny process-exec*)
(allow process-exec* (literal (param "HELPER")) (literal "/usr/sbin/taskpolicy")
  (literal (string-append (param "DEV") "/usr/bin/git")))
(allow file-write* (subpath (param "GITDIR_0")))
"###;

/// `@` stands for the workspace. No `.git` and no `.env` file, as in [`GIT`] and [`DOT_ENV`], and
/// the workspace itself stays where it is.
const WRITES: &str = r###"(deny process-exec*)
(allow process-exec* (literal (param "HELPER")))
(allow file-write* (subpath (param "@")))
(deny file-write-create file-write-unlink (literal (param "@")))
(deny file-write* file-link file-clone (regex #"/\.[gG][iI][tT](/|$)"))
(deny file-write* file-link file-clone (require-all (subpath (param "@"))
  (regex #"/\.[eE][nN][vV](\.[^/]*)?$") (require-not (regex #"/\.env\.(example|sample|template)$"))))
"###;

/// A link to one of these, in place of a file that git reads whole, would fill the memory.
const NO_ENDLESS_FILE: &str = r###"(deny file-read* (literal "/dev/zero") (literal "/dev/random") (literal "/dev/urandom"))
"###;

/// The workspace for a git that compares its files: `@` stands for it. The settings of
/// repositories in it are closed as in [`GIT`], and `.env` files as in [`DOT_ENV`].
const WORK: &str = r###"(allow file-read* file-test-existence (subpath (param "@")))
(allow file-read-metadata file-test-existence (path-ancestors (param "@")))
(deny file-read-data (require-all (subpath (param "@"))
  (regex #"/\.[gG][iI][tT]/(.*/)?[cC][oO][nN][fF][iI][gG](\.[wW][oO][rR][kK][tT][rR][eE][eE])?$")))
(deny file-read-data (require-all (subpath (param "@"))
  (regex #"/\.[eE][nN][vV](\.[^/]*)?$") (require-not (regex #"/\.env\.(example|sample|template)$"))))
"###;

/// The same without any `.git`, as in [`GIT`].
const NO_GIT: &str = r###"(deny file-read* (require-all (subpath (param "@")) (regex #"/\.[gG][iI][tT](/|$)")))
"###;

/// One directory that git may read: `@` stands for it.
const SHOWN: &str = r###"(allow file-read* file-test-existence (subpath (param "@")))
(allow file-read-metadata file-test-existence (path-ancestors (param "@")))
"###;

/// Version 3, not 1: under version 1 `(deny default)` leaves about 35 operations open
/// (`process-info*`, `file-link`, `nvram*`, `iokit-get-properties` ...). The last rule that
/// matches wins, so every deny below sits under the allows it cuts into.
const HEAD: &str = "(version 3)\n(deny default)\n";

/// What no later rule opens looks to a session as if it was not there, as on Linux, whether it is
/// or not. Many programs look for a file in every folder from the workspace up, and give up on
/// "not permitted" where they expect "not found": node for `package.json`, pnpm for
/// `pnpm-workspace.yaml`. To let them see that a file is missing without this would also tell
/// which ones are there. A rule that closes something in a place that is open still answers "not
/// permitted".
///
/// Not for [`for_reading`]: git skips a file that its configuration includes if it is not there,
/// and has to fail when the sandbox closes one.
const UNSEEN: &str = "(deny file-read* file-test-existence (with errno ENOENT))\n";

/// The one rule that the shell of a terminal has beside those of pi: without it neither the size
/// nor single keys work. The shell gets the device as a descriptor that is open already. It must
/// not open one by name: the next terminal that the user opens anywhere can have the same name.
const TERMINAL: &str = "(allow file-ioctl (literal (param \"TTY\")))\n";

/// S3, plus the silent refusal of signals that leave the sandbox.
const PROCESS: &str = r###"; --- processes: anything may run, only inside this sandbox instance ---
(allow process-exec)
(allow process-fork)
; The watcher asks about every pid when it ends the session. The refusals are not worth a log line each.
(deny signal (with no-report))
(allow signal (target same-sandbox))
(allow process-info* (target same-sandbox))
; KERN_PROCARGS2 returns the environment of any process of this user. The kernel refuses it only if BOTH this name and process-info are denied.
(allow sysctl-read)
; mechanics every process needs under version 3
(allow syscall* system-fcntl system-mac-syscall socket-option* socket-ioctl mach-bootstrap dynamic-code-generation process-codesigning)
; System V queues, semaphores and shared memory outlive the session. Without ipc-sysv* they cannot be used or removed, but still be made.
(deny syscall-unix (syscall-number SYS_msgget SYS_semget SYS_shmget))
"###;

/// S3. Below `(allow sysctl-read)`.
const PROCESS_ARGUMENTS: &str = r###"(deny sysctl-read (sysctl-name-prefix "kern.procargs"))
"###;

/// S3, plus `piecrust-inside` itself.
const SYSTEM: &str = r###"; --- system reads: OS, shells, toolchains. No /Users, no /Volumes, no other temp ---
(allow file-read* file-test-existence file-map-executable
  (subpath "/System") (subpath "/usr") (subpath "/bin") (subpath "/sbin")
  (subpath "/Library/Apple") (subpath "/Library/Developer/CommandLineTools")
  (subpath "/private/var/db/timezone") (subpath "/var/db/timezone") (subpath "/private/etc/ssl") (subpath "/etc/ssl")
  (subpath "/opt/homebrew/bin") (subpath "/opt/homebrew/lib") (subpath "/opt/homebrew/opt")
  (subpath "/opt/homebrew/Cellar") (subpath "/opt/homebrew/share")
  (subpath (param "DEV")) (subpath (param "PI"))
; What belongs to node, and not the settings and data of other programs beside it, such as etc/npmrc
  (subpath (string-append (param "NODE") "/bin")) (subpath (string-append (param "NODE") "/lib"))
  (subpath (string-append (param "NODE") "/include")) (subpath (string-append (param "NODE") "/share")))
; On Intel, Homebrew keeps the configuration and data of its services below /usr/local. Those of /opt/homebrew are not listed above.
(deny file-read-data file-map-executable (subpath "/usr/local/etc") (subpath "/usr/local/var"))
(allow file-read* file-test-existence
  (literal "/") (literal "/private/etc/passwd") (literal "/private/etc/hosts") (literal "/private/etc/services")
  (literal "/private/etc/protocols") (literal "/private/etc/shells") (literal "/private/etc/zshenv") (literal "/etc/localtime") (literal "/private/etc/localtime")
  (literal "/dev/null") (literal "/dev/zero") (literal "/dev/random") (literal "/dev/urandom") (literal "/dev/dtracehelper")
  (literal "/Library/Preferences/com.apple.dt.Xcode.plist") (literal "/private/var/select/sh") (literal "/private/var/select/developer_dir") (literal "/private/var/db/xcode_select_link"))
; stat() of path components, so realpath() works. Does not allow listing them.
(allow file-read-metadata file-test-existence
  (literal "/etc") (literal "/tmp") (literal "/var")
  (path-ancestors (param "WS")) (path-ancestors (param "SES")) (path-ancestors (param "PI"))
  (literal (param "NODE")) (path-ancestors (param "NODE")) (path-ancestors (param "DEV")) (path-ancestors "/private/var/select/sh")
; Python and Ruby of Homebrew do not start without it.
  (path-ancestors "/opt/homebrew/bin"))
(allow file-write-data file-ioctl (literal "/dev/null") (literal "/dev/zero") (literal "/dev/dtracehelper"))
(allow file-read-data file-write-data file-test-existence (subpath "/dev/fd"))
; piecrust-inside: the probe, and the watcher that ends the session
(allow file-read* file-test-existence file-map-executable (literal (param "HELPER")))
(allow file-read-metadata file-test-existence (path-ancestors (param "HELPER")))
"###;

/// One `read_paths` entry. `@` stands for its parameter. Above every built-in deny, so the
/// policy cannot reopen `.git`, `.env` or the injected settings.
const POLICY_READ: &str = r###"(allow file-read* file-test-existence file-map-executable (subpath (param "@")))
(allow file-read-metadata file-test-existence (path-ancestors (param "@")))
"###;

/// S3.
const WRITABLE: &str = r###"; --- writable: workspace, session state, session temp ---
(allow file-read* file-test-existence file-write* file-map-executable (subpath (param "WS")) (subpath (param "SES")))
(deny file-write-setugid)
(allow file-link file-clone (subpath (param "WS")) (subpath (param "SES")))
"###;

/// One `write_paths` entry; the read rules above cover it too. Set-user-ID bits stay refused:
/// under version 3 `file-write*` does not hold `file-write-setugid`. A listed directory stays
/// where it is: without it, or with something else in its place, the next session cannot start.
const POLICY_WRITE: &str = r###"(allow file-write* file-link file-clone (subpath (param "@")))
(deny file-write-unlink (require-all (literal (param "@")) (vnode-type DIRECTORY)))
"###;

/// S3, and the way to the places that the rules name: a policy write path above the workspace
/// would let code inside move that directory, and every rule would name a place that is gone.
const INJECTED: &str = r###"(deny file-write-unlink file-write-create file-link file-clone
  (path-ancestors (param "WS")) (path-ancestors (param "SES")) (path-ancestors (param "GIT")))
; --- injected by PieCrust: readable, never writable, never moved aside ---
; pi must create lock directories beside settings.json and auth.json, so the agent dir is read-only except for those names.
(deny file-write* (literal (param "SES")) (subpath (string-append (param "SES") "/ro"))
  (require-all (subpath (string-append (param "SES") "/agent")) (require-not (require-any
    (literal (string-append (param "SES") "/agent/auth.json")) (subpath (string-append (param "SES") "/agent/auth.json.lock"))
    (literal (string-append (param "SES") "/agent/models-store.json")) (subpath (string-append (param "SES") "/agent/models-store.json.lock"))
    (subpath (string-append (param "SES") "/agent/settings.json.lock"))))))
"###;

/// The host's git directory is not the sandbox's: git inside works on one of the session's own,
/// in the session directory, and takes nothing from the host's but objects. So `config`, `hooks`
/// and `commondir`, which name programs, and `index` and refs, which can name any file, are all
/// out of reach, and what remotes cost to reach (`config` can hold a token) is not shown.
///
/// The rules about the name `.git` hold in every place that the sandbox writes: git on the host
/// obeys any repository that it comes upon.
const GIT: &str = r###"; --- git: GIT is the host's common git directory (WS/.git, or the main repository's for a linked worktree). Objects can be read.
(allow file-read-metadata file-test-existence (path-ancestors (param "GIT")))
(deny file-read* file-write* file-link file-clone file-map-executable file-test-existence file-ioctl process-exec* (subpath (param "GIT")))
(allow file-read-metadata file-test-existence (literal (param "GIT")))
(allow file-read* file-test-existence (subpath (string-append (param "GIT") "/objects")))
; No .git may be created, replaced or removed, anywhere, and one that is there stays as it is, with its mode and what is in it. In any
; case of letters, because most disks do not tell them apart. Other spellings count as .git on some disks but not on APFS, and
; no session starts on another one.
(deny file-write-create file-write-unlink file-link file-clone (literal (param "WS")) (literal (param "GIT")))
(deny file-write* file-link file-clone (regex #"/\.[gG][iI][tT](/|$)"))
; The settings of another repository in the workspace can hold a token. git does not work in it without them.
(deny file-read-data (require-all (subpath (param "WS"))
  (regex #"/\.[gG][iI][tT]/(.*/)?[cC][oO][nN][fF][iI][gG](\.[wW][oO][rR][kK][tT][rR][eE][eE])?$")))
; The .git of a linked worktree is a file that names a directory. If git could read the name and not the directory, it would take
; the files there for the workspace's own. The workspace's .git can be such a file too, and that one stays.
(deny file-read-data (require-all (subpath (param "WS")) (vnode-type REGULAR-FILE)
  (regex #"/\.[gG][iI][tT]$") (require-not (literal (string-append (param "WS") "/.git")))))
"###;

/// The `.git` of one submodule: `@` stands for it. A file names a git directory in the host's, and
/// of a folder the settings are closed. git gives up on the whole repository when it cannot read
/// either. One that it does not see is a submodule that is not checked out.
const SUBMODULE: &str = r###"(deny file-read* file-test-existence (subpath (param "@")))
"###;

/// One directory from the workspace up, of a workspace without a `.git`: `@` stands for its
/// `HEAD`. git takes the directory itself for a repository if it holds `HEAD`, `objects` and
/// `refs`, and reads its `config`. Without `HEAD` there is none.
const NO_BARE_REPOSITORY: &str = r###"(deny file-write* file-link file-clone (literal (param "@")))
"###;

/// S3.
const DOT_ENV: &str = r###"; --- secret files in the workspace: no read, and no rename or link to a readable name ---
; In any case of letters, as for .git.
(deny file-read-data file-write* file-link file-clone (require-all (subpath (param "WS"))
  (regex #"/\.[eE][nN][vV](\.[^/]*)?$") (require-not (regex #"/\.env\.(example|sample|template)$"))))
"###;

/// S3.
const PROXY: &str = r###"; --- network: one TCP port. DNS, Unix sockets, bind and inbound stay denied ---
(allow network-outbound (remote ip (param "PROXY")))
"###;

/// One `loopback_ports` entry (S3, ADR 0006).
const LOOPBACK_PORT: &str = r###"(allow network-outbound (remote ip (param "@")))
"###;

/// S3.
const USER_LOOKUP: &str = r###"; --- mach: user and group lookup only. No launchd jobs, LaunchServices, pasteboard, keychain, Apple Events ---
(allow mach-lookup (global-name "com.apple.system.opendirectoryd.libinfo"))
"###;

/// ADR 0006.
const SEMAPHORES: &str = r###"; Python multiprocessing, Chromium and several build tools need named semaphores (ADR 0006).
(allow ipc-posix-sem*)
"###;

/// ADR 0006.
const FILE_EVENTS: &str = r###"; File watchers: without it they fall back to polling or fail (ADR 0006).
(allow mach-lookup (global-name "com.apple.FSEvents"))
"###;

/// One `denied_paths` entry, below everything else. `file*` is no wildcard for all file
/// operations, so they are named. The second rule keeps the path's name fixed: a directory
/// above it can be neither renamed, replaced nor cloned, which would give the denied files a
/// name that the first rule does not match. Creating and removing other entries inside those
/// directories stays allowed.
const POLICY_DENIED: &str = r###"(deny file-read* file-write* file-link file-clone file-map-executable file-test-existence file-ioctl process-exec* (subpath (param "@")))
(deny file-write-unlink file-write-create file-link file-clone (path-ancestors (param "@")))
"###;

#[cfg(test)]
mod tests {
    use piecrust_policy::path::PathFlavor;

    use super::*;

    #[test]
    fn cp23_terminal_opens_more_than_its_own_device() -> Result<(), String> {
        let policy = Policy::parse("", PathFlavor::MacOs, crate::on_disk)
            .map_err(|error| format!("{error:?}"))?;
        let rules = |terminal| {
            let places = Places {
                workspace: "/w",
                git_dir: "/w/.git",
                has_git: true,
                submodules: &[],
                session_dir: "/s",
                pi: "/pi",
                node: "/node",
                developer_dir: "/dev-tools",
                helper: "/helper",
                proxy_port: NonZeroU16::MIN,
                terminal,
            };
            let arguments = arguments(&places, &policy, None);
            let lines = arguments.iter().flat_map(|argument| argument.lines());
            lines.map(str::to_owned).collect::<Vec<_>>()
        };
        let mut shell = rules(Some("/dev/ttys999"));
        for own in [
            "(allow file-ioctl (literal (param \"TTY\")))",
            "-DTTY=/dev/ttys999",
        ] {
            let at = shell.iter().position(|line| line == own).ok_or(own)?;
            shell.remove(at);
        }
        assert_eq!(shell, rules(None));
        Ok(())
    }
}
