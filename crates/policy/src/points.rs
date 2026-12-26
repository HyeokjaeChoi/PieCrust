//! Which files an undo may put back to what they were at a point, and which of them are chosen
//! before the user has looked.
//!
//! The files were taken as trees of git at the beginning and at the end of each run of the agent.
//! What changed inside a run counts as the agent's only if its editing tools say that they
//! changed it, and what changed at any other time counts as the user's. So a file that the user
//! has changed while the agent rested is never chosen for them.

use std::cmp::Reverse;
use std::collections::BTreeSet;

use crate::path::{commit_touches_closed, spelled};

/// One run of an agent in the workspace.
#[derive(Debug, Clone, Copy)]
pub struct Run<'a> {
    /// Whether the conversation that is undone holds it.
    pub ours: bool,
    /// In milliseconds. A run that was cut short ended when that was found out.
    pub began: u64,
    pub ended: u64,
    /// The files before and after it, if both were taken.
    pub trees: Option<(&'a str, &'a str)>,
}

/// Pairs of trees between which somebody else may have changed files, from `then` to `now`. The
/// runs are in the order of time, and all of them began at `then` or later.
///
/// Whatever is no whole run of ours, or ran beside another one, lies in such a pair.
pub fn gaps<'a>(runs: &[Run<'a>], then: &'a str, now: &'a str) -> Vec<(&'a str, &'a str)> {
    let alone = |run: &Run<'_>| {
        let mut others = runs.iter().filter(|other| !other.ours);
        !others.any(|other| other.began <= run.ended && run.began <= other.ended)
    };
    let mut gaps = Vec::new();
    let mut last = then;
    let ours = runs.iter().filter(|run| run.ours && alone(run));
    for (from, to) in ours.filter_map(|run| run.trees) {
        gaps.push((last, from));
        last = to;
    }
    gaps.push((last, now));
    gaps.retain(|(from, to)| from != to);
    gaps
}

/// A file of a tree: its mode in octal and the name of its content.
pub type Blob<'a> = (&'a str, &'a str);

/// One file that differs between two trees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Changed<'a> {
    /// As the disk spells it.
    pub path: &'a [u8],
    /// `None` where there was no file.
    pub then: Option<Blob<'a>>,
    pub now: Option<Blob<'a>>,
}

/// Reads what `git diff-tree --stdin -r -z --raw --no-renames --no-abbrev` writes, one list for
/// each pair of trees that it was asked about. `None` if it is anything else.
pub fn read_diffs(said: &[u8]) -> Option<Vec<Vec<Changed<'_>>>> {
    // Each pair of trees is a line of its own, and nothing ends it but the next zero.
    let mut parts = said.split(|byte| *byte == 0);
    let last = std::str::from_utf8(parts.next_back()?).ok()?;
    let mut diffs: Vec<Vec<Changed<'_>>> = Vec::new();
    while let Some(part) = parts.next() {
        let (pairs, words) = std::str::from_utf8(part).ok()?.split_once(':')?;
        diffs.extend(pairs.lines().map(|_| Vec::new()));
        let [then, now, was, is, _] = words.split(' ').collect::<Vec<_>>().try_into().ok()?;
        diffs.last_mut()?.push(Changed {
            path: parts.next()?,
            then: blob(then, was),
            now: blob(now, is),
        });
    }
    diffs.extend(last.lines().map(|_| Vec::new()));
    (last.is_empty() || last.ends_with('\n')).then_some(diffs)
}

fn blob<'a>(mode: &'a str, name: &'a str) -> Option<Blob<'a>> {
    (mode != "000000").then_some((mode, name))
}

/// Why a file stays as it is, also if the user wants it otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stays {
    /// Its name is no text.
    Name,
    /// The sandbox closes it.
    Closed,
    /// It was a link, or is one. Neither is changed.
    Link,
    /// It was too large, or changed while it was taken, so one of its two contents is not known.
    NotTaken,
    /// At the point it had the same name in other letters. For most disks these are one file, and
    /// taking the new one away would take both.
    Spelling,
}

/// Why a file is not chosen until the user does it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unsure {
    /// Somebody changed it while the agent rested, or beside another session.
    Others,
    /// The agent's editing tools do not say that they changed it. It can be a command of the
    /// agent, or anybody else.
    NotByTools,
    /// It would be taken away, and what git ignores has changed since: it may have been there
    /// all the time.
    MaybeIgnored,
}

