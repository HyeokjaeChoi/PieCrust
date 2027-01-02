use std::rc::Rc;

use piecrust_client::git::{self, Commit, Git, Kept, Place, Push, Pushed, Wrote};
use piecrust_client::pull;
use piecrust_core::{Source, Sourced, Text};

use super::model::{Page, Part};
use crate::shared::kit::theme::{self, S1, S2, S3, S4};
use crate::shared::kit::{
    self, El, GrowthSpec, Kit, Stands, Tx, WARNING, boxed, col, copy_button, disclosure, el, mark,
    meanwhile, paragraph, path, row, secondary, tag, unfolding,
};
use crate::shared::panel::{
    self, Top, about, details, item, meta, named, nth, panel, quoted, said, source_mark, source_of,
};
use crate::shared::{Port, Request};

pub(crate) const NAME: &str = "브랜치";
/// The key of the buttons that write into the input.
const ASKS: &str = "git asks";

/// To the first button, which is there with a repository.
pub(crate) fn focus(page: &Page, tx: &mut Tx) {
    panel::focus(page.git().is_some().then_some(ASKS), tx);
}

pub(crate) fn view<S: 'static>(
    page: &Page,
    written: bool,
    k: &Rc<Kit>,
    port: Port<S, Page>,
    covers: Option<f32>,
) -> El {
    let top = Top {
        name: NAME,
        summary: None,
        // What a commit says of itself is from inside, and what is not says so.
        source: page.git().and_then(source),
        covers,
    };
    let note = |words: &str| col().w_full().px(S4).child(about(words, k));
    let body = match &page.found {
        None => meanwhile(note("저장소를 읽는 중입니다")),
        Some(Err(why)) => note(why.as_str()),
        Some(Ok(_)) => parts(page, written, k, port),
    };
    let content = col().py(S4).child(body);
    panel(top, k, port.ask, None).child(panel::body(k, "저장소의 상태", content))
}

/// Of the whole panel.
fn source(git: &Git) -> Option<Source> {
    let wrote = !git.commits.is_empty() || !git.kept.is_empty();
    source_of(
        [Some(Git::SOURCE), wrote.then_some(Wrote::SOURCE)]
            .into_iter()
            .flatten(),
    )
}

/// Of a part that nobody inside has written, where the panel has such parts too.
fn checked(git: &Git, k: &Kit) -> Option<El> {
    (source(git) != Some(Git::SOURCE)).then(|| source_mark(Git::SOURCE, k))
}

fn parts<S: 'static>(page: &Page, written: bool, k: &Rc<Kit>, port: Port<S, Page>) -> El {
    let k = k.clone();
    let copied = page.copied.what().map(str::to_owned);
    let opened = page.opened.as_ref().map(|id| id.as_str().to_owned());
    let details = page.details;
    col()
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows::<S>(
            page.parts.len(),
            theme::MESSAGE_GUESS,
            move |state, at| format!("{:?}", (port.get)(state).parts.get(at)).into(),
            move |state, at| {
                let page = (port.get)(state);
                let part = page.git().zip(page.parts.get(at));
                let part =
                    part.and_then(|(git, part)| self::part(git, *part, written, page, &k, port));
                part.map_or_else(el, |part| col().w_full().px(S4).child(part))
            },
        )
        // A copy button says something else for a while, and a part opens.
        .virtual_rows_version((page.version, copied, written, opened, details))
}

fn part<S: 'static>(
    git: &Git,
    part: Part,
    written: bool,
    page: &Page,
    k: &Kit,
    port: Port<S, Page>,
) -> Option<El> {
    // The rows follow it as parts of their own.
    let title = |words: &'static str, mark: Option<El>| {
        let title = panel::section(words, mark, k);
        title.pt(theme::SECTION).pb(S1)
    };
    let below = |words: &str| paragraph(words, theme::SMALL, k.fg.subtle).w_full().pt(S2);
    Some(match part {
        Part::Standing => standing(git, k, port),
        Part::Stuck => {
            let why = git.stuck.as_ref()?.as_str();
            let words = format!("새 커밋을 아직 저장소로 옮기지 못했습니다: {why}");
            said(&WARNING, k.fg.warning, words, k).pt(S4)
        }
        Part::None(words) => col().w_full().pt(S4).child(about(words, k)),
        Part::Commits => title("이 세션의 커밋", None),
        Part::Commit(at) => nth(at, commit(git.commits.get(at)?, page.now, k), k),
        Part::Cut => below(git.cut.as_ref()?.as_str()),
        Part::Pushes => {
            // Said once where it is that of all.
            let all = only_repository(git).map(|all| meta(all.as_str(), k));
            title("이 세션의 push", checked(git, k)).children(all)
        }
        Part::Push(at) => nth(at, push(git, git.pushes.get(at)?, written, k, port), k),
        Part::KeptOnes => title("따로 보관한 커밋", None).child(about(git::KEPT, k)),
        Part::Kept(at) => nth(at, kept(git.kept.get(at)?, page, k, port), k),
        Part::Rest => below(&git.rest()?),
        Part::Details => {
            let flip = move |state: &mut S| {
                let page = (port.get_mut)(state);
                page.details = !page.details;
            };
            let words = [about(pull::ONLY_GITHUB, k)];
            col()
                .w_full()
                .pt(theme::SECTION)
                .child(details(page.details, k, flip, words))
        }
    })
}

