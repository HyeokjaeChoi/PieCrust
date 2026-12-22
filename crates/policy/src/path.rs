//! Resolved file paths and the read and write rules over them.
//!
//! A path is compared twice. Allowing needs the exact names. Denying uses a coarse fold
//! of the names, because some file system somewhere treats two spellings as one file
//! and this crate cannot ask which one it is on.

use std::collections::BTreeSet;
use std::fmt;
use std::ops::RangeInclusive;

use unicode_normalization::UnicodeNormalization;

/// Which operating system's path syntax applies. A value, never `cfg`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathFlavor {
    MacOs,
    Linux,
    Windows,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Read,
    /// A write path can also be read.
    Write,
}

/// Why a text cannot be read as one resolved path with certainty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathError {
    /// NUL, a line break, an escape or another control character.
    ControlCharacter,
    /// Empty, relative, or on Windows without a drive root (`C:dir`, `\dir`).
    NotAbsolute,
    /// `//` or a separator at the end.
    EmptyComponent,
    /// `.` or `..`: the caller did not resolve the path.
    DotComponent,
    /// macOS: `/etc`, `/tmp` and `/var` are symlinks, so no resolved path starts with
    /// them. Under `/.vol`, `/.nofollow`, `/.resolve` and `/System/Volumes/Data` a file
    /// has a second name that is not a symlink, so resolving a path leaves it.
    Alias,
    /// Windows UNC, `\\.\`, and `\\?\` for anything but a drive.
    NetworkOrDevice,
    /// Windows: one of `< > : " / | ? *` in a name. `:` is an alternate data stream.
    /// In an entry of the policy file on any system: `*`, `?` or `[`. An entry names one
    /// path, and a pattern would be taken as the name of a file.
    ForbiddenCharacter(char),
    /// Windows drops these, except behind `\\?\`.
    TrailingDotOrSpace,
    /// Windows device name such as `NUL` or `COM1`, with or without an extension.
    ReservedName,
    /// Windows 8.3 form such as `PROGRA~1`, which may be a second name of another file.
    ShortName,
}

/// Why a path is not allowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathDenial {
    Unreadable(PathError),
    /// It is a denied path or under one, in some spelling.
    Denied,
    /// It is listed, but a denied path lies under it, so it must not be replaced.
    HoldsDenied,
    /// It is under a listed path only when case, normal form or ignorable code points
    /// are disregarded. On a file system that keeps them apart it is another file.
    SpellingDiffers,
    /// No listed path covers it in any spelling.
    NotListed,
}

/// An absolute path without symlinks, `.` or `..`, in its one canonical spelling.
///
/// The crate checks the spelling. That no symlink is left is the caller's promise.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ResolvedPath {
    text: String,
    /// Root first. On Windows the first name is the drive, such as `C:`.
    names: Vec<String>,
    /// The names as the deny rules compare them. `None` is a name shaped like a short
    /// name, which may be the second name of any file beside it.
    folded: Vec<Option<String>>,
}

impl ResolvedPath {
    pub(crate) fn parse(flavor: PathFlavor, text: &str) -> Result<Self, PathError> {
        if text.chars().any(char::is_control) {
            return Err(PathError::ControlCharacter);
        }
        let (text, names) = match flavor {
            PathFlavor::Linux | PathFlavor::MacOs => (text.to_owned(), posix_names(text)?),
            PathFlavor::Windows => windows_names(text)?,
        };
        let folded: Vec<Option<String>> = names.iter().map(|name| fold(name)).collect();
        if flavor == PathFlavor::MacOs {
            const ALIASES: [&[&str]; 7] = [
                &["etc"],
                &["tmp"],
                &["var"],
                &[".vol"],
                &[".nofollow"],
                &[".resolve"],
                &["system", "volumes", "data"],
            ];
            let starts_with = |alias: &&[&str]| {
                let names = folded.iter().take(alias.len()).map(Option::as_deref);
                names.eq(alias.iter().copied().map(Some))
            };
            if ALIASES.iter().any(starts_with) {
                return Err(PathError::Alias);
            }
        }
        Ok(Self {
            text,
            names,
            folded,
        })
    }

    /// Whether `self` is `root` or under it, in some spelling.
    pub(crate) fn is_under(&self, root: &Self) -> bool {
        cover(root, self) != Cover::Outside
    }

    /// Whether `self` is under `root`, in some spelling, and not `root` itself.
    pub(crate) fn is_below(&self, root: &Self) -> bool {
        self.names.len() > root.names.len() && self.is_under(root)
    }
}

