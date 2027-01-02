//! Opening a pull request for a pushed branch, and the CI of its commit ([ADR 0023]). It is shown
//! in the panel of the branches.
//!
//! The form, then a confirmation with every word as it is sent, never as Markdown. The button that
//! sends counts once all of that was in the body of the panel and has stood there. The CI is read
//! again only while the page can be seen.
//!
//! [ADR 0023]: https://github.com/HyeokjaeChoi/PieCrust/blob/main/docs/adr/0023-pull-requests.md

use std::time::Duration;

use piecrust_client::pull::{self, Checks, Job, Mark, Opener, Opening, PullAsk, Trouble};
use piecrust_client::{Ask, Yes};
use piecrust_core::{Session, Sourced, Text};

use crate::shared::kit::theme::{self, S1, S2, S3, S4, SECTION};
use crate::shared::kit::{
    self, Button, Copied, EXTERNAL, El, Icon, Kit, RELOAD, STEP_DONE, Stands, TO_INPUT, TextArea,
    TextEdit, TextInput, Tx, WARNING, check, col, copy_button, field, glyphs, icon_button,
    lines_field, mark, meanwhile, paragraph, path, primary, row, secondary, tag,
};
use crate::shared::panel::{
    self, Top, about, acts, fact, item, meta, quoted, ruled, said, source_mark,
};
use crate::shared::sight::{Sight, pressed_at};
use crate::shared::{Port, Request};

const FORM: &str = "PR";
/// Another name than the form, so that the confirmation begins at its top.
const CONFIRM: &str = "PR 확인";
/// Added to the time of a wake, so that the hold is over when it comes.
const AFTER: f64 = 0.001;

#[derive(Default)]
pub(crate) struct Page {
    pub(crate) state: Opener,
    /// It is in the place of the page of the branches. It is kept when that comes back, so that
    /// what was typed is still there.
    pub(crate) shown: bool,
    /// Its form and CI are still to be asked for, once it is seen: nobody pressed for them.
    unasked: bool,
    base: TextEdit,
    title: TextEdit,
    body: TextEdit,
    pub(crate) sight: Sight,
    /// The commit that was copied last, and by which of the two buttons.
    copied: Copied,
    copied_by: &'static str,
    /// Where the body of the panel and all of the confirmation are, as last laid out.
    view_at: [f32; 4],
    all_at: Option<[f32; 4]>,
    /// The time of the window at its last turn, and whether the button counted then.
    now: Duration,
    open: bool,
}

impl Page {
    pub(crate) fn new(repository: Text, branch: Text) -> Self {
        Self {
            state: Opener::new(repository, branch),
            shown: true,
            ..Self::default()
        }
    }

    /// The same after the connection was gone: what was typed, and no answer or confirmation. What
    /// may have been sent is still said, or the same words would go out twice.
    pub(crate) fn again(mut self) -> Self {
        self.state.lost();
        let mut page = Self {
            shown: self.shown,
            unasked: true,
            base: self.base,
            title: self.title,
            body: self.body,
            ..Self::new(self.state.repository, self.state.branch)
        };
        page.state.draft = self.state.draft;
        let unknown = |outcome: &Opening| matches!(outcome, Opening::Unknown { .. });
        page.state.outcome = self.state.outcome.filter(unknown);
        page
    }

    pub(crate) fn laid(&mut self, body: [f32; 4]) {
        self.view_at = body;
    }

    pub(crate) fn is_of(&self, repository: &Text, branch: &Text) -> bool {
        self.state.repository == *repository && self.state.branch == *branch
    }

    pub(crate) fn arrived(&mut self, ask: &PullAsk, found: pull::PullFound) {
        self.state.answered(ask, found, self.now);
        if self.base.text.is_empty()
            && let Some(form) = self.state.writable()
        {
            self.base = TextEdit::new(form.base.as_str().to_owned());
        }
    }

