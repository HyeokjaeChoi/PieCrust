//! A new session that begins with the conversation of a running one before one of the user's
//! messages. The process of the running one makes it and changes nothing of its own. Nothing
//! runs: it is kept like a session that has ended, and opening it continues it.
//!
//! What the model knows of it is the beginning of pi's record, which code in the sandbox writes.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek};

use piecrust_boundary::Files;
use piecrust_boundary::index::{self, About};
use piecrust_boundary::points::Points;
use piecrust_core::cost::dollars;
use piecrust_core::{Event, Item, Session, Text, Turn, goal, step};
use piecrust_pi::{EntryKind, MAX_LINE};
use piecrust_protocol::branch::Branch;
use piecrust_protocol::{MAX_NAME, Places, SessionId, attach};
use tokio::sync::watch;

use super::import::keep;
use crate::Handle;
use crate::asks::beside;
use crate::uis::{now, shown_prompt};

/// What the name of a branched session ends with.
const SUFFIX: &str = "(갈라냄)";
const WORKS: &str = "에이전트가 일하는 중에는 새 세션을 열 수 없습니다. 멈추거나 끝난 뒤에 하세요";
const IMPORTED: &str = "다른 도구에서 가져온 메시지에서는 새 세션을 열 수 없습니다. 이 세션에서 보낸 \
                        메시지를 고르세요";
const LOST: &str = "에이전트의 기록에서 이 메시지의 자리를 확인하지 못했습니다. 다른 메시지에서 \
                    새 세션을 열거나, 이 메시지의 글을 복사해 새 세션을 시작하세요";
const LIMIT: &str = "이 세션의 비용 한도와 고른 모델을 확인하지 못해 새 세션을 열지 않았습니다. 비용 \
                     패널에서 한도를 다시 정한 뒤에 하세요";
const TAKEN: &str = "새 세션의 ID를 다른 세션이 쓰고 있습니다. 다시 하세요";

impl Handle {
    pub(crate) async fn branch(&self, asked: &Branch) -> Result<SessionId, Text> {
        let Some((places, own)) = self.kept.clone() else {
            return Err(Text::new(
                "저장하지 않는 세션에서는 새 세션을 열 수 없습니다",
            ));
        };
        // A choice of the model that was sent before this holds in the branch too.
        self.decided().await;
        let (files, session) = (self.files.clone(), self.session.clone());
        let asked = asked.clone();
        let points = self
            .recorder
            .as_ref()
            .map(|recorder| recorder.points().clone());
        beside(move || make(&places, &own, &files, points.as_ref(), &session, &asked)).await
    }
}

fn make(
    places: &Places,
    own: &SessionId,
    files: &Files,
    points: Option<&Points>,
    watched: &watch::Receiver<Session>,
    asked: &Branch,
) -> Result<SessionId, String> {
    let from = Some((own.clone(), asked.before));
    // Asked for again. It may be open by now.
    let made = || {
        index::about(places, &asked.id).map(|about| {
            let same = about.from == from;
            same.then(|| asked.id.clone())
                .ok_or_else(|| TAKEN.to_owned())
        })
    };
    if let Some(made) = made() {
        return made;
    }
    let session = watched.borrow().clone();
    if !rests(&session) {
        return Err(WORKS.to_owned());
    }
    let mut view = session.before(asked.before).ok_or(LOST)?;
    let messages = || {
        session
            .transcript()
            .iter()
            .filter_map(|(id, item)| match item {
                Item::User(text) => Some((id, text)),
                _ => None,
            })
    };
    let at = messages().position(|(id, _)| id == asked.before);
    let at = at.ok_or(LOST)?;
    let screen: Vec<Text> = messages().map(|(_, text)| text.clone()).collect();

    let unread = |error: io::Error| format!("에이전트의 기록을 읽지 못했습니다: {error}");
    let mut file = files.record().map_err(unread)?.ok_or(LOST)?;
    let record = read(&file).map_err(unread)?;
    let forgotten = session.transcript().forgotten() > 0;
    let found = line_up(&screen, &record.texts, at, forgotten, record.imported)?;
    let cut = record.lines.get(found).ok_or(LOST)?.at;
    // pi only adds to its record, so what comes before the message stays as it was read.
    {
        let now = watched.borrow();
        if now.run() != session.run() || !rests(&now) {
            return Err(WORKS.to_owned());
        }
    }

    let held = index::hold(places, &asked.id).map_err(|refusal| refusal.to_string())?;
    let held = held.ok_or(TAKEN)?;
    // Another one may have made it while this one read.
    if let Some(made) = made() {
        return made;
    }
    let earlier = index::about(places, own).ok_or("이 세션의 정보를 읽지 못했습니다")?;
    let listed = index::list(places).map_err(|refusal| refusal.to_string())?;
    let title = listed.iter().find(|entry| entry.id == *own);
    let title = title.map(|entry| entry.title()).unwrap_or_default();
    let stays = view.transcript().iter().find_map(|(_, item)| match item {
        Item::User(text) => Some(text),
        _ => None,
    });
    let first_prompt = stays.or_else(|| screen.get(at)).ok_or(LOST)?;
    let first_prompt = shown_prompt(first_prompt.as_str());
    let said = format!(
        "“{title}”의 앞 대화로 연 새 세션입니다. {}앞 세션도 목록에 남아 있습니다.",
        match asked.files {
            // What came of them is told when it is done.
            Some(_) => "",
            None => "작업 폴더의 파일은 그대로이고, ",
        }
    );
    let limit = session.cost().limit.map(|limit| {
        let limit = dollars(limit);
        format!(" 비용 한도 {limit}도 이어받았고, 쓴 금액은 0부터 셉니다.")
    });
    let said = said + &limit.unwrap_or_default();
    drop(step(&mut view, Event::Announced(said)));
    file.rewind().map_err(unread)?;
    // Before the session is there: one that says nothing of its files must not be opened.
    if let Some(files) = asked.files.clone() {
        let points = points.ok_or("이 세션에서는 파일을 되돌릴 수 없습니다")?;
        points.order(&held, files).inspect_err(|_| {
            held.unmake();
        })?;
    }
    // The file is written after the screen, or not at all if the disk is full. Only what holds in
    // this session is handed on.
    let begins = held.begin_costs(places, own);
    let holds = begins.is_ok_and(|begins| {
        let now = session.cost();
        begins.limit == now.limit && begins.fast == now.fast && begins.fallbacks == now.fallbacks
    });
    if !holds {
        held.unmake();
        return Err(LIMIT.to_owned());
    }
    keep(
        &held,
        &mut file.take(cut),
        &view,
        &record.images(found),
        Some(&name(&title)),
        &About {
            workspace: earlier.workspace,
            first_prompt,
            last_used: now(),
            directory: None,
            choice: earlier.choice,
            approvals: 0,
            from,
            // They share it, as they would share the user's own.
            apart: earlier.apart,
            // It is the user's own, and no part of anybody's work.
            part: None,
        },
    )?;
    Ok(asked.id.clone())
}

