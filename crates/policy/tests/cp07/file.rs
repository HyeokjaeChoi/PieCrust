use piecrust_policy::domain::{Host, HostDenial, HostError};
use piecrust_policy::path::{Access, PathDenial, PathError, PathFlavor};
use piecrust_policy::{Policy, PolicyError};

use crate::{Fixture, parse, policy};

const EXAMPLE: &str = r#"
# Read once when the session starts.
read_paths = ["/usr/lib", "/opt/tools"]
write_paths = ["/home/me/.cache/tool"]
denied_paths = ["/home/me/.cache/tool/secrets"]
domains = ["crates.io", "*.crates.io"]
denied_domains = ["evil.crates.io"]
git_repositories = ["github.com/Owner/Name"]
loopback_ports = [5432, 6379]
"#;

fn error(text: &str) -> Option<PolicyError> {
    parse(text, PathFlavor::Linux).err()
}

fn shown<T: ToString>(items: impl IntoIterator<Item = T>) -> Vec<String> {
    items.into_iter().map(|item| item.to_string()).collect()
}

fn ports(policy: &Policy) -> Vec<u16> {
    policy
        .loopback_ports()
        .iter()
        .map(|port| port.get())
        .collect()
}

fn host(text: &str) -> Result<Host, String> {
    Host::parse(text).map_err(|error| format!("fixture host {text}: {error:?}"))
}

#[test]
fn cp07_policy_file_entry_is_lost_or_altered() -> Fixture {
    let policy = policy(PathFlavor::Linux, EXAMPLE)?;
    // A write path is readable too.
    assert_eq!(
        shown(policy.read_paths()),
        ["/home/me/.cache/tool", "/opt/tools", "/usr/lib"]
    );
    assert_eq!(shown(policy.write_paths()), ["/home/me/.cache/tool"]);
    assert_eq!(
        shown(policy.denied_paths()),
        ["/home/me/.cache/tool/secrets"]
    );
    assert_eq!(shown(policy.repositories()), ["github.com/owner/name"]);
    assert_eq!(ports(&policy), [5432, 6379]);
    assert_eq!(policy.check_host(&host("crates.io")?), Ok(()));
    assert_eq!(policy.check_host(&host("static.crates.io")?), Ok(()));
    assert_eq!(
        policy.check_host(&host("evil.crates.io")?),
        Err(HostDenial::DeniedByPolicy)
    );
    assert_eq!(
        policy.check_path("/home/me/.cache/tool/x", Access::Write),
        Ok(())
    );
    assert_eq!(
        policy.check_path("/home/me/.cache/tool/secrets/key", Access::Read),
        Err(PathDenial::Denied)
    );
    Ok(())
}

#[test]
fn cp07_empty_policy_file_allows_something() -> Fixture {
    for text in [
        "",
        "# nothing\n",
        "read_paths = []\ndomains = []\nloopback_ports = []",
    ] {
        let policy = policy(PathFlavor::Linux, text)?;
        assert_eq!(shown(policy.read_paths()), [""; 0]);
        assert_eq!(shown(policy.write_paths()), [""; 0]);
        assert_eq!(shown(policy.denied_paths()), [""; 0]);
        assert_eq!(shown(policy.repositories()), [""; 0]);
        assert_eq!(ports(&policy), [0; 0]);
        for access in [Access::Read, Access::Write] {
            assert_eq!(policy.check_path("/", access), Err(PathDenial::NotListed));
            assert_eq!(
                policy.check_path("/tmp/x", access),
                Err(PathDenial::NotListed)
            );
        }
        assert_eq!(
            policy.check_host(&host("example.com")?),
            Err(HostDenial::NotListed)
        );
    }
    Ok(())
}

