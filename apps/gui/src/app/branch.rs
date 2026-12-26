//! The place where a session is branched before a message of the user, with or without the files of
//! then, and where putting files back is undone.

use std::time::{Duration, SystemTime};

use piecrust_client::branching::{self, Prompt};
use piecrust_client::points::{At, Look, Mark, Restore, WaysBack};
use piecrust_client::{Ask, Command, Open, SessionId, days_until, size};
use piecrust_core::{ItemId, Source, Text};

use super::{App, Dialog};
use crate::pages::sessions::age_text;
use crate::shared::kit::theme::{self, S1, S2, S3, S4};
use crate::shared::kit::{
    Checkbox, Dialog as Card, El, Kit, ScrollSpec, button, col, el, label, paragraph, row,
};

/// Said when the answer came after the user had closed the place.
const LISTED: &str = "갈라낸 새 세션은 세션 목록에서 열 수 있습니다";
/// Said when no answer can come any more.
const UNANSWERED: &str = "갈라낸 새 세션이 만들어졌다면 세션 목록에 있습니다";
const UNDO_UNANSWERED: &str = "되돌리기를 취소하는 요청의 답을 받지 못했습니다";
const UNDO: &str = "되돌리기 취소";
/// The least height of a row in a list that scrolls.
const ROW: f32 = 20.0;
const ABOUT: [&str; 2] = [
    "앞의 대화로 새 세션을 만들고, 메시지는 입력란에 넣습니다.",
    "대화만이면 이 세션은 그대로 남고, 파일은 바뀌지 않습니다.",
];
/// What the user agrees to who has files put back.
const CONFIRMS: [&str; 4] = [
    "에이전트가 도는 동안 당신이 고친 파일도 이 목록에 있을 수 있습니다.",
    "이 세션은 끝나고, 돌고 있는 작업도 함께 끝납니다.",
    "commit과 이미 밖으로 나간 것은 되돌리지 않습니다.",
    "지금 파일은 30일 동안 남아, 되돌리기를 취소할 수 있습니다.",
];

pub(super) struct Place {
    /// The message that a new session begins before. None where only putting back can be undone.
    prompt: Option<Prompt>,
    /// The times that files were put back. None until they have come.
    ways: Option<Result<WaysBack, Text>>,
    /// The list of files, once the user wants them.
    list: Option<List>,
    refused: Option<Text>,
}

impl Place {
    /// What the buttons are about.
    fn at(&self) -> Option<At> {
        let message = self
            .prompt
            .as_ref()
            .map(|prompt| At::Message(prompt.before));
        self.list.as_ref().map(|list| list.at).or(message)
    }
}

struct List {
    at: At,
    /// None while the files are read.
    look: Option<Result<Look, Text>>,
    /// One for each file of the look.
    chosen: Vec<bool>,
}

impl List {
    fn count(&self) -> usize {
        self.chosen.iter().filter(|chosen| **chosen).count()
    }

    /// None if no file is chosen.
    fn restore(&self) -> Option<Restore> {
        let Some(Ok(look)) = &self.look else {
            return None;
        };
        let chosen = look.files.iter().zip(&self.chosen);
        let chosen = chosen.filter(|(_, chosen)| **chosen);
        let files: Vec<_> = chosen.map(|(file, _)| file.path.clone()).collect();
        (!files.is_empty()).then(|| Restore {
            then: look.then.clone(),
            now: look.now.clone(),
            files,
        })
    }
}

/// A request for a new session, or to undo that files were put back, that is on its way.
pub(super) struct Branching {
    at: At,
    /// Of the new session, if one was asked for.
    new: Option<SessionId>,
    /// Files are put back, for which this session has to end.
    files: bool,
    /// The session that was asked.
    of: Option<String>,
}

impl Branching {
    pub(super) fn of(&self) -> Option<&str> {
        self.of.as_deref()
    }

    pub(super) fn unanswered(&self) -> Text {
        Text::new(match self.at {
            At::Message(_) => UNANSWERED,
            At::Restore(_) => UNDO_UNANSWERED,
        })
    }
}

impl App {
    /// Opens the place for the message before which this is, or for the newest one.
    pub(super) fn ask_to_branch(&mut self, before: Option<ItemId>) {
        let mut prompts = branching::prompts(self.chat.session()).into_iter();
        let prompt = prompts.find(|prompt| before.is_none_or(|before| prompt.before == before));
        let asked = self.desk.send(Command::Ask(Ask::WaysBack)).is_ok();
        if prompt.is_some() {
            self.open_place(prompt, None);
        } else {
            self.chat.say("아직 보낸 메시지가 없습니다");
            // A session without messages may still have files that were put back.
            self.looks_back = asked;
        }
    }