impl fmt::Display for ResolvedPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

fn posix_names(text: &str) -> Result<Vec<String>, PathError> {
    let rest = text.strip_prefix('/').ok_or(PathError::NotAbsolute)?;
    if rest.is_empty() {
        return Ok(Vec::new());
    }
    rest.split('/')
        .map(|name| plain_name(name).map(str::to_owned))
        .collect()
}

fn plain_name(name: &str) -> Result<&str, PathError> {
    match name {
        "" => Err(PathError::EmptyComponent),
        "." | ".." => Err(PathError::DotComponent),
        _ => Ok(name),
    }
}

/// Accepts `C:\a\b`, the same with `/`, and `\\?\C:\a\b`. Returns the first form.
fn windows_names(text: &str) -> Result<(String, Vec<String>), PathError> {
    let (verbatim, rest) = match text.strip_prefix(r"\\?\") {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    // Behind `\\?\` a forward slash is part of a name, and no name may hold one.
    let is_separator = |c: char| c == '\\' || (c == '/' && !verbatim);

    let Some((drive, tail)) = drive_root(rest, is_separator) else {
        let two_separators = rest
            .strip_prefix(['\\', '/'])
            .is_some_and(|rest| rest.starts_with(['\\', '/']));
        return Err(if verbatim || two_separators {
            PathError::NetworkOrDevice
        } else {
            PathError::NotAbsolute
        });
    };
    let below_drive = if tail.is_empty() {
        Vec::new()
    } else {
        tail.split(is_separator)
            .map(windows_name)
            .collect::<Result<Vec<_>, _>>()?
    };
    let text = format!("{drive}:\\{}", below_drive.join("\\"));
    let names = std::iter::once(format!("{drive}:"))
        .chain(below_drive.into_iter().map(str::to_owned))
        .collect();
    Ok((text, names))
}

/// Splits `X:\rest` into the upper-case drive letter and `rest`.
fn drive_root(text: &str, is_separator: impl Fn(char) -> bool) -> Option<(char, &str)> {
    let mut chars = text.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    let tail = chars
        .as_str()
        .strip_prefix(':')?
        .strip_prefix(is_separator)?;
    Some((letter.to_ascii_uppercase(), tail))
}

fn windows_name(name: &str) -> Result<&str, PathError> {
    plain_name(name)?;
    if let Some(forbidden) = name.chars().find(|c| r#"<>:"/|?*"#.contains(*c)) {
        return Err(PathError::ForbiddenCharacter(forbidden));
    }
    if name.ends_with(['.', ' ']) {
        return Err(PathError::TrailingDotOrSpace);
    }
    if is_reserved(name) {
        return Err(PathError::ReservedName);
    }
    if is_short_name_shaped(name) {
        return Err(PathError::ShortName);
    }
    Ok(name)
}

/// Windows reads these as devices in any directory, whatever follows the first dot.
fn is_reserved(name: &str) -> bool {
    const DEVICES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
    const PORTS: [&str; 2] = ["COM", "LPT"];
    const UNITS: &str = "0123456789\u{b9}\u{b2}\u{b3}";

    let base = name.split_once('.').map_or(name, |(base, _)| base);
    let base = base.trim_end_matches(' ').to_ascii_uppercase();
    DEVICES.contains(&base.as_str())
        || PORTS.iter().any(|port| {
            base.strip_prefix(port).is_some_and(|unit| {
                let mut unit = unit.chars();
                unit.next().is_some_and(|c| UNITS.contains(c)) && unit.next().is_none()
            })
        })
}

/// Up to eight characters ending in `~` and digits, then at most a three-character
/// extension: the shape Windows gives the generated second name of a long name.
fn is_short_name_shaped(name: &str) -> bool {
    let (base, extension) = name.split_once('.').unwrap_or((name, ""));
    let stem = base.trim_end_matches(|c: char| c.is_ascii_digit());
    stem.len() < base.len()
        && stem.ends_with('~')
        && base.chars().count() <= 8
        && extension.chars().count() <= 3
        && !extension.contains('.')
}

/// Two names that some file system treats as one get the same fold. The fold is coarser
/// than any one file system: compatibility decomposition, case, ignorable code points
/// and the dots and spaces at the end all go. It is only ever used to refuse.
///
/// `None` is a name that FAT or NTFS may have made up as the short form of a long one.
/// Which long one cannot be told from the text, so it is taken to match any.
fn fold(name: &str) -> Option<String> {
    // FAT drops the dots at the end of a name and Windows the spaces as well.
    let name = name.trim_end_matches(['.', ' ']);
    if is_short_name_shaped(name) {
        return None;
    }
    // Lower, upper, lower: upper and lower alone leave U+1E9E apart from `ss`.
    let folded = name
        .nfkd()
        .flat_map(char::to_lowercase)
        .flat_map(char::to_uppercase)
        .flat_map(char::to_lowercase)
        .filter(|c| !IGNORABLE.iter().any(|range| range.contains(c)))
        .map(|c| match c {
            // The old Georgian capitals lower to Nuskhuri here and to Mkhedruli on HFS+.
            '\u{2d00}'..='\u{2d25}' => char::from_u32(u32::from(c) - 0x2d00 + 0x10d0).unwrap_or(c),
            _ => c,
        })
        .collect();
    Some(folded)
}

/// Unicode `Default_Ignorable_Code_Point`. HFS+ ignores some of these in names and
/// case-folding ext4 drops all of them.
const IGNORABLE: [RangeInclusive<char>; 17] = [
    '\u{ad}'..='\u{ad}',
    '\u{34f}'..='\u{34f}',
    '\u{61c}'..='\u{61c}',
    '\u{115f}'..='\u{1160}',
    '\u{17b4}'..='\u{17b5}',
    '\u{180b}'..='\u{180f}',
    '\u{200b}'..='\u{200f}',
    '\u{202a}'..='\u{202e}',
    '\u{2060}'..='\u{206f}',
    '\u{3164}'..='\u{3164}',
    '\u{fe00}'..='\u{fe0f}',
    '\u{feff}'..='\u{feff}',
    '\u{ffa0}'..='\u{ffa0}',
    '\u{fff0}'..='\u{fff8}',
    '\u{1bca0}'..='\u{1bca3}',
    '\u{1d173}'..='\u{1d17a}',
    '\u{e0000}'..='\u{e0fff}',
];

/// How far `root` covers `path`. The order matters: the best cover wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Cover {
    Outside,
    /// Under the root only once the names are folded.
    Folded,
    Exact,
}

