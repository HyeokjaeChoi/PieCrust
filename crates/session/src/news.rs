//! What became of the approvals, as lines of PieCrust's own in the conversation. They are part of
//! the session, so every UI shows the same ones, also a UI that comes later.

use std::collections::BTreeMap;

use piecrust_boundary::approvals::{Approvals, Ending, Event, RequestId, Ui, What};
use piecrust_core::{Item, Session};

pub(crate) struct News {
    approvals: Approvals,
    /// Listens like a UI that never answers. `None` once the approvals are over.
    ui: Option<Ui>,
    asked: BTreeMap<RequestId, What>,
    /// The unknown results that the conversation has. Every process of a session is told of them
    /// again.
    known: Vec<String>,
}

impl News {
    /// Attached before anything can be asked, so it knows every question.
    pub(crate) async fn new(approvals: Approvals, session: &Session) -> Self {
        let announced = |(_, item): (_, &Item)| match item {
            Item::Announcement(line) => Some(line.as_str().to_owned()),
            _ => None,
        };
        Self {
            known: session.transcript().iter().filter_map(announced).collect(),
            ui: Some(approvals.attach().await),
            approvals,
            asked: BTreeMap::new(),
        }
    }

    /// The next lines, often none. `None`, once, if nothing can be approved any more. It may be
    /// dropped anywhere.
    pub(crate) async fn next(&mut self) -> Option<Vec<String>> {
        let Some(ui) = &mut self.ui else {
            return std::future::pending().await;
        };
        match ui.next().await {
            Some(event) => Some(self.lines(event)),
            None if self.approvals.are_over() => {
                self.ui = None;
                None
            }
            // It was cut because the loop was busy for long.
            None => {
                self.ui = Some(self.approvals.attach().await);
                Some(Vec::new())
            }
        }
    }

    fn lines(&mut self, event: Event) -> Vec<String> {
        let line = match event {
            Event::Unknown(actions) => {
                let line = |(_, what)| ended(&Some(what), &Ending::Unknown);
                let mut known = self.known.clone();
                let mut lines: Vec<String> = actions.into_iter().map(line).collect();
                // The same action may be in it twice.
                lines.retain(|line| {
                    let at = known.iter().position(|known| known == line);
                    at.map(|at| known.swap_remove(at)).is_none()
                });
                self.known.extend_from_slice(&lines);
                return lines;
            }
            Event::Asked(question) => {
                self.asked.insert(question.id, question.what);
                return Vec::new();
            }
            // It may run for long, and the others are over at once.
            Event::Approved(id) => match self.asked.get(&id) {
                Some(what @ What::Command { .. }) => format!(
                    "승인함 · {}. 샌드박스 밖에서 시작합니다. 시간 제한이 없으니, 멈추려면 작업을 \
                     중단하세요.",
                    what.in_short()
                ),
                _ => return Vec::new(),
            },
            Event::NotCounted(_) | Event::Over => return Vec::new(),
            Event::Ended { id, ending } => {
                let line = ended(&self.asked.remove(&id), &ending);
                if ending == Ending::Unknown {
                    self.known.push(line.clone());
                }
                line
            }
            Event::TooLate(id) => format!(
                "이미 시작해서 멈출 수 없음 · {}. 끝나면 결과를 알립니다.",
                name(self.asked.get(&id))
            ),
            Event::Stopping(id) => format!(
                "끝내는 중 · {}. 길면 15초쯤 걸립니다.",
                name(self.asked.get(&id))
            ),
            Event::CannotRecord(why) => format!(
                "승인을 디스크에 기록할 수 없어서 지금은 아무것도 승인할 수 없습니다: {why}"
            ),
            Event::Records => "승인을 다시 기록할 수 있습니다.".to_owned(),
        };
        vec![line]
    }
}

/// One that waited behind another was never shown.
fn name(what: Option<&What>) -> String {
    what.map_or_else(|| "아직 묻지 않은 요청".to_owned(), What::in_short)
}

fn ended(what: &Option<What>, ending: &Ending) -> String {
    let (did, did_not) = match what {
        Some(What::Push { .. } | What::McpCall { .. }) => ("보냈습니다", "보내지 않았습니다"),
        Some(What::Host(_)) => ("이 세션이 끝날 때까지 열어 둡니다", "열지 않았습니다"),
        Some(What::Command { .. }) | None => ("실행했습니다", "실행하지 않았습니다"),
    };
    let what = name(what.as_ref());
    match ending {
        Ending::Refused => format!("거부함 · {what}. {did_not}."),
        Ending::Expired => format!("만료됨 · {what}. 제때 답이 없어 {did_not}."),
        Ending::Aborted => format!("중단됨 · {what}. {did_not}."),
        Ending::Left => format!("요청이 사라짐 · {what}. 기다리던 쪽이 먼저 끝나 {did_not}."),
        Ending::NotRecorded => {
            format!("승인했지만 취소됨 · {what}. 승인을 디스크에 기록할 수 없어 {did_not}.")
        }
        Ending::Done => format!("승인함 · {what}. {did}."),
        Ending::Failed(why) => format!("승인했지만 실패함 · {what}: {why}"),
        Ending::AbortedRunning => {
            format!("승인했고 도중에 끝냄 · {what}. 작업을 멈춰서 실행 중인 것을 끝냈습니다.")
        }
        Ending::LeftRunning => {
            format!("승인했고 도중에 끝냄 · {what}. 부탁한 쪽이 사라져 실행 중인 것을 끝냈습니다.")
        }
        Ending::Unknown => {
            format!("결과 알 수 없음 · {what}. 실행됐을 수 있고, 다시 하지 않습니다.")
        }
    }
}
