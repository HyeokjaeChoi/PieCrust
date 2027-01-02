//! The files that would be put back, to choose from, and the confirmation below them.

use crossterm::event::KeyEvent;
use piecrust_client::Yes;
use piecrust_client::branching::Prompt;
use piecrust_client::points::{At, Effect, Listed, Look, Mark, Restore, warning};
use piecrust_core::Text;
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;

use crate::shared::consent::Consent;
use crate::shared::keys::Key;
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, paint_clipped, paint_path, row, width, wrap};
use crate::shared::{Reply, keys, theme};

/// What the user agrees to. They stay on the screen with the button.
const SENTENCES: [&str; 4] = [
    "에이전트가 일하는 동안 사용자가 고친 파일도 이 목록에 있을 수 있습니다.",
    "이 세션은 실행 중인 작업, 터미널과 함께 끝납니다.",
    "커밋과 이미 밖으로 나간 것은 되돌리지 않습니다.",
    "지금 파일은 30일 동안 남습니다.",
];
const SMALL: &str = "창이 작아 되돌리기를 확인할 수 없습니다. 창을 키우세요";
/// Rows of the list for which the sentences run on in one paragraph.
const ROOM: usize = 4;

/// What the list is of.
pub(super) enum Of {
    /// The files as they were before this message.
    Message(Prompt),
    /// Those from before they were put back.
    Way(u64),
}

/// What the button on the screen does.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Offer {
    #[default]
    Nothing,
    /// A branch without files.
    Conversation,
    Files,
}

pub(super) struct Files {
    pub(super) of: Of,
    look: Option<Result<Look, Text>>,
    chosen: Vec<bool>,
    marked: usize,
    /// As last drawn. Enter does only what the screen says.
    offer: Offer,
    /// To the files. The list comes by itself, under an Enter that was meant for the page before.
    pub(super) consent: Consent,
    scroll: Scroll,
}

enum Line {
    File(usize),
    /// A part of why the marked file is marked as it is.
    Why(String),
    Nameless(String),
}

fn why(listed: &Listed) -> Option<&str> {
    match &listed.mark {
        Mark::Chosen => None,
        Mark::Offered(why) | Mark::Stays(why) => Some(why.as_str()),
    }
}

/// The box to choose a file with.
fn choice(listed: &Listed, chosen: bool) -> &'static str {
    match listed.mark {
        Mark::Stays(_) => " - ",
        _ if chosen => "[x]",
        _ => "[ ]",
    }
}

/// How wide the column of the effects is in a list: its widest words and a space.
fn column(at: At) -> usize {
    let effects = [Effect::Changes, Effect::Returns, Effect::Goes];
    let widths = effects.map(|effect| width(effect.words(at)));
    // Those of a file that stays are no wider than the widest of these.
    widths.into_iter().max().unwrap_or_default() + 1
}

/// Whether the reason stands behind the path.
fn fits(listed: &Listed, at: At, columns: usize) -> bool {
    why(listed).is_none_or(|why| {
        let path = width(listed.path.shown().as_str());
        // The box and the effect take as much for all of them.
        let before = width(choice(listed, false)) + 1 + column(at);
        before + path + usize::from(theme::HINT_GAP) + width(why) <= columns
    })
}

fn rows(words: &[&str], columns: u16) -> Vec<String> {
    let mut rows = Vec::new();
    for words in words {
        wrap(words, 0, columns.into(), |start, end| {
            rows.push(words.get(start..end).unwrap_or_default().to_owned());
        });
    }
    rows
}

impl Files {
    pub(super) fn new(of: Of) -> Self {
        Self {
            of,
            look: None,
            chosen: Vec::new(),
            marked: 0,
            offer: Offer::Nothing,
            consent: Consent::default(),
            scroll: Scroll::default(),
        }
    }

    pub(super) fn at(&self) -> At {
        match &self.of {
            Of::Message(prompt) => At::Message(prompt.before),
            Of::Way(run) => At::Restore(*run),
        }
    }

    /// One that is late, for another list, is not for this one. Nor does a second one undo what
    /// the user has chosen.
    pub(super) fn arrived(&mut self, at: At, look: Result<Look, Text>) {
        if at != self.at() || self.look.is_some() {
            return;
        }
        let files = look.iter().flat_map(|look| &look.files);
        self.chosen = files.map(|listed| listed.mark == Mark::Chosen).collect();
        self.look = Some(look);
    }

