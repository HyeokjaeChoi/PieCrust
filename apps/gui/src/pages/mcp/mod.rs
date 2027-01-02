//! The MCP servers of the session: what each is, where it runs and what it offers.

use std::collections::BTreeSet;

use piecrust_client::{
    Ask, COMMAND_NOTE, MISSING_TOOLS, Mcp, McpServer, McpTool, NO_SERVERS, NOT_READ, SCHEMA_NOTE,
    SIGN_OUT, SignIn, SignInCard, Tone, mcp_servers,
};
use piecrust_core::status::Status;
use piecrust_core::{Source, Text};

use crate::shared::kit::theme::{self, S1, S2, S3, S4};
use crate::shared::kit::{
    self, Button, El, Kit, Stands, Tx, WARNING, boxed, col, meanwhile, paragraph, quiet, row,
    secondary, tag, waits_for_another,
};
use crate::shared::panel::{
    self, Top, about, details, item, meta, named, opens, panel, ruled, said, signed, source_mark,
    source_of,
};
use crate::shared::{Port, Request};

pub(crate) const NAME: &str = "MCP 서버";

#[derive(Default)]
pub(crate) struct Page {
    /// `None` until the first answer.
    pub(crate) found: Option<Result<Box<Mcp>, Text>>,
    /// The explanations are open.
    details: bool,
    /// The servers whose tools are open, by their names.
    opened: BTreeSet<String>,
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
    let servers = match &page.found {
        Some(Ok(mcp)) => mcp_servers(mcp, status),
        _ => Vec::new(),
    };
    let from = source_of(servers.iter().map(|server| server.from));
    let top = Top {
        name: NAME,
        summary: None,
        source: from,
        covers,
    };
    let content = match &page.found {
        None => vec![meanwhile(about("MCP 서버를 읽는 중입니다", k))],
        Some(Err(why)) => vec![said(&WARNING, k.fg.warning, why.as_str(), k)],
        Some(Ok(mcp)) => {
            let flip = move |state: &mut S| {
                let page = (port.get_mut)(state);
                page.details = !page.details;
            };
            let mut content = listed(page, mcp, &servers, from, k, port);
            content.push(details(page.details, k, flip, [about(SCHEMA_NOTE, k)]));
            content
        }
    };
    let content = col().px(S4).py(S4).gap(theme::SECTION).children(content);
    panel(top, k, port.ask, None).child(panel::body(k, "MCP 패널의 내용", content))
}

/// The servers by where they run, and the file that names them.
fn listed<S: 'static>(
    page: &Page,
    mcp: &Mcp,
    servers: &[McpServer],
    of_all: Option<Source>,
    k: &Kit,
    port: Port<S, Page>,
) -> Vec<El> {
    let group = |title, from: Source| {
        let here = servers.iter().filter(|server| server.from == from);
        let here: Vec<El> = here.map(|server| one(server, page, k, port)).collect();
        // All that is said of them comes from one place.
        let mark = (of_all != Some(from)).then(|| source_mark(from, k));
        (!here.is_empty()).then(|| panel::section(title, mark, k).child(ruled(here, k)))
    };
    let groups = [
        group("로컬", Source::Inside),
        group("원격", Source::Outside),
    ];
    let code = |words: &str| paragraph(words, theme::CODE, k.fg.neutral);
    let none = servers.is_empty().then(|| about(NO_SERVERS, k));
    let file = panel::section("설정 파일", None, k)
        .children(none)
        .child(paragraph(mcp.file.as_str(), theme::CODE, k.fg.muted))
        .child(about(COMMAND_NOTE, k));
    let not_read = (!mcp.not_read.is_empty()).then(|| {
        let paths = mcp.not_read.iter().map(|path| path.as_str());
        let paths = paths.collect::<Vec<_>>().join(", ");
        col()
            .w_full()
            .pt(S3)
            .gap(S1)
            .child(said(&WARNING, k.fg.warning, NOT_READ, k))
            .child(code(&paths).pl(UNDER_NAME))
    });
    let groups = groups.into_iter().flatten();
    groups.chain([file.children(not_read)]).collect()
}

