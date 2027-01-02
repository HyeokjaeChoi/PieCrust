//! Opening a pull request for a pushed branch, and the CI of its commit ([ADR 0023]). It is shown
//! in the panel of the branches.
//!
//! The form, then a confirmation with every word as it is sent, never as Markdown. The button that
//! sends counts once all of that was in the body of the panel and has stood there. The CI is read
//! again only while the page can be seen.
//!
//! [ADR 0023]: https://github.com/HyeokjaeChoi/PieCrust/blob/main/docs/adr/0023-pull-requests.md

use std::time::Duration;

use piecrust_client::pull::{self, Checks, Mark, Opener, Opening, PullAsk, Trouble};
use piecrust_client::{Ask, Yes, utc};
use piecrust_core::{Session, Sourced, Text};

use crate::shared::kit::theme::{self, S1, S2, S4};
use crate::shared::kit::{
    Color, El, Kit, TextArea, TextEdit, TextInput, Tx, boxed, button, check, col, field,
    lines_field, meanwhile, paragraph, primary, row, tag,
};
use crate::shared::panel::{self, Top, panel, source_mark};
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
    base: TextEdit,
    title: TextEdit,
    body: TextEdit,
    pub(crate) sight: Sight,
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
    ) -> (bool, Option<PullAsk>) {
        self.now = Duration::try_from_secs_f64(now).unwrap_or_default();
        let mut again = false;
        let mut open = false;
        let mut ask = None;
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
            ask = self.state.poll(self.now);
            if let Some(at) = self.state.looks_at().filter(|at| *at > self.now) {
                tx.wake_at(at.as_secs_f64() + AFTER);
            }
        }
        (
            std::mem::replace(&mut self.open, open) != open || again,
            ask,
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

fn note(words: impl Into<String>, k: &Kit) -> El {
    paragraph(words, theme::NOTE, k.fg.muted)
}

fn plain(words: impl Into<String>, k: &Kit) -> El {
    paragraph(words, theme::BODY, k.fg.neutral)
}

fn heading(words: &str, k: &Kit) -> El {
    tag(words, theme::UI_STRONG, k.fg.neutral)
        .role("heading")
        .level(2)
}

/// A button that asks the app for something. `name` is what assistive technology calls it.
fn asks<S: 'static>(
    words: &str,
    name: String,
    request: impl Fn(&mut Page, &mut Tx) -> Option<Request> + 'static,
    k: &Kit,
    port: Press<S>,
) -> El {
    let press = move |state: &mut S, tx: &mut Tx| {
        if let Some(request) = request((port.get_mut)(state), tx) {
            (port.ask)(state, request, tx);
        }
    };
    let button = button(words, k).on_press(press).build(k).label(name);
    row().child(button)
}

/// A page of the repository or a constant, which opens without a question.
fn link<S: 'static>(words: &str, page: &str, k: &Kit, port: Press<S>) -> El {
    let page = page.to_owned();
    let open = move |_: &mut Page, _: &mut Tx| Some(Request::Visit(page.clone()));
    asks(words, words.to_owned(), open, k, port)
}

fn look(ask: PullAsk) -> Option<Request> {
    Some(Request::Look(Ask::Pull(ask)))
}

fn trouble<S: 'static>(why: &Trouble, k: &Kit, port: Press<S>) -> Vec<El> {
    let mut els = vec![paragraph(why.why.as_str(), theme::NOTE, k.fg.warning)];
    els.extend(links(why, k, port));
    els
}