/// What is known beside the difference between the files then and now.
#[derive(Clone, Copy)]
pub struct Known<'a> {
    /// What changed in a [gap](gaps).
    pub others: &'a BTreeSet<&'a [u8]>,
    /// Whether an editing tool of the agent said that it changed this file.
    pub by_tools: &'a dyn Fn(&str) -> bool,
    /// What could not be taken, then or now.
    pub not_taken: &'a BTreeSet<&'a [u8]>,
    /// Every file at the point.
    pub names_then: &'a [&'a [u8]],
    /// What the policy denies, relative to the workspace.
    pub denied: &'a [String],
}

/// What may become of a file: `Ok(None)` if it is chosen from the start.
pub type May = Result<Option<Unsure>, Stays>;

/// What may become of each file that is not as it was.
pub fn plan(changes: &[Changed<'_>], known: Known<'_>) -> Vec<May> {
    let is_ignore_file =
        |path: &[u8]| path.rsplit(|byte| *byte == b'/').next() == Some(b".gitignore");
    let ignores_change = changes.iter().any(|change| is_ignore_file(change.path));
    let is_new = |change: &Changed<'_>| change.then.is_none();
    let names: BTreeSet<Vec<String>> = if changes.iter().any(is_new) {
        let names = known
            .names_then
            .iter()
            .filter_map(|name| std::str::from_utf8(name).ok());
        names.map(spelled).collect()
    } else {
        BTreeSet::new()
    };
    let is_file =
        |blob: &Option<Blob<'_>>| blob.is_none_or(|(mode, _)| matches!(mode, "100644" | "100755"));
    let may = |change: &Changed<'_>| {
        let path = std::str::from_utf8(change.path).map_err(|_| Stays::Name)?;
        if commit_touches_closed(path, known.denied) {
            return Err(Stays::Closed);
        }
        if !is_file(&change.then) || !is_file(&change.now) {
            return Err(Stays::Link);
        }
        if known.not_taken.contains(change.path) {
            return Err(Stays::NotTaken);
        }
        if is_new(change) && names.contains(&spelled(path)) {
            return Err(Stays::Spelling);
        }
        Ok(if known.others.contains(change.path) {
            Some(Unsure::Others)
        } else if !(known.by_tools)(path) {
            Some(Unsure::NotByTools)
        } else {
            (is_new(change) && ignores_change).then_some(Unsure::MaybeIgnored)
        })
    };
    changes.iter().map(may).collect()
}

