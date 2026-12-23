//! Whether the sandbox holds what was asked for.
//!
//! `bwrap` resolves the source of every mount first and mounts later. A session beside this one
//! can write in the same workspace, and can put a link in the way at any moment in between. Then
//! another folder of the user is in the sandbox, or a cover lies somewhere else. Nobody outside
//! can change the mounts once they are made, so they are compared with what was asked for then,
//! before the program starts.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// One mount that `bwrap` is told to make.
#[derive(Debug, Clone)]
pub(super) struct Mount {
    /// The path on the host, or `None` for an empty folder in memory.
    pub(super) from: Option<PathBuf>,
    pub(super) to: PathBuf,
    pub(super) read_only: bool,
}

/// One line of `/proc/<pid>/mountinfo`.
struct Line<'a> {
    device: &'a [u8],
    /// What of the disk is mounted.
    root: PathBuf,
    point: PathBuf,
    read_only: bool,
}

fn lines(table: &[u8]) -> Vec<Line<'_>> {
    table
        .split(|byte| *byte == b'\n')
        .filter_map(|line| {
            let mut fields = line.split(|byte| *byte == b' ').skip(2);
            Some(Line {
                device: fields.next()?,
                root: path(fields.next()?),
                point: path(fields.next()?),
                read_only: fields
                    .next()?
                    .split(|byte| *byte == b',')
                    .any(|it| it == b"ro"),
            })
        })
        .collect()
}

/// The kernel writes space, tab, line end and backslash as a backslash and three octal digits.
fn path(field: &[u8]) -> PathBuf {
    let mut bytes = Vec::with_capacity(field.len());
    let mut rest = field;
    while let Some((&first, after)) = rest.split_first() {
        let escaped = after.split_at_checked(3).filter(|_| first == b'\\');
        let code = escaped.and_then(|(digits, after)| {
            let digits = str::from_utf8(digits).ok()?;
            Some((u8::from_str_radix(digits, 8).ok()?, after))
        });
        let (byte, after) = code.unwrap_or((first, after));
        bytes.push(byte);
        rest = after;
    }
    PathBuf::from(OsStr::from_bytes(&bytes))
}