/// What may help against it.
fn links<S: 'static>(why: &Trouble, k: &Kit, port: Press<S>) -> Vec<El> {
    let until = why.until.map(|until| {
        let words = format!("{}까지 요청을 보내지 않습니다", utc(until));
        note(words, k)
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
    let close = button("브랜치로", k)
        .on_press(move |state: &mut S, tx: &mut Tx| (port.ask)(state, Request::ClosePull, tx))
        .build(k);
    let branch = format!("브랜치 {}", page.state.branch.as_str());
    let mut content = vec![
        plain(format!("저장소 {}", page.state.repository.as_str()), k),
        plain(branch, k),
    ];
    match &page.state.confirm {
        Some(_) => content = confirmation(page, k, port),
        None => {
            // By name, so that a button that is being pressed stays itself when an answer comes.
            let part = |name, els| col().key(name).w_full().gap(S2).children(els);
            content.push(part("form", form(page, session, k, port)));
            content.push(part("ci", ci(page, k, port)));
        }
    }
    let content = col()
        .px(S4)
        .py(S4)
        .gap(S2)
        .on_layout(laid)
        .children(content);
    panel(top, k, port.ask, [close]).child(panel::body(k, "pull request와 CI", content))
}

fn confirmation<S: 'static>(page: &Page, k: &Kit, port: Press<S>) -> Vec<El> {
    let Some(confirm) = &page.state.confirm else {
        return Vec::new();
    };
    let wanted = confirm.wanted();
    // The words as the characters that are sent, on a ground of their own.
    let exact = |words: &str| boxed(k, paragraph(words, theme::NOTE, k.fg.neutral));
    let body = match wanted.body.as_str() {
        "" => note("본문이 비어 있습니다", k),
        body => exact(body),
    };
    let placed = move |state: &mut S, rect| (port.get_mut)(state).all_at = Some(rect);
    let all = col()
        .key("pull confirmation")
        .w_full()
        .gap(S2)
        .on_layout(placed)
        .children(confirm.head().iter().map(|words| plain(words.as_str(), k)))
        .child(note("제목", k))
        .child(exact(&wanted.title))
        .child(note("본문", k))
        .child(body)
        .children(
            confirm
                .notices()
                .iter()
                .map(|words| paragraph(words.as_str(), theme::NOTE, k.fg.warning)),
        );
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
    let back = button("고치기", k)
        .on_press(move |state: &mut S, _: &mut Tx| (port.get_mut)(state).state.confirm = None)
        .build(k);
    let unread = (!read).then(|| note(pull::UNREAD, k));
    vec![
        all,
        row().w_full().gap(S2).child(open).child(back),
        col().w_full().children(unread),
    ]
}

fn form<S: 'static>(page: &Page, session: &Session, k: &Kit, port: Press<S>) -> Vec<El> {
    let form = match &page.state.form {
        None => return vec![meanwhile(note("GitHub에 물어보는 중입니다", k))],
        Some(Err(why)) => {
            let mut els = trouble(why, k, port);
            let again = |page: &mut Page, _: &mut Tx| look(page.state.reload());
            els.push(asks("다시 읽기", "다시 읽기".into(), again, k, port));
            return els;
        }
        Some(Ok(form)) => form,
    };
    let mut els = vec![plain(format!("커밋 {}", form.commit.as_str()), k)];
    els.extend(
        form.other_commit()
            .map(|words| paragraph(words, theme::NOTE, k.fg.warning)),
    );
    if let Some(outcome) = &page.state.outcome {
        els.push(paragraph(outcome.words(), theme::BODY_STRONG, k.fg.neutral));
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
            "열린 PR #{} · {} ← {}{draft}",
            open.number,
            open.base.as_str(),
            form.branch.as_str()
        );
        els.push(plain(words, k));
        els.push(boxed(k, plain(open.title.as_str(), k)));
        els.push(link("열린 PR 보기", &open.page, k, port));
        return els;
    }
    if page.state.sending {
        els.push(meanwhile(note("보내는 중입니다", k)));
        return els;
    }
    if page.state.writable().is_none() {
        let again = |page: &mut Page, _: &mut Tx| look(page.state.reload());
        els.push(asks(
            "양식 다시 열기",
            "양식 다시 열기".into(),
            again,
            k,
            port,
        ));
        return els;
    }
    let get_mut = port.get_mut;
    for (name, edit, of) in [
        (
            "base",
            &page.base,
            (|page| &mut page.base) as fn(&mut Page) -> &mut TextEdit,
        ),
        ("제목", &page.title, |page| &mut page.title),
    ] {
        let input = TextInput::new(edit)
            .label(name)
            .on_edit(move |state: &mut S| of(get_mut(state)));
        els.push(note(name, k).a11y_hidden());
        els.push(field(input, k).key(name));
    }
    let input = TextArea::new(&page.body)
        .label("본문")
        .auto_grow(3, theme::INPUT_ROWS.1)
        .on_edit(move |state: &mut S| &mut get_mut(state).body);
    els.push(note("본문", k).a11y_hidden());
    els.push(lines_field(input, k).key("본문"));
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
    if let Some(written) = pull::written(session) {
        els.push(note(pull::WRITTEN, k));
        els.push(boxed(k, plain(written.title.as_str(), k)));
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
        els.push(asks(pull::FILL, pull::FILL.into(), fill, k, port).key(pull::FILL));
    }
    els.extend(
        page.state
            .problem
            .map(|why| paragraph(why, theme::NOTE, k.fg.critical)),
    );
    let review = |page: &mut Page, tx: &mut Tx| {
        page.review();
        panel::focus(None, tx);
        None
    };
    els.push(asks(pull::REVIEW, pull::REVIEW.into(), review, k, port).key(pull::REVIEW));
    els
}

