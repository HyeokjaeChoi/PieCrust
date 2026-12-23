//! What became of the commits of this session, for the panel that shows it.
//!
//! The program inside has written the session's git directory. It is asked for one thing only:
//! which commits there are that the user's repository does not have. Everything else is read from
//! the user's repository, where every object was looked at before it came in. What was pushed
//! comes from the caller, who reads it in the journal of the approvals. So a ref, a reflog or a
//! commit that the session forges changes no word about what is on a branch, kept or pushed.
//!
//! The user's own settings may name files of the workspace. So the commits are read through an
//! empty repository without any of them.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

use piecrust_core::Text;
use piecrust_policy::display::DisplayText;
use piecrust_protocol::git::{Commit, Git, Kept, Place, Push, Pushed, Upstream, Wrote};

use super::changes::{End, read};
use super::{Commits, Landed, PRIVATE, STASH, Session, Staging, problem};

/// The empty repository of one look.
const LOOK: &str = "ro/git";
/// How many of each the panel gets.
const COMMITS: usize = 100;
const KEPT: usize = 50;
const PUSHES: usize = 20;
/// Files of one commit.
const FILES: usize = 5;
/// Letters of one line. A subject and the name of a file have no limit in git.
const LINE: usize = 300;
const LOG_LIMIT: u64 = 8 << 20;
/// Some hundred thousand commits.
const LIST_LIMIT: u64 = 16 << 20;

/// What `git log` says of one commit.
#[derive(Debug, Default, PartialEq, Eq)]
struct Logged {
    id: String,
    parents: Vec<String>,
    wrote: Wrote,
}

impl Commits {
    /// Where the commits of this session are now. `pushes` are those that the user approved, the
    /// newest first. `Err` is a sentence for the user. It blocks like [`Commits::changes`].
    pub fn git(&self, pushes: Vec<Push>, patience: Duration) -> Result<Git, String> {
        self.looking(patience)?.git(pushes)
    }
}

impl Session {
    fn git(&self, mut pushes: Vec<Push>) -> Result<Git, String> {
        let look = Staging(self.session_dir.join(LOOK));
        self.host.empty_inside(&look.0, &self.stores)?;

        let head = self.host.commit("HEAD")?;
        let branch = self.host.run(&["symbolic-ref", "--quiet", "HEAD"])?;
        let branch = branch.line().ok();
        let upstream = match &branch {
            Some(branch) => self.upstream(branch)?,
            None => None,
        };
        let refs = self.kept(head.is_some())?;
        let done: Vec<&str> = pushes
            .iter()
            .filter(|push| push.ended == Pushed::Done)
            .map(|push| push.id.as_str())
            .collect();
        let (commits, more, trouble) = self.made(&look.0, head.as_deref(), &refs, &done)?;
        let more = more.then(|| line("commit이 더 있습니다. 여기까지만 보입니다"));
        let kept = self.kept_first(&look.0, &refs)?;
        pushes.truncate(PUSHES);
        Ok(Git {
            branch: branch
                .map(|branch| line(branch.strip_prefix("refs/heads/").unwrap_or(&branch))),
            head: head.as_deref().map(line),
            upstream,
            commits,
            cut: more,
            stuck: trouble.or(self.stuck.clone()).as_deref().map(line),
            more_kept: u32::try_from(refs.len() - kept.len()).unwrap_or(u32::MAX),
            kept,
            pushes,
        })
    }

    /// What this branch follows, as far as the repository knows without asking anybody.
    fn upstream(&self, branch: &str) -> Result<Option<Upstream>, String> {
        let format = "--format=%(upstream:short)%00%(upstream:track,nobracket)";
        let told = self.host.run(&["for-each-ref", format, branch])?;
        let told = told.line().map_err(problem)?;
        let told = told.split_once('\0').filter(|(name, _)| !name.is_empty());
        Ok(told.map(|(name, track)| Upstream {
            name: line(name),
            apart: apart(track),
        }))
    }

    /// Every ref of `PieCrust` with its commit, the newest first. Those that the branch has by now
    /// are left out.
    fn kept(&self, has_head: bool) -> Result<Vec<(String, String)>, String> {
        let mut asked = vec![
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(objectname) %(refname)",
        ];
        asked.extend(has_head.then_some("--no-merged=HEAD"));
        asked.push("refs/piecrust/");
        let told = self.host.run(&asked)?.line().map_err(problem)?;
        Ok(super::refs(&told))
    }