/// Where the repository is, and what can be asked of the agent.
fn standing<S: 'static>(git: &Git, k: &Kit, port: Port<S, Page>) -> El {
    let mut lines = git.standing().into_iter();
    let first = lines.next().unwrap_or_default();
    let title = match &git.branch {
        None => named(first, k),
        Some(branch) => {
            let at = git.head.as_ref();
            let at = at.map_or_else(|| meta("아직 커밋이 없습니다", k), |head| hash(head, k));
            row()
                .w_full()
                .gap(S2)
                .center_y()
                .child(of_branch(branch, k))
                .child(at)
        }
    };
    let title = match checked(git, k) {
        Some(mark) => line(title, mark),
        None => title,
    };
    let asks = [
        ("커밋 요청", git::ASK_FOR_A_COMMIT),
        ("PR에 쓸 글 요청", git::ASK_FOR_A_PR),
    ];
    // They only write into the input.
    let asks = asks.map(|(name, prompt)| {
        let write = move |state: &mut S, tx: &mut Tx| {
            (port.ask)(state, Request::Write(prompt), tx);
        };
        secondary(name, k).on_press(write).build(k)
    });
    let asks = row().key(ASKS).w_full().gap(S2).flex_wrap().children(asks);
    col()
        .w_full()
        .gap(S2)
        .child(item(
            None,
            title,
            lines.next().map(|line| meta(line, k)),
            None,
        ))
        .child(asks)
}

fn of_branch(branch: &Text, k: &Kit) -> El {
    path(branch.as_str(), theme::CODE, k.fg.neutral)
}

/// The beginning of an id. What is to be run with one has all of it.
fn hash(id: &Text, k: &Kit) -> El {
    let short = id.as_str().get(..10).unwrap_or(id.as_str());
    tag(short, theme::SMALL.mono(), k.fg.subtle)
}

/// How something stands, at the end of its row. Only the sign has a colour.
fn stands(sign: Option<El>, words: &str, k: &Kit) -> El {
    row()
        .gap(S1)
        .center_y()
        .children(sign)
        .child(tag(words, theme::SMALL, k.fg.muted))
}

/// A line with something at its end.
fn line(left: El, right: El) -> El {
    let left = left.grow(1.0).shrink().min_w(0.0);
    row().w_full().gap(S3).center_y().child(left).child(right)
}

/// Two lines at the left, and how it stands over its id at the right. `said` is all of what the
/// right has to say, for who cannot see the row.
fn two([first, second]: [El; 2], state: El, id: &Text, said: String, k: &Kit) -> El {
    let second = Some(line(second, hash(id, k)));
    item(None, line(first, state), second, None)
        .role("group")
        .label(said)
}

/// What a commit says of itself, all of it behind the line.
fn wrote(wrote: &Wrote, now: u64, k: &Kit) -> [El; 2] {
    let rest = format!("{} · {}", wrote.age(now), wrote.changed());
    [named(wrote.subject.as_str(), k), meta(rest, k)].map(|words| quoted(k, words))
}

fn commit(commit: &Commit, now: u64, k: &Kit) -> El {
    let warns = || Some(mark(&WARNING, k.fg.warning));
    let (sign, words) = match &commit.place {
        Place::Branch if commit.pushed => (None, "push됨"),
        Place::Branch => (None, "브랜치에 있음"),
        Place::Session => (None, "세션 안에만 있음"),
        Place::Kept(_) => (warns(), "따로 보관됨"),
        Place::Loose => (warns(), "브랜치에 없음"),
    };
    let because = match &commit.place {
        Place::Kept(Some(because)) => Some(format!("보관한 까닭: {}", because.as_str())),
        _ => None,
    };
    // Ours, so it stands below the line and not behind it.
    let because = because.map(|because| {
        let because = paragraph(because, theme::SMALL, k.fg.subtle);
        because.pl(S2).pb(S2)
    });
    let state = stands(sign, words, k);
    let lines = wrote(&commit.wrote, now, k);
    let row = two(lines, state, &commit.id, commit.to_string(), k);
    col().w_full().child(row).children(because)
}