pub(super) fn rests(session: &Session) -> bool {
    session.turn() == Turn::Idle && !session.works()
}

/// The suffix stays, also after a long title, and is there once.
fn name(title: &str) -> String {
    let title = title.strip_suffix(SUFFIX).unwrap_or(title).trim_end();
    // One for the space.
    let room = MAX_NAME - SUFFIX.chars().count() - 1;
    let title: String = title.chars().take(room).collect();
    format!("{title} {SUFFIX}")
}

/// What of pi's record counts here.
#[derive(Default)]
struct Record {
    /// Of the messages of the user, in order.
    texts: Vec<Text>,
    /// The same, one for each.
    lines: Vec<Line>,
    /// Of each compaction: where its line begins, and the first entry that pi keeps.
    compacted: Vec<(u64, usize)>,
    imported: bool,
}

struct Line {
    /// Where it begins in the record.
    at: u64,
    /// Which entry it is, counted from the first.
    entry: usize,
    /// Bytes of its images in base64.
    images: usize,
}

impl Record {
    /// The images that the model has at the message of this number.
    fn images(&self, message: usize) -> Vec<(String, usize)> {
        let cut = self.lines.get(message).map_or(0, |line| line.at);
        let mut images: Vec<(usize, String, usize)> = self
            .lines
            .iter()
            .zip(&self.texts)
            .take(message)
            .filter(|(line, _)| line.images > 0)
            .filter_map(|(line, text)| {
                let path = attach::listed(text.as_str()).next()?;
                Some((line.entry, path.to_owned(), line.images))
            })
            .collect();
        for (_, kept) in self.compacted.iter().take_while(|(at, _)| *at < cut) {
            images.retain(|(entry, ..)| entry >= kept);
        }
        images
            .into_iter()
            .map(|(_, path, size)| (path, size))
            .collect()
    }
}

/// Reads the record as far as it goes now. A line longer than [`MAX_LINE`] is not held.
fn read(file: &File) -> io::Result<Record> {
    let mut lines = BufReader::new(file.take(file.metadata()?.len()));
    let (mut record, mut ids) = (Record::default(), HashMap::new());
    let (mut at, mut line, mut number) = (0, Vec::new(), 0);
    loop {
        line.clear();
        let most = MAX_LINE as u64 + 1;
        let mut length = (&mut lines).take(most).read_until(b'\n', &mut line)? as u64;
        if length == 0 {
            return Ok(record);
        }
        if length == most && !line.ends_with(b"\n") {
            length += lines.skip_until(b'\n')? as u64;
            line.clear();
        }
        if let Some(entry) = piecrust_pi::entry(line.strip_suffix(b"\n").unwrap_or(&line)) {
            number += 1;
            ids.insert(entry.id, number);
            match entry.kind {
                // The screen shows the words of the user for the first run of a goal, and no
                // message for the later ones.
                EntryKind::User { text, .. }
                    if goal::read(&text).is_some_and(|(run, _)| run != 1) => {}
                EntryKind::User { text, images } => {
                    let words = goal::read(&text).map_or(text.as_str(), |(_, words)| words);
                    record.texts.push(Text::new(words));
                    record.lines.push(Line {
                        at,
                        entry: number,
                        images,
                    });
                }
                EntryKind::Imported => record.imported = true,
                // One that is not known keeps nothing.
                EntryKind::Compaction { kept } => {
                    let kept = ids.get(&kept).copied().unwrap_or(number);
                    record.compacted.push((at, kept));
                }
                EntryKind::Other => {}
            }
        }
        at += length;
    }
}