/// The word says how it stands, and the colour only with it.
fn standing(name: &Text, standing: &Text, mark: Mark, k: &Kit) -> El {
    let color: Color = match mark {
        Mark::Good => k.fg.positive,
        Mark::Bad => k.fg.critical,
        Mark::Other => k.fg.neutral,
    };
    let words = format!("{} · {}", standing.as_str(), name.as_str());
    paragraph(words, theme::BODY, color)
}

fn ci<S: 'static>(page: &Page, k: &Kit, port: Press<S>) -> Vec<El> {
    let again = |page: &mut Page, _: &mut Tx| page.state.refresh().and_then(look);
    let head = row()
        .w_full()
        .gap(S2)
        .center_y()
        .child(heading("CI", k))
        .child(row().grow(1.0))
        .child(asks("새로 읽기", "CI 새로 읽기".into(), again, k, port));
    let mut els = vec![head.pt(S4)];
    els.extend(
        page.state
            .no_log
            .as_ref()
            .map(|why| paragraph(why.why.as_str(), theme::NOTE, k.fg.critical)),
    );
    match &page.state.checks {
        None => els.push(meanwhile(note("CI를 읽는 중입니다", k))),
        Some(Err(why)) => els.extend(trouble(why, k, port)),
        Some(Ok(checks)) => els.extend(found(checks, k, port)),
    }
    els
}

fn found<S: 'static>(checks: &Checks, k: &Kit, port: Press<S>) -> Vec<El> {
    let mut els = vec![
        row().child(source_mark(Checks::SOURCE, k)),
        plain(format!("커밋 {}", checks.commit.as_str()), k),
    ];
    els.extend(
        checks
            .other_commit()
            .map(|words| paragraph(words, theme::NOTE, k.fg.warning)),
    );
    els.push(note(format!("읽은 시각 {}", utc(checks.at)), k));
    if let Some(until) = checks.paused {
        let words = format!("GitHub가 쉬라고 해서 {}까지 읽지 않습니다", utc(until));
        els.push(paragraph(words, theme::NOTE, k.fg.warning));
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
            els.push(plain(actions.line.as_str(), k));
            for run in &actions.runs {
                els.push(standing(&run.name, &run.standing, run.mark, k));
                let page = run.page.clone();
                let open = move |_: &mut Page, _: &mut Tx| Some(Request::Visit(page.clone()));
                let name = format!("열기: {}", run.name.as_str());
                els.push(asks("열기", name, open, k, port));
                match &run.failed {
                    Err(why) => els.extend(trouble(why, k, port)),
                    Ok(jobs) => {
                        for job in jobs {
                            let step = job
                                .step
                                .as_ref()
                                .map(|step| format!(" · {}", step.as_str()));
                            let words =
                                format!("실패 · {}{}", job.name.as_str(), step.unwrap_or_default());
                            let page = job.page.clone();
                            let open =
                                move |_: &mut Page, _: &mut Tx| Some(Request::Visit(page.clone()));
                            let name = format!("열기: {}", job.name.as_str());
                            let mut buttons = row()
                                .w_full()
                                .gap(S2)
                                .child(asks("열기", name, open, k, port));
                            if job.step.is_some() {
                                let id = job.id;
                                let give =
                                    move |page: &mut Page, _: &mut Tx| look(page.state.log(id));
                                let name = format!("{}: {}", pull::GIVE, job.name.as_str());
                                buttons = buttons.child(asks(pull::GIVE, name, give, k, port));
                            }
                            els.push(col().w_full().gap(S1).child(plain(words, k)).child(buttons));
                        }
                    }
                }
            }
            els.extend(
                actions
                    .left_out
                    .as_ref()
                    .map(|words| note(words.as_str(), k)),
            );
        }
    }
    match &checks.statuses {
        Err(why) => els.extend(trouble(why, k, port)),
        Ok(statuses) => {
            els.push(plain(statuses.line.as_str(), k));
            for status in &statuses.all {
                els.push(standing(&status.name, &status.standing, status.mark, k));
                if !status.about.as_str().is_empty() {
                    els.push(note(status.about.as_str(), k));
                }
                if let Some(address) = &status.link {
                    let address = address.clone();
                    let show =
                        move |_: &mut Page, _: &mut Tx| Some(Request::OpenLink(address.clone()));
                    let name = format!("주소 보기: {}", status.name.as_str());
                    els.push(asks("주소 보기", name, show, k, port));
                }
            }
        }
    }
    els
}
