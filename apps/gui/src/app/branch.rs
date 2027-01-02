//! The place where a session is branched before a message of the user, with or without the files of
//! then, and where putting files back is undone.

use std::time::{Duration, SystemTime};

use piecrust_client::branching::{self, Prompt};
use piecrust_client::points::{At, Effect, Listed, Look, Mark, REVIVE, Restore, WaysBack, warning};
use piecrust_client::{Ask, Command, Open, SessionId, days_until, size};
use piecrust_core::{ItemId, Source, Text};

use super::{App, Dialog};
use crate::pages::sessions::age_text;
use crate::shared::kit::theme::{self, S1, S2, S3, S4};
use crate::shared::kit::{
    Button, Checkbox, Dialog as Card, El, Kit, TRASH, Tx, chevron, col, failed, label, mark,
    paragraph, primary, quiet, row, scrolling, scrolling_marked, secondary, side_row, tag,
};
use crate::shared::panel::{about, meta, named, quoted, said, source_mark};
use crate::shared::sight::Held;

/// How a button of the kit looks.
type Look_ = fn(&str, &Kit) -> Button;
/// What a press on one does.
type Does = Box<dyn Fn(&mut App, &mut Tx)>;

/// Said when the answer came after the user had closed the place.
const LISTED: &str = "새 세션은 세션 목록에서 열 수 있습니다";
/// Said when no answer can come any more.
const UNANSWERED: &str = "새 세션이 만들어졌다면 세션 목록에 있습니다";
const UNDO_UNANSWERED: &str = "파일을 다시 살리는 요청의 답을 받지 못했습니다";
/// Said in a new session, where nothing else says what became of the old one.
pub(super) const OPENED: &str = "앞의 대화로 새 세션을 열었습니다";
/// The least height of a row in a list that scrolls.
const ROW: f32 = 20.0;
/// From the top of a row of files to that of the next. A list that is higher than its rows of
/// this kind by half a row ends inside one, which shows that there is more.
const PITCH: f32 = ROW + S2;
/// What a window with the list of files needs for all that is not the list.
const AROUND: f32 = 464.0;
const ABOUT: [&str; 2] = [
    "앞의 대화로 새 세션을 만들고, 메시지는 입력란에 넣습니다.",
    "대화만이면 이 세션은 그대로 남고, 파일은 바뀌지 않습니다.",
];
const ENDS: &str = "이 세션은 실행 중인 작업, 터미널과 함께 끝납니다.";
/// What the user agrees to who has files put back. All but the end of the session are notes.
const CONFIRMS: [&str; 4] = [
    "에이전트가 일하는 동안 사용자가 고친 파일도 이 목록에 있을 수 있습니다.",
    ENDS,
    "커밋과 이미 밖으로 나간 것은 되돌리지 않습니다.",
    "지금 파일은 30일 동안 남습니다.",
];

pub(super) struct Place {
    /// The yes of what it shows now. Anew whenever that changes.
    pub(super) held: Held,
    /// The message that a new session begins before. None where only putting back can be undone.
    prompt: Option<Prompt>,
    /// The times that files were put back. None until they have come.
    ways: Option<Result<WaysBack, Text>>,
    /// The list of files, once the user wants them.
    list: Option<List>,
    refused: Option<Text>,
    /// With one way back, its list of files comes at once.
    straight: bool,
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

    /// How many of the chosen files go.
    fn goes(&self) -> usize {
        let Some(Ok(look)) = &self.look else {
            return 0;
        };
        let chosen = look.files.iter().zip(&self.chosen);
        chosen
            .filter(|(file, chosen)| **chosen && file.effect == Effect::Goes)
            .count()
    }