/// Which message of the user in the record is the one at `at` of those on the screen. They are
/// counted from the beginning, unless the screen or the record lacks it, and from the end. A
/// killed process may have left either of them without some, so both must not differ.
fn line_up(
    screen: &[Text],
    record: &[Text],
    at: usize,
    forgotten: bool,
    imported: bool,
) -> Result<usize, &'static str> {
    let from_start = !forgotten && !imported && record.get(..=at) == screen.get(..=at);
    let rest = screen.get(at..).ok_or(LOST)?;
    let from_end = record.len().checked_sub(rest.len());
    let from_end = from_end.filter(|&first| record.get(first..) == Some(rest));
    match (from_start, from_end) {
        (true, Some(other)) if other != at => Err(LOST),
        (true, _) => Ok(at),
        (false, Some(found)) => Ok(found),
        (false, None) if imported && rest.len() > record.len() => Err(IMPORTED),
        (false, None) => Err(LOST),
    }
}

#[cfg(test)]
mod tests {
    use piecrust_protocol::attach::ATTACHED_MARK;

    use super::*;

    #[test]
    fn cp21_branch_cuts_the_record_at_another_message() {
        let texts = |texts: &[&str]| -> Vec<Text> { texts.iter().map(|t| Text::new(t)).collect() };
        let attached = format!("look{ATTACHED_MARK}\n- /a/shot.png");
        let attached = attached.as_str();
        // The screen, the record, the message on the screen, forgotten, imported, and where the
        // record is cut.
        type Case<'a> = (
            &'a [&'a str],
            &'a [&'a str],
            usize,
            bool,
            bool,
            Result<usize, &'a str>,
        );
        let cases: [Case<'_>; 21] = [
            (&["a", "b"], &["a", "b"], 0, false, false, Ok(0)),
            (&["a", "b"], &["a", "b"], 1, false, false, Ok(1)),
            // Equal texts: the two counts agree.
            (&["a", "a", "a"], &["a", "a", "a"], 1, false, false, Ok(1)),
            (&["", ""], &["", ""], 1, false, false, Ok(1)),
            (&[attached, "b"], &[attached, "b"], 1, false, false, Ok(1)),
            // Imported before own.
            (&["i", "a"], &["a"], 1, false, true, Ok(0)),
            (&["i", "a"], &["a"], 0, false, true, Err(IMPORTED)),
            (&["a", "a"], &["a"], 0, false, true, Err(IMPORTED)),
            (&["i"], &[], 0, false, true, Err(IMPORTED)),
            // The screen has forgotten its beginning.
            (&["b", "c"], &["a", "b", "c"], 0, true, false, Ok(1)),
            (&["a", "a"], &["a", "a", "a"], 1, true, false, Ok(2)),
            // The record has one more, which a killed process did not show: in the middle,
            (&["a", "c"], &["a", "b", "c"], 0, false, false, Ok(0)),
            (&["a", "c"], &["a", "b", "c"], 1, false, false, Ok(2)),
            (&["a", "a"], &["a", "a", "a"], 0, false, false, Err(LOST)),
            (&["a", "a"], &["a", "a", "a"], 1, false, false, Err(LOST)),
            // or at the end.
            (&["a", "b"], &["a", "b", "c"], 1, false, false, Ok(1)),
            (&["a", "a"], &["a", "a", "b"], 1, false, false, Ok(1)),
            // The record lacks the beginning, or all.
            (&["a", "b"], &["b"], 1, false, false, Ok(0)),
            (&["a", "b"], &["b"], 0, false, false, Err(LOST)),
            (&["a"], &[], 0, false, false, Err(LOST)),
            // Another text than the one on the screen.
            (&["a", "b"], &["a", "x"], 1, false, false, Err(LOST)),
        ];
        for (screen, record, at, forgotten, imported, expected) in cases {
            let found = line_up(&texts(screen), &texts(record), at, forgotten, imported);
            assert_eq!(
                found, expected,
                "{screen:?} {record:?} {at} {forgotten} {imported}"
            );
        }
    }
}