#[test]
fn cp07_unknown_key_is_ignored() {
    assert_eq!(
        error("colour = 'red'"),
        Some(PolicyError::UnknownKey("colour".to_owned()))
    );
    // One letter away from a real key: the deny list the user meant is not there.
    assert_eq!(
        error("write_paths = ['/work']\ndenied_path = ['/work/secret']"),
        Some(PolicyError::UnknownKey("denied_path".to_owned()))
    );
    assert_eq!(
        error("[paths]\nread = ['/usr/lib']"),
        Some(PolicyError::UnknownKey("paths".to_owned()))
    );
    assert_eq!(
        error("Read_Paths = ['/usr/lib']"),
        Some(PolicyError::UnknownKey("Read_Paths".to_owned()))
    );
}

#[test]
fn cp07_repeated_key_is_merged_or_overridden() {
    for text in [
        "denied_paths = ['/a']\ndenied_paths = ['/b']",
        "denied_paths = ['/a']\ndenied_paths = ['/a']",
        "loopback_ports = [1]\n'loopback_ports' = [2]",
    ] {
        assert!(
            matches!(error(text), Some(PolicyError::Syntax(_))),
            "{text}"
        );
    }
}

#[test]
fn cp07_text_that_is_not_toml_starts_a_session() {
    for text in [
        "read_paths = [",
        "read_paths",
        "{}",
        "read_paths = ['/a'] trailing",
    ] {
        assert!(
            matches!(error(text), Some(PolicyError::Syntax(_))),
            "{text}"
        );
    }
}

#[test]
fn cp07_value_of_the_wrong_type_is_coerced() {
    for (text, key) in [
        ("read_paths = '/usr/lib'", "read_paths"),
        ("read_paths = [1]", "read_paths"),
        ("write_paths = [['/work']]", "write_paths"),
        ("write_paths = { path = '/work' }", "write_paths"),
        ("denied_paths = ['/a', false]", "denied_paths"),
        ("domains = 'example.com'", "domains"),
        ("domains = [1.5]", "domains"),
        ("denied_domains = [1979-05-27]", "denied_domains"),
        ("git_repositories = true", "git_repositories"),
        ("git_repositories = [{}]", "git_repositories"),
        ("loopback_ports = 5432", "loopback_ports"),
        ("loopback_ports = ['5432']", "loopback_ports"),
        ("loopback_ports = [5432.0]", "loopback_ports"),
        ("loopback_ports = [[5432]]", "loopback_ports"),
        ("loopback_ports = [5432, '6379']", "loopback_ports"),
    ] {
        assert_eq!(
            error(text),
            Some(PolicyError::WrongType(key.to_owned())),
            "{text}"
        );
    }
}

#[test]
fn cp07_port_outside_the_range_is_accepted() -> Fixture {
    for (text, shown) in [
        ("loopback_ports = [0]", "0"),
        ("loopback_ports = [65536]", "65536"),
        ("loopback_ports = [-1]", "-1"),
        ("loopback_ports = [5432, 70000]", "70000"),
        (
            "loopback_ports = [9223372036854775807]",
            "9223372036854775807",
        ),
    ] {
        assert_eq!(
            error(text),
            Some(PolicyError::Port(shown.to_owned())),
            "{text}"
        );
    }
    let policy = policy(PathFlavor::Linux, "loopback_ports = [65535, 1, 0x1538, 1]")?;
    assert_eq!(ports(&policy), [1, 5432, 65535]);
    Ok(())
}

#[test]
fn cp07_port_range_is_accepted() {
    for text in [
        "loopback_ports = ['5000-5010']",
        "loopback_ports = [[5000, 5010]]",
        "loopback_ports = [{ from = 5000, to = 5010 }]",
    ] {
        assert_eq!(
            error(text),
            Some(PolicyError::WrongType("loopback_ports".to_owned())),
            "{text}"
        );
    }
}