    /// Runs with every turn of the window. `visible` is whether the page is in sight: in the
    /// window, with nothing over it, in a window that is not hidden. `sight` finds this page
    /// again. Returns whether it shows something else now, and what is due to be asked.
    pub(crate) fn tick<S: 'static>(
        &mut self,
        now: f64,
        visible: bool,
        sight: impl Fn(&mut S) -> Option<&mut Sight> + 'static,
        tx: &mut Tx,
    ) -> (bool, Vec<PullAsk>) {
        self.now = Duration::try_from_secs_f64(now).unwrap_or_default();
        let mut again = self.copied.tick(now);
        let mut open = false;
        let mut asks = Vec::new();
        if let Some(confirm) = &mut self.state.confirm {
            if confirm.stood_still(self.now) {
                self.sight.lose();
                again = true;
            }
            if visible {
                confirm.look();
                // The part of it that is within the body, measured from its top.
                if let Some([_, y, width, height]) = self.all_at {
                    let [_, top, _, tall] = self.view_at;
                    let (from, to) = ((top - y).max(0.0), (top + tall - y).min(height));
                    if to > from {
                        let part = from as usize..to.ceil() as usize;
                        confirm.seen(part, [height as usize, width as usize]);
                    }
                }
                if self.sight.turn(now, tx, sight) {
                    again |= confirm.on_screen(self.now);
                }
            } else {
                confirm.away();
                self.sight.lose();
            }
            if let Some(at) = confirm.opens_at().filter(|at| *at > self.now) {
                tx.wake_at(at.as_secs_f64() + AFTER);
            }
            open = confirm.counts(self.now) == Yes::Counts;
        }
        if visible {
            if std::mem::take(&mut self.unasked) {
                asks.extend(self.state.opens());
            }
            asks.extend(self.state.poll(self.now));
            if let Some(at) = self.state.looks_at().filter(|at| *at > self.now) {
                tx.wake_at(at.as_secs_f64() + AFTER);
            }
        }
        (
            std::mem::replace(&mut self.open, open) != open || again,
            asks,
        )
    }

    fn review(&mut self) {
        let (base, title, body) = (&self.base.text, &self.title.text, &self.body.text);
        self.state.review(base, title, body);
        // Of the confirmation before.
        self.all_at = None;
        self.sight.lose();
    }
}

type Press<S> = Port<S, Page>;

fn plain(words: impl Into<String>, k: &Kit) -> El {
    paragraph(words, theme::UI, k.fg.neutral)
}

fn warns(words: impl Into<String>, k: &Kit) -> El {
    said(&WARNING, k.fg.warning, words, k)
}

/// A commit in few characters. The button has all of it, and so has assistive technology.
fn commit<S: 'static>(
    button: &'static str,
    before: &str,
    commit: &Text,
    after: &str,
    page: &Page,
    k: &Kit,
    port: Press<S>,
) -> El {
    let whole = commit.as_str().to_owned();
    let words = |commit: &str| format!("{before}커밋 {commit}{after}");
    let copied = page.copied.what() == Some(&whole) && page.copied_by == button;
    let words = paragraph(words(&pull::short(commit)), theme::SMALL, k.fg.subtle)
        .label(words(&whole))
        .help(whole.clone());
    let copy = copy_button(k, button, copied)
        .press_on_return(true)
        .on_press(move |state: &mut S, tx: &mut Tx| {
            let page = (port.get_mut)(state);
            page.copied.copy(whole.clone(), tx);
            page.copied_by = button;
        });
    row()
        .w_full()
        .gap(S1)
        .center_y()
        .hover_group()
        .child(words.shrink())
        .child(acts(copy.build(k)))
}

/// A button that asks the app for something.
fn asks<S: 'static>(
    button: Button,
    request: impl Fn(&mut Page, &mut Tx) -> Option<Request> + 'static,
    k: &Kit,
    port: Press<S>,
) -> El {
    let press = move |state: &mut S, tx: &mut Tx| {
        if let Some(request) = request((port.get_mut)(state), tx) {
            (port.ask)(state, request, tx);
        }
    };
    row().child(button.on_press(press).build(k))
}

/// The same at the end of a row, as a sign. The pointer is told `words`.
fn sign<S: 'static>(
    sign: &'static Icon,
    words: &'static str,
    of: &str,
    request: impl Fn(&mut Page) -> Option<Request> + 'static,
    k: &Kit,
    port: Press<S>,
) -> El {
    icon_button(k, sign, &format!("{words}: {of}"))
        .help(words)
        .press_on_return(true)
        .on_press(move |state: &mut S, tx: &mut Tx| {
            if let Some(request) = request((port.get_mut)(state)) {
                (port.ask)(state, request, tx);
            }
        })
        .build(k)
}