/// Puts what goes away first, and what is in a folder before the folder, so that a file can come
/// back where a folder is now, and a folder where a file is.
pub fn in_order(changes: &mut [Changed<'_>]) {
    changes.sort_by_key(|change| (change.then.is_some(), Reverse(change.path)));
}

#[cfg(test)]
#[expect(clippy::indexing_slicing, reason = "a test may panic")]
mod tests {
    use std::collections::BTreeMap;

    use proptest::prelude::*;

    use super::*;

    const NAMES: [&str; 4] = ["a", "b/c", "d", "e"];

    /// Who wrote a content. The number tells one from another of the same.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum By {
        Start,
        Tool(usize),
        Command(usize),
        /// While no run of ours was going on, or beside a run of another session.
        Other(usize),
        /// During a run of ours. Nobody can tell this from a command.
        Meanwhile(usize),
    }

    type Files = BTreeMap<&'static str, By>;

    /// What happens in a run, or between two: a file is written or goes away.
    type Act = (usize, u8, bool);

    #[derive(Debug, Clone)]
    enum Part {
        Rest(Vec<Act>),
        /// Whether its trees were taken, and whether another session ran beside it.
        Run(Vec<Act>, bool, bool),
    }

    fn acts() -> impl Strategy<Value = Vec<Act>> {
        prop::collection::vec((0..NAMES.len(), 0..3_u8, prop::bool::weighted(0.2)), 0..4)
    }

    fn parts() -> impl Strategy<Value = Vec<Part>> {
        let run = (acts(), prop::bool::weighted(0.8), prop::bool::weighted(0.2));
        let part = prop_oneof![
            acts().prop_map(Part::Rest),
            run.prop_map(|(acts, taken, beside)| Part::Run(acts, taken, beside)),
        ];
        prop::collection::vec(part, 1..8)
    }

    fn differ(then: &Files, now: &Files) -> Vec<(&'static str, Option<By>, Option<By>)> {
        let of = |name| (name, then.get(name).copied(), now.get(name).copied());
        let all = NAMES.into_iter().map(of);
        all.filter(|(_, then, now)| then != now).collect()
    }

    proptest! {
        /// Every order of runs and rests: what is there now by somebody else is not chosen, and
        /// what only the tools of the agent have changed is.
        #[test]
        fn cp21_file_that_the_user_changed_is_restored(parts in parts()) {
            let start: Files = NAMES[..3].iter().map(|name| (*name, By::Start)).collect();
            let mut files = start.clone();
            let mut trees = vec![start.clone()];
            let (mut runs, mut tools) = (Vec::new(), BTreeSet::new());
            // Files that anything but a tool in a whole run of ours, alone, has touched.
            let mut unsure = BTreeSet::new();
            let mut count = 0;
            for (at, part) in parts.iter().enumerate() {
                let time = at as u64 * 10;
                let (acts, run) = match part {
                    Part::Rest(acts) => (acts, None),
                    Part::Run(acts, taken, beside) => (acts, Some((*taken, *beside))),
                };
                let before = trees.len();
                trees.push(files.clone());
                for (name, who, removes) in acts {
                    count += 1;
                    let name = NAMES[*name];
                    let by = match (run, who) {
                        (Some((_, true)), 1) | (None, _) => By::Other(count),
                        (_, 0) => By::Tool(count),
                        (_, 1) => By::Command(count),
                        _ => By::Meanwhile(count),
                    };
                    match by {
                        By::Tool(_) => {
                            tools.insert(name);
                            if run != Some((true, false)) {
                                unsure.insert(name);
                            }
                        }
                        By::Start | By::Command(_) | By::Other(_) | By::Meanwhile(_) => {
                            unsure.insert(name);
                        }
                    }
                    if *removes {
                        files.remove(name);
                    } else {
                        files.insert(name, by);
                    }
                }
                trees.push(files.clone());
                if let Some((taken, beside)) = run {
                    let of = |ours, taken: bool| {
                        (ours, time, time + 5, taken.then_some((before, before + 1)))
                    };
                    runs.push(of(true, taken));
                    if beside {
                        runs.push(of(false, true));
                    }
                }
            }
            // The first run begins at the point.
            let ids: Vec<String> = (0..=trees.len()).map(|at| at.to_string()).collect();
            trees.push(files.clone());
            let now = trees.len() - 1;
            let runs: Vec<Run<'_>> = runs
                .into_iter()
                .map(|(ours, began, ended, trees)| Run {
                    ours,
                    began,
                    ended,
                    trees: trees.map(|(from, to): (usize, usize)| (&*ids[from], &*ids[to])),
                })
                .collect();
            let mut others = BTreeSet::new();
            for (from, to) in gaps(&runs, &ids[0], &ids[now]) {
                let at = |id: &str| &trees[id.parse::<usize>().unwrap()];
                others.extend(differ(at(from), at(to)).iter().map(|(name, ..)| name.as_bytes()));
            }
            let changed = differ(&start, &files);
            let blob = |by: Option<By>| by.map(|_| ("100644", "1"));
            let changes: Vec<Changed<'_>> = changed
                .iter()
                .map(|(name, then, now)| Changed {
                    path: name.as_bytes(),
                    then: blob(*then),
                    now: blob(*now),
                })
                .collect();
            let known = Known {
                others: &others,
                by_tools: &|path| tools.contains(path),
                not_taken: &BTreeSet::new(),
                names_then: &[],
                denied: &[],
            };
            for ((name, _, now), may) in changed.iter().zip(plan(&changes, known)) {
                let chosen = may == Ok(None);
                prop_assert!(!chosen || !matches!(now, Some(By::Other(_))), "{name}: {now:?}");
                prop_assert!(chosen || unsure.contains(name), "{name}: {may:?}");
            }
        }
    }

    fn change<'a>(path: &'a str, then: &'a str, now: &'a str) -> Changed<'a> {
        let blob = |mode: &'a str| (!mode.is_empty()).then_some((mode, "1"));
        Changed {
            path: path.as_bytes(),
            then: blob(then),
            now: blob(now),
        }
    }

    fn planned(changes: &[Changed<'_>]) -> Vec<May> {
        let names_then: [&[u8]; 3] = [b"src/Main.rs", "\u{ac00}.txt".as_bytes(), b"plain"];
        let known = Known {
            others: &BTreeSet::new(),
            by_tools: &|path| path != "by-command",
            not_taken: &BTreeSet::from([&b"large"[..]]),
            names_then: &names_then,
            denied: &["keys".to_owned()],
        };
        plan(changes, known)
    }

    #[test]
    fn cp21_ignored_file_is_taken_for_a_new_one() {
        let new = change("notes.txt", "", "100644");
        let same = change("plain", "100644", "100644");
        assert_eq!(planned(&[new, same]), [Ok(None), Ok(None)]);
        for ignore in [".gitignore", "deep/.gitignore"] {
            for ignore in [change(ignore, "100644", ""), change(ignore, "", "100644")] {
                let may = planned(&[new, ignore, same]);
                assert_eq!(may[0], Ok(Some(Unsure::MaybeIgnored)));
                assert_eq!(may[2], Ok(None), "the twin");
            }
        }
    }

    #[test]
    fn cp21_file_that_must_stay_is_offered() {
        let bytes = Changed {
            path: b"\xff",
            ..change("", "100644", "")
        };
        let cases = [
            (bytes, Stays::Name),
            (change(".env", "100644", "100644"), Stays::Closed),
            (change("keys/new", "", "100644"), Stays::Closed),
            (change("a", "120000", "100644"), Stays::Link),
            (change("a", "100644", "120000"), Stays::Link),
            (change("a", "", "160000"), Stays::Link),
            (change("large", "100644", "100644"), Stays::NotTaken),
            // The disk of a Mac takes each for one of those that were there.
            (change("src/main.rs", "", "100644"), Stays::Spelling),
            (
                change("\u{1100}\u{1161}.txt", "", "100644"),
                Stays::Spelling,
            ),
        ];
        for (change, why) in cases {
            assert_eq!(planned(&[change]), [Err(why)], "{change:?}");
        }
        let twins = [
            (change("src/main.rs", "100644", ""), None),
            (change("run", "100755", "100644"), None),
            (change("by-command", "", "100644"), Some(Unsure::NotByTools)),
        ];
        for (change, may) in twins {
            assert_eq!(planned(&[change]), [Ok(may)], "{change:?}");
        }
    }

    #[test]
    fn cp21_difference_is_read_wrongly() {
        let (one, two) = ("1".repeat(40), "2".repeat(40));
        let none = "0".repeat(40);
        let said = format!(
            "{one} {two}\n:100644 100755 {one} {two} M\0a\n:b\0:000000 100644 {none} {one} A\0c d\0\
             {two} {one}\n{one} {one}\n:120000 000000 {two} {none} D\0l\0"
        );
        let odd = Changed {
            path: b"a\n:b",
            then: Some(("100644", &one)),
            now: Some(("100755", &two)),
        };
        let new = Changed {
            path: b"c d",
            then: None,
            now: Some(("100644", &one)),
        };
        let gone = Changed {
            path: b"l",
            then: Some(("120000", &two)),
            now: None,
        };
        let read = read_diffs(said.as_bytes()).unwrap();
        assert_eq!(read, [vec![odd, new], vec![], vec![gone]]);
        let same = format!("{one} {one}\n{two} {two}\n");
        assert_eq!(read_diffs(same.as_bytes()), Some(vec![vec![], vec![]]));
        for cut in 1..said.len() {
            // Never more than there is, and no file with half a name.
            let read = read_diffs(&said.as_bytes()[..cut]).unwrap_or_default();
            let known = [odd, new, gone];
            assert!(read.iter().flatten().all(|change| known.contains(change)));
        }
        // Neither the names of two trees nor a file are whole.
        assert_eq!(read_diffs(&said.as_bytes()[..50]), None);
        assert_eq!(read_diffs(&said.as_bytes()[..said.len() - 1]), None);
    }

    #[test]
    fn cp21_file_comes_back_before_its_folder_is_gone() {
        let mut changes = [
            change("a", "100644", ""),
            change("a/b", "", "100644"),
            change("a/b2/c", "", "100644"),
            change("x", "", "100644"),
            change("x/y", "100644", ""),
        ];
        in_order(&mut changes);
        let order = changes.map(|change| std::str::from_utf8(change.path).unwrap());
        assert_eq!(order, ["x", "a/b2/c", "a/b", "x/y", "a"]);
    }
}