    /// Whether a file goes if it is chosen.
    fn may_delete(&self) -> bool {
        matches!(&self.look, Some(Ok(look)) if look.files.iter().any(Listed::deletes))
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
            held: Held::default(),
            prompt,
            ways,
            list: None,
            refused: None,
            straight: false,
        })));
    }

    /// The place to undo that files were put back, which the announcement of that offers. Not
    /// while something is being branched.
    pub(super) fn ask_to_undo(&mut self) {
        if self.branching.is_some() {
            return;
        }
        if let Err(why) = self.desk.send(Command::Ask(Ask::WaysBack)) {
            return self.chat.tell(Text::new(why));
        }
        self.open_place(None, None);
        if let Some(Dialog::Branch(place)) = &mut self.dialog {
            place.straight = true;
        }
    }

    pub(super) fn ways_arrived(&mut self, ways: Result<WaysBack, Text>) {
        let some = matches!(&ways, Ok(ways) if !ways.ways.is_empty());
        let wanted = std::mem::take(&mut self.looks_back);
        match &mut self.dialog {
            Some(Dialog::Branch(place)) => {
                let only = match &ways {
                    Ok(ways) if std::mem::take(&mut place.straight) => match &ways.ways[..] {
                        [way] => Some(way.run),
                        _ => None,
                    },
                    _ => None,
                };
                place.ways = Some(ways);
                place.held = Held::default();
                if let Some(run) = only {
                    self.list_files(At::Restore(run));
                }
            }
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
        place.held = Held::default();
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
            place.held = Held::default();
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
    fn confirm(&mut self, files: bool, tx: &Tx) {
        let Some(Dialog::Branch(place)) = &mut self.dialog else {
            return;
        };
        if self.branching.is_some() || !place.held.meant(tx) {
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
            self.brings = Some((new, prompt, files));
        }
    }
}

/// What a list of so many rows keeps of its height, so that a short one leaves no room empty.
fn least(rows: usize) -> f32 {
    rows.min(3) as f32 * ROW
}

/// The most height of a list of files in a window of this height: some rows, and half of one.
fn most(window: f32) -> f32 {
    let rows = ((window - AROUND - ROW / 2.0) / PITCH).floor();
    rows.clamp(2.0, 11.0) * PITCH + ROW / 2.0
}

/// The keyboard is on what changes nothing, as in every question here.
pub(super) fn view(
    place: &Place,
    waits: Option<&Branching>,
    window: f32,
    k: &Kit,
    layers: &mut Vec<El>,
) {
    let listing = place.list.as_ref();
    let restores = listing.and_then(|list| match list.at {
        At::Restore(run) => Some(run),
        At::Message(_) => None,
    });
    let waits = waits.filter(|asked| Some(asked.at) == place.at());
    let undoes = restores.is_some() || place.prompt.is_none();
    let title = if undoes {
        REVIVE
    } else {
        "이전 대화에서 새 세션"
    };

    let mut body = col().w_full().min_h(0.0).shrink().gap(S4);
    if restores.is_none()
        && let Some(prompt) = &place.prompt
    {
        let from = row().child(source_mark(Source::Inside, k));
        let message = col().key("message").w_full().gap(S1).child(from);
        body = body.child(message.child(self::message(prompt, k)));
    }
    match listing {
        None => {
            if place.prompt.is_some() {
                let about = ABOUT.map(|line| paragraph(line, theme::NOTE, k.fg.muted));
                body = body.child(col().key("about").w_full().gap(S1).children(about));
            }
            if place.prompt.is_none()
                && matches!(&place.ways, Some(Ok(ways)) if ways.ways.is_empty())
            {
                let none = "취소할 수 있는 되돌리기가 없습니다";
                body = body.child(paragraph(none, theme::UI, k.fg.neutral).key("none"));
            }
            let ways = place
                .ways
                .as_ref()
                .and_then(|ways| ways_back(ways, undoes, k));
            body = body.children(ways.map(|ways| ways.key("ways-back")));
        }
        Some(list) => body = files(body, list, window, k),
    }
    let refused = place.refused.as_ref();
    body = body.children(refused.map(|why| refusal(why, k).key("refused")));

    let action = |look: Look_, name: &str, on_press: Does| {
        if waits.is_some() {
            look(name, k).aria_disabled(true).build(k)
        } else {
            look(name, k).on_press(on_press).build(k)
        }
    };
    // A key of its own for each view, so that it gets the keyboard when the view comes.
    let cancel = quiet("닫기", k)
        .on_press(super::ui::close)
        .build(k)
        .key(if listing.is_some() {
            "cancel-files"
        } else {
            "cancel"
        })
        .autofocus();
    let mut buttons = vec![cancel];
    let talk = place.prompt.as_ref().filter(|_| restores.is_none());
    if let Some(prompt) = talk {
        if listing.is_none() {
            let at = At::Message(prompt.before);
            let open = Box::new(move |app: &mut App, _: &mut Tx| app.list_files(at));
            buttons.push(action(secondary, "파일도 되돌리기", open).key("files-too"));
        }
        let goes = waits.is_some_and(|asked| !asked.files);
        let name = if goes {
            "여는 중"
        } else {
            "대화만으로 새 세션"
        };
        // The list of files has its own yes.
        let look: Look_ = if listing.is_none() {
            primary
        } else {
            secondary
        };
        let only = action(look, name, Box::new(|app, tx| app.confirm(false, tx)));
        buttons.push(only.key("only"));
    }
    if let Some(count) = listing.map(List::count).filter(|count| *count > 0) {
        let name = match restores {
            None if waits.is_some_and(|asked| asked.files) => "되돌리는 중".to_owned(),
            Some(_) if waits.is_some() => "다시 살리는 중".to_owned(),
            None => format!("파일 {count}개 되돌리고 새 세션"),
            Some(_) => format!("파일 {count}개 다시 살리기"),
        };
        let yes = action(primary, &name, Box::new(|app, tx| app.confirm(true, tx)));
        buttons.push(yes.key("yes"));
    }
    // What the yes deletes stands over it, always in sight. Its line stays without a chosen file
    // that goes, so that no button moves under a press.
    if let Some(list) = listing.filter(|list| list.may_delete()) {
        let goes = warning(list.goes());
        let goes = goes.map(|words| said(&TRASH, k.fg.critical, words, k));
        let line = row().w_full().min_h(theme::UI.line_height).children(goes);
        buttons.insert(0, line.key("goes"));
    }
    let card = Card::alert("branch", title)
        .width(theme::DIALOG)
        .close_button(false)
        .on_close_tx(super::ui::close);
    super::ui::framed(card, k, body, buttons, layers);
}

/// Its first line, set apart as the address of a link is.
fn message(prompt: &Prompt, k: &Kit) -> El {
    let written = Text::new(&prompt.written);
    let mut lines = written.as_str().lines();
    let begins = lines.find(|line| !line.trim().is_empty());
    let line = label(begins.unwrap_or("첨부 파일"), theme::UI, k.fg.neutral);
    quoted(k, line)
}

fn refusal(why: &Text, k: &Kit) -> El {
    let words = paragraph(why.as_str(), theme::UI, k.fg.neutral)
        .role("alert")
        .label(why.as_str().to_owned());
    row().gap(S2).items_start().child(failed(k)).child(words)
}

/// Nothing if files were never put back.
/// `titled` where the title of the dialog says already what these are.
fn ways_back(ways: &Result<WaysBack, Text>, titled: bool, k: &Kit) -> Option<El> {
    let ways = match ways {
        Ok(ways) if ways.ways.is_empty() => return None,
        Ok(ways) => ways,
        Err(why) => return Some(refusal(why, k)),
    };
    let now = SystemTime::now();
    let since = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    let rows = ways.ways.iter().map(|way| {
        let age = age_text(since.saturating_sub(Duration::from_secs(way.at)));
        let files = format!("파일 {}개", way.files);
        let left = format!("{} 남음", days_until(way.until, now));
        let words = format!("{age} · {files} · {left}");
        let at = At::Restore(way.run);
        // It opens its list of files.
        let line = row()
            .child(named(age, k).shrink_by(0.0))
            .child(meta(files, k).grow(1.0))
            .child(meta(left, k).shrink_by(0.0))
            .child(chevron(k, false));
        // Its words stand on the edge of the column, and its ground reaches past it.
        let width = theme::DIALOG - 2.0 * S4 + 2.0 * S2;
        side_row(k, k.bg.floating, words, width, line)
            .on_press(move |app: &mut App| app.list_files(at))
    });
    let takes = format!("되돌리기 전의 파일이 {}를 씁니다", size(ways.bytes));
    let takes = paragraph(takes, theme::NOTE, k.fg.muted);
    let mark = source_mark(Source::Outside, k);
    let head = row()
        .w_full()
        .gap(S2)
        .center_y()
        .justify_between()
        .flex_wrap();
    // Where the title of the dialog is the heading, the mark stands by the line.
    let head = match titled {
        true => vec![head.child(takes).child(mark)],
        false => {
            let heading = label(REVIVE, theme::LABEL, k.fg.neutral);
            vec![head.child(heading).child(mark), takes]
        }
    };
    let list = col()
        .key("ways")
        .gap(S1)
        .shrink()
        .min_h(least(ways.ways.len()))
        .max_h(theme::OUTPUT)
        .children(rows);
    Some(
        col()
            .w_full()
            .gap(S2)
            .shrink()
            .min_h(0.0)
            .children(head)
            .child(scrolling(k, list).mx(-S2)),
    )
}

/// The list, what it leaves out, and what the user agrees to with the button under it.
fn files(mut body: El, list: &List, window: f32, k: &Kit) -> El {
    let plain = |words: &str| paragraph(words, theme::UI, k.fg.neutral);
    let look = match &list.look {
        None => {
            let reading = plain("되돌릴 파일을 읽는 중입니다").role("status");
            return body.child(reading.key("reading"));
        }
        Some(Err(why)) => return body.child(refusal(why, k).key("failed")),
        Some(Ok(look)) => look,
    };
    let from = source_mark(Source::Outside, k);
    let nameless = (look.nameless > 0).then(|| {
        let stay = format!(
            "이름을 보일 수 없는 파일 {}개는 그대로 둡니다",
            look.nameless
        );
        about(stay, k).key("nameless")
    });
    if look.files.is_empty() {
        let empty = plain("되돌릴 파일이 없습니다").key("empty");
        return body.child(from).child(empty).children(nameless);
    }
    // What the list is, and who says so, below it where both do not fit.
    let heading = label(list.at.heading(), theme::LABEL, k.fg.neutral);
    let heading = row()
        .key("heading")
        .w_full()
        .gap(S2)
        .center_y()
        .justify_between()
        .flex_wrap()
        .child(heading)
        .child(from);
    body = body.child(heading);
    // ponytail: every row is built. Virtual rows if a list of thousands is slow.
    let rows = look.files.iter().zip(&list.chosen).enumerate();
    let rows = rows.map(|(number, (file, chosen))| {
        let path = file.path.shown();
        let words = file.words(list.at);
        let name = format!("{words} · {}", path.as_str());
        let mut choice = Checkbox::new(*chosen).label(name).wrap_anywhere();
        // Drawn here, so that the path is in the font of paths. The label and the
        // description are what is read out.
        let goes = file.deletes();
        let ink = if goes { k.fg.neutral } else { k.fg.muted };
        let effect = row().gap(S1).center_y();
        let effect = effect.children(goes.then(|| mark(&TRASH, k.fg.critical)));
        let effect = effect.child(tag(words, theme::SMALL, ink));
        let path = paragraph(path.as_str(), theme::CODE, k.fg.neutral).selectable(false);
        let line = row().w_full().gap(S3).items_start();
        // The path takes all the room that there is, so that the effects end at one edge.
        let line = line
            .child(path.w(theme::DIALOG).shrink().min_w(0.0))
            .child(effect.shrink_by(0.0));
        // Its first line is level with the box.
        let mut drawn = col()
            .w_full()
            .mt((theme::ICON - theme::CODE.line_height) / 2.0)
            .child(line);
        if let Mark::Offered(why) | Mark::Stays(why) = &file.mark {
            choice = choice.description(why.as_str());
            let why = paragraph(why.as_str(), theme::SMALL, k.fg.muted);
            drawn = drawn.child(why.selectable(false));
        }
        let choice = choice.content(drawn);
        let choice = match file.mark {
            Mark::Stays(_) => choice.aria_disabled(true),
            _ => choice.on_toggle(move |app: &mut App| app.choose_file(number)),
        };
        // The box stands by the path, also over a second line.
        choice.build(k).w_full().min_h(ROW).items_start()
    });
    let rows = col()
        .key("files")
        .w_full()
        .gap(S2)
        .pr(S3)
        .shrink()
        .min_h(match look.files.len() {
            few @ 0..=2 => least(few),
            _ => 2.0 * PITCH + ROW / 2.0,
        })
        .max_h(most(window))
        .children(rows)
        .children(nameless);
    body = body.child(scrolling_marked(k, rows));
    if list.count() > 0 {
        let confirms = CONFIRMS.map(|line| match line == ENDS {
            true => paragraph(line, theme::NOTE, k.fg.neutral),
            false => about(line, k),
        });
        body = body.child(col().key("confirms").w_full().gap(S1).children(confirms));
    }
    body
}
