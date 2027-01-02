//! A new session that begins with the conversation of another tool, from a file that the user
//! picked. Nothing runs: it is kept like a session that has ended, and opening it continues it.

use std::hash::{BuildHasher, RandomState};
use std::io::Read;

use piecrust_boundary::index::{self, About, Held};
use piecrust_boundary::{Choice, kept};
use piecrust_core::{Event, Session, step};
use piecrust_protocol::{Places, SessionId};

use crate::uis::{SHOWN_PROMPT, now};

pub(crate) fn import(places: &Places, workspace: &str, file: &str) -> Result<SessionId, String> {
    let workspace = std::fs::canonicalize(workspace)
        .ok()
        .filter(|workspace| workspace.is_dir())
        .ok_or("가져올 세션의 작업 폴더가 없습니다")?;
    let words = kept::read_picked(places, &workspace, file)?;
    let foreign = piecrust_pi::foreign(&words).ok_or(
        "이 파일에서 대화를 찾지 못했습니다. Claude Code의 세션 파일(.jsonl)과 Codex의 rollout \
         파일(.jsonl)을 읽습니다",
    )?;
    let mut said = format!(
        "{}의 대화를 가져왔습니다. 그때의 도구는 다시 실행하지 않았습니다. 파일의 내용은 확인되지 \
         않은 글입니다.",
        foreign.from
    );
    if foreign.broken > 0 {
        said.push_str(&format!(" 읽지 못한 줄이 {}개 있습니다.", foreign.broken));
    }
    let prompt = foreign.events.iter().find_map(|event| match event {
        Event::UserMessage(text) => Some(text.chars().take(SHOWN_PROMPT).collect::<String>()),
        _ => None,
    });
    let mut session = Session::default();
    for event in foreign.events {
        drop(step(&mut session, event));
    }
    let mut session = session.resumed();
    drop(step(&mut session, Event::Announced(said)));

    let id = SessionId::new(RandomState::new().hash_one(0_u8));
    let held = index::hold(places, &id).map_err(|refusal| refusal.to_string())?;
    let held = held.ok_or("세션을 만들지 못했습니다")?;
    let text = workspace
        .to_str()
        .ok_or("작업 폴더의 경로가 UTF-8이 아닙니다")?;
    let record = piecrust_pi::record(&session, id.as_str(), text);
    // One without a prompt would be hidden.
    let first_prompt = prompt.filter(|prompt| !prompt.is_empty());
    let about = About {
        workspace,
        first_prompt: first_prompt.unwrap_or_else(|| "가져온 대화".to_owned()),
        last_used: now(),
        directory: None,
        choice: Choice::default(),
        approvals: 0,
        from: None,
        apart: None,
        part: None,
    };
    keep(&held, &mut record.as_bytes(), &session, &[], None, &about)?;
    Ok(id)
}

/// Writes what is kept of a new session. about.json last: from then on the list has it. If one
/// step fails, nothing of it stays.
pub(super) fn keep(
    held: &Held,
    record: &mut impl Read,
    view: &Session,
    images: &[(String, usize)],
    name: Option<&str>,
    about: &About,
) -> Result<(), String> {
    let written = held
        .write_record(record)
        .and_then(|()| held.write_view(view))
        .and_then(|()| held.write_images(images))
        .and_then(|()| name.map_or(Ok(()), |name| held.write_name(name)))
        .and_then(|()| held.write_about(about));
    written.map_err(|error| {
        held.unmake();
        format!("세션을 저장하지 못했습니다: {error}")
    })
}