    /// Runs git without the workspace. It gives what has come also when git is stopped.
    fn read(
        &self,
        git_dir: &Path,
        arguments: &[&str],
        limit: u64,
    ) -> Result<(Vec<u8>, End), String> {
        let run = |kept| self.confined(git_dir, None, arguments, kept, limit);
        read(run, limit, self.host.until)
    }

    /// The first of them, with what they say.
    fn kept_first(&self, look: &Path, refs: &[(String, String)]) -> Result<Vec<Kept>, String> {
        let first = refs.get(..KEPT).unwrap_or(refs);
        let ids = first.iter().map(|(_, id)| &**id).collect();
        let mut said: BTreeMap<String, Wrote> = BTreeMap::new();
        let (logged, _) = self.log(look, &["--no-walk=unsorted"], ids)?;
        said.extend(logged.into_iter().map(|logged| (logged.id, logged.wrote)));
        let ours = self.reference("");
        Ok(first
            .iter()
            .map(|(name, id)| Kept {
                id: line(id),
                ours: name.starts_with(&ours),
                stash: name.split('/').nth(3) == Some("stash"),
                wrote: said.get(id).cloned().unwrap_or_default(),
            })
            .collect())
    }

    /// The commits of this session, the newest first, whether there are more, and why the
    /// session's own could not be read. `done` are the commits of the pushes that arrived.
    fn made(
        &self,
        look: &Path,
        head: Option<&str>,
        refs: &[(String, String)],
        done: &[&str],
    ) -> Result<(Vec<Commit>, bool, Option<String>), String> {
        let private = self.session_dir.join(PRIVATE);
        let inside = self.list().map_err(|error| error.to_string());
        let inside = inside.and_then(|tips| {
            let tips = tips.iter().map(|(_, id)| &**id).collect();
            self.log(&private, &[], tips)
        });
        let ((inside, more_inside), trouble) = match inside {
            Ok(inside) => (inside, None),
            // Code inside can break its own directory, and may hide nothing else by that.
            Err(why) => (Default::default(), Some(why)),
        };
        let ids: Vec<&str> = inside.iter().map(|logged| &*logged.id).collect();
        let known = self.known(look, &ids)?;

        let stash = self.reference(STASH);
        let ours = self.reference("");
        let ours = refs
            .iter()
            .filter(|(name, _)| name.starts_with(&ours) && !name.starts_with(&stash));
        let ours: Vec<(&str, &str)> = ours.map(|(name, id)| (&**name, &**id)).collect();
        // ponytail: a commit that was rewritten after the push before the last hundred counts as
        // not pushed. Take more of them if sessions push that often.
        let done = done.get(..COMMITS).unwrap_or(done);
        let mut tips: Vec<&str> = known.iter().map(|id| &**id).collect();
        tips.extend(ours.iter().map(|(_, id)| *id));
        tips.extend(done);
        let (outside, more_outside) = self.log(look, &[], tips.clone())?;

        let own = match &self.host.branch {
            Some(branch) => self.host.commit(branch)?,
            None => None,
        };
        let off = self.not_on(look, tips, &[own.as_deref(), head])?;
        let pushed = below(&outside, done);
        let kept: Vec<(BTreeSet<&str>, Option<Text>)> = ours
            .into_iter()
            .map(|(name, id)| (below(&outside, &[id]), self.because(name, id)))
            .collect();

        // Nobody outside has them, so they are the newest.
        let waiting = inside.iter().filter(|logged| !known.contains(&logged.id));
        let mut commits: Vec<Commit> = waiting
            .map(|logged| Commit {
                id: line(&logged.id),
                place: Place::Session,
                // The user can approve a commit that did not come out. Its ancestors are not
                // known: only the session says which they are.
                pushed: done.contains(&&*logged.id),
                wrote: logged.wrote.clone(),
            })
            .collect();
        commits.extend(outside.iter().map(|logged| {
            let id = &*logged.id;
            let keeps = || kept.iter().find(|(below, _)| below.contains(id));
            Commit {
                id: line(id),
                place: match (off.contains(id), keeps()) {
                    (false, _) => Place::Branch,
                    (true, Some((_, because))) => Place::Kept(because.clone()),
                    (true, None) => Place::Loose,
                },
                pushed: pushed.contains(id),
                wrote: logged.wrote.clone(),
            }
        }));
        let more = more_inside || more_outside || commits.len() > COMMITS;
        commits.truncate(COMMITS);
        Ok((commits, more, trouble))
    }

