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
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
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
    /// More than 4096 bytes, which is more than Linux and macOS take for one path.
    /// Windows takes longer ones, and they are refused here.
    TooLong,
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
    /// In an entry of the policy file on any system: a FAT volume gives such names too,
    /// so in deny matching the entry would stand for every name beside it.
    ShortName,
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TooLong => "4096바이트보다 깁니다",
            Self::ControlCharacter => "제어 문자가 들어 있습니다",
            Self::NotAbsolute => "절대 경로로 적으세요",
            Self::EmptyComponent => "'/'가 겹치거나 끝에 남아 있습니다",
            Self::DotComponent => "'.'이나 '..' 없이 적으세요",
            Self::Alias => "다른 이름으로 가는 경로입니다. 실제 경로로 적으세요",
            Self::NetworkOrDevice => "네트워크나 장치의 경로는 쓸 수 없습니다",
            Self::ForbiddenCharacter(character) => {
                return write!(f, "'{character}' 글자는 쓸 수 없습니다");
            }
            Self::TrailingDotOrSpace => "이름이 점이나 공백으로 끝납니다",
            Self::ReservedName => "Windows가 장치에 쓰는 이름입니다",
            Self::ShortName => "줄인 이름입니다. 원래 이름으로 적으세요",
        })
    }
}

/// Why a path is not allowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathDenial {
    Unreadable(PathError),
    /// It is a denied path or under one, in some spelling.
    Denied,
    /// It is listed, but a denied path lies under it, so it must not be replaced.
    /// The sandbox may write into it all the same.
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
    /// Root first. On Windows the first name is the drive, such as `C:`.
    names: Vec<String>,
    /// The names as the deny rules compare them. `None` is a name shaped like a short
    /// name, which may be the second name of any file beside it.
    folded: Vec<Option<String>>,
    flavor: PathFlavor,
}

impl ResolvedPath {
    pub(crate) fn parse(flavor: PathFlavor, text: &str) -> Result<Self, PathError> {
        if text.len() > 4096 {
            return Err(PathError::TooLong);
        }
        if text.chars().any(char::is_control) {
            return Err(PathError::ControlCharacter);
        }
        let names = match flavor {
            PathFlavor::Linux | PathFlavor::MacOs => posix_names(text)?,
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
            names,
            folded,
            flavor,
        })
    }

    /// Whether `self` is `root` or under it, in some spelling.
    pub(crate) fn is_under(&self, root: &Self) -> bool {
        cover(root, self) != Cover::Outside
    }

    /// The name after the last separator. The root has none.
    pub(crate) fn last_name(&self) -> Option<&str> {
        self.names.last().map(String::as_str)
    }

    /// Whether `self` is under `root`, in some spelling, and not `root` itself.
    pub(crate) fn is_below(&self, root: &Self) -> bool {
        self.names.len() > root.names.len() && self.is_under(root)
    }

    /// Whether some name may be the short form of any other name in its directory.
    pub(crate) fn has_short_name(&self) -> bool {
        self.folded.contains(&None)
    }

    /// The directories above this path, from the root down.
    fn ancestors(&self) -> impl Iterator<Item = Self> {
        // A drive has nothing above it.
        let shortest = usize::from(self.flavor == PathFlavor::Windows);
        (shortest..self.names.len()).map(|length| Self {
            names: self.names.iter().take(length).cloned().collect(),
            folded: self.folded.iter().take(length).cloned().collect(),
            flavor: self.flavor,
        })
    }
}

/// `/a/b`, and on Windows `C:\a\b`, whichever accepted form was read.
impl fmt::Display for ResolvedPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.flavor, self.names.split_first()) {
            (PathFlavor::Windows, Some((drive, below))) => {
                write!(f, "{drive}\\{}", below.join("\\"))
            }
            (PathFlavor::Windows, None) | (PathFlavor::Linux | PathFlavor::MacOs, _) => {
                write!(f, "/{}", self.names.join("/"))
            }
        }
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

/// Accepts `C:\a\b`, the same with `/`, and `\\?\C:\a\b`. The first name is the drive.
fn windows_names(text: &str) -> Result<Vec<String>, PathError> {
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
    let mut names = vec![format!("{drive}:")];
    if !tail.is_empty() {
        for name in tail.split(is_separator) {
            names.push(windows_name(name)?.to_owned());
        }
    }
    Ok(names)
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
// ponytail: the shape is all a text can show. A FAT volume mounted on Linux with
// `nonumtail` makes second names without `~`, and only the caller's resolver, which
// can read the directory, is able to tell those from first names.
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
/// and the dots and spaces at the end all go, in whichever order a file system takes
/// those steps. It is only ever used to refuse.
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
            // The iota subscript has become the letter. As a mark again it sorts behind
            // the other marks, wherever a file system folded it.
            '\u{3b9}' => '\u{345}',
            _ => c,
        })
        // Once more: marks that a dropped code point or an iota kept apart now touch,
        // and file systems differ in whether they order those.
        .nfkd()
        .collect();
    Some(folded)
}