/// A page of the repository or a constant, which opens without a question.
fn link<S: 'static>(words: &str, page: &str, k: &Kit, port: Press<S>) -> El {
    let page = page.to_owned();
    let open = move |_: &mut Page, _: &mut Tx| Some(Request::Visit(page.clone()));
    asks(secondary(words, k), open, k, port)
}

fn look(ask: PullAsk) -> Option<Request> {
    Some(Request::Look(Ask::Pull(ask)))
}

fn trouble<S: 'static>(why: &Trouble, k: &Kit, port: Press<S>) -> Vec<El> {
    let mut els = vec![warns(why.why.as_str(), k)];
    els.extend(links(why, k, port));
    els
}

/// What may help against it.
fn links<S: 'static>(why: &Trouble, k: &Kit, port: Press<S>) -> Vec<El> {
    let until = why.until.map(|until| {
        let words = format!("{}까지 요청을 보내지 않습니다", pull::end_of(until));
        about(words, k)
    });
    let token = why.token_page.as_deref();
    let token = token.map(|page| link("권한이 있는 token 만들기", page, k, port));
    let pull = why.pull_page.as_deref();
    let pull = pull.map(|page| link("브라우저에서 PR 열기", page, k, port));
    until.into_iter().chain(token).chain(pull).collect()
}

/// What stands in the place of the page of the branches.
pub(crate) fn view<S: 'static>(
    page: &Page,
    session: &Session,
    k: &Kit,
    port: Press<S>,
    covers: Option<f32>,
    laid: fn(&mut S, [f32; 4]),
) -> El {
    let name = if page.state.confirm.is_some() {
        CONFIRM
    } else {
        FORM
    };
    let top = Top {
        name,
        summary: None,
        // Its parts say it.
        source: None,
        covers,
    };
    let (content, gap) = match &page.state.confirm {
        Some(_) => (confirmation(page, k, port), S4),
        None => {
            // By name, so that a button that is being pressed stays itself when an answer comes.
            let form = col()
                .key("form")
                .w_full()
                .gap(S4)
                .child(place(page, k, port))
                .children(form(page, session, k, port));
            (vec![form, ci(page, k, port)], SECTION)
        }
    };
    let content = col()
        .px(S4)
        .py(S4)
        .gap(gap)
        .on_layout(laid)
        .children(content);
    let back = ("브랜치로", (|| Request::ClosePull) as fn() -> Request);
    panel::inner(top, k, back, port.ask).child(panel::body(k, "pull request와 CI", content))
}

/// Where it goes: the branch, and the one it is for while that can be written. Below them the
/// repository and the commit.
fn place<S: 'static>(page: &Page, k: &Kit, port: Press<S>) -> El {
    let (repository, branch) = (page.state.repository.as_str(), page.state.branch.as_str());
    let base = page.state.writable().map(|_| {
        let input = TextInput::new(&page.base)
            .label("base")
            .on_edit(move |state: &mut S| &mut (port.get_mut)(state).base);
        let to = tag("→", theme::UI, k.fg.subtle).a11y_hidden();
        let base = field(input, k).key("base").grow(1.0).min_w(0.0);
        row().grow(1.0).gap(S2).center_y().child(to).child(base)
    });
    let branches = row()
        .w_full()
        .min_h(theme::ITEM.0)
        .gap(S2)
        .center_y()
        .child(path(branch, theme::CODE, k.fg.neutral))
        .children(base);
    let below = match &page.state.form {
        Some(Ok(form)) => {
            let before = format!("{repository} · ");
            commit("커밋 전체 복사", &before, &form.commit, "", page, k, port)
        }
        _ => meta(repository, k),
    };
    col().w_full().child(branches).child(below)
}