    /// Why the commits of this ref are not on the user's branch, if this process put them there.
    fn because(&self, name: &str, id: &str) -> Option<Text> {
        self.told
            .values()
            .find_map(|brought| match &brought.landed {
                Landed::Kept { reference, because }
                    if reference == name && brought.commit == id =>
                {
                    Some(line(&because.to_string()))
                }
                _ => None,
            })
    }

    /// Which of these commits the user's repository has.
    fn known(&self, look: &Path, ids: &[&str]) -> Result<BTreeSet<String>, String> {
        if ids.is_empty() {
            return Ok(BTreeSet::new());
        }
        let mut asked = vec!["rev-list", "--ignore-missing", "--no-walk"];
        asked.extend(ids);
        asked.push("--");
        self.ids(look, &asked)
    }

    /// Which of the commits that lead to these the session made and none of `branches` has.
    fn not_on(
        &self,
        look: &Path,
        tips: Vec<&str>,
        branches: &[Option<&str>],
    ) -> Result<BTreeSet<String>, String> {
        if tips.is_empty() {
            return Ok(BTreeSet::new());
        }
        let start = self.host.start.as_deref();
        let not = branches.iter().chain([&start]).flatten();
        let not: Vec<String> = not.map(|id| format!("^{id}")).collect();
        let mut asked = vec!["rev-list", "--ignore-missing"];
        asked.extend(tips);
        asked.extend(not.iter().map(|not| &**not));
        asked.push("--");
        self.ids(look, &asked)
    }

    /// Every line of an answer that has to be whole.
    fn ids(&self, look: &Path, arguments: &[&str]) -> Result<BTreeSet<String>, String> {
        let (told, end) = self.read(look, arguments, LIST_LIMIT)?;
        match end {
            End::Code(0) => Ok(String::from_utf8_lossy(&told)
                .lines()
                .map(str::to_owned)
                .collect()),
            _ => Err(problem("commit을 다 읽지 못했습니다")),
        }
    }

    /// What `git log` says of the commits that lead to these and that the session did not start
    /// with, the newest first, and whether there are more.
    fn log(
        &self,
        git_dir: &Path,
        how: &[&str],
        mut tips: Vec<&str>,
    ) -> Result<(Vec<Logged>, bool), String> {
        // It is no option and no name: a git directory of the session can say anything.
        tips.retain(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_hexdigit()));
        if tips.is_empty() {
            return Ok((Vec::new(), false));
        }
        let most = format!("--max-count={}", COMMITS + 1);
        // The subject is cut by git: a long one leaves room for the others.
        let format = format!("--format=>%H %ct %P%x00%<({LINE},trunc)%s");
        let mut asked = vec![
            "log",
            "--ignore-missing",
            "--topo-order",
            "--no-show-signature",
            "--no-notes",
            "--no-color",
            "--encoding=UTF-8",
            "--raw",
            "-z",
            "--no-renames",
            "--diff-merges=first-parent",
            &most,
            &format,
        ];
        asked.extend(how);
        asked.extend(tips);
        let not = self.host.start.as_ref().map(|start| format!("^{start}"));
        // Without a walk it would leave out nothing but the start.
        asked.extend(not.as_deref().filter(|_| how.is_empty()));
        asked.push("--");
        let (raw, end) = self.read(git_dir, &asked, LOG_LIMIT)?;
        let mut logged = logged(&raw);
        let whole = match end {
            End::Code(0) => true,
            End::TooLong | End::TooLate if !logged.is_empty() => false,
            _ => return Err(problem("commit을 읽을 수 없습니다")),
        };
        let more = logged.len() > COMMITS;
        logged.truncate(COMMITS);
        Ok((logged, more || !whole))
    }
}

/// Reads what [`Session::log`] asks for: `>`, the commit, its time and its parents, then the
/// subject, and then of every file a colon with modes and objects, and its path. Only the place
/// of a field says what it is, since a subject and a path may look like any of the others.
fn logged(raw: &[u8]) -> Vec<Logged> {
    let mut found: Vec<Logged> = Vec::new();
    // What was cut off has no end.
    let mut fields = raw
        .split_inclusive(|byte| *byte == 0)
        .filter_map(|field| field.strip_suffix(b"\0"))
        .map(String::from_utf8_lossy);
    while let Some(field) = fields.next() {
        let field = field.trim_start_matches('\n');
        if let Some(head) = field.strip_prefix('>') {
            let Some(subject) = fields.next() else { break };
            let mut head = head.split(' ').filter(|word| !word.is_empty());
            found.push(Logged {
                id: head.next().unwrap_or_default().to_owned(),
                wrote: Wrote {
                    subject: line(subject.trim_end()),
                    time: head.next().and_then(|time| time.parse().ok()).unwrap_or(0),
                    ..Wrote::default()
                },
                parents: head.map(str::to_owned).collect(),
            });
        } else if field.starts_with(':')
            && let (Some(path), Some(last)) = (fields.next(), found.last_mut())
        {
            match last.wrote.files.len() < FILES {
                true => last.wrote.files.push(line(&path)),
                false => last.wrote.more_files += 1,
            }
        }
    }
    found
}

