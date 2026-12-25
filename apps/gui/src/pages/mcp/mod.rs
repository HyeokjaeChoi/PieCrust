//! The MCP servers of the session: what each is, where it runs and what it offers.

use piecrust_client::{
    COMMAND_NOTE, Mcp, McpServer, McpTool, NO_SERVERS, NOT_READ, SCHEMA_NOTE, Tone, mcp_servers,
};
use piecrust_core::Text;
use piecrust_core::status::Status;

use crate::shared::Port;
use crate::shared::kit::theme::{self, S1, S2, S3, S4};
use crate::shared::kit::{
    El, Kit, ScrollSpec, Tx, boxed, col, meanwhile, paragraph, row, tag, waits_for_another,
};
use crate::shared::panel::{Top, panel};

pub(crate) const NAME: &str = "MCP 서버";
const BODY: &str = "mcp";

/// `None` until the first answer.
#[derive(Default)]
pub(crate) struct Page(pub(crate) Option<Result<Box<Mcp>, Text>>);

pub(crate) fn focus(tx: &mut Tx) {
    tx.focus(BODY, tx.focus_visible());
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
    let note = |words: &str| paragraph(words, theme::NOTE, k.c.text_muted);
    let content = match &page.0 {
        None => vec![meanwhile(note("MCP 서버를 읽는 중입니다"))],
        Some(Err(why)) => vec![note(why.as_str())],
        Some(Ok(mcp)) => listed(mcp, status, k),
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
        .gap(theme::SECTION)
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(theme::FADE)
        .children(content);
    panel(top, k, port.ask, None).child(body)
}

fn listed(mcp: &Mcp, status: &Status, k: &Kit) -> Vec<El> {
    let quiet = |words: String| paragraph(words, theme::SMALL_NOTE, k.c.text_muted);
    let mut file = col()
        .w_full()
        .gap(S1)
        .child(paragraph(
            format!("설정 {}", mcp.file.as_str()),
            theme::SMALL,
            k.c.text_muted,
        ))
        .child(quiet(COMMAND_NOTE.to_owned()));
    if !mcp.not_read.is_empty() {
        let paths = mcp.not_read.iter().map(|path| path.as_str());
        let paths = paths.collect::<Vec<_>>().join(", ");
        file = file
            .child(paragraph(NOT_READ, theme::NOTE, k.c.text_base))
            .child(paragraph(paths, theme::CODE, k.c.text_muted));
    }
    let mut content = vec![file];
    let servers = mcp_servers(mcp, status);
    if servers.is_empty() {
        content.push(paragraph(NO_SERVERS, theme::NOTE, k.c.text_muted));
    }
    let each = servers.iter().map(|server| one(server, k));
    // A server is a thing of several lines.
    content.extend((!servers.is_empty()).then(|| col().w_full().gap(S4).children(each)));
    content.push(quiet(SCHEMA_NOTE.to_owned()));
    content
}

fn one(server: &McpServer, k: &Kit) -> El {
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
    let advice = advice.map(|words| paragraph(words, theme::NOTE, k.c.text_base));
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
        // Another state is new words, as that of a job is.
        .child(waits_for_another(paragraph(state.as_str(), theme::SMALL_NOTE, color)).key(state))
        .child(paragraph(server.how.as_str(), theme::CODE, k.c.text_muted))
        .children(trouble)
        .children(advice)
        .children(tools)
        .children(more)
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
    col().w_full().child(name).child(paragraph(
        part.about.as_str(),
        theme::SMALL_NOTE,
        k.c.text_muted,
    ))
}
