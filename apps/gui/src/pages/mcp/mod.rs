//! The MCP servers of the session: what each is, where it runs and what it offers.

use piecrust_client::{
    Ask, COMMAND_NOTE, MISSING_TOOLS, Mcp, McpServer, McpTool, NO_SERVERS, NOT_READ, SCHEMA_NOTE,
    SIGN_OUT, SignIn, SignInCard, Tone, mcp_servers,
};
use piecrust_core::Text;
use piecrust_core::status::Status;

use crate::shared::kit::theme::{self, S1, S2, S3, S4};
use crate::shared::kit::{
    Button, El, Kit, Tx, boxed, col, meanwhile, named, paragraph, quiet, row, secondary, tag,
    waits_for_another,
};
use crate::shared::panel::{self, Top, details, panel, source_mark};
use crate::shared::{Port, Request};

pub(crate) const NAME: &str = "MCP 서버";

#[derive(Default)]
pub(crate) struct Page {
    /// `None` until the first answer.
    pub(crate) found: Option<Result<Box<Mcp>, Text>>,
    /// The explanations are open.
    details: bool,
    /// A page that did not open in the user's browser.
    pub(crate) unopened: Option<String>,
}

impl Page {
    /// Whether a sign-in still waits for what this card says.
    pub(crate) fn has(&self, card: &SignInCard) -> bool {
        let found = self.found.iter().flatten();
        let servers = found.flat_map(|mcp| mcp_servers(mcp, &Status::default()));
        let mut cards = servers.filter_map(|server| server.sign_in?.card);
        cards.any(|other| other == *card)
    }
}

pub(crate) fn focus(tx: &mut Tx) {
    panel::focus(None, tx);
}

pub(crate) fn view<S: 'static>(
    page: &Page,
    status: &Status,
    k: &Kit,
    port: Port<S, Page>,
    covers: Option<f32>,
) -> El {
    // Each server says itself where what it shows comes from.
    let top = Top {
        name: NAME,
        summary: None,
        source: None,
        covers,
    };
    let note = |words: &str| paragraph(words, theme::NOTE, k.fg.muted);
    let content = match &page.found {
        None => vec![meanwhile(note("MCP 서버를 읽는 중입니다"))],
        Some(Err(why)) => vec![note(why.as_str())],
        Some(Ok(mcp)) => {
            let flip = move |state: &mut S| {
                let page = (port.get_mut)(state);
                page.details = !page.details;
            };
            let (mut content, why) = listed(mcp, page.unopened.as_deref(), status, k, port);
            content.push(details(page.details, k, flip, why));
            content
        }
    };
    let content = col().px(S4).py(S4).gap(theme::SECTION).children(content);
    panel(top, k, port.ask, None).child(panel::body(k, "MCP 패널의 내용", content))
}

/// What is shown, and the explanations that wait below it.
fn listed<S: 'static>(
    mcp: &Mcp,
    unopened: Option<&str>,
    status: &Status,
    k: &Kit,
    port: Port<S, Page>,
) -> (Vec<El>, Vec<El>) {
    let quiet = |words: &str| paragraph(words, theme::NOTE, k.fg.muted);
    let path = paragraph(
        format!("설정 {}", mcp.file.as_str()),
        theme::SMALL,
        k.fg.muted,
    );
    let servers = mcp_servers(mcp, status);
    let mut file = col()
        .w_full()
        .gap(S1)
        .child(quiet("command에 비밀을 적지 마세요."));
    // With no server yet, the file is where the user goes.
    let mut why = Vec::new();
    if servers.is_empty() {
        file = file.child(path);
    } else {
        why.push(path);
    }
    why.extend([quiet(COMMAND_NOTE), quiet(SCHEMA_NOTE)]);
    if !mcp.not_read.is_empty() {
        let paths = mcp.not_read.iter().map(|path| path.as_str());
        let paths = paths.collect::<Vec<_>>().join(", ");
        file = file
            .child(paragraph(NOT_READ, theme::NOTE, k.fg.neutral))
            .child(paragraph(paths, theme::CODE, k.fg.muted));
    }
    let mut content = vec![file];
    if servers.is_empty() {
        content.push(quiet(NO_SERVERS));
    }
    // Where the one above comes from. A server says it only where that changes.
    let mut from = None;
    let each = servers.iter().map(|server| {
        let mark = from.replace(server.from) != Some(server.from);
        let mark = mark.then(|| source_mark(server.from, k));
        one(server, mark, unopened, k, port)
    });
    // A server is a thing of several lines.
    content.extend((!servers.is_empty()).then(|| col().w_full().gap(S4).children(each)));
    (content, why)
}