/// The names of a relative path, the same for two paths that some disk may take for one. Names
/// that Windows shortens are not looked at.
pub(crate) fn spelled(path: &str) -> Vec<String> {
    let names = path.split('/');
    names
        .map(|name| fold(name).unwrap_or_else(|| name.to_lowercase()))
        .collect()
}

/// Unicode `Default_Ignorable_Code_Point`. HFS+ ignores some of these in names and
/// case-folding ext4 drops all of them.
pub(crate) const IGNORABLE: [RangeInclusive<char>; 17] = [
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

/// Whether a commit that adds or changes this path would touch a file that the sandbox closes: a
/// `.env` file, or something in or around a path of `denied`. Every path is relative to the
/// workspace and has `/` between its names.
///
/// Code inside can neither read nor write such a file, but it can commit any name. The next git
/// command of the user then puts the committed content in the file's place, or commits what is in
/// the file, where code inside can read it.
pub fn commit_touches_closed(path: &str, denied: &[String]) -> bool {
    let is_env = |name: &str| {
        // The sandbox leaves these three open, in this spelling.
        let example = matches!(name, ".env.example" | ".env.sample" | ".env.template");
        let folded = fold(name).unwrap_or_default();
        let env = folded.strip_prefix(".env");
        !example && env.is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    };
    let names = |path: &str| path.split('/').map(fold).collect::<Vec<_>>();
    let folded = names(path);
    path.split('/').any(is_env)
        // Also a file in the place of a folder that a denied path is in.
        || denied.iter().any(|denied| folded.iter().zip(&names(denied)).all(may_be_same))
}

/// Whether some file system takes the one name for the other. The short form that Windows makes up
/// of a long name is not among these: it leads to that one, and another file never has it.
pub fn is_same_name(one: &str, other: &str) -> bool {
    fold(one).is_some_and(|one| Some(one) == fold(other))
}

/// How far `root` covers `path`. The order matters: the best cover wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Cover {
    Outside,
    /// Under the root only once the names are folded.
    Folded,
    Exact,
}

/// Whether some file system takes two folded names for the same.
fn may_be_same((one, other): (&Option<String>, &Option<String>)) -> bool {
    one.is_none() || other.is_none() || one == other
}

fn cover(root: &ResolvedPath, path: &ResolvedPath) -> Cover {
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
#[derive(Debug, Clone)]
pub(crate) struct PathRules {
    pub(crate) flavor: PathFlavor,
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

    pub(crate) fn moved(&mut self, from: &str, to: &str) -> Result<(), PathError> {
        let from = ResolvedPath::parse(self.flavor, from)?;
        let to = ResolvedPath::parse(self.flavor, to)?;
        for listed in [&mut self.readable, &mut self.writable] {
            listed.retain(|path| !path.is_under(&from));
        }
        let mut there = BTreeSet::new();
        for denied in &self.denied {
            if from.is_under(denied) {
                there.insert(to.clone());
            } else if denied.is_under(&from) {
                let mut path = to.clone();
                let rest = denied.names.iter().skip(from.names.len());
                path.names.extend(rest.cloned());
                there.insert(ResolvedPath::parse(self.flavor, &path.to_string())?);
            }
        }
        self.denied.append(&mut there);
        Ok(())
    }

    pub(crate) fn check(&self, resolved: &str, access: Access) -> Result<(), PathDenial> {
        let path = ResolvedPath::parse(self.flavor, resolved).map_err(PathDenial::Unreadable)?;
        self.decide(&path, access)
    }

    pub(crate) fn certainly_not_writable(&self, resolved: &str) -> bool {
        ResolvedPath::parse(self.flavor, resolved).is_ok_and(|path| {
            let may_reach = |root: &ResolvedPath| path.is_under(root) || root.is_under(&path);
            !self.writable.iter().any(may_reach)
        })
    }

    pub(crate) fn denied_ancestors(&self) -> BTreeSet<ResolvedPath> {
        let ancestors = self.denied.iter().flat_map(ResolvedPath::ancestors);
        ancestors
            .filter(|path| self.decide(path, Access::Write) == Err(PathDenial::HoldsDenied))
            .collect()
    }

    fn decide(&self, path: &ResolvedPath, access: Access) -> Result<(), PathDenial> {
        if self.denied.iter().any(|denied| path.is_under(denied)) {
            return Err(PathDenial::Denied);
        }
        let (listed, holds_denied) = match access {
            Access::Read => (&self.readable, false),
            Access::Write => (
                &self.writable,
                self.denied.iter().any(|denied| denied.is_under(path)),
            ),
        };
        match listed.iter().map(|root| cover(root, path)).max() {
            Some(Cover::Exact) if holds_denied => Err(PathDenial::HoldsDenied),
            Some(Cover::Exact) => Ok(()),
            Some(Cover::Folded) => Err(PathDenial::SpellingDiffers),
            Some(Cover::Outside) | None => Err(PathDenial::NotListed),
        }
    }
}