/// Compares the table of the first process inside with what was asked for. `outside` is the
/// table of this process. The error is the first place that holds something else.
pub(super) fn check(asked: &[Mount], inside: &[u8], outside: &[u8]) -> Result<(), PathBuf> {
    let host = lines(outside);
    let inside = lines(inside);
    // Of mounts in one place the last one counts, there and here.
    let asked: BTreeMap<&Path, &Mount> = asked
        .iter()
        .map(|mount| (mount.to.as_path(), mount))
        .collect();
    let there: BTreeMap<&Path, &Line<'_>> = inside
        .iter()
        .map(|line| (line.point.as_path(), line))
        .collect();
    if let Some(missing) = asked.keys().find(|to| !there.contains_key(*to)) {
        return Err((*missing).to_owned());
    }
    for (point, line) in there {
        let mut of_host = host.iter().filter(|mount| mount.device == line.device);
        // What was asked for here, or above: a mount brings those below its source along.
        let right = match point.ancestors().find_map(|above| asked.get(above)) {
            Some(mount) if mount.read_only && !line.read_only => false,
            Some(Mount {
                from: Some(from),
                to,
                ..
            }) => {
                let source = point.strip_prefix(to).map(|below| from.join(below));
                source.is_ok_and(|source| {
                    of_host.any(|mount| {
                        let below = source.strip_prefix(&mount.point);
                        below.is_ok_and(|below| mount.root.join(below) == line.root)
                    })
                })
            }
            // Made with the sandbox, so on no disk of the host.
            _ => of_host.next().is_none(),
        };
        if !right {
            return Err(point.to_owned());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Mount, check};

    const OUTSIDE: &str = "\
25 1 8:1 / / rw,relatime shared:1 - ext4 /dev/sda1 rw
26 25 0:5 / /dev rw,nosuid shared:2 - devtmpfs udev rw
30 25 8:2 /@home /home rw,relatime shared:9 - btrfs /dev/sda2 rw
";

    fn asked() -> Vec<Mount> {
        let mount = |from: Option<&str>, to: &str, read_only| Mount {
            from: from.map(Into::into),
            to: to.into(),
            read_only,
        };
        vec![
            mount(Some("/usr"), "/usr", true),
            mount(Some("/home/me/a b"), "/home/me/a b", false),
            mount(Some("/home/me/a b/x/.git"), "/home/me/a b/x/.git", true),
            mount(Some("/dev/null"), "/home/me/a b/.env", true),
            mount(None, "/home/me/a b/closed", true),
        ]
    }

    const INSIDE: [&str; 7] = [
        "90 80 0:77 /newroot / ro,nosuid - tmpfs tmpfs rw",
        "91 90 8:1 /usr /usr ro,nosuid master:1 - ext4 /dev/sda1 rw",
        "92 90 8:2 /@home/me/a\\040b /home/me/a\\040b rw,nosuid master:9 - btrfs /dev/sda2 rw",
        "93 92 8:2 /@home/me/a\\040b/x/.git /home/me/a\\040b/x/.git ro master:9 - btrfs /dev/sda2 rw",
        "94 92 0:5 /null /home/me/a\\040b/.env ro,nodev master:2 - devtmpfs udev rw",
        "95 92 0:78 / /home/me/a\\040b/closed ro - tmpfs tmpfs rw,mode=000",
        "96 90 0:79 / /proc rw - proc proc rw",
    ];

    /// The place that is wrong once the line that begins with this number is another one.
    fn wrong(number: &str, line: &str) -> Option<String> {
        let table: Vec<&str> = INSIDE
            .iter()
            .map(|there| {
                if there.starts_with(number) {
                    line
                } else {
                    there
                }
            })
            .collect();
        let checked = check(&asked(), table.join("\n").as_bytes(), OUTSIDE.as_bytes());
        checked.err().map(|path| path.display().to_string())
    }

    #[test]
    fn cp04_mount_of_another_place_passes_for_the_one_asked_for() {
        assert_eq!(wrong("none", ""), None);
        for (number, line, place) in [
            // A folder of the user in place of the repository.
            (
                "93",
                "93 92 8:2 /@home/me/.ssh /home/me/a\\040b/x/.git ro - btrfs /dev/sda2 rw",
                "/home/me/a b/x/.git",
            ),
            // The same folder on another disk, one that may be written, and none.
            (
                "93",
                "93 92 8:1 /@home/me/a\\040b/x/.git /home/me/a\\040b/x/.git ro - ext4 /dev/sda1 rw",
                "/home/me/a b/x/.git",
            ),
            (
                "93",
                "93 92 8:2 /@home/me/a\\040b/x/.git /home/me/a\\040b/x/.git rw - btrfs /dev/sda2 rw",
                "/home/me/a b/x/.git",
            ),
            ("93", "", "/home/me/a b/x/.git"),
            // The cover of the secret lies elsewhere.
            (
                "94",
                "94 92 0:5 /null /home/me/a\\040b/plain ro - devtmpfs udev rw",
                "/home/me/a b/.env",
            ),
            // A folder of the host in a place that nobody asked for, and in place of a cover.
            ("96", "96 90 8:1 /etc /srv ro - ext4 /dev/sda1 rw", "/srv"),
            (
                "95",
                "95 92 8:1 /srv /home/me/a\\040b/closed ro - ext4 /dev/sda1 rw",
                "/home/me/a b/closed",
            ),
            // The repository was moved after it was mounted, and then removed.
            (
                "93",
                "93 92 8:2 /@home/me/a\\040b/x/.git//deleted /home/me/a\\040b/x/.git ro - btrfs b rw",
                "/home/me/a b/x/.git",
            ),
        ] {
            assert_eq!(wrong(number, line).as_deref(), Some(place), "{line}");
        }
        // The twin: another disk below a folder comes along with it, and stays read-only.
        let below = "96 91 0:44 / /usr/lib/x ro - overlay none rw";
        assert_eq!(wrong("96", below).as_deref(), Some("/usr/lib/x"));
        let outside = format!("{OUTSIDE}40 25 0:44 / /usr/lib/x rw - overlay none rw\n");
        let mut table = INSIDE.to_vec();
        table.push(below);
        let table = table.join("\n");
        assert_eq!(
            check(&asked(), table.as_bytes(), outside.as_bytes()),
            Ok(())
        );
    }
}