    fn open_place(&mut self, prompt: Option<Prompt>, ways: Option<Result<WaysBack, Text>>) {
        self.dialog = Some(Dialog::Branch(Box::new(Place {
            prompt,
            ways,
            list: None,
            refused: None,
        })));
    }

    pub(super) fn ways_arrived(&mut self, ways: Result<WaysBack, Text>) {
        let some = matches!(&ways, Ok(ways) if !ways.ways.is_empty());
        let wanted = std::mem::take(&mut self.looks_back);
        match &mut self.dialog {
            Some(Dialog::Branch(place)) => place.ways = Some(ways),
            None if wanted && some && !self.approval.is_open() => {
                self.chat.go_on();
                self.open_place(None, Some(ways));
            }
            _ => {}
        }
    }

    /// Shows the list of files and asks for it.
    fn list_files(&mut self, at: At) {
        let Some(Dialog::Branch(place)) = &mut self.dialog else {
            return;
        };
        if self.branching.is_some() {
            return;
        }
        let sent = self.desk.send(Command::Ask(Ask::Points(at)));
        place.refused = None;
        place.list = Some(List {
            at,
            look: sent.err().map(|why| Err(Text::new(why))),
            chosen: Vec::new(),
        });
    }

    /// The list of another message or way back than the one that is open is ignored.
    pub(super) fn files_arrived(&mut self, at: At, look: Result<Look, Text>) {
        if let Some(Dialog::Branch(place)) = &mut self.dialog
            && let Some(list) = &mut place.list
            && list.at == at
        {
            let files = look.iter().flat_map(|look| &look.files);
            list.chosen = files.map(|file| file.mark == Mark::Chosen).collect();
            list.look = Some(look);
        }
    }

    fn choose_file(&mut self, number: usize) {
        if let Some(Dialog::Branch(place)) = &mut self.dialog
            && let Some(list) = &mut place.list
            && let Some(Ok(look)) = &list.look
            && let Some(file) = look.files.get(number)
            && !matches!(file.mark, Mark::Stays(_))
            && let Some(chosen) = list.chosen.get_mut(number)
        {
            *chosen = !*chosen;
        }
    }

    /// The yes of the place. It stays until the answer is there.
    fn confirm(&mut self, files: bool) {
        let Some(Dialog::Branch(place)) = &mut self.dialog else {
            return;
        };
        if self.branching.is_some() {
            return;
        }
        let restore = place
            .list
            .as_ref()
            .filter(|_| files)
            .and_then(List::restore);
        if files && restore.is_none() {
            return;
        }
        let at = place.list.as_ref().map(|list| list.at);
        let (at, new, ask) = match (at, &place.prompt, restore) {
            (Some(At::Restore(run)), _, Some(files)) => {
                (At::Restore(run), None, Ask::TakeBack { run, files })
            }
            (_, Some(prompt), restore) => {
                let asked = branching::branch(prompt.before, restore);
                let new = Some(asked.id.clone());
                (At::Message(prompt.before), new, Ask::Branch(asked))
            }
            _ => return,
        };
        match self.desk.send(Command::Ask(ask)) {
            Ok(()) => {
                place.refused = None;
                self.branching = Some(Branching {
                    at,
                    new,
                    files,
                    of: self.desk.id().map(str::to_owned),
                });
            }
            Err(why) => place.refused = Some(Text::new(why)),
        }
    }

    /// The session in the answer is opened only if the user still waits for it in the place.
    pub(super) fn branched(
        &mut self,
        at: At,
        new: Option<&SessionId>,
        answer: Result<SessionId, Text>,
    ) {
        let asked = self
            .branching
            .take_if(|asked| asked.at == at && asked.new.as_ref() == new);
        let Some(asked) = asked else {
            return;
        };
        let waited = match &mut self.dialog {
            Some(Dialog::Branch(place)) if place.at() == Some(at) => Some(place),
            _ => None,
        };
        match (answer, waited) {
            (Err(why), Some(place)) => place.refused = Some(why),
            (Err(why), None) => self.chat.tell(why),
            (Ok(new), Some(place)) => {
                let message = matches!(at, At::Message(_));
                let prompt = place.prompt.take().filter(|_| message);
                self.dialog = None;
                self.list();
                self.enter(new, asked.files, prompt);
            }
            (Ok(new), None) => {
                self.list();
                let said = match asked.files {
                    false => LISTED,
                    true if self.desk.id() == Some(&new.to_string()) => {
                        "파일은 아직 그대로입니다. 이 세션을 다시 시작할 때 되돌립니다"
                    }
                    true => "파일은 아직 그대로입니다. 세션 목록에서 그 세션을 열 때 되돌립니다",
                };
                self.chat.tell(Text::new(said));
            }
        }
    }

