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
    pub(crate) session_dir: &'a str,
    pub(crate) pi: &'a str,
    pub(crate) node: &'a str,
    pub(crate) developer_dir: &'a str,
    pub(crate) helper: &'a str,
    pub(crate) proxy_port: NonZeroU16,
}

/// The arguments for `sandbox-exec`, up to the program to run.
pub(crate) fn arguments(
    places: &Places<'_>,
    policy: &Policy,
    without: Option<RuleGroup>,
) -> Vec<String> {
    let mut text = String::from(HEAD);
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
                each(
                    "HEAD",
                    &mut Path::new(places.workspace)
                        .ancestors()
                        .map(|above| above.join("HEAD").display().to_string()),
                    NO_BARE_REPOSITORY,
                );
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

/// Version 3, not 1: under version 1 `(deny default)` leaves about 35 operations open
/// (`process-info*`, `file-link`, `nvram*`, `iokit-get-properties` ...). The last rule that
/// matches wins, so every deny below sits under the allows it cuts into.
const HEAD: &str = "(version 3)\n(deny default)\n";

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
  (literal (param "NODE")) (path-ancestors (param "NODE")) (path-ancestors (param "DEV")) (path-ancestors "/private/var/select/sh"))
; pnpm looks for its workspace file, and npm run for programs, in every parent folder. They give up on "not permitted" where they expect
; "not found". Existence of these names only: reading or running one that is there still fails.
(allow file-test-existence (regex #"/(pnpm-workspace\.yaml|node_modules(/\.bin(/[^/]*)?)?)$"))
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

/// S3, and what the review of M1b found: git on the host also follows links, moved directories,
/// alternates and a second repository, wherever on the disk they lie. So the rules hold in every
/// place that the sandbox writes, not only in the workspace.
///
/// They cannot tell a new directory from one that is moved into place with links in it. Where
/// git has to make directories (`refs`, `objects/ab`, `rebase-merge`), that way stays open.
const GIT: &str = r###"; --- git: config, hooks, commondir, gitfiles, worktree and submodule redirects all make the NEXT HOST git command, even
; "git status", run a program. So .git is read-only except for the names below. Names are exact: on a case-insensitive disk
; COMMONDIR would be read as commondir. GIT is the common git directory (WS/.git, or the main repository's for a linked worktree).
(allow file-read* file-test-existence file-write* file-link file-clone (subpath (param "GIT")))
(allow file-read-metadata file-test-existence (path-ancestors (param "GIT")))
(define gitdir-inside (regex #"/\.[gG][iI][tT]/"))
(define git-state (require-any
  (regex #"/\.git/((modules|worktrees)/.+/)?(objects|refs|logs|rebase-merge|rebase-apply)(/.*)?$")
  (regex #"/\.git/((modules|worktrees)/.+/)?(HEAD|ORIG_HEAD|FETCH_HEAD|MERGE_HEAD|MERGE_MODE|MERGE_MSG|MERGE_RR|MERGE_AUTOSTASH|SQUASH_MSG|CHERRY_PICK_HEAD|REVERT_HEAD|REBASE_HEAD|AUTO_MERGE|COMMIT_EDITMSG|TAG_EDITMSG|packed-refs|index|shallow|rebased-patches|gc\.pid|gc\.log)(\.lock|\.new)?$")
  (regex #"/\.git/((modules|worktrees)/.+/)?(next-index-[0-9]+(\.lock)?|index\.stash\.[0-9]+(\.lock)?|shallow_[A-Za-z0-9]+|info/refs(_[A-Za-z0-9]+)?(\.lock)?|BISECT_(START|HEAD|LOG|EXPECTED_REV|ANCESTORS_OK|NAMES|TERMS|FIRST_PARENT)(\.lock)?)$")))
(deny file-write* file-link file-clone (require-all gitdir-inside (require-not git-state)))
; the .git entry itself: none may be created, replaced or removed, anywhere; a .git file is a redirect, so it is not writable
(deny file-write-create file-write-unlink file-link file-clone (literal (param "WS")) (literal (param "GIT")) (regex #"/\.[gG][iI][tT]$"))
(deny file-write* (require-all (regex #"/\.[gG][iI][tT]$") (vnode-type REGULAR-FILE)))
; The host's git writes through a link that it finds in place of its own file: only files and directories are made here.
(deny file-write-create (require-all gitdir-inside (require-not (vnode-type REGULAR-FILE DIRECTORY))))
; A directory can be moved here with links in it, and no rule tells that from mkdir. So directories are made only where git
; cannot work without. None in logs (git appends the text of a commit message there; start.rs turns new logs off), none
; beside the packs, and never again the ones that every repository has.
(deny file-write-create (require-all (vnode-type DIRECTORY) (require-any
  (regex #"/\.git/((modules|worktrees)/.+/)?logs(/|$)")
  (regex #"/\.git/((modules|worktrees)/.+/)?objects/(info|pack)(/|$)")
  (regex #"/\.git/((modules|worktrees)/.+/)?(objects|refs)$"))))
(deny file-write-unlink (require-all (vnode-type DIRECTORY)
  (regex #"/\.git/((modules|worktrees)/.+/)?(objects|objects/info|objects/pack|refs|refs/heads|refs/remotes|refs/tags|logs|logs/refs|logs/refs/heads|logs/refs/remotes)$")))
; The host's git runs a git command in the repository that is named here, with the config that it finds there.
(deny file-write* file-link file-clone (regex #"/\.git/((modules|worktrees)/.+/)?objects/info/(http-)?alternates"))
"###;

/// One directory from the workspace up: `@` stands for its `HEAD`. Once the content of `.git` is
/// broken, git takes the directory itself for a repository if it holds `HEAD`, `objects` and
/// `refs`, and reads its `config`. Without `HEAD` there is none.
const NO_BARE_REPOSITORY: &str = r###"(deny file-write* file-link file-clone (literal (param "@")))
"###;

/// S3.
const DOT_ENV: &str = r###"; --- secret files in the workspace: no read, and no rename or link to a readable name ---
(deny file-read-data file-write* file-link file-clone (require-all (subpath (param "WS"))
  (regex #"/\.env(\.[^/]*)?$") (require-not (regex #"/\.env\.(example|sample|template)$"))))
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