fn confirmation<S: 'static>(page: &Page, k: &Kit, port: Press<S>) -> Vec<El> {
    let Some(confirm) = &page.state.confirm else {
        return Vec::new();
    };
    let wanted = confirm.wanted();
    // The words as the characters that are sent, apart from ours and under their name.
    let exact = |name: &str, words: &str| {
        let words = match words {
            "" => about("비어 있습니다", k),
            words => quoted(k, paragraph(words, theme::NOTE, k.fg.neutral)),
        };
        let name = tag(name, theme::SMALL, k.fg.subtle);
        col().w_full().gap(S1).child(name).child(words)
    };
    let facts = confirm.head().iter().map(|words| {
        let (name, value) = words.split_once(' ').unwrap_or(("", words));
        let name = name.trim_end_matches(':');
        if name != "커밋" {
            return fact(name, value, k);
        }
        let value = paragraph(value, theme::CODE, k.fg.neutral);
        let line = row().w_full().py(S1).gap(S3).items_start();
        line.child(plain(name, k).color(k.fg.muted).w(theme::TERM))
            .child(value.grow(1.0))
    });
    let sign = row()
        .h(theme::UI.line_height)
        .center_y()
        .child(mark(&WARNING, k.fg.warning));
    // The last three are always these. What names and the workflow do is only to be known.
    let notices = confirm.notices();
    let (warnings, notes) = match notices.split_last_chunk() {
        Some((first, [names, workflow, unchecked])) => {
            let warnings: Vec<_> = first.iter().chain([unchecked]).collect();
            (warnings, vec![names, workflow])
        }
        None => (notices.iter().collect(), Vec::new()),
    };
    let bare = |words: &String| words.replace('`', "");
    let warnings = warnings.into_iter().map(|words| plain(bare(words), k));
    let notes = notes.into_iter().map(|words| about(bare(words), k));
    let warnings = col().grow(1.0).min_w(0.0).gap(S1).children(warnings);
    let warnings = row().w_full().gap(S2).child(sign).child(warnings);
    let notes = col().w_full().gap(S1).children(notes);
    let notices = col().w_full().gap(S3).child(warnings).child(notes);
    let placed = move |state: &mut S, rect| (port.get_mut)(state).all_at = Some(rect);
    let all = col()
        .key("pull confirmation")
        .w_full()
        .gap(S4)
        .on_layout(placed)
        .child(col().w_full().children(facts))
        .child(exact("제목", &wanted.title))
        .child(exact("본문", &wanted.body))
        .child(notices);
    let read = confirm.read();
    let open = primary(pull::OPEN, k)
        .aria_disabled(!(page.open && read))
        .on_press(move |state: &mut S, tx: &mut Tx| {
            let at = pressed_at(tx);
            if let (_, Some(ask)) = (port.get_mut)(state).state.send(at) {
                (port.ask)(state, Request::Look(Ask::Pull(ask)), tx);
            }
        })
        .build(k);
    let back = secondary("고치기", k)
        .on_press(move |state: &mut S, _: &mut Tx| (port.get_mut)(state).state.confirm = None)
        .build(k);
    let unread = (!read).then(|| about(pull::UNREAD, k));
    vec![
        all,
        row().w_full().gap(S2).child(open).child(back),
        col().w_full().children(unread),
    ]
}