#[test]
fn cp07_unreadable_entry_is_skipped() {
    assert_eq!(
        error("read_paths = ['/usr/lib', 'relative/path']"),
        Some(PolicyError::Path {
            entry: "relative/path".to_owned(),
            error: PathError::NotAbsolute
        })
    );
    assert_eq!(
        error("write_paths = ['/work/']"),
        Some(PolicyError::Path {
            entry: "/work/".to_owned(),
            error: PathError::EmptyComponent
        })
    );
    assert_eq!(
        error("denied_paths = ['/work/../secret']"),
        Some(PolicyError::Path {
            entry: "/work/../secret".to_owned(),
            error: PathError::DotComponent
        })
    );
    assert_eq!(
        error("domains = ['example.com', '10.0.0.1']"),
        Some(PolicyError::Domain {
            entry: "10.0.0.1".to_owned(),
            error: HostError::NumericLastLabel
        })
    );
    assert_eq!(
        error("denied_domains = ['b\u{fc}cher.example']"),
        Some(PolicyError::Domain {
            entry: "b\u{fc}cher.example".to_owned(),
            error: HostError::ForbiddenCharacter('\u{fc}')
        })
    );
    assert_eq!(
        parse(r"read_paths = ['\\server\share']", PathFlavor::Windows).err(),
        Some(PolicyError::Path {
            entry: r"\\server\share".to_owned(),
            error: PathError::NetworkOrDevice
        })
    );
}

/// The user reads this in the window where the session should have started.
#[test]
fn cp07_refused_policy_file_does_not_say_what_to_correct() {
    for (file, expected) in [
        ("read_path = []", "'read_path'라는 설정은 없습니다"),
        ("read_paths = ['a/b']", "경로 'a/b': 절대 경로로 적으세요"),
        (
            "domains = ['10.0.0.1']",
            "도메인 '10.0.0.1': IP 주소는 쓸 수 없습니다",
        ),
        (
            "domains = ['a_b.com']",
            "도메인 'a_b.com': '_' 글자는 쓸 수 없습니다. 이름만 적고, 한글 도메인은 xn--로 적으세요",
        ),
        (
            "loopback_ports = [0]",
            "포트 0: 1부터 65535까지의 숫자여야 합니다",
        ),
    ] {
        let told = error(file).map(|error| error.to_string());
        assert_eq!(told.as_deref(), Some(expected), "{file}");
    }
}

