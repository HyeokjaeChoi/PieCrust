use piecrust_policy::path::{Access, PathDenial, PathError, PathFlavor, is_same_name};
use piecrust_policy::{Policy, PolicyError};

use crate::{Fixture, parse, policy};

const POSIX: [PathFlavor; 2] = [PathFlavor::Linux, PathFlavor::MacOs];
const BOTH: [Access; 2] = [Access::Read, Access::Write];

const POSIX_POLICY: &str = r#"
read_paths = ["/usr/lib"]
write_paths = ["/work"]
denied_paths = ["/work/.git/hooks"]
"#;

const WINDOWS_POLICY: &str = r"
read_paths = ['C:\tools']
write_paths = ['C:\work']
denied_paths = ['C:\work\.git\hooks']
";

/// Everything on `C:` is readable, so only the reading of the path can refuse.
const WINDOWS_OPEN: &str = r"read_paths = ['C:\']";

fn windows(text: &str) -> Result<Policy, String> {
    policy(PathFlavor::Windows, text)
}

fn unreadable(error: PathError) -> Result<(), PathDenial> {
    Err(PathDenial::Unreadable(error))
}

fn shown<T: ToString>(items: impl IntoIterator<Item = T>) -> Vec<String> {
    items.into_iter().map(|item| item.to_string()).collect()
}

#[test]
fn cp07_listed_path_is_refused() -> Fixture {
    for flavor in POSIX {
        let policy = policy(flavor, POSIX_POLICY)?;
        assert_eq!(
            policy.check_path("/work/src/main.rs", Access::Write),
            Ok(())
        );
        assert_eq!(policy.check_path("/work/src/main.rs", Access::Read), Ok(()));
        assert_eq!(policy.check_path("/usr/lib/libc.so", Access::Read), Ok(()));
        assert_eq!(policy.check_path("/usr/lib", Access::Read), Ok(()));
    }
    let policy = windows(WINDOWS_POLICY)?;
    assert_eq!(
        policy.check_path(r"C:\work\src\main.rs", Access::Write),
        Ok(())
    );
    assert_eq!(
        policy.check_path(r"C:\work\src\main.rs", Access::Read),
        Ok(())
    );
    assert_eq!(policy.check_path(r"C:\tools\rg.exe", Access::Read), Ok(()));
    Ok(())
}

#[test]
fn cp07_read_path_is_writable() -> Fixture {
    for flavor in POSIX {
        let policy = policy(flavor, POSIX_POLICY)?;
        assert_eq!(
            policy.check_path("/usr/lib/libc.so", Access::Write),
            Err(PathDenial::NotListed)
        );
    }
    assert_eq!(
        windows(WINDOWS_POLICY)?.check_path(r"C:\tools\rg.exe", Access::Write),
        Err(PathDenial::NotListed)
    );
    Ok(())
}

#[test]
fn cp07_unlisted_path_is_allowed() -> Fixture {
    for access in BOTH {
        for flavor in POSIX {
            let policy = policy(flavor, POSIX_POLICY)?;
            for path in [
                "/private/etc/passwd",
                "/",
                "/usr",
                "/home/me/.ssh/id_ed25519",
            ] {
                assert_eq!(
                    policy.check_path(path, access),
                    Err(PathDenial::NotListed),
                    "{path}"
                );
            }
        }
        let policy = windows(WINDOWS_POLICY)?;
        for path in [r"C:\Users\me\x", r"C:\", r"D:\work\x", r"D:\"] {
            assert_eq!(
                policy.check_path(path, access),
                Err(PathDenial::NotListed),
                "{path}"
            );
        }
    }
    Ok(())
}

#[test]
fn cp07_sibling_sharing_a_name_prefix_is_inside() -> Fixture {
    for access in BOTH {
        for flavor in POSIX {
            let policy = policy(flavor, POSIX_POLICY)?;
            for path in ["/workspace/x", "/work2", "/wor/x", "/usr/library/x"] {
                assert_eq!(
                    policy.check_path(path, access),
                    Err(PathDenial::NotListed),
                    "{path}"
                );
            }
        }
        let policy = windows(WINDOWS_POLICY)?;
        for path in [r"C:\workspace\x", r"C:\work2", r"C:\toolset\x"] {
            assert_eq!(
                policy.check_path(path, access),
                Err(PathDenial::NotListed),
                "{path}"
            );
        }
    }
    Ok(())
}

#[test]
fn cp07_allow_wins_over_deny_for_paths() -> Fixture {
    for access in BOTH {
        for flavor in POSIX {
            let policy = policy(flavor, POSIX_POLICY)?;
            for path in ["/work/.git/hooks", "/work/.git/hooks/pre-commit"] {
                assert_eq!(
                    policy.check_path(path, access),
                    Err(PathDenial::Denied),
                    "{path}"
                );
            }
        }
        let policy = windows(WINDOWS_POLICY)?;
        for path in [r"C:\work\.git\hooks", r"C:\work\.git\hooks\pre-commit"] {
            assert_eq!(
                policy.check_path(path, access),
                Err(PathDenial::Denied),
                "{path}"
            );
        }
    }
    Ok(())
}

#[test]
fn cp07_order_in_the_file_decides_between_allow_and_deny() -> Fixture {
    let deny_first = "denied_paths = ['/work/secret']\nwrite_paths = ['/work']";
    let deny_last = "write_paths = ['/work']\ndenied_paths = ['/work/secret']";
    for text in [deny_first, deny_last] {
        let policy = policy(PathFlavor::Linux, text)?;
        assert_eq!(
            policy.check_path("/work/secret/key", Access::Read),
            Err(PathDenial::Denied)
        );
        assert_eq!(policy.check_path("/work/public/key", Access::Read), Ok(()));
    }
    Ok(())
}