    /// Goes to the session that was asked for. One that puts files back waits until this one has
    /// ended. If ending it does not work, the other is opened all the same.
    fn enter(&mut self, new: SessionId, files: bool, prompt: Option<Prompt>) {
        let id = new.to_string();
        if files {
            let own = self.desk.id() == Some(&id);
            if own && self.desk.send(Command::Restart).is_ok() {
                return;
            }
            if !own {
                // A link that is lost refuses it, and opening makes a new one.
                self.desk.send(Command::End).ok();
            }
        }
        let sent = self.desk.open(Open::Existing(id));
        if self.sent(sent)
            && let Some(prompt) = prompt
        {
            self.brings = Some((new, prompt));
        }
    }
}

/// What a list of so many rows keeps of its height, so that a short one leaves no room empty.
fn least(rows: usize) -> f32 {
    rows.min(3) as f32 * ROW
}

/// The keyboard is on what changes nothing, as in every question here.
pub(super) fn view(place: &Place, waits: Option<&Branching>, k: &Kit, layers: &mut Vec<El>) {
    let listing = place.list.as_ref();
    let restores = listing.and_then(|list| match list.at {
        At::Restore(run) => Some(run),
        At::Message(_) => None,
    });
    let waits = waits.filter(|asked| Some(asked.at) == place.at());
    let undoes = restores.is_some() || place.prompt.is_none();
    let title = if undoes { UNDO } else { "갈라내기" };

    let mut body = col().w_full().min_h(0.0).shrink().gap(S4);
    if restores.is_none()
        && let Some(prompt) = &place.prompt
    {
        let from = paragraph(Source::Inside.label(), theme::UI, k.c.text_muted);
        let message = col().key("message").w_full().gap(S1).child(from);
        body = body.child(message.child(self::message(prompt, k)));
    }
    match listing {
        None => {
            if place.prompt.is_some() {
                let about = ABOUT.map(|line| paragraph(line, theme::BODY, k.c.text_base));
                body = body.child(col().key("about").w_full().gap(S1).children(about));
            }
            let ways = place.ways.as_ref().and_then(|ways| ways_back(ways, k));
            body = body.children(ways.map(|ways| ways.key("ways-back")));
        }
        Some(list) => body = files(body, list, k),
    }
    let refused = place.refused.as_ref();
    body = body.children(refused.map(|why| failed(why, k).key("refused")));

    let action = |name: &str, on_press: Box<dyn Fn(&mut App)>| {
        if waits.is_some() {
            button(name, k).aria_disabled(true).build(k)
        } else {
            button(name, k).on_press(on_press).build(k)
        }
    };
    // A key of its own for each view, so that it gets the keyboard when the view comes.
    let cancel = button("취소", k)
        .on_press(super::ui::close)
        .build(k)
        .key(if listing.is_some() {
            "cancel-files"
        } else {
            "cancel"
        })
        .autofocus();
    let mut buttons = row()
        .key("buttons")
        .w_full()
        .gap(S2)
        .child(el().grow(1.0))
        .child(cancel);
    let talk = place.prompt.as_ref().filter(|_| restores.is_none());
    if let Some(prompt) = talk {
        if listing.is_none() {
            let at = At::Message(prompt.before);
            let open = Box::new(move |app: &mut App| app.list_files(at));
            buttons = buttons.child(action("파일도 되돌리기", open).key("files-too"));
        }
        let goes = waits.is_some_and(|asked| !asked.files);
        let name = if goes {
            "갈라내는 중"
        } else {
            "대화만"
        };
        let only = action(name, Box::new(|app| app.confirm(false)));
        buttons = buttons.child(only.key("only"));
    }
    if let Some(count) = listing.map(List::count).filter(|count| *count > 0) {
        let name = match restores {
            _ if waits.is_some_and(|asked| asked.files) => "되돌리는 중".to_owned(),
            None => format!("파일 {count}개 되돌리고 갈라내기"),
            Some(_) => format!("파일 {count}개를 되돌리기 전으로"),
        };
        let yes = action(&name, Box::new(|app| app.confirm(true)));
        buttons = buttons.child(yes.key("confirm"));
    }

    Card::alert("branch", title)
        .open(true)
        .fit()
        .body_padded(true)
        .width(theme::DIALOG)
        .close_button(false)
        .on_close_tx(super::ui::close)
        .child(body.child(buttons))
        .build(k, layers);
}

