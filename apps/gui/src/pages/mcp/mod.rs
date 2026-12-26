//! The MCP servers of the session: what each is, where it runs and what it offers.

use piecrust_client::{
    Ask, COMMAND_NOTE, Mcp, McpServer, McpTool, NO_SERVERS, NOT_READ, SCHEMA_NOTE, SIGN_OUT,
    SignIn, SignInCard, Tone, mcp_servers,
};
use piecrust_core::Text;
use piecrust_core::status::Status;

use crate::shared::kit::theme::{self, S1, S2, S3, S4, S5};
use crate::shared::kit::{El, Kit, ScrollSpec, Tx, boxed, button, col, paragraph, row, tag};
use crate::shared::panel::{Top, panel};
use crate::shared::{Port, Request};

pub(crate) const NAME: &str = "MCP 서버";
const BODY: &str = "mcp";

#[derive(Default)]
pub(crate) struct Page {
    /// `None` until the first answer.
    pub(crate) found: Option<Result<Box<Mcp>, Text>>,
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
    tx.focus(BODY, true);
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
        summary: String::new(),
        source: None,
        covers,
    };
    let note = |words: &str| paragraph(words, theme::UI, k.c.text_muted);
    let content = match &page.found {
        None => vec![note("MCP 서버를 읽는 중입니다")],
        Some(Err(why)) => vec![note(why.as_str())],
        Some(Ok(mcp)) => listed(mcp, page.unopened.as_deref(), status, k, port),
    };
    let body = col()
        .key(BODY)
        .role("group")
        .label("MCP 패널의 내용")
        .focusable(true)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(S4)
        .py(S4)
        .gap(S5)
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(theme::FADE)
        .children(content);
    panel(top, k, port.ask, None).child(body)
}

fn listed<S: 'static>(
    mcp: &Mcp,
    unopened: Option<&str>,
    status: &Status,
    k: &Kit,
    port: Port<S, Page>,
) -> Vec<El> {
    let quiet = |words: String| paragraph(words, theme::SMALL, k.c.text_muted);
    let mut file = col()
        .w_full()
        .gap(S1)
        .child(quiet(format!("설정 {}", mcp.file.as_str())))
        .child(quiet(COMMAND_NOTE.to_owned()));
    if !mcp.not_read.is_empty() {
        let paths = mcp.not_read.iter().map(|path| path.as_str());
        let paths = paths.collect::<Vec<_>>().join(", ");
        file = file
            .child(paragraph(NOT_READ, theme::UI, k.c.text_base))
            .child(paragraph(paths, theme::CODE, k.c.text_muted));
    }
    let mut content = vec![file];
    let servers = mcp_servers(mcp, status);
    if servers.is_empty() {
        content.push(paragraph(NO_SERVERS, theme::UI, k.c.text_muted));
    }
    content.extend(servers.iter().map(|server| one(server, unopened, k, port)));
    content.push(quiet(SCHEMA_NOTE.to_owned()));
    content
}

fn one<S: 'static>(server: &McpServer, unopened: Option<&str>, k: &Kit, port: Port<S, Page>) -> El {
    let color = match server.tone {
        Tone::Plain => k.c.text_muted,
        Tone::Good => k.c.success.fg,
        Tone::Bad => k.c.danger.fg,
    };
    let head = row()
        .w_full()
        .gap(S2)
        .center_y()
        .child(
            tag(server.name.as_str(), theme::UI_STRONG, k.c.text_base)
                .role("heading")
                .level(2),
        )
        .child(tag(server.place, theme::SMALL, k.c.text_muted));
    let state = format!("{} ({})", server.state, server.source);
    let code = |words: &String| paragraph(words.as_str(), theme::CODE, k.c.text_base);
    let trouble = (!server.trouble.is_empty())
        .then(|| boxed(k, col().children(server.trouble.iter().map(code))));
    let advice = server.advice.as_deref();
    let advice = advice.map(|words| paragraph(words, theme::UI, k.c.text_base));
    let tools = (!server.tools.is_empty()).then(|| {
        let tools = server.tools.iter().map(|part| tool(part, k));
        col().w_full().pl(S3).pt(S1).gap(S2).children(tools)
    });
    let more = server.more.as_deref();
    let more = more.map(|words| paragraph(words, theme::SMALL, k.c.text_muted).pl(S3));
    col()
        .key(server.name.as_str())
        .role("group")
        .label(server.name.as_str())
        .w_full()
        .gap(S1)
        .child(head)
        .child(paragraph(state, theme::UI, color))
        .child(paragraph(server.how.as_str(), theme::CODE, k.c.text_muted))
        .children(trouble)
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
    let note = |words: &str| paragraph(words, theme::UI, k.c.text_base);
    let press = |name: &str, request: Box<dyn Fn() -> Request>| {
        button(name, k)
            .on_press(move |state: &mut S, tx: &mut Tx| (port.ask)(state, request(), tx))
            .build(k)
    };
    let name = Text::new(server);
    let begins = now.begins.map(|words| {
        let name = name.clone();
        press(
            words,
            Box::new(move || Request::Look(Ask::McpSignIn(name.clone()))),
        )
    });
    let shows = now.card.clone().map(|card| {
        press(
            "로그인하는 곳 보기",
            Box::new(move || Request::SignIn(Box::new(card.clone()))),
        )
    });
    let ends = now.ends.then(|| {
        press(
            SIGN_OUT,
            Box::new(move || Request::Look(Ask::McpSignOut(name.clone()))),
        )
    });
    let page = now.card.as_ref().map(|card| &*card.page);
    let unopened = page.filter(|page| Some(*page) == unopened).map(|page| {
        let words = "브라우저를 열지 못했습니다. 이 주소를 직접 여세요:";
        let page = Text::new(page);
        let page = paragraph(page.as_str(), theme::CODE, k.c.text_base);
        boxed(k, col().gap(S1).child(note(words)).child(page))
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
    let mark = mark.map(|words| tag(words, theme::SMALL, k.c.text_muted));
    let name = row()
        .w_full()
        .gap(S2)
        .center_y()
        .child(paragraph(part.name.as_str(), theme::CODE, k.c.text_base))
        .children(mark);
    col()
        .w_full()
        .child(name)
        .child(paragraph(part.about.as_str(), theme::SMALL, k.c.text_muted))
}