    fn listed(&self) -> &[Listed] {
        match &self.look {
            Some(Ok(look)) => &look.files,
            _ => &[],
        }
    }

    fn count(&self) -> usize {
        self.chosen.iter().filter(|chosen| **chosen).count()
    }

    fn restore(&self) -> Option<Restore> {
        let Some(Ok(look)) = &self.look else {
            return None;
        };
        let chosen = look.files.iter().zip(&self.chosen);
        let files: Vec<_> = chosen
            .filter(|(_, chosen)| **chosen)
            .map(|(listed, _)| listed.path.clone())
            .collect();
        (!files.is_empty()).then(|| Restore {
            then: look.then.clone(),
            now: look.now.clone(),
            files,
        })
    }

    /// The rows that the mark can be on: the files, and below them the note of those without a
    /// name, which a low screen would else cut off.
    fn stops(&self) -> usize {
        let note =
            matches!(&self.look, Some(Ok(look)) if look.nameless > 0 && !look.files.is_empty());
        self.listed().len() + usize::from(note)
    }

    pub(super) fn about(&self) -> String {
        let all = self.listed().len();
        if all == 0 {
            return String::new();
        }
        format!("{}/{all}", (self.marked + 1).min(all))
    }

    pub(super) fn hints(&self) -> Vec<Key> {
        let mut hints = Vec::new();
        if !self.listed().is_empty() {
            hints.push(keys::TOGGLE.to("고르기"));
        }
        match self.offer {
            Offer::Nothing => {}
            Offer::Conversation => hints.push(keys::ENTER.to("대화만")),
            Offer::Files => {
                let does = match self.of {
                    Of::Message(_) => "되돌리기",
                    Of::Way(_) => "다시 살리기",
                };
                hints.push(keys::ENTER.to(does).once(self.consent.counts()));
            }
        }
        if !self.listed().is_empty() {
            hints.extend([keys::UP.to("위로"), keys::DOWN.to("아래로")]);
        }
        hints
    }

    pub(super) fn key(&mut self, key: &KeyEvent) -> Reply {
        if keys::ENTER.is(key) {
            return match (self.offer, &self.of) {
                (Offer::Conversation, Of::Message(prompt)) => Reply::Branch(prompt.clone(), None),
                (Offer::Files, _) if self.consent.given() != Yes::Counts => Reply::Nothing,
                (Offer::Files, of) => match (of, self.restore()) {
                    (Of::Message(prompt), Some(files)) => {
                        Reply::Branch(prompt.clone(), Some(files))
                    }
                    (Of::Way(run), Some(files)) => Reply::TakeBack(*run, files),
                    (_, None) => Reply::Nothing,
                },
                _ => Reply::Nothing,
            };
        }
        if keys::TOGGLE.is(key) {
            let listed = self.listed().get(self.marked);
            let stays = listed.is_none_or(|listed| matches!(listed.mark, Mark::Stays(_)));
            return match self.chosen.get_mut(self.marked) {
                Some(chosen) if !stays => {
                    *chosen = !*chosen;
                    self.consent.gone();
                    self.offer = Offer::Nothing;
                    Reply::Redraw
                }
                _ => Reply::Nothing,
            };
        }
        let marked = if keys::UP.is(key) {
            self.marked.saturating_sub(1)
        } else if keys::DOWN.is(key) {
            (self.marked + 1).min(self.stops().saturating_sub(1))
        } else {
            return Reply::Nothing;
        };
        let moved = marked != self.marked;
        self.marked = marked;
        Reply::redraw_if(moved)
    }