fn only_repository(git: &Git) -> Option<&Text> {
    let first = &git.pushes.first()?.repository;
    let same = git.pushes.iter().all(|push| push.repository == *first);
    same.then_some(first)
}

fn push<S: 'static>(git: &Git, push: &Push, written: bool, k: &Kit, port: Port<S, Page>) -> El {
    let sign = match push.ended {
        Pushed::Running => Stands::Runs,
        Pushed::Done => Stands::Done,
        Pushed::NotSent => Stands::Stopped,
        Pushed::Refused => Stands::Failed,
        Pushed::Unknown => Stands::Unknown,
    };
    let state = stands(Some(kit::stands(sign, k)), &push.ended.to_string(), k);
    let branch = of_branch(&push.branch, k);
    let row = if only_repository(git).is_some() {
        let state = row().gap(S3).center_y().child(state);
        let words = line(branch, state.child(hash(&push.id, k)));
        let row = item(None, words, None, None).role("group");
        row.label(push.to_string())
    } else {
        let lines = [branch, meta(push.repository.as_str(), k)];
        two(lines, state, &push.id, push.to_string(), k)
    };
    let offered = pull::offered(git).into_iter();
    let offer = offered
        .filter(|offered| std::ptr::eq(*offered, push))
        .map(|push| offer(push, written, k, port));
    col().w_full().child(row).children(offer)
}

/// The way to the page of the pull request of a branch that was pushed.
fn offer<S: 'static>(push: &Push, written: bool, k: &Kit, port: Port<S, Page>) -> El {
    let (repository, branch) = (push.repository.clone(), push.branch.clone());
    let name = format!("{}: {}", pull::OPEN, branch.as_str());
    let open = secondary(pull::OPEN, k)
        .on_press(move |state: &mut S, tx: &mut Tx| {
            let request = Request::Pull(repository.clone(), branch.clone());
            (port.ask)(state, request, tx);
        })
        .build(k)
        .key(name.clone())
        .label(name);
    row()
        .w_full()
        .py(S2)
        .gap(S3)
        .center_y()
        .child(open)
        .children(written.then(|| meta(pull::WRITTEN, k)))
}

fn kept<S: 'static>(kept: &Kept, page: &Page, k: &Kit, port: Port<S, Page>) -> El {
    let whose = match (kept.ours, kept.stash) {
        (true, false) => "이 세션",
        (true, true) => "이 세션 · stash",
        (false, false) => "이전 세션",
        (false, true) => "이전 세션 · stash",
    };
    let lines = wrote(&kept.wrote, page.now, k);
    let above = two(lines, stands(None, whose, k), &kept.id, kept.to_string(), k);
    let warning = kept.warning.as_ref();
    let warning = warning.map(|warning| said(&WARNING, k.fg.warning, warning.as_str(), k).pt(S1));
    let command = |name: &str, command: String| {
        let words = paragraph(command.clone(), theme::CODE, k.fg.neutral);
        let copy = format!("{name}는 명령 복사");
        let copy = copy_button(k, &copy, page.copied.what() == Some(&command))
            .press_on_return(true)
            .on_press(move |state: &mut S, tx: &mut Tx| {
                (port.get_mut)(state).copied.copy(command.clone(), tx);
            });
        // The button is above: beside the words it would take the room of the SHA at their end.
        let head = row().w_full().center_y().justify_between();
        let name = tag(format!("{name}기"), theme::SMALL, k.fg.subtle);
        col()
            .w_full()
            .child(head.child(name).child(copy.build(k)))
            .child(boxed(k, col().child(words)))
    };
    let open = page.opened.as_ref() == Some(&kept.id);
    let id = kept.id.clone();
    let words = tag("가져오는 방법", theme::SMALL, k.fg.muted);
    let name = format!("가져오는 방법: {}", kept.wrote.subject.as_str());
    let more = disclosure(k, name, open, words).on_press(move |state: &mut S| {
        let opened = &mut (port.get_mut)(state).opened;
        *opened = (opened.as_ref() != Some(&id)).then(|| id.clone());
    });
    let commands = open.then(|| {
        let commands = [("살펴보", kept.look()), ("가져오", kept.take())];
        let commands = commands.map(|(name, words)| command(name, words));
        col().w_full().gap(S1).pb(S3).children(commands)
    });
    col()
        .w_full()
        .pb(S1)
        .child(above)
        .children(warning)
        .child(more)
        .child(unfolding(commands))
}