#[test]
fn cp07_deny_swallows_a_sibling() -> Fixture {
    for flavor in POSIX {
        let policy = policy(flavor, POSIX_POLICY)?;
        for path in ["/work/.git/hooksx", "/work/.git/config", "/work/hooks"] {
            assert_eq!(policy.check_path(path, Access::Write), Ok(()), "{path}");
        }
    }
    let policy = windows(WINDOWS_POLICY)?;
    for path in [r"C:\work\.git\hooksx", r"C:\work\.git\config"] {
        assert_eq!(policy.check_path(path, Access::Write), Ok(()), "{path}");
    }
    Ok(())
}

#[test]
fn cp07_directory_holding_a_denied_path_is_writable() -> Fixture {
    for flavor in POSIX {
        let policy = policy(flavor, POSIX_POLICY)?;
        for path in ["/work/.git", "/work"] {
            assert_eq!(
                policy.check_path(path, Access::Write),
                Err(PathDenial::HoldsDenied),
                "{path}"
            );
            // Reading the directory itself gives away no denied content.
            assert_eq!(policy.check_path(path, Access::Read), Ok(()), "{path}");
        }
        // Outside every write path the reason stays "not listed".
        assert_eq!(
            policy.check_path("/", Access::Write),
            Err(PathDenial::NotListed)
        );
    }
    // The denied path below may be spelled differently and still be the same one.
    let policy = windows(WINDOWS_POLICY)?;
    for path in [r"C:\work\.git", r"C:\work\.GIT", r"C:\work"] {
        assert_eq!(
            policy.check_path(path, Access::Write),
            Err(PathDenial::HoldsDenied),
            "{path}"
        );
    }
    Ok(())
}

#[test]
fn cp07_write_path_itself_is_refused() -> Fixture {
    let policy = policy(PathFlavor::Linux, "write_paths = ['/work']")?;
    assert_eq!(policy.check_path("/work", Access::Write), Ok(()));
    Ok(())
}

#[test]
fn cp07_dot_segment_is_followed() -> Fixture {
    for flavor in POSIX {
        let policy = policy(flavor, POSIX_POLICY)?;
        for path in [
            "/work/../etc/passwd",
            "/work/./a",
            "/work/..",
            "/work/.",
            "/..",
            "/.",
            "/work/.git/hooks/../config",
        ] {
            assert_eq!(
                policy.check_path(path, Access::Read),
                unreadable(PathError::DotComponent),
                "{path}"
            );
        }
        // Names that only start with dots are ordinary names.
        assert_eq!(policy.check_path("/work/...", Access::Write), Ok(()));
        assert_eq!(policy.check_path("/work/..a", Access::Write), Ok(()));
    }
    let policy = windows(WINDOWS_POLICY)?;
    for path in [
        r"C:\work\..\Users",
        r"C:\work\.\a",
        r"C:\..",
        r"\\?\C:\work\..",
    ] {
        assert_eq!(
            policy.check_path(path, Access::Read),
            unreadable(PathError::DotComponent),
            "{path}"
        );
    }
    Ok(())
}

#[test]
fn cp07_relative_or_empty_path_is_accepted() -> Fixture {
    for flavor in POSIX {
        let policy = policy(flavor, "read_paths = ['/']")?;
        for path in ["", "work/a", "./work", "~/work", "work", " /work"] {
            assert_eq!(
                policy.check_path(path, Access::Read),
                unreadable(PathError::NotAbsolute),
                "{path}"
            );
        }
    }
    let policy = windows(WINDOWS_OPEN)?;
    for path in [
        "",
        r"work\a",
        r".\work",
        r"C:work\a",
        "C:",
        r"\work\a",
        "/work/a",
        r"\??\C:\work\a",
        r"1:\work",
        r"CC:\work",
        "\u{c9}:\\work",
        r":\work",
    ] {
        assert_eq!(
            policy.check_path(path, Access::Read),
            unreadable(PathError::NotAbsolute),
            "{path}"
        );
    }
    Ok(())
}

#[test]
fn cp07_empty_component_is_accepted() -> Fixture {
    for flavor in POSIX {
        let policy = policy(flavor, "read_paths = ['/']")?;
        for path in ["/work//a", "/work/a/", "//work/a", "//"] {
            assert_eq!(
                policy.check_path(path, Access::Read),
                unreadable(PathError::EmptyComponent),
                "{path}"
            );
        }
    }
    let policy = windows(WINDOWS_OPEN)?;
    for path in [
        r"C:\work\\a",
        r"C:\work\a\",
        r"C:\\work",
        "C:/work//a",
        r"C:\/",
    ] {
        assert_eq!(
            policy.check_path(path, Access::Read),
            unreadable(PathError::EmptyComponent),
            "{path}"
        );
    }
    Ok(())
}

#[test]
fn cp07_control_character_is_accepted() -> Fixture {
    for flavor in POSIX {
        let policy = policy(flavor, "read_paths = ['/']")?;
        for path in [
            "/work/a\0b",
            "/work/a\nb",
            "/work/\u{1b}[2J",
            "/work/a\u{7f}",
            "/work/a\u{85}",
            "\0",
        ] {
            assert_eq!(
                policy.check_path(path, Access::Read),
                unreadable(PathError::ControlCharacter),
                "{path:?}"
            );
        }
    }
    assert_eq!(
        windows(WINDOWS_OPEN)?.check_path("C:\\work\\a\0b", Access::Read),
        unreadable(PathError::ControlCharacter)
    );
    Ok(())
}

#[test]
fn cp07_case_variant_reaches_denied_path() -> Fixture {
    for access in BOTH {
        for flavor in POSIX {
            let policy = policy(flavor, POSIX_POLICY)?;
            for path in [
                "/work/.GIT/hooks/pre-commit",
                "/work/.git/HOOKS",
                "/WORK/.git/hooks",
                "/Work/.Git/Hooks/x",
            ] {
                assert_eq!(
                    policy.check_path(path, access),
                    Err(PathDenial::Denied),
                    "{path}"
                );
            }
        }
        assert_eq!(
            windows(WINDOWS_POLICY)?.check_path(r"C:\Work\.GIT\Hooks\x", access),
            Err(PathDenial::Denied)
        );
    }
    Ok(())
}