    pub(super) fn draw(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        waits: bool,
        refused: Option<&Text>,
    ) {
        let height = usize::from(area.height);
        let alone = match self.of {
            Of::Message(_) => Some((Offer::Conversation, "대화만으로 새 세션".to_owned())),
            Of::Way(_) => None,
        };
        let count = self.count();
        let nameless = match &self.look {
            Some(Ok(look)) if look.nameless > 0 => {
                let count = look.nameless;
                format!("이름을 보일 수 없는 파일 {count}개는 그대로 둡니다")
            }
            _ => String::new(),
        };
        // What stands below the list, and the button.
        let (mut words, style, mut button): (Vec<&str>, Style, _) = match &self.look {
            None => (vec!["파일을 읽는 중입니다"], theme::BUSY, None),
            Some(Err(why)) => (vec![why.as_str()], theme::BAD, alone),
            Some(Ok(look)) if look.files.is_empty() => {
                let mut words = vec!["되돌릴 파일이 없습니다"];
                words.extend(Some(nameless.as_str()).filter(|words| !words.is_empty()));
                (words, theme::PLAIN, alone)
            }
            Some(Ok(_)) if count == 0 => {
                let words = vec!["고른 파일이 없습니다. Space로 고릅니다"];
                (words, theme::PLAIN, alone)
            }
            Some(Ok(_)) => {
                let label = match self.of {
                    Of::Message(_) => format!("파일 {count}개 되돌리고 새 세션"),
                    Of::Way(_) => format!("파일 {count}개 다시 살리기"),
                };
                (
                    SENTENCES.to_vec(),
                    theme::PLAIN,
                    Some((Offer::Files, label)),
                )
            }
        };
        let mut style = style;
        if let Some(why) = refused {
            (words, style, button) = (vec![why.as_str()], theme::BAD, None);
        }
        if waits {
            button = Some((Offer::Nothing, "요청을 보냈습니다".to_owned()));
        }

        // By the button, where files go with it.
        let offers_files =
            |button: &Option<(Offer, String)>| matches!(button, Some((Offer::Files, _)));
        let goes = self.listed().iter().zip(&self.chosen);
        let goes = goes.filter(|(listed, chosen)| **chosen && listed.effect == Effect::Goes);
        let mut goes = warning(goes.count()).filter(|_| offers_files(&button));

        // Each sentence on its own line where that leaves the list room, else all run on.
        let all = self.listed().len();
        let used = usize::from(button.is_some());
        let inner = area.width.saturating_sub(theme::INDENT);
        let mut left = theme::INDENT;
        let mut below = rows(&words, inner);
        if below.len() + used + all.min(ROOM) > height {
            left = 0;
            below = rows(&[&words.join(" ")], area.width);
        }
        if offers_files(&button) && below.len() + used + usize::from(all > 0) > height {
            (left, button, goes, style) = (theme::INDENT, None, None, theme::BAD);
            below = rows(&[SMALL], inner);
        }
        let used = usize::from(button.is_some());

        let room = height.saturating_sub(below.len() + used);
        let columns = usize::from(inner);
        let of = self.at();
        let mut lines = Vec::new();
        for (at, listed) in self.listed().iter().enumerate() {
            lines.push(Line::File(at));
            // On a row of its own, where there is more than one.
            if at == self.marked && room > 1 && !fits(listed, of, columns) {
                let why = why(listed).unwrap_or_default();
                wrap(why, 0, columns.saturating_sub(4), |start, end| {
                    lines.push(Line::Why(
                        why.get(start..end).unwrap_or_default().to_owned(),
                    ));
                });
            }
        }
        if all > 0 && !nameless.is_empty() {
            wrap(&nameless, 0, columns, |start, end| {
                let words = nameless.get(start..end).unwrap_or_default();
                lines.push(Line::Nameless(words.to_owned()));
            });
        }
        // On a low screen the marked row and its reason come first, then the warning, then the
        // line above the files. The rows of files that go say so all the same.
        let marked = lines.iter().filter(|line| match line {
            Line::File(_) => false,
            Line::Why(_) => true,
            Line::Nameless(_) => self.marked == all,
        });
        let need = marked.count() + usize::from(self.marked < all);
        goes = goes.filter(|_| room > need);
        let room = room - usize::from(goes.is_some());
        let heading = usize::from(all > 0 && room > need.max(3));
        let room = room - heading;

        let spare = room.saturating_sub(lines.len());
        let (top, gap) = (usize::from(spare >= 2), usize::from(spare >= 1));

        let head = lines.iter().position(|line| match line {
            Line::File(at) => *at == self.marked,
            Line::Nameless(_) => self.marked == all,
            Line::Why(_) => false,
        });
        let head = head.unwrap_or_default();
        let parts = lines.iter().skip(head + 1);
        let mut tail = head
            + parts
                .take_while(|line| matches!(line, Line::Why(_)))
                .count();
        if self.marked + 1 >= all {
            tail = lines.len().saturating_sub(1);
        }
        self.scroll.fit(lines.len(), room - top.min(room));
        self.scroll.show(tail);
        if self.marked == 0 {
            self.scroll.show(0);
        }
        self.scroll.show(head);

        let shown = lines.len().min(room - top.min(room));
        let buffer = frame.buffer_mut();
        if heading > 0 {
            let place = indent(row(area, top), theme::INDENT);
            paint_clipped(buffer, place, of.heading(), theme::QUIET);
        }
        let top = top + heading;
        for (at, line) in self.scroll.shown(&lines) {
            let place = row(area, top + at);
            let note = lines.get(head).filter(|_| self.marked == all);
            if note.is_some_and(|note| std::ptr::eq(note, line)) {
                paint(buffer, place, theme::PICKED, theme::ACCENT);
            }
            self.draw_line(buffer, place, line, room);
        }
        let mut at = top + shown + gap;
        for words in &below {
            paint(buffer, indent(row(area, at), left), words, style);
            at += 1;
        }
        if let Some(words) = goes {
            let place = indent(row(area, at), theme::INDENT);
            paint_clipped(buffer, place, &words, theme::BAD);
            at += 1;
        }
        self.offer = Offer::Nothing;
        if let Some((offer, label)) = button {
            let place = indent(row(area, at), theme::INDENT);
            if offer != Offer::Nothing {
                let counts = offer != Offer::Files || self.consent.counts();
                let ink = if counts { theme::ACCENT } else { theme::QUIET };
                let end = paint(buffer, place, keys::ENTER.label, ink);
                let place = indent(place, end - place.x + 1);
                paint_clipped(buffer, place, &label, theme::STRONG);
                // Not one that is below the screen.
                if at < height {
                    self.offer = offer;
                }
            } else {
                paint_clipped(buffer, place, &label, theme::BUSY);
            }
        }
        self.consent.drawn(self.offer == Offer::Files);
    }