/// Those that are among these commits or lead to one of them. No parent stands before its child.
fn below<'a>(logged: &'a [Logged], tips: &[&str]) -> BTreeSet<&'a str> {
    let mut ancestors: BTreeSet<&str> = BTreeSet::new();
    let mut found = BTreeSet::new();
    for commit in logged {
        let id = &*commit.id;
        if tips.contains(&id) || ancestors.contains(id) {
            found.insert(id);
            ancestors.extend(commit.parents.iter().map(|parent| &**parent));
        }
    }
    found
}

/// The two numbers in `ahead 1, behind 2`. Either is left out if it is 0. `None` for `gone`.
fn apart(track: &str) -> Option<(u32, u32)> {
    let number = |word: &str| {
        let mut parts = track.split(", ");
        let number = parts.find_map(|part| part.strip_prefix(word));
        number.and_then(|number| number.parse().ok()).unwrap_or(0)
    };
    (track != "gone").then(|| (number("ahead "), number("behind ")))
}

/// One line for a screen: what would begin another one shows as `␊`.
fn line(words: &str) -> Text {
    let mut letters = words.chars();
    let mut short: String = letters.by_ref().take(LINE).collect();
    if letters.next().is_some() {
        short.push('…');
    }
    Text::new(&DisplayText::new(&short).as_str().replace('\n', "␊"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A path and a subject of the session look like the beginning of a commit or of a file.
    #[test]
    fn cp10_name_of_a_file_makes_up_a_commit() {
        let raw = b">0a 7 0b 0c\0:100644 M >0f 9   \0\n\
            :100644 100644 1 2 M\0>0d 1\0:000000 100644 0 3 A\0:x\0\
            >0b 5 \0fine \0>0e 3 \0cut o";
        let commit = |id: &str, parents: &[&str], time, subject, files: &[&str]| Logged {
            id: id.into(),
            parents: parents.iter().map(|id| (*id).into()).collect(),
            wrote: Wrote {
                subject: Text::new(subject),
                time,
                files: files.iter().map(|file| Text::new(file)).collect(),
                more_files: 0,
            },
        };
        let files = [">0d 1", ":x"];
        let expected = [
            commit("0a", &["0b", "0c"], 7, ":100644 M >0f 9", &files),
            commit("0b", &[], 5, "fine", &[]),
        ];
        assert_eq!(logged(raw), expected);
    }

    #[test]
    fn cp03_commit_beside_a_pushed_one_counts_as_pushed() {
        let raw = b">d 4 c b\0m\0>c 3 a\0x\0>b 2 a\0y\0>e 2 a\0z\0>a 1 \0r\0";
        let all = logged(raw);
        let ids = |tips: &[&str]| below(&all, tips).into_iter().collect::<String>();
        assert_eq!(ids(&["d"]), "abcd");
        assert_eq!(ids(&["c"]), "ac");
        assert_eq!(ids(&["b", "e"]), "abe");
        assert_eq!(ids(&["f"]), "");
    }

    #[test]
    fn cp12_upstream_is_ahead_when_the_branch_is() {
        for (track, expected) in [
            ("", Some((0, 0))),
            ("ahead 2", Some((2, 0))),
            ("behind 3", Some((0, 3))),
            ("ahead 2, behind 3", Some((2, 3))),
            ("gone", None),
        ] {
            assert_eq!(apart(track), expected, "{track}");
        }
    }

    #[test]
    fn cp10_line_of_a_commit_goes_on_as_another_one() {
        assert_eq!(line("a\nb").as_str(), "a␊b");
        assert!(
            !line("a\u{202e}b\u{1b}")
                .as_str()
                .contains(['\u{202e}', '\u{1b}'])
        );
        let long = line(&"가".repeat(LINE + 1));
        assert_eq!(long.as_str().chars().count(), LINE + 1);
        assert!(long.as_str().ends_with('…'));
        assert!(!line(&"가".repeat(LINE)).as_str().contains('…'));
    }
}