fn form<S: 'static>(page: &Page, session: &Session, k: &Kit, port: Press<S>) -> Vec<El> {
    let outcome = page.state.outcome.as_ref();
    let ended = outcome.map(|outcome| match outcome {
        Opening::Opened { moved: false, .. } => said(&STEP_DONE, k.fg.positive, outcome.words(), k),
        _ => warns(outcome.words(), k),
    });
    let form = match &page.state.form {
        None => {
            let asks = meanwhile(about("GitHub에 물어보는 중입니다", k));
            return ended.into_iter().chain([asks]).collect();
        }
        Some(Err(why)) => {
            let mut els: Vec<El> = ended.into_iter().collect();
            els.extend(trouble(why, k, port));
            let again = |page: &mut Page, _: &mut Tx| look(page.state.reload());
            els.push(asks(secondary("다시 읽기", k), again, k, port));
            return els;
        }
        Some(Ok(form)) => form,
    };
    let other = form.other_commit();
    let other = other.map(|words| warns(words, k));
    let mut els: Vec<El> = other.into_iter().chain(ended).collect();
    if let Some(outcome) = outcome {
        match outcome {
            Opening::NotSent(why) | Opening::Refused(why) => els.extend(links(why, k, port)),
            Opening::Opened { pull, .. } => {
                let words = format!("PR #{} 보기", pull.number);
                els.push(link(&words, &pull.page, k, port));
                return els;
            }
            Opening::Unknown { page } => {
                let page = page.as_deref();
                els.extend(page.map(|page| link("저장소의 PR 보기", page, k, port)));
            }
            Opening::Changed(_) => {}
        }
    }
    if let Some(open) = &form.open {
        let draft = if open.draft { " · 초안" } else { "" };
        let words = format!(
            "열린 PR #{} · {} → {}{draft}",
            open.number,
            form.branch.as_str(),
            open.base.as_str()
        );
        let title = quoted(k, plain(open.title.as_str(), k));
        // Ours has no line and starts where the title does.
        let words = paragraph(words, theme::SMALL, k.fg.subtle).pl(S2);
        els.push(col().w_full().gap(S1).child(title).child(words));
        els.push(link("열린 PR 보기", &open.page, k, port));
        return els;
    }
    if page.state.sending {
        els.push(meanwhile(about("보내는 중입니다", k)));
        return els;
    }
    if page.state.writable().is_none() {
        let again = |page: &mut Page, _: &mut Tx| look(page.state.reload());
        els.push(asks(secondary("양식 다시 열기", k), again, k, port));
        return els;
    }
    let get_mut = port.get_mut;
    if let Some(written) = pull::written(session) {
        let title = quoted(k, plain(written.title.as_str(), k));
        let fill = move |page: &mut Page, _: &mut Tx| {
            for (edit, words) in [
                (&mut page.title, &written.title),
                (&mut page.body, &written.body),
            ] {
                // Undo brings back what was there.
                edit.set_selection(0, edit.text.len());
                edit.insert(words.as_str());
            }
            None
        };
        let fill = asks(secondary(pull::FILL, k), fill, k, port).key(pull::FILL);
        els.push(col().w_full().gap(S2).child(title).child(fill));
    }
    let title = TextInput::new(&page.title)
        .label("제목")
        .placeholder("제목")
        .on_edit(move |state: &mut S| &mut get_mut(state).title);
    let body = TextArea::new(&page.body)
        .label("본문")
        .placeholder("본문")
        .auto_grow(3, theme::INPUT_ROWS.1)
        .on_edit(move |state: &mut S| &mut get_mut(state).body);
    let title = field(title, k).key("제목");
    let body = lines_field(body, k).key("본문");
    els.push(col().w_full().gap(S2).child(title).child(body));
    els.push(check(
        k,
        "초안으로 열기",
        "아직 검토받지 않는 PR로 엽니다",
        page.state.draft,
        move |state: &mut S, _: &mut Tx| {
            let page = get_mut(state);
            page.state.draft = !page.state.draft;
        },
    ));
    els.extend(
        page.state
            .problem
            .map(|why| said(&glyphs::CIRCLE_X, k.fg.critical, why, k)),
    );
    let review = primary(pull::REVIEW, k)
        .on_press(move |state: &mut S, tx: &mut Tx| {
            get_mut(state).review();
            panel::focus(None, tx);
        })
        .build(k);
    els.push(row().key(pull::REVIEW).child(review));
    els
}

/// How something stands: a sign, its name, and at the end the word for it and what can be done.
/// What its app says `about` it stands apart below, or it could read as how it stands.
fn stands(name: &Text, standing: &str, about: &str, how: Mark, does: Vec<El>, k: &Kit) -> El {
    let sign = match how {
        Mark::Good => Stands::Done,
        Mark::Bad => Stands::Failed,
        Mark::Other => Stands::Open,
    };
    let sign = kit::stands(sign, k);
    let about = (!about.is_empty()).then(|| {
        let about = paragraph(about, theme::SMALL, k.fg.subtle);
        quoted(k, about)
    });
    let standing = tag(standing, theme::SMALL, k.fg.muted);
    // The words end at one edge, whatever can be done.
    let trailing = does.into_iter().chain([standing]);
    item(Some(sign), plain(name.as_str(), k), about, trailing)
}