#[test]
fn cp07_backslash_escape_in_a_windows_path_is_taken_for_the_path() {
    // In double quotes TOML reads a backslash as an escape: `\t` is a tab and `\x64` is
    // `d`, so `"C:/build\x64"` is the path `C:\buildd`, which nobody wrote. Only some
    // escapes give a path that is refused, so every one of them is.
    let windows = |text: &str| parse(text, PathFlavor::Windows).err();
    for written in [
        r#""C:/build\x64""#,
        r#""C:\tools""#,
        r#""C:\x41bc""#,
        r#""C:\\tools""#,
        r#""C:/caf\u00e9""#,
        r#""""C:\\tools""""#,
        "\"\"\"C:/to\\\n  ols\"\"\"",
    ] {
        for key in ["read_paths", "write_paths", "denied_paths"] {
            assert_eq!(
                windows(&format!("{key} = ['C:\\a', {written}]")),
                Some(PolicyError::Escape(written.to_owned())),
                "{key} {written}"
            );
        }
    }
    assert_eq!(
        windows(r#"domains = ["exa\u006dple.com"]"#),
        Some(PolicyError::Escape(r#""exa\u006dple.com""#.to_owned()))
    );
    assert_eq!(
        windows(r#"git_repositories = ["github.com/o\u002fn/x"]"#),
        Some(PolicyError::Escape(r#""github.com/o\u002fn/x""#.to_owned()))
    );
    // An escape that TOML does not know was never read as a path.
    assert!(matches!(
        windows(r#"read_paths = ["C:\work"]"#),
        Some(PolicyError::Syntax(_))
    ));
    // Single quotes take the backslash as written, and without one both kinds agree.
    assert_eq!(
        windows(r#"read_paths = ['C:\tools', '''C:\work''', "C:/x64", """C:/y"""]"#),
        None
    );
    assert_eq!(
        parse(r#"read_paths = ["/usr/lib"]"#, PathFlavor::Linux).err(),
        None
    );
}

#[test]
fn cp07_repository_has_a_second_spelling() -> Fixture {
    let policy = policy(
        PathFlavor::Linux,
        "git_repositories = ['GitHub.com/Owner/Name', 'github.com/owner/name', \
         'github.com/o-1/.github', 'github.com/o_x/a.b-c_d']",
    )?;
    assert_eq!(
        shown(policy.repositories()),
        [
            "github.com/o-1/.github",
            "github.com/o_x/a.b-c_d",
            "github.com/owner/name"
        ]
    );
    Ok(())
}

#[test]
fn cp07_repository_outside_github_or_misspelled_is_accepted() {
    for entry in [
        "gitlab.com/owner/name",
        "github.com.evil.net/owner/name",
        "evilgithub.com/owner/name",
        "owner/name",
        "github.com/owner",
        "github.com/owner/name/extra",
        "github.com/owner/name/",
        "github.com//name",
        "github.com/owner/",
        "github.com/owner/.",
        "github.com/owner/..",
        "github.com/./name",
        "github.com/../name",
        "github.com/owner/name.git",
        "github.com/owner/name.GIT",
        "https://github.com/owner/name",
        "git@github.com:owner/name",
        "github.com/owner/na me",
        "github.com/owner/na%6de",
        "github.com/own\u{e9}r/name",
        "github.com/owner/name?x",
        "github.com/owner/name#x",
        "github.com:443/owner/name",
        "",
    ] {
        assert_eq!(
            error(&format!("git_repositories = ['{entry}']")),
            Some(PolicyError::Repository(entry.to_owned())),
            "{entry}"
        );
    }
}

#[test]
fn cp07_allowed_path_that_deny_always_beats_starts_a_session() {
    for (key, allowed, denied) in [
        ("read_paths", "/a/b", "/a"),
        ("read_paths", "/a", "/a"),
        ("write_paths", "/a/b/c", "/a"),
        ("write_paths", "/a", "/a"),
        // On a case-insensitive disk these are one directory.
        ("read_paths", "/a/Secret/x", "/a/secret"),
        ("write_paths", "/a", "/"),
    ] {
        assert_eq!(
            error(&format!(
                "{key} = ['{allowed}']\ndenied_paths = ['{denied}']"
            )),
            Some(PolicyError::Conflict {
                allowed: allowed.to_owned(),
                denied: denied.to_owned()
            }),
            "{key} {allowed} {denied}"
        );
    }
}

#[test]
fn cp07_deny_inside_an_allowed_path_is_called_a_conflict() -> Fixture {
    for (allowed, denied) in [
        ("/a", "/a/b"),
        ("/a/b", "/a/c"),
        ("/a/bc", "/a/b"),
        ("/", "/a"),
    ] {
        for key in ["read_paths", "write_paths"] {
            policy(
                PathFlavor::Linux,
                &format!("{key} = ['{allowed}']\ndenied_paths = ['{denied}']"),
            )?;
        }
    }
    Ok(())
}

#[test]
fn cp07_harmless_repetition_stops_a_session() -> Fixture {
    let policy = policy(
        PathFlavor::Linux,
        "read_paths = ['/a', '/a', '/b']\nwrite_paths = ['/b']\n\
         domains = ['example.com', 'EXAMPLE.com.']\n\
         git_repositories = ['github.com/o/n', 'github.com/O/N']",
    )?;
    assert_eq!(shown(policy.read_paths()), ["/a", "/b"]);
    assert_eq!(shown(policy.write_paths()), ["/b"]);
    assert_eq!(shown(policy.repositories()), ["github.com/o/n"]);
    Ok(())
}

#[test]
fn cp07_pattern_in_a_path_entry_is_taken_literally() -> Fixture {
    // `/w/.env*` would name one file called `.env*` and leave `/w/.env` open.
    for key in ["read_paths", "write_paths", "denied_paths"] {
        for (flavor, entry, character) in [
            (PathFlavor::Linux, "/w/.env*", '*'),
            (PathFlavor::MacOs, "/w/.env*", '*'),
            (PathFlavor::Linux, "/w/file?.txt", '?'),
            (PathFlavor::MacOs, "/w/[ab]/c", '['),
            (PathFlavor::Linux, "/w/*/[x]?", '*'),
            (PathFlavor::Windows, r"C:\w\[ab]", '['),
            (PathFlavor::Windows, r"C:\w\.env*", '*'),
            (PathFlavor::Windows, r"C:\w\file?.txt", '?'),
        ] {
            assert_eq!(
                parse(&format!("{key} = ['{entry}']"), flavor).err(),
                Some(PolicyError::Path {
                    entry: entry.to_owned(),
                    error: PathError::ForbiddenCharacter(character)
                }),
                "{key} {entry}"
            );
        }
    }
    // A file may be named so. Asking about it is not a pattern.
    let policy = policy(PathFlavor::Linux, "read_paths = ['/w']")?;
    assert_eq!(policy.check_path("/w/.env*", Access::Read), Ok(()));
    assert_eq!(policy.check_path("/w/[ab]/c?", Access::Read), Ok(()));
    let policy = self::policy(PathFlavor::Windows, r"read_paths = ['C:\w']")?;
    assert_eq!(policy.check_path(r"C:\w\[ab]", Access::Read), Ok(()));
    Ok(())
}

#[test]
fn cp07_entry_that_is_not_its_path_on_disk_starts_a_session() {
    // On this disk `/home/me/link` is a symlink to `/data`, `/Users/Me` is stored as
    // `/Users/me`, `/gone` cannot be resolved and `/odd` gets a broken answer.
    let disk = |path: &str| match path {
        "/home/me/link/secret" => Some("/data/secret".to_owned()),
        "/Users/Me/tools" => Some("/Users/me/tools".to_owned()),
        "/gone" => None,
        "/odd" => Some("odd".to_owned()),
        "/longer" => Some("/longer/still".to_owned()),
        "/shorter/still" => Some("/shorter".to_owned()),
        other => Some(other.to_owned()),
    };
    for key in ["read_paths", "write_paths", "denied_paths"] {
        for (entry, on_disk) in [
            ("/home/me/link/secret", Some("/data/secret")),
            ("/Users/Me/tools", Some("/Users/me/tools")),
            ("/gone", None),
            ("/odd", Some("odd")),
            ("/longer", Some("/longer/still")),
            ("/shorter/still", Some("/shorter")),
        ] {
            assert_eq!(
                Policy::parse(
                    &format!("{key} = ['/fine', '{entry}']"),
                    PathFlavor::Linux,
                    disk
                )
                .err(),
                Some(PolicyError::Unresolved {
                    entry: entry.to_owned(),
                    on_disk: on_disk.map(str::to_owned)
                }),
                "{key} {entry}"
            );
        }
        // The same places under the names the disk gives them are accepted.
        let text = format!("{key} = ['/fine', '/data/secret', '/Users/me/tools']");
        assert_eq!(Policy::parse(&text, PathFlavor::Linux, disk).err(), None);
    }
}

#[test]
fn cp07_resolver_is_asked_in_another_spelling_than_it_answers() -> Fixture {
    // Windows answers in the `\\?\` form. The entry may use `/` and a small drive letter.
    let mut asked = Vec::new();
    let policy = Policy::parse(
        "read_paths = ['c:/Tools/bin']\nwrite_paths = ['C:/work']",
        PathFlavor::Windows,
        |path| {
            asked.push(path.to_owned());
            Some(format!(r"\\?\{path}"))
        },
    )
    .map_err(|error| format!("{error:?}"))?;
    asked.sort();
    assert_eq!(asked, [r"C:\Tools\bin", r"C:\work"]);
    assert_eq!(shown(policy.read_paths()), [r"C:\Tools\bin", r"C:\work"]);
    // Another case is another name, whatever Windows does with it later.
    assert_eq!(
        Policy::parse("read_paths = ['c:/tools/bin']", PathFlavor::Windows, |_| {
            Some(r"\\?\C:\Tools\bin".to_owned())
        })
        .err(),
        Some(PolicyError::Unresolved {
            entry: "c:/tools/bin".to_owned(),
            on_disk: Some(r"\\?\C:\Tools\bin".to_owned())
        })
    );
    Ok(())
}

#[test]
fn cp07_read_entry_under_a_write_entry_stays_writable() -> Fixture {
    // A write path can also be read. `/w/.git` in the read list under `/w` in the write
    // list reads like "read only" and would leave the hooks writable.
    for (flavor, write, read) in [
        (PathFlavor::Linux, "/w", "/w/.git"),
        (PathFlavor::MacOs, "/w", "/w/.git/hooks"),
        (PathFlavor::Linux, "/", "/usr"),
        // Some file system takes these for names under the write path.
        (PathFlavor::MacOs, "/w", "/W/.git"),
        (PathFlavor::Linux, "/w/long name", "/w/long name./x"),
        (PathFlavor::Windows, r"C:\w", r"C:\W\.git"),
    ] {
        let text = format!("write_paths = ['{write}']\nread_paths = ['{read}']");
        assert_eq!(
            parse(&text, flavor).err(),
            Some(PolicyError::Conflict {
                allowed: write.to_owned(),
                denied: read.to_owned()
            }),
            "{text}"
        );
    }
    assert_eq!(
        parse(
            "read_paths = ['/usr/lib', '/w/.git', '/x']\nwrite_paths = ['/a', '/w', '/z']",
            PathFlavor::Linux
        )
        .err(),
        Some(PolicyError::Conflict {
            allowed: "/w".to_owned(),
            denied: "/w/.git".to_owned()
        })
    );
    // The other way round says what it does: one writable directory in a readable tree.
    let policy = policy(
        PathFlavor::Linux,
        "read_paths = ['/w', '/wx/.git', '/W']\nwrite_paths = ['/w/out', '/w']",
    )?;
    assert_eq!(policy.check_path("/w/out/x", Access::Write), Ok(()));
    assert_eq!(
        policy.check_path("/wx/.git/x", Access::Write),
        Err(PathDenial::NotListed)
    );
    Ok(())
}

#[test]
fn cp07_repository_name_of_any_length_is_accepted() {
    // GitHub takes 39 characters for an owner and 100 for a name.
    let error = |owner: usize, name: usize| {
        let entry = format!("github.com/{}/{}", "o".repeat(owner), "n".repeat(name));
        (error(&format!("git_repositories = ['{entry}']")), entry)
    };
    assert_eq!(error(39, 100).0, None);
    let (refused, entry) = error(40, 100);
    assert_eq!(refused, Some(PolicyError::Repository(entry)));
    let (refused, entry) = error(39, 101);
    assert_eq!(refused, Some(PolicyError::Repository(entry)));
}

#[test]
fn cp07_short_name_in_an_entry_matches_every_name_beside_it() {
    // In deny matching a name shaped like a short name stands for any name, because it
    // may be the second name of any file beside it. As an entry it would close, or make
    // doubtful, every directory next to the one it names.
    for key in ["read_paths", "write_paths", "denied_paths"] {
        for flavor in [PathFlavor::Linux, PathFlavor::MacOs] {
            for entry in ["/w/BACKUP~1", "/OUT~2/x", "/w/a~1.txt/y", "/w/backup~1."] {
                assert_eq!(
                    parse(&format!("{key} = ['{entry}']"), flavor).err(),
                    Some(PolicyError::Path {
                        entry: entry.to_owned(),
                        error: PathError::ShortName
                    }),
                    "{key} {entry}"
                );
            }
            for entry in ["/w/backup~", "/w/a~b", "/w/verylongname~1", "/w/a~1.text"] {
                assert_eq!(
                    parse(&format!("{key} = ['{entry}']"), flavor).err(),
                    None,
                    "{key} {entry}"
                );
            }
        }
    }
}