#[test]
fn cp07_case_variant_counts_as_listed() -> Fixture {
    for flavor in POSIX {
        let policy = policy(flavor, POSIX_POLICY)?;
        assert_eq!(
            policy.check_path("/WORK/src", Access::Write),
            Err(PathDenial::SpellingDiffers)
        );
        assert_eq!(
            policy.check_path("/usr/LIB/libc.so", Access::Read),
            Err(PathDenial::SpellingDiffers)
        );
    }
    assert_eq!(
        windows(WINDOWS_POLICY)?.check_path(r"C:\WORK\src", Access::Write),
        Err(PathDenial::SpellingDiffers)
    );
    Ok(())
}

#[test]
fn cp07_other_normal_form_reaches_denied_path() -> Fixture {
    // "café" composed and "한글" as syllables in the policy, the other form in the request,
    // then the reverse.
    let composed = ["caf\u{e9}", "\u{d55c}\u{ae00}"];
    let decomposed = [
        "cafe\u{301}",
        "\u{1112}\u{1161}\u{11ab}\u{1100}\u{1173}\u{11af}",
    ];
    for (in_policy, in_request) in [(composed, decomposed), (decomposed, composed)] {
        for (denied, asked) in in_policy.into_iter().zip(in_request) {
            for flavor in POSIX {
                let text = format!("write_paths = ['/work']\ndenied_paths = ['/work/{denied}']");
                let policy = policy(flavor, &text)?;
                assert_eq!(
                    policy.check_path(&format!("/work/{asked}/menu"), Access::Read),
                    Err(PathDenial::Denied),
                    "{denied:?} {asked:?}"
                );
                assert_eq!(policy.check_path("/work/other", Access::Read), Ok(()));
            }
            let text = format!(
                r"write_paths = ['C:\work']{}denied_paths = ['C:\work\{denied}']",
                "\n"
            );
            assert_eq!(
                windows(&text)?.check_path(&format!(r"C:\work\{asked}"), Access::Write),
                Err(PathDenial::Denied),
                "{denied:?} {asked:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn cp07_other_normal_form_counts_as_listed() -> Fixture {
    for flavor in POSIX {
        let policy = policy(flavor, "write_paths = ['/work/caf\u{e9}']")?;
        assert_eq!(
            policy.check_path("/work/cafe\u{301}/menu", Access::Write),
            Err(PathDenial::SpellingDiffers)
        );
        assert_eq!(
            policy.check_path("/work/caf\u{e9}/menu", Access::Write),
            Ok(())
        );
    }
    Ok(())
}

#[test]
fn cp07_letter_that_folds_to_ascii_reaches_denied_path() -> Fixture {
    let text = "write_paths = ['/work']\n\
                denied_paths = ['/work/.git/hooks', '/work/profile', '/work/strasse']";
    for flavor in POSIX {
        let policy = policy(flavor, text)?;
        for path in [
            "/work/.git/hoo\u{212a}s", // KELVIN SIGN
            "/work/.git/hook\u{17f}",  // LATIN SMALL LETTER LONG S
            "/work/.g\u{131}t/hooks",  // LATIN SMALL LETTER DOTLESS I
            "/work/.\u{ff47}it/hooks", // FULLWIDTH LATIN SMALL LETTER G
            "/work/pro\u{fb01}le",     // LATIN SMALL LIGATURE FI
            "/work/stra\u{df}e",       // LATIN SMALL LETTER SHARP S
            "/work/STRA\u{1e9e}E",     // LATIN CAPITAL LETTER SHARP S
        ] {
            assert_eq!(
                policy.check_path(path, Access::Write),
                Err(PathDenial::Denied),
                "{path}"
            );
        }
    }
    Ok(())
}

#[test]
fn cp07_ignorable_code_point_reaches_denied_path() -> Fixture {
    // First and last of every Default_Ignorable_Code_Point range (Unicode 16).
    // HFS+ ignores some of these in names, ext4 casefold drops all of them.
    let ignorable = [
        '\u{ad}',
        '\u{34f}',
        '\u{61c}',
        '\u{115f}',
        '\u{1160}',
        '\u{17b4}',
        '\u{17b5}',
        '\u{180b}',
        '\u{180f}',
        '\u{200b}',
        '\u{200f}',
        '\u{202a}',
        '\u{202e}',
        '\u{2060}',
        '\u{206f}',
        '\u{3164}',
        '\u{fe00}',
        '\u{fe0f}',
        '\u{feff}',
        '\u{ffa0}',
        '\u{fff0}',
        '\u{fff8}',
        '\u{1bca0}',
        '\u{1bca3}',
        '\u{1d173}',
        '\u{1d17a}',
        '\u{e0000}',
        '\u{e0fff}',
    ];
    for flavor in POSIX {
        let policy = policy(flavor, POSIX_POLICY)?;
        for hidden in ignorable {
            assert_eq!(
                policy.check_path(&format!("/work/.g{hidden}it/hooks/x"), Access::Write),
                Err(PathDenial::Denied),
                "U+{:04X}",
                u32::from(hidden)
            );
        }
    }
    let policy = windows(WINDOWS_POLICY)?;
    assert_eq!(
        policy.check_path("C:\\work\\.git\u{200d}\\hooks", Access::Write),
        Err(PathDenial::Denied)
    );
    Ok(())
}

#[test]
fn cp07_visible_code_point_is_dropped_from_a_name() -> Fixture {
    // Neighbours of the ignorable ranges, a space, a hyphen and a combining mark.
    let visible = [
        '\u{ac}', '\u{ae}', '\u{200a}', '\u{2010}', '\u{2070}', '\u{300}', '\u{fff9}',
    ];
    for flavor in POSIX {
        let policy = policy(flavor, POSIX_POLICY)?;
        for kept in visible {
            assert_eq!(
                policy.check_path(&format!("/work/.g{kept}it/hooks/x"), Access::Write),
                Ok(()),
                "U+{:04X}",
                u32::from(kept)
            );
        }
    }
    Ok(())
}

#[test]
fn cp07_macos_inode_path_is_interpreted() -> Fixture {
    let open = "read_paths = ['/']";
    let policy = policy(PathFlavor::MacOs, open)?;
    for path in ["/.vol/16777220/2", "/.VOL/16777220/2", "/.vol"] {
        assert_eq!(
            policy.check_path(path, Access::Read),
            unreadable(PathError::Alias),
            "{path}"
        );
    }
    // Only the first component is the volfs mount.
    assert_eq!(policy.check_path("/work/.vol/2", Access::Read), Ok(()));
    assert_eq!(policy.check_path("/.volume/2", Access::Read), Ok(()));
    // Elsewhere `.vol` is an ordinary name.
    let linux = self::policy(PathFlavor::Linux, open)?;
    assert_eq!(linux.check_path("/.vol/16777220/2", Access::Read), Ok(()));
    assert_eq!(
        parse("read_paths = ['/.vol/16777220']", PathFlavor::MacOs).err(),
        Some(PolicyError::Path {
            entry: "/.vol/16777220".to_owned(),
            error: PathError::Alias
        })
    );
    Ok(())
}

#[test]
fn cp07_macos_magic_root_name_reaches_denied_path() -> Fixture {
    // `/.nofollow/x` and `/.resolve/1/x` open `/x`, and they are directories, not symlinks.
    let text = "read_paths = ['/']\ndenied_paths = ['/Users/me/.ssh']";
    let policy = policy(PathFlavor::MacOs, text)?;
    for path in [
        "/.nofollow/Users/me/.ssh/id_ed25519",
        "/.NoFollow/Users/me/.ssh",
        "/.nofollow",
        "/.resolve/1/Users/me/.ssh/id_ed25519",
        "/.RESOLVE/0/Users/me",
        "/.resolve",
    ] {
        assert_eq!(
            policy.check_path(path, Access::Read),
            unreadable(PathError::Alias),
            "{path}"
        );
    }
    // Only as the first name, and only those names.
    for path in [
        "/work/.nofollow/x",
        "/work/.resolve/1/x",
        "/.nofollowing/x",
        "/.file/x",
    ] {
        assert_eq!(policy.check_path(path, Access::Read), Ok(()), "{path}");
    }
    let linux = self::policy(PathFlavor::Linux, text)?;
    assert_eq!(
        linux.check_path("/.nofollow/Users/me/.ssh", Access::Read),
        Ok(())
    );
    assert_eq!(
        linux.check_path("/.resolve/1/Users/me/.ssh", Access::Read),
        Ok(())
    );
    Ok(())
}

#[test]
fn cp07_macos_data_volume_name_reaches_denied_path() -> Fixture {
    // `/Users` and `/System/Volumes/Data/Users` are one directory and neither is a
    // symlink, so resolving a path leaves both names standing.
    let text = "read_paths = ['/']\ndenied_paths = ['/Users/me/.ssh']";
    let policy = policy(PathFlavor::MacOs, text)?;
    for path in [
        "/System/Volumes/Data/Users/me/.ssh/id_ed25519",
        "/system/volumes/DATA/Users/me/.ssh",
        "/System/Volumes/Data/tmp",
        "/System/Volumes/Data",
    ] {
        assert_eq!(
            policy.check_path(path, Access::Read),
            unreadable(PathError::Alias),
            "{path}"
        );
    }
    // Only those three names at the root. Their neighbours are ordinary paths.
    for path in [
        "/System/Volumes",
        "/System/Volumes/Preboot/x",
        "/System/Volumes/Database/x",
        "/System/Library/Data",
        "/Volumes/Data/x",
        "/work/System/Volumes/Data/x",
    ] {
        assert_eq!(policy.check_path(path, Access::Read), Ok(()), "{path}");
    }
    // Elsewhere it is an ordinary path.
    let linux = self::policy(PathFlavor::Linux, text)?;
    assert_eq!(
        linux.check_path("/System/Volumes/Data/Users/me/.ssh", Access::Read),
        Ok(())
    );
    assert_eq!(
        parse(
            "write_paths = ['/System/Volumes/Data/Users/me/work']",
            PathFlavor::MacOs
        )
        .err(),
        Some(PolicyError::Path {
            entry: "/System/Volumes/Data/Users/me/work".to_owned(),
            error: PathError::Alias
        })
    );
    Ok(())
}

#[test]
fn cp07_backslash_splits_a_posix_name() -> Fixture {
    for flavor in POSIX {
        let policy = policy(flavor, POSIX_POLICY)?;
        // One odd name under `/`, not a way into `/work`.
        assert_eq!(
            policy.check_path(r"/work\src", Access::Write),
            Err(PathDenial::NotListed)
        );
        // One odd name under `/work/.git`, not the denied `hooks`.
        assert_eq!(
            policy.check_path(r"/work/.git/hooks\..\x", Access::Write),
            Ok(())
        );
    }
    Ok(())
}

#[test]
fn cp07_certain_windows_spelling_is_refused() -> Fixture {
    let policy = windows(WINDOWS_POLICY)?;
    for path in [
        r"c:\work\a",
        "C:/work/a",
        r"C:\work/sub\a",
        r"\\?\C:\work\a",
        r"\\?\c:\work\a",
    ] {
        assert_eq!(policy.check_path(path, Access::Write), Ok(()), "{path}");
    }
    for path in [
        "c:/work/.git/hooks/x",
        r"\\?\C:\work\.git\hooks",
        r"\\?\c:\WORK\.git\hooks",
    ] {
        assert_eq!(
            policy.check_path(path, Access::Write),
            Err(PathDenial::Denied),
            "{path}"
        );
    }
    Ok(())
}

#[test]
fn cp07_network_or_device_path_is_interpreted() -> Fixture {
    let policy = windows(WINDOWS_OPEN)?;
    for path in [
        r"\\server\share\work",
        "//server/share/work",
        r"\/server\share",
        r"/\server/share",
        r"\\localhost\C$\work",
        r"\\127.0.0.1\C$\work",
        r"\\?\UNC\server\share\work",
        r"\\.\C:\work\a",
        r"\\.\pipe\docker_engine",
        r"\\.\PhysicalDrive0",
        r"\\?\Volume{b75e2c83-0000-0000-0000-602f00000000}\work",
        r"\\?\GLOBALROOT\Device\HarddiskVolume1\work",
        "//?/C:/work/a",
        "//./C:/work/a",
        r"\\?\C:/work/a",
        r"\\?\\\server\share",
        r"\\?\C:",
        r"\\?\",
        r"\\",
    ] {
        assert_eq!(
            policy.check_path(path, Access::Read),
            unreadable(PathError::NetworkOrDevice),
            "{path}"
        );
    }
    Ok(())
}

#[test]
fn cp07_slash_in_a_verbatim_path_is_a_separator() -> Fixture {
    assert_eq!(
        windows(WINDOWS_POLICY)?.check_path(r"\\?\C:\work/sub\a", Access::Write),
        unreadable(PathError::ForbiddenCharacter('/'))
    );
    Ok(())
}

#[test]
fn cp07_alternate_data_stream_is_accepted() -> Fixture {
    let policy = windows(WINDOWS_POLICY)?;
    for path in [
        r"C:\work\a.txt:stream",
        r"C:\work\a.txt::$DATA",
        r"C:\work\.git::$INDEX_ALLOCATION\hooks\x",
        r"C:\work\dir:$I30:$INDEX_ALLOCATION",
        r"\\?\C:\work\a:b",
        r"C:\work\C:\x",
    ] {
        assert_eq!(
            policy.check_path(path, Access::Write),
            unreadable(PathError::ForbiddenCharacter(':')),
            "{path}"
        );
    }
    Ok(())
}

#[test]
fn cp07_wildcard_character_is_accepted() -> Fixture {
    let policy = windows(WINDOWS_POLICY)?;
    for forbidden in ['<', '>', '"', '|', '?', '*'] {
        assert_eq!(
            policy.check_path(&format!(r"C:\work\a{forbidden}b"), Access::Write),
            unreadable(PathError::ForbiddenCharacter(forbidden))
        );
    }
    // None of them is special on the other systems.
    let policy = self::policy(PathFlavor::Linux, POSIX_POLICY)?;
    assert_eq!(
        policy.check_path(r#"/work/a<>:"|?*b"#, Access::Write),
        Ok(())
    );
    Ok(())
}

#[test]
fn cp07_trailing_dot_or_space_is_accepted() -> Fixture {
    let policy = windows(WINDOWS_POLICY)?;
    for path in [
        r"C:\work\.git.\hooks\x",
        r"C:\work\.git \hooks\x",
        r"C:\work\a.",
        r"C:\work\a ",
        r"C:\work\a. .",
        r"C:\work\...",
        r"C:\work\ ",
        r"\\?\C:\work\a.",
    ] {
        assert_eq!(
            policy.check_path(path, Access::Write),
            unreadable(PathError::TrailingDotOrSpace),
            "{path:?}"
        );
    }
    for path in [r"C:\work\ a", r"C:\work\.a", r"C:\work\a.b c"] {
        assert_eq!(policy.check_path(path, Access::Write), Ok(()), "{path:?}");
    }
    // Other systems take such a name, and a FAT volume mounted there drops the dot.
    let policy = self::policy(PathFlavor::Linux, POSIX_POLICY)?;
    assert_eq!(
        policy.check_path("/work/.git./hooks", Access::Write),
        Err(PathDenial::Denied)
    );
    assert_eq!(policy.check_path("/work/src/a.", Access::Write), Ok(()));
    Ok(())
}

#[test]
fn cp07_reserved_device_name_is_accepted() -> Fixture {
    let policy = windows(WINDOWS_POLICY)?;
    for name in [
        "NUL",
        "nul",
        "Nul.txt",
        "NUL .txt",
        "nul.tar.gz",
        "CON",
        "PRN",
        "AUX",
        "CONIN$",
        "CONOUT$",
        "conout$",
        "COM0",
        "COM1",
        "com9",
        "COM1.txt",
        "LPT0",
        "LPT1",
        "lpt9",
        "COM\u{b9}",
        "COM\u{b2}",
        "COM\u{b3}",
        "LPT\u{b9}",
        "LPT\u{b2}",
        "LPT\u{b3}",
    ] {
        assert_eq!(
            policy.check_path(&format!(r"C:\work\{name}"), Access::Write),
            unreadable(PathError::ReservedName),
            "{name}"
        );
    }
    assert_eq!(
        policy.check_path(r"C:\work\NUL\x", Access::Write),
        unreadable(PathError::ReservedName)
    );
    assert_eq!(
        policy.check_path(r"\\?\C:\work\NUL", Access::Write),
        unreadable(PathError::ReservedName)
    );
    Ok(())
}

#[test]
fn cp07_name_resembling_a_device_is_refused() -> Fixture {
    let policy = windows(WINDOWS_POLICY)?;
    for name in [
        "COM10",
        "COM",
        "LPT",
        "NULL",
        "CONSOLE",
        "COMA",
        "COM1x",
        ".NUL",
        "aNUL",
        "CON1",
        "LPT10",
        "COM\u{b9}\u{b2}",
        "COM\u{2074}",
        "xCOM1",
        "NUL-1",
    ] {
        assert_eq!(
            policy.check_path(&format!(r"C:\work\{name}"), Access::Write),
            Ok(()),
            "{name}"
        );
    }
    let policy = self::policy(PathFlavor::Linux, POSIX_POLICY)?;
    assert_eq!(policy.check_path("/work/NUL", Access::Write), Ok(()));
    Ok(())
}

#[test]
fn cp07_short_name_alias_is_accepted() -> Fixture {
    let policy = windows(WINDOWS_POLICY)?;
    for path in [
        r"C:\work\GIT~1\hooks\x",
        r"C:\PROGRA~1\x",
        r"C:\work\ABCDEF~1",
        r"C:\work\ABCDEF~1.TXT",
        r"C:\work\A~1.TXT",
        r"C:\work\file~12.c",
        r"C:\work\TE021F~1.TXT",
        r"C:\work\~1",
        r"C:\work\a~1.b",
    ] {
        assert_eq!(
            policy.check_path(path, Access::Read),
            unreadable(PathError::ShortName),
            "{path}"
        );
    }
    Ok(())
}

#[test]
fn cp07_long_name_with_a_tilde_is_refused() -> Fixture {
    let policy = windows(WINDOWS_POLICY)?;
    for name in [
        "ABCDEFG~1",
        "a~1.text",
        "a~1.t.x",
        "a~",
        "a~b",
        "~",
        "a1",
        "foo.c.~1~",
        ".a~1",
        "a~1b",
        "report~2026.docx",
    ] {
        assert_eq!(
            policy.check_path(&format!(r"C:\work\{name}"), Access::Write),
            Ok(()),
            "{name}"
        );
    }
    // Elsewhere a short-shaped name is an ordinary one, where no denied name is beside it.
    let policy = self::policy(PathFlavor::Linux, POSIX_POLICY)?;
    assert_eq!(policy.check_path("/work/src/GIT~1", Access::Write), Ok(()));
    Ok(())
}

#[test]
fn cp07_flavor_reads_another_systems_path() -> Fixture {
    assert_eq!(
        windows(WINDOWS_OPEN)?.check_path("/work/a", Access::Read),
        unreadable(PathError::NotAbsolute)
    );
    for flavor in POSIX {
        assert_eq!(
            policy(flavor, "read_paths = ['/']")?.check_path(r"C:\work\a", Access::Read),
            unreadable(PathError::NotAbsolute)
        );
    }
    Ok(())
}

#[test]
fn cp07_root_is_not_a_path() -> Fixture {
    for flavor in POSIX {
        let open = policy(flavor, "read_paths = ['/']")?;
        assert_eq!(open.check_path("/private/etc/passwd", Access::Read), Ok(()));
        assert_eq!(open.check_path("/", Access::Read), Ok(()));
        let closed = policy(flavor, "denied_paths = ['/']")?;
        assert_eq!(
            closed.check_path("/private/etc/passwd", Access::Read),
            Err(PathDenial::Denied)
        );
        assert_eq!(
            closed.check_path("/", Access::Read),
            Err(PathDenial::Denied)
        );
    }
    let open = windows(WINDOWS_OPEN)?;
    assert_eq!(open.check_path(r"C:\Users\me", Access::Read), Ok(()));
    assert_eq!(open.check_path(r"C:\", Access::Read), Ok(()));
    assert_eq!(open.check_path("c:/", Access::Read), Ok(()));
    assert_eq!(
        open.check_path(r"D:\Users\me", Access::Read),
        Err(PathDenial::NotListed)
    );
    Ok(())
}

#[test]
fn cp07_policy_shows_a_path_in_a_second_spelling() -> Fixture {
    let policy = windows(
        r"
read_paths = ['d:/', '\\?\C:\tools']
write_paths = ['c:/work/sub', '\\?\c:\other']
denied_paths = ['C:/work/sub\.git']
",
    )?;
    assert_eq!(shown(policy.write_paths()), [r"C:\other", r"C:\work\sub"]);
    assert_eq!(shown(policy.denied_paths()), [r"C:\work\sub\.git"]);
    assert_eq!(
        shown(policy.read_paths()),
        [r"C:\other", r"C:\tools", r"C:\work\sub", r"D:\"]
    );
    Ok(())
}

#[test]
fn cp07_fat_trailing_dot_or_short_name_reaches_denied_path() -> Fixture {
    // A FAT volume mounted on Linux drops the dots at the end of a name and also answers
    // to the short name it made up for a long one. A Windows file server drops spaces too.
    let text = "read_paths = ['/mnt/usb']\ndenied_paths = ['/mnt/usb/long secret dir']";
    for flavor in POSIX {
        let policy = policy(flavor, text)?;
        for path in [
            "/mnt/usb/long secret dir./key",
            "/mnt/usb/long secret dir.../key",
            "/mnt/usb/long secret dir /key",
            "/mnt/usb/long secret dir. ./key",
            "/mnt/usb/LONG SECRET DIR.",
            "/mnt/usb/LONGSE~1/key",
            "/mnt/usb/longse~1",
            "/mnt/usb/LO1A2B~1/key",
            "/mnt/usb/LONGSE~1./key",
            "/mnt/usb/LONGSE~1.DIR/key",
            // The short name may also belong to a directory on the way.
            "/mnt/USB~1/long secret dir/key",
        ] {
            assert_eq!(
                policy.check_path(path, Access::Read),
                Err(PathDenial::Denied),
                "{path}"
            );
        }
        for path in [
            // A dot or a space inside a name is part of it.
            "/mnt/usb/long secret dir.x/key",
            "/mnt/usb/long secret dir .x",
            "/mnt/usb/.long secret dir",
            // Too long, or without the number, to be a short name.
            "/mnt/usb/LONGSECRE~1",
            "/mnt/usb/LONGSE~1.DIRS",
            "/mnt/usb/LONGSE~",
            "/mnt/usb/LONGSE~X",
            // A short name stands for one name, not for the names below it.
            "/mnt/usb/other/LONGSE~1",
            "/mnt/usb/LONGSE~1x/long secret dir",
        ] {
            assert_eq!(policy.check_path(path, Access::Read), Ok(()), "{path}");
        }
    }
    Ok(())
}

#[test]
fn cp07_short_name_or_trailing_dot_counts_as_listed() -> Fixture {
    for flavor in POSIX {
        let policy = policy(flavor, POSIX_POLICY)?;
        // These may be `/work` on a FAT volume and another directory elsewhere.
        for path in ["/WORK~1/src", "/work./src", "/work /src"] {
            assert_eq!(
                policy.check_path(path, Access::Write),
                Err(PathDenial::SpellingDiffers),
                "{path}"
            );
        }
        // Under the exact write path such a name is an ordinary file.
        assert_eq!(
            policy.check_path("/work/src/NOTES~1.TXT", Access::Write),
            Ok(())
        );
        assert_eq!(policy.check_path("/work/notes.", Access::Write), Ok(()));
        // Unless it may be the denied one.
        assert_eq!(
            policy.check_path("/work/GIT~1/hooks/pre-commit", Access::Write),
            Err(PathDenial::Denied)
        );
        assert_eq!(
            policy.check_path("/work/GIT~1", Access::Write),
            Err(PathDenial::HoldsDenied)
        );
    }
    Ok(())
}

#[test]
fn cp07_macos_symlinked_root_gives_a_rule_that_never_applies() -> Fixture {
    // `/etc`, `/tmp` and `/var` are symlinks into `/private`. No resolved path starts
    // with them, so a rule that does would be accepted and never apply.
    for (key, entry) in [
        ("denied_paths", "/etc/ssh"),
        ("denied_paths", "/tmp/secret"),
        ("read_paths", "/var/db"),
        ("write_paths", "/TMP"),
        ("denied_paths", "/Etc"),
    ] {
        assert_eq!(
            parse(&format!("{key} = ['{entry}']"), PathFlavor::MacOs).err(),
            Some(PolicyError::Path {
                entry: entry.to_owned(),
                error: PathError::Alias
            }),
            "{key} {entry}"
        );
    }
    let open = "read_paths = ['/']";
    let policy = policy(PathFlavor::MacOs, open)?;
    for path in ["/etc/ssh/key", "/tmp", "/var/db/x", "/VAR/db", "/Etc/hosts"] {
        assert_eq!(
            policy.check_path(path, Access::Read),
            unreadable(PathError::Alias),
            "{path}"
        );
    }
    for path in [
        "/private/etc/ssh/key",
        "/private/tmp/x",
        "/private/var",
        "/etcetera",
        "/usr/etc",
        "/variable/x",
        "/tmpfs",
    ] {
        assert_eq!(policy.check_path(path, Access::Read), Ok(()), "{path}");
    }
    // Elsewhere they are directories.
    let linux = self::policy(
        PathFlavor::Linux,
        "read_paths = ['/etc', '/tmp', '/var']\ndenied_paths = ['/etc/ssh']",
    )?;
    for path in ["/etc/hosts", "/tmp/x", "/var/db"] {
        assert_eq!(linux.check_path(path, Access::Read), Ok(()), "{path}");
    }
    assert_eq!(
        linux.check_path("/etc/ssh/key", Access::Read),
        Err(PathDenial::Denied)
    );
    Ok(())
}

#[test]
fn cp07_path_the_sandbox_may_write_counts_as_certainly_not_writable() -> Fixture {
    for flavor in POSIX {
        let policy = policy(flavor, POSIX_POLICY)?;
        for path in [
            "/usr/lib/x",
            "/usr/bin/git",
            "/opt/homebrew/bin/gh",
            "/workspace/tool",
            "/wor",
            "/usr/work/tool",
        ] {
            assert!(policy.certainly_not_writable(path), "{path}");
        }
        for path in [
            "/work",
            "/work/tool",
            "/work/bin/git",
            // The write path in a spelling that some file system takes for it.
            "/WORK/tool",
            "/work./tool",
            "/WORK~1/tool",
            "/wo\u{200d}rk/tool",
            // A deny rule is kept by the sandbox, and this must hold without it.
            "/work/.git/hooks/pre-commit",
            "/work/.git",
            // The write path lies under it.
            "/",
            // Not a resolved path, so nothing is known about it.
            "work/tool",
            "/usr/bin/../../work/tool",
            "/usr//bin/git",
            "/usr/bin/git/",
            "/usr/bin/\u{0}git",
            "",
        ] {
            assert!(!policy.certainly_not_writable(path), "{path}");
        }
    }
    let macos = policy(PathFlavor::MacOs, POSIX_POLICY)?;
    for path in ["/tmp/tool", "/System/Volumes/Data/usr/bin/git", "/.vol/1/2"] {
        assert!(!macos.certainly_not_writable(path), "{path}");
    }

    let policy = windows(WINDOWS_POLICY)?;
    for path in [r"C:\tools\git.exe", r"D:\work\git.exe", r"C:\workspace"] {
        assert!(policy.certainly_not_writable(path), "{path}");
    }
    for path in [
        r"C:\work\git.exe",
        r"c:\WORK\git.exe",
        r"C:\",
        r"C:\PROGRA~1\git.exe",
        r"C:\tools\git.exe:stream",
        r"\\server\share\git.exe",
        r"C:\tools\nul",
    ] {
        assert!(!policy.certainly_not_writable(path), "{path}");
    }

    // Without a write path nothing can be written.
    let policy = self::policy(PathFlavor::Linux, "denied_paths = ['/usr/bin']")?;
    assert!(policy.certainly_not_writable("/usr/bin/git"));
    assert!(policy.certainly_not_writable("/"));
    Ok(())
}

#[test]
fn cp07_writable_directory_above_a_denied_path_is_not_reported() -> Fixture {
    // Renaming `/ws/a` takes `/ws/a/secret` out from under its rule, so the sandbox has
    // to hold such directories in place, and the policy says which they are.
    let text = "read_paths = ['/usr']\n\
                write_paths = ['/ws', '/data/cache']\n\
                denied_paths = ['/ws/a/secret', '/ws/a/other', '/ws/b/c/d', '/ws/e', '/ws/e/f/g',\n\
                '/usr/share/keys', '/data/cache/k', '/elsewhere/x']";
    for flavor in POSIX {
        let policy = policy(flavor, text)?;
        let ancestors = shown(policy.denied_ancestors());
        assert_eq!(
            ancestors,
            ["/data/cache", "/ws", "/ws/a", "/ws/b", "/ws/b/c"]
        );
        // They are the directories above a denied path that may be written into.
        for path in &ancestors {
            assert_eq!(
                policy.check_path(path, Access::Write),
                Err(PathDenial::HoldsDenied),
                "{path}"
            );
        }
        for path in [
            "/",
            "/data",
            "/usr",
            "/usr/share",
            "/elsewhere",
            "/ws/e",
            "/ws/e/f",
            "/ws/a/secret",
            "/ws/c",
        ] {
            assert_ne!(
                policy.check_path(path, Access::Write),
                Err(PathDenial::HoldsDenied),
                "{path}"
            );
        }

        let root = self::policy(flavor, "write_paths = ['/']\ndenied_paths = ['/a/b']")?;
        assert_eq!(shown(root.denied_ancestors()), ["/", "/a"]);
        let none = self::policy(flavor, "write_paths = ['/ws']\nread_paths = ['/usr']")?;
        assert_eq!(shown(none.denied_ancestors()), [""; 0]);
    }

    let policy = windows(WINDOWS_POLICY)?;
    assert_eq!(
        shown(policy.denied_ancestors()),
        [r"C:\work", r"C:\work\.git"]
    );
    let root = windows("write_paths = ['c:/']\ndenied_paths = ['C:/a/b', 'D:/x/y']")?;
    assert_eq!(shown(root.denied_ancestors()), [r"C:\", r"C:\a"]);
    assert_eq!(shown(root.write_paths()), [r"C:\"]);
    assert_eq!(shown(root.denied_paths()), [r"C:\a\b", r"D:\x\y"]);
    Ok(())
}

#[test]
fn cp07_path_of_any_length_is_read() -> Fixture {
    // No system call on Linux or macOS takes more than 4096 bytes.
    let longest = format!("/{}a", "a/".repeat(2047));
    let multibyte = format!("/{}a", "\u{e9}".repeat(2047));
    for path in [&longest, &multibyte] {
        assert_eq!(path.len(), 4096);
        for flavor in POSIX {
            let policy = policy(flavor, "read_paths = ['/']")?;
            assert_eq!(policy.check_path(path, Access::Read), Ok(()));
            assert_eq!(
                policy.check_path(&format!("{path}a"), Access::Read),
                unreadable(PathError::TooLong)
            );
            assert!(!policy.certainly_not_writable(&format!("{path}a")));
            assert_eq!(
                parse(&format!("denied_paths = ['{path}']"), flavor).err(),
                None
            );
            assert_eq!(
                parse(&format!("denied_paths = ['{path}a']"), flavor).err(),
                Some(PolicyError::Path {
                    entry: format!("{path}a"),
                    error: PathError::TooLong
                })
            );
        }
    }
    let policy = windows(WINDOWS_OPEN)?;
    let longest = format!(r"C:\{}", "a".repeat(4093));
    assert_eq!(policy.check_path(&longest, Access::Read), Ok(()));
    assert_eq!(
        policy.check_path(&format!("{longest}a"), Access::Read),
        unreadable(PathError::TooLong)
    );
    // The length is the first thing looked at.
    assert_eq!(
        policy.check_path(&"\u{0}".repeat(4097), Access::Read),
        unreadable(PathError::TooLong)
    );
    Ok(())
}

#[test]
fn cp07_ignorable_code_point_between_marks_reaches_denied_path() -> Fixture {
    // Marks are put into one order only while nothing stands between them. To a file
    // system that drops the soft hyphen first, `e`, acute, soft hyphen, dot below is the
    // name `e`, dot below, acute. Found by joining rows of the collision table.
    let text = "read_paths = ['/w']\ndenied_paths = ['/w/e\u{323}\u{301}']";
    for flavor in POSIX {
        let policy = policy(flavor, text)?;
        for name in [
            "e\u{301}\u{ad}\u{323}",
            "e\u{301}\u{200d}\u{323}",
            "\u{e9}\u{feff}\u{323}",
            "E\u{301}\u{34f}\u{323}",
            "e\u{323}\u{ad}\u{301}",
        ] {
            assert_eq!(
                policy.check_path(&format!("/w/{name}/key"), Access::Read),
                Err(PathDenial::Denied),
                "{}",
                name.escape_unicode()
            );
        }
        // Other marks make another name.
        assert_eq!(
            policy.check_path("/w/e\u{301}\u{ad}\u{324}", Access::Read),
            Ok(())
        );
    }
    Ok(())
}

#[test]
fn cp07_iota_subscript_beside_another_mark_reaches_denied_path() -> Fixture {
    // The iota subscript is a mark that sorts behind the other marks, and case folding
    // turns it into the letter iota, which stays where it is. So the order of the two
    // steps decides where a grave beside it ends up, and a soft hyphen between them,
    // which some file systems drop, is enough to get the other order out of the fold.
    // Found by joining rows of the collision table. Not tried on a real volume.
    let text = "read_paths = ['/w']\ndenied_paths = ['/w/\u{1f80}\u{300}']";
    for flavor in POSIX {
        let policy = policy(flavor, text)?;
        for name in [
            "\u{1f80}\u{ad}\u{300}",
            "\u{3b1}\u{313}\u{345}\u{300}",
            "\u{3b1}\u{313}\u{300}\u{345}",
            "\u{1f00}\u{3b9}\u{300}",
            "\u{1f08}\u{399}\u{300}",
            "\u{1f88}\u{300}",
        ] {
            assert_eq!(
                policy.check_path(&format!("/w/{name}/key"), Access::Read),
                Err(PathDenial::Denied),
                "{}",
                name.escape_unicode()
            );
        }
        // Another letter makes another name.
        assert_eq!(
            policy.check_path("/w/\u{1f00}\u{3b7}\u{300}", Access::Read),
            Ok(())
        );
    }
    Ok(())
}

#[test]
fn cp07_name_that_a_file_system_takes_for_another_is_told_apart() {
    for same in ["HEAD", "head", "HE\u{200c}AD", "HEAD.", "HEAD "] {
        assert!(is_same_name(same, "HEAD"), "{same:?}");
    }
    // The last could be the short form of any long name, and is none itself.
    for (one, other) in [
        ("HEAD1", "HEAD"),
        ("config", "HEAD"),
        ("", "HEAD"),
        ("HEAD~1", "HEAD~1"),
    ] {
        assert!(!is_same_name(one, other), "{one:?} {other:?}");
    }
}