fn ci<S: 'static>(page: &Page, k: &Kit, port: Press<S>) -> El {
    let again = icon_button(k, &RELOAD, "CI 새로 읽기")
        .press_on_return(true)
        .on_press(move |state: &mut S, tx: &mut Tx| {
            let ask = (port.get_mut)(state).state.refresh();
            if let Some(request) = ask.and_then(look) {
                (port.ask)(state, request, tx);
            }
        })
        .build(k)
        .key("ci again");
    let read = matches!(page.state.checks, Some(Ok(_)));
    let source = read.then(|| source_mark(Checks::SOURCE, k));
    let end = row().gap(S1).center_y().children(source).child(again);
    let no_log = page.state.no_log.as_ref();
    let no_log = no_log.map(|why| said(&glyphs::CIRCLE_X, k.fg.critical, why.why.as_str(), k));
    let below = match &page.state.checks {
        None => vec![meanwhile(about("CI를 읽는 중입니다", k))],
        Some(Err(why)) => trouble(why, k, port),
        Some(Ok(checks)) => found(page, checks, k, port),
    };
    panel::section("CI", Some(end), k)
        .children(no_log)
        .children(below)
}

fn found<S: 'static>(page: &Page, checks: &Checks, k: &Kit, port: Press<S>) -> Vec<El> {
    let at = format!(" · {} 기준", pull::moment(checks.at));
    let mut els = vec![commit(
        "CI의 커밋 전체 복사",
        "",
        &checks.commit,
        &at,
        page,
        k,
        port,
    )];
    els.extend(checks.other_commit().map(|words| warns(words, k)));
    if let Some(until) = checks.paused {
        let words = format!(
            "GitHub가 쉬라고 해서 {}까지 읽지 않습니다",
            pull::end_of(until)
        );
        els.push(warns(words, k));
    }
    match &checks.open {
        Ok(Some(open)) => {
            let words = format!("열린 PR #{} 보기", open.number);
            els.push(link(&words, &open.page, k, port));
        }
        Ok(None) => {}
        Err(why) => els.extend(trouble(why, k, port)),
    }
    match &checks.actions {
        Err(why) => els.extend(trouble(why, k, port)),
        Ok(actions) => {
            els.push(about(actions.line.as_str(), k));
            for run in &actions.runs {
                let mut rows = vec![stands(
                    &run.name,
                    run.standing.as_str(),
                    "",
                    run.mark,
                    vec![visit(&run.name, &run.page, k, port)],
                    k,
                )];
                match &run.failed {
                    Err(why) => rows.extend(trouble(why, k, port)),
                    Ok(jobs) => rows.extend(jobs.iter().map(|job| failed_job(job, k, port))),
                }
                els.push(ruled(rows, k));
            }
            let left_out = actions.left_out.as_ref();
            els.extend(left_out.map(|words| about(words.as_str(), k)));
        }
    }
    match &checks.statuses {
        Err(why) => els.extend(trouble(why, k, port)),
        Ok(statuses) => {
            els.push(about(statuses.line.as_str(), k).pt(S2));
            for status in &statuses.all {
                let show = status.link.as_ref().map(|address| {
                    let address = address.clone();
                    let show = move |_: &mut Page| Some(Request::OpenLink(address.clone()));
                    acts(sign(
                        &EXTERNAL,
                        "주소 보기",
                        status.name.as_str(),
                        show,
                        k,
                        port,
                    ))
                });
                let (standing, about) = (status.standing.as_str(), status.about.as_str());
                let show = show.into_iter().collect();
                els.push(stands(&status.name, standing, about, status.mark, show, k));
            }
        }
    }
    els
}

fn visit<S: 'static>(name: &Text, page: &str, k: &Kit, port: Press<S>) -> El {
    let page = page.to_owned();
    let open = move |_: &mut Page| Some(Request::Visit(page.clone()));
    acts(sign(&EXTERNAL, "열기", name.as_str(), open, k, port))
}

/// Under its run.
fn failed_job<S: 'static>(job: &Job, k: &Kit, port: Press<S>) -> El {
    let id = job.id;
    let give = job.step.as_ref().map(|_| {
        let give = move |page: &mut Page| look(page.state.log(id));
        sign(&TO_INPUT, pull::GIVE, job.name.as_str(), give, k, port)
    });
    let step = job.step.as_ref().map_or("", Text::as_str);
    // What shows with the pointer alone leaves its room away from the words.
    let does = [visit(&job.name, &job.page, k, port)]
        .into_iter()
        .chain(give);
    stands(&job.name, "실패", step, Mark::Bad, does.collect(), k).pl(theme::ICON + S2)
}