    fn draw_line(&self, buffer: &mut Buffer, area: Rect, line: &Line, room: usize) {
        let place = indent(area, theme::INDENT);
        let at = match line {
            Line::Why(why) => {
                paint(buffer, indent(place, 4), why, theme::QUIET);
                return;
            }
            Line::Nameless(words) => {
                paint(buffer, place, words, theme::QUIET);
                return;
            }
            Line::File(at) => *at,
        };
        let (Some(listed), Some(chosen)) = (self.listed().get(at), self.chosen.get(at)) else {
            return;
        };
        let marked = at == self.marked;
        if marked {
            paint(buffer, area, theme::PICKED, theme::ACCENT);
        }
        let style = if marked { theme::STRONG } else { theme::PLAIN };
        let end = paint(buffer, place, choice(listed, *chosen), style);
        let effect = indent(place, end - place.x + 1);
        let goes = listed.deletes();
        let ink = if goes { theme::BAD } else { style };
        paint_clipped(buffer, effect, listed.words(self.at()), ink);
        let column = u16::try_from(column(self.at())).unwrap_or(u16::MAX);
        let rest = indent(effect, column);
        let path = listed.path.shown();
        let behind = fits(listed, self.at(), place.width.into());
        // The marked file has its reason on rows of its own, where there are rows for that.
        let reason = why(listed).filter(|_| behind || !marked || room <= 1);
        let path_area = match reason {
            // Cut or not, the reason of the marked file is there. The path comes first.
            Some(_) if !behind && marked => {
                let needs = u16::try_from(width(path.as_str())).unwrap_or(u16::MAX);
                let needs = needs.min(rest.width.saturating_sub(8));
                Rect {
                    width: needs.max(rest.width / 2),
                    ..rest
                }
            }
            _ => rest,
        };
        let end = paint_path(buffer, path_area, path.as_str(), style);
        if let Some(reason) = reason {
            let place = indent(rest, end - rest.x + theme::HINT_GAP);
            paint_clipped(buffer, place, reason, theme::QUIET);
        }
    }
}