/// Where the words below a name begin, past the column of its sign.
const UNDER_NAME: f32 = theme::ICON + S2;

fn one<S: 'static>(server: &McpServer, page: &Page, k: &Kit, port: Port<S, Page>) -> El {
    let sign = match server.tone {
        Tone::Plain => Stands::Open,
        Tone::Runs => Stands::Runs,
        Tone::Good => Stands::Done,
        Tone::Off => Stands::Stopped,
        Tone::Bad => Stands::Failed,
    };
    let sign = kit::stands(sign, k);
    // Its group says the place, and not the plugin that brings it.
    let plugin = server.place.split_once(" · ").map(|(_, plugin)| plugin);
    let state = plugin.map_or_else(
        || server.state.clone(),
        |plugin| format!("{} · {plugin}", server.state),
    );
    // Another state is new words, as that of a job is. Why it failed is in them, so all is seen.
    let state = waits_for_another(paragraph(state.as_str(), theme::SMALL, k.fg.subtle))
        .selectable(false)
        .key(state);
    let sign = row().w_full().justify_center().child(sign);
    let head = item(
        Some(sign),
        named(server.name.as_str(), k),
        Some(state),
        None,
    );
    let how = paragraph(server.how.as_str(), theme::CODE, k.fg.muted);

    let code = |words: &str| col().child(paragraph(words, theme::CODE, k.fg.neutral));
    let trouble = (!server.trouble.is_empty()).then(|| boxed(k, code(&server.trouble.join("\n"))));
    let missing = (!server.missing.is_empty())
        .then(|| kit::named(MISSING_TOOLS, &server.missing, theme::NOTE, k.fg.neutral))
        .map(|words| signed(&WARNING, k.fg.warning, words));
    let advice = server.advice.as_deref().map(|words| match server.from {
        // A command, for a terminal.
        Source::Outside => boxed(k, code(words)),
        _ => paragraph(words, theme::UI, k.fg.neutral),
    });
    let sign_in = server.sign_in.as_ref();
    let account = sign_in.map(|now| {
        let unopened = page.unopened.as_deref();
        account(&server.name, now, unopened, k, port)
    });
    // What the user has to know or to do is there without a press.
    let now = [trouble, advice, account].into_iter().flatten();
    let under = |it: El| col().w_full().pl(UNDER_NAME).child(it);
    let now: Vec<El> = now.map(under).collect();

    let (head, how) = if server.tools.is_empty() && server.more.is_none() {
        (head, Some(how))
    } else {
        let open = page.opened.contains(&server.name);
        let tools = open.then(|| {
            let tools = server.tools.iter().map(|part| tool(part, k));
            let more = server.more.as_deref().map(|words| meta(words, k));
            let under = col().w_full().pl(UNDER_NAME).pt(S1).pb(S3).gap(S2);
            under.child(how).children(tools).children(more)
        });
        let key = server.name.clone();
        let flip = move |state: &mut S| {
            let opened = &mut (port.get_mut)(state).opened;
            if !opened.remove(&key) {
                opened.insert(key.clone());
            }
        };
        let name = format!("{}의 도구", server.name);
        (opens(k, name, open, flip, head, None, tools), None)
    };
    let how = how.map(under);
    let below = (how.is_some() || missing.is_some() || !now.is_empty()).then(|| {
        let below = col().w_full().pb(S3).gap(S2);
        below.children(how).children(missing).children(now)
    });
    col()
        .key(server.name.as_str())
        .role("group")
        .label(server.name.as_str())
        .w_full()
        .child(head)
        .children(below)
}

fn account<S: 'static>(
    server: &str,
    now: &SignIn,
    unopened: Option<&str>,
    k: &Kit,
    port: Port<S, Page>,
) -> El {
    let note = |words: &str| about(words, k);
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
    let buttons = row().w_full().flex_wrap().gap(S1).children(buttons);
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
        .gap(S3)
        .justify_between()
        .child(paragraph(part.name.as_str(), theme::CODE, k.fg.neutral))
        .children(mark);
    let says = paragraph(part.about.as_str(), theme::SMALL, k.fg.subtle);
    col().w_full().child(name).child(says)
}