/// Its first line, set apart as the address of a link is.
fn message(prompt: &Prompt, k: &Kit) -> El {
    let written = Text::new(&prompt.written);
    let mut lines = written.as_str().lines();
    let begins = lines.find(|line| !line.trim().is_empty());
    row()
        .w_full()
        .px(S3)
        .py(S2)
        .radius(k.radius.md)
        .fill(k.alpha(k.c.text_base, theme::BUTTON_INK))
        .child(label(
            begins.unwrap_or("첨부 파일"),
            theme::UI,
            k.c.text_base,
        ))
}

fn failed(why: &Text, k: &Kit) -> El {
    paragraph(why.as_str(), theme::UI, k.c.danger.fg)
        .role("alert")
        .label(why.as_str().to_owned())
}

/// Nothing if files were never put back.
fn ways_back(ways: &Result<WaysBack, Text>, k: &Kit) -> Option<El> {
    let ways = match ways {
        Ok(ways) if ways.ways.is_empty() => return None,
        Ok(ways) => ways,
        Err(why) => return Some(failed(why, k)),
    };
    let now = SystemTime::now();
    let since = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    let rows = ways.ways.iter().map(|way| {
        let words = format!(
            "{} · 파일 {}개 · {} 남음",
            age_text(since.saturating_sub(Duration::from_secs(way.at))),
            way.files,
            days_until(way.until, now),
        );
        let at = At::Restore(way.run);
        button(&words, k)
            .on_press(move |app: &mut App| app.list_files(at))
            .build(k)
            .w_full()
    });
    let takes = format!(
        "되돌리기 전의 파일이 {}를 씁니다 · {}",
        size(ways.bytes),
        Source::Outside.label()
    );
    let list = col()
        .key("ways")
        .w_full()
        .gap(S1)
        .shrink()
        .min_h(least(ways.ways.len()))
        .max_h(theme::OUTPUT)
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(theme::FADE)
        .children(rows);
    Some(
        col()
            .w_full()
            .gap(S2)
            .shrink()
            .min_h(0.0)
            .child(label(UNDO, theme::UI_STRONG, k.c.text_base))
            .child(paragraph(takes, theme::UI, k.c.text_muted))
            .child(list),
    )
}

/// The list, what it leaves out, and what the user agrees to with the button under it.
fn files(mut body: El, list: &List, k: &Kit) -> El {
    let said = |words: &str| paragraph(words, theme::UI, k.c.text_base);
    let look = match &list.look {
        None => {
            let reading = said("되돌릴 파일을 읽는 중입니다").role("status");
            return body.child(reading.key("reading"));
        }
        Some(Err(why)) => return body.child(failed(why, k).key("failed")),
        Some(Ok(look)) => look,
    };
    let from = Source::Outside.label();
    let from = match look.files.len() {
        0 => from.to_owned(),
        count => format!("파일 {count}개 · {from}"),
    };
    body = body.child(paragraph(from, theme::UI, k.c.text_muted).key("from"));
    if look.files.is_empty() {
        body = body.child(said("되돌릴 파일이 없습니다").key("empty"));
    } else {
        // ponytail: every row is built. Virtual rows if a list of thousands is slow.
        let rows = look.files.iter().zip(&list.chosen).enumerate();
        let rows = rows.map(|(number, (file, chosen))| {
            let name = format!("{} · {}", file.effect.words(), file.path.shown().as_str());
            let mut choice = Checkbox::new(*chosen).label(name).wrap_anywhere();
            if let Mark::Offered(why) | Mark::Stays(why) = &file.mark {
                choice = choice.description(why.as_str());
            }
            let choice = match file.mark {
                Mark::Stays(_) => choice.aria_disabled(true),
                _ => choice.on_toggle(move |app: &mut App| app.choose_file(number)),
            };
            choice.build(k)
        });
        let rows = col()
            .key("files")
            .w_full()
            .gap(S2)
            .shrink()
            .min_h(least(look.files.len()))
            .max_h(theme::OUTPUT)
            .scroll(ScrollSpec::default())
            .scroll_edge_fade(theme::FADE)
            .children(rows);
        body = body.child(rows);
    }
    if look.nameless > 0 {
        let stay = format!(
            "이름을 보일 수 없는 파일 {}개는 그대로 둡니다",
            look.nameless
        );
        body = body.child(said(&stay).key("nameless"));
    }
    if list.count() > 0 {
        let confirms = CONFIRMS.map(said);
        body = body.child(col().key("confirms").w_full().gap(S1).children(confirms));
    }
    body
}