fn one<S: 'static>(
    server: &McpServer,
    mark: Option<El>,
    unopened: Option<&str>,
    k: &Kit,
    port: Port<S, Page>,
) -> El {
    let color = match server.tone {
        Tone::Plain => k.fg.muted,
        Tone::Good => k.fg.positive,
        Tone::Bad => k.fg.critical,
    };
    let head = row()
        .w_full()
        .gap(S2)
        .center_y()
        .child(
            tag(server.name.as_str(), theme::UI_STRONG, k.fg.neutral)
                .role("heading")
                .level(2),
        )
        .child(tag(server.place.as_str(), theme::SMALL, k.fg.muted))
        .child(row().grow(1.0))
        .children(mark);
    let code = |words: &String| paragraph(words.as_str(), theme::CODE, k.fg.neutral);
    let trouble = (!server.trouble.is_empty())
        .then(|| boxed(k, col().children(server.trouble.iter().map(code))));
    let missing = (!server.missing.is_empty())
        .then(|| named(MISSING_TOOLS, &server.missing, theme::NOTE, k.fg.warning));
    let advice = server.advice.as_deref();
    let advice = advice.map(|words| paragraph(words, theme::NOTE, k.fg.neutral));
    let tools = (!server.tools.is_empty()).then(|| {
        let tools = server.tools.iter().map(|part| tool(part, k));
        col().w_full().pl(S3).pt(S1).gap(S2).children(tools)
    });
    let more = server.more.as_deref();
    let more = more.map(|words| paragraph(words, theme::SMALL, k.fg.muted).pl(S3));
    col()
        .key(server.name.as_str())
        .role("group")
        .label(server.name.as_str())
        .w_full()
        .gap(S1)
        .child(head)
        // Another state is new words, as that of a job is.
        .child(
            waits_for_another(paragraph(server.state.as_str(), theme::NOTE, color))
                .key(server.state.as_str()),
        )
        .child(paragraph(server.how.as_str(), theme::CODE, k.fg.muted))
        .children(trouble)
        .children(missing)
        .children(advice)
        .children(
            server
                .sign_in
                .as_ref()
                .map(|now| account(&server.name, now, unopened, k, port)),
        )
        .children(tools)
        .children(more)
}

fn account<S: 'static>(
    server: &str,
    now: &SignIn,
    unopened: Option<&str>,
    k: &Kit,
    port: Port<S, Page>,
) -> El {
    let note = |words: &str| paragraph(words, theme::NOTE, k.fg.neutral);
    let press = |button: Button, request: Box<dyn Fn() -> Request>| {
        button
            .on_press(move |state: &mut S, tx: &mut Tx| (port.ask)(state, request(), tx))
            .build(k)
    };
    let name = Text::new(server);
    let begins = now.begins.map(|words| {
        let name = name.clone();
        press(
            secondary(words, k),
            Box::new(move || Request::Look(Ask::McpSignIn(name.clone()))),
        )
    });
    let shows = now.card.clone().map(|card| {
        press(
            secondary("로그인 계속", k),
            Box::new(move || Request::SignIn(Box::new(card.clone()))),
        )
    });
    let ends = now.ends.then(|| {
        // Alone in its row, words without an edge would read as text.
        let alone = now.begins.is_none() && now.card.is_none();
        press(
            if alone {
                secondary(SIGN_OUT, k)
            } else {
                quiet(SIGN_OUT, k)
            },
            Box::new(move || Request::Look(Ask::McpSignOut(name.clone()))),
        )
    });
    let page = now.card.as_ref().map(|card| &*card.page);
    let unopened = page.filter(|page| Some(*page) == unopened).map(|page| {
        let words = "브라우저를 열지 못했습니다. 이 주소를 직접 여세요:";
        let page = Text::new(page);
        let page = paragraph(page.as_str(), theme::CODE, k.fg.neutral);
        col().w_full().gap(S1).child(note(words)).child(page)
    });
    let buttons = [begins, shows, ends].into_iter().flatten();
    let buttons = row().w_full().flex_wrap().gap(S2).children(buttons);
    col()
        .key("account")
        .w_full()
        .gap(S1)
        .children(now.notes.iter().map(|words| note(words)))
        .children(unopened)
        .child(buttons.key("buttons").mt(S1))
}

fn tool(part: &McpTool, k: &Kit) -> El {
    let mark = part.mark.as_deref();
    let mark = mark.map(|words| tag(words, theme::SMALL, k.fg.muted));
    let name = row()
        .w_full()
        .gap(S2)
        .center_y()
        .child(paragraph(part.name.as_str(), theme::CODE, k.fg.neutral))
        .children(mark);
    col()
        .w_full()
        .child(name)
        .child(paragraph(part.about.as_str(), theme::NOTE, k.fg.muted))
}