fn cover(root: &ResolvedPath, path: &ResolvedPath) -> Cover {
    let may_be_same = |(root, name): (&Option<String>, &Option<String>)| {
        root.is_none() || name.is_none() || root == name
    };
    if path.names.starts_with(&root.names) {
        Cover::Exact
    } else if root.folded.len() <= path.folded.len()
        && root.folded.iter().zip(&path.folded).all(may_be_same)
    {
        Cover::Folded
    } else {
        Cover::Outside
    }
}

/// The path lists of one policy. All paths in it share one flavor.
#[derive(Debug)]
pub(crate) struct PathRules {
    flavor: PathFlavor,
    /// Includes the writable paths.
    pub(crate) readable: BTreeSet<ResolvedPath>,
    pub(crate) writable: BTreeSet<ResolvedPath>,
    pub(crate) denied: BTreeSet<ResolvedPath>,
}

impl PathRules {
    pub(crate) fn new(
        flavor: PathFlavor,
        read: BTreeSet<ResolvedPath>,
        writable: BTreeSet<ResolvedPath>,
        denied: BTreeSet<ResolvedPath>,
    ) -> Self {
        let readable = read.union(&writable).cloned().collect();
        Self {
            flavor,
            readable,
            writable,
            denied,
        }
    }

    pub(crate) fn check(&self, resolved: &str, access: Access) -> Result<(), PathDenial> {
        let path = ResolvedPath::parse(self.flavor, resolved).map_err(PathDenial::Unreadable)?;
        if self.denied.iter().any(|denied| path.is_under(denied)) {
            return Err(PathDenial::Denied);
        }
        let (listed, holds_denied) = match access {
            Access::Read => (&self.readable, false),
            Access::Write => (
                &self.writable,
                self.denied.iter().any(|denied| denied.is_under(&path)),
            ),
        };
        match listed.iter().map(|root| cover(root, &path)).max() {
            Some(Cover::Exact) if holds_denied => Err(PathDenial::HoldsDenied),
            Some(Cover::Exact) => Ok(()),
            Some(Cover::Folded) => Err(PathDenial::SpellingDiffers),
            Some(Cover::Outside) | None => Err(PathDenial::NotListed),
        }
    }
}
