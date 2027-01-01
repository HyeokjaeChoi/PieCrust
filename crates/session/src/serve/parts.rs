//! The parts that a session starts when the user has pressed for it (ADR 0025). The process of the
//! lead makes them as kept sessions, none of which runs. Opening one starts it, and its own process
//! sends the text.
//!
//! The titles and texts may come from inside. All else is known out here: the folder, the commit,
//! the model, what goes along with it and the share of the limit.

use std::hash::{BuildHasher, RandomState};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use piecrust_boundary::apart::{self, Apart};
use piecrust_boundary::index::{self, About, Held, Part as Membership};
use piecrust_boundary::{Commits, Division, Programs};
use piecrust_core::{Session, Text};
use piecrust_protocol::git::Place;
use piecrust_protocol::parts::{Look, MAX_PARTS, Made, Part, StartParts, check, key};
use piecrust_protocol::{Places, SessionId};

use super::branch::rests;
use crate::Handle;
use crate::asks::{LOOK_TIME, beside};
use crate::uis::{now, shown_prompt};

const WORKS: &str = "에이전트가 일하는 중에는 파트를 시작할 수 없습니다. 멈추거나 끝난 뒤에 하세요";
const PLANS: &str = "계획 모드에서는 파트를 시작할 수 없습니다. 계획 모드를 끈 뒤에 하세요";
const APART: &str =
    "전용 폴더에서 일하는 세션은 파트를 시작할 수 없습니다. 원래 폴더의 세션에서 하세요";
const NOT_OUT: &str = "이 세션의 커밋이 아직 저장소로 나오지 않아, 파트에 없을 커밋이 있습니다. git \
                       패널을 확인하고 다시 하세요";
const NO_MODEL: &str = "이 세션의 모델을 아직 모릅니다. 모델을 고른 뒤에 하세요";
const UNKEPT: &str = "비용을 디스크에 적지 못해 파트를 시작할 수 없습니다. 디스크에 빈 곳이 있는지 \
                      확인하세요";
const COSTS: &str = "이 세션의 비용 한도와 고른 모델을 확인하지 못해 파트를 만들지 않았습니다. 다시 \
                     하세요";

/// What a session needs to start parts.
#[derive(Debug, Clone)]
pub(crate) struct Team {
    pub(crate) programs: Programs,
    pub(crate) division: Division,
    /// Held while parts are looked at or made, so that two presses make one team.
    pub(crate) alone: Arc<Mutex<()>>,
}

/// The session that starts them, and what of it was read before.
struct Lead {
    places: Places,
    own: SessionId,
    team: Team,
    session: Session,
    commits: Commits,
}

/// A part that can be made: its id, its folder and what that is made from.
type Planned = (SessionId, PathBuf, Apart);

impl Handle {
    pub(crate) async fn parts(&self, parts: &[Part]) -> Result<Box<Look>, Text> {
        let (lead, parts) = (self.lead().await?, parts.to_vec());
        beside(move || {
            let team = lead.team.clone();
            let _alone = team.alone.lock().unwrap_or_else(PoisonError::into_inner);
            let made = lead.made(&parts)?;
            Ok(Box::new(lead.look(&made)?.0))
        })
        .await
    }

    pub(crate) async fn start_parts(&self, asked: &StartParts) -> Result<Box<Made>, Text> {
        let (lead, asked) = (self.lead().await?, asked.clone());
        beside(move || {
            let team = lead.team.clone();
            let _alone = team.alone.lock().unwrap_or_else(PoisonError::into_inner);
            lead.start(&asked).map(Box::new)
        })
        .await
    }

    async fn lead(&self) -> Result<Lead, Text> {
        // A choice of the model that was sent before this holds in the parts too.
        self.decided().await;
        let (Some((places, own)), Some(team)) = (self.kept.clone(), self.team.clone()) else {
            return Err(Text::new(
                "저장하지 않는 세션에서는 파트를 시작할 수 없습니다",
            ));
        };
        Ok(Lead {
            places,
            own,
            team,
            session: self.session.borrow().clone(),
            commits: self.commits.clone().map_err(|why| Text::new(&why))?,
        })
    }
}

impl Lead {
    /// The session of each part that is there already, by its place. Refuses what nobody may start.
    fn made(&self, parts: &[Part]) -> Result<Vec<Option<SessionId>>, String> {
        check(parts)?;
        // Not from inside, and not from the tool that such a session does not have.
        if self.about()?.apart.is_some() {
            return Err(APART.to_owned());
        }
        let proposal = key(parts);
        let listed = index::list(&self.places).map_err(|refusal| refusal.to_string())?;
        let made = |place: usize| {
            let mut listed = listed.iter();
            let found = listed.find(|entry| {
                entry.part.as_ref().is_some_and(|part| {
                    part.lead == self.own
                        && part.proposal == proposal
                        && usize::from(part.place) == place
                })
            });
            found.map(|entry| entry.id.clone())
        };
        Ok((0..parts.len()).map(made).collect())
    }

    fn about(&self) -> Result<About, String> {
        let about = index::about(&self.places, &self.own);
        about.ok_or_else(|| "이 세션의 정보를 읽지 못했습니다".to_owned())
    }

    /// What a start means now, and the parts that it would make. An error is why there is none.
    fn look(&self, made: &[Option<SessionId>]) -> Result<(Look, Vec<Planned>), String> {
        let places = (0..).zip(made).filter(|(_, made)| made.is_none());
        let missing: Vec<u8> = places.map(|(place, _)| place).collect();
        if missing.is_empty() {
            return Ok((Look::default(), Vec::new()));
        }
        if !rests(&self.session) {
            return Err(WORKS.to_owned());
        }
        if self.session.plans() {
            return Err(PLANS.to_owned());
        }
        let git = self.commits.git(Vec::new(), LOOK_TIME)?;
        let is_inside = |place: &Place| matches!(place, Place::Session);
        if git.stuck.is_some() || git.commits.iter().any(|commit| is_inside(&commit.place)) {
            return Err(NOT_OUT.to_owned());
        }
        let cost = self.session.cost();
        if cost.unkept {
            return Err(UNKEPT.to_owned());
        }
        let about = self.about()?;
        let model = about.choice.model.as_ref().ok_or(NO_MODEL)?;
        let share = self.team.division.share(missing.len() as u64)?;
        let ids: Vec<SessionId> = missing
            .iter()
            .map(|_| SessionId::new(RandomState::new().hash_one(0_u8)))
            .collect();
        let programs = &self.team.programs;
        // All begin at the commit that is read here, once.
        let planned = apart::plan_all(&self.places, &ids, &about.workspace, programs)?;
        let scratch = self.places.sessions().join(self.own.as_str());
        let uncommitted =
            apart::uncommitted(&self.places, &about.workspace, programs, &scratch).ok();
        let commit = planned.first().map(|(_, apart)| apart.start.as_str());
        let look = Look {
            commit: Text::new(commit.unwrap_or_default()),
            uncommitted,
            model: Text::new(model),
            effort: about.choice.effort,
            fast: cost.fast.clone(),
            fallbacks: cost.fallbacks.clone(),
            advice: cost.advice,
            share,
            missing,
        };
        let planned = ids.into_iter().zip(planned);
        let planned = planned.map(|(id, (folder, apart))| (id, folder, apart));
        Ok((look, planned.collect()))
    }

    fn start(&self, asked: &StartParts) -> Result<Made, String> {
        let mut made = self.made(&asked.parts)?;
        // Another UI was first, or this one asks again.
        if let Some(all) = made.iter().cloned().collect() {
            return Ok(Made::Sessions(all));
        }
        let (look, planned) = self.look(&made)?;
        if !look.is_what_was(&asked.shown) {
            return Ok(Made::Changed(look));
        }
        let proposal = key(&asked.parts);
        // Until all are there nobody else opens one.
        let mut held: Vec<Held> = Vec::with_capacity(MAX_PARTS);
        for (place, planned) in look.missing.iter().zip(planned) {
            let part = asked.parts.get(usize::from(*place));
            let part = part.ok_or("파트를 찾지 못했습니다")?;
            let id = planned.0.clone();
            let membership = Membership {
                lead: self.own.clone(),
                proposal: proposal.clone(),
                place: *place,
                task: Some(part.text.as_str().to_owned()),
            };
            match self.make(part, membership, planned, &look) {
                Ok(one) => held.push(one),
                Err(why) => {
                    // No part has started, so nothing of their shares is spent.
                    for one in &held {
                        self.unmake(one, look.share);
                    }
                    return Err(why);
                }
            }
            if let Some(made) = made.get_mut(usize::from(*place)) {
                *made = Some(id);
            }
        }
        Ok(Made::Sessions(made.into_iter().flatten().collect()))
    }

    /// Makes one part, or leaves nothing of it. Its share is out of the limit of the lead, on the
    /// disk, before anything of the part is there: whoever is killed in between has counted too
    /// much and not too little.
    fn make(
        &self,
        part: &Part,
        membership: Membership,
        (id, folder, apart): Planned,
        look: &Look,
    ) -> Result<Held, String> {
        if let Some(share) = look.share {
            self.team.division.give(share)?;
        }
        let held = index::hold(&self.places, &id).map_err(|refusal| refusal.to_string());
        let held =
            held.and_then(|held| held.ok_or("세션의 ID가 이미 있습니다. 다시 하세요".to_owned()));
        // Nothing was written.
        let held = held.inspect_err(|_| self.take_back(look.share))?;
        let kept = self.keep(&held, part, membership, (folder, apart), look);
        kept.inspect_err(|_| self.unmake(&held, look.share))?;
        Ok(held)
    }

    /// A part that stays in the list can be opened and spends its share, so the lead does not get
    /// that back.
    fn unmake(&self, held: &Held, share: Option<u64>) {
        if held.unmake() {
            self.take_back(share);
        }
    }

    fn keep(
        &self,
        held: &Held,
        part: &Part,
        membership: Membership,
        (workspace, apart): (PathBuf, Apart),
        look: &Look,
    ) -> Result<(), String> {
        let about = self.about()?;
        let begins = held.begin_share(&self.places, &self.own, look.share);
        // What was written aside may not be on the disk yet, or another choice by now.
        let is_shown = begins.is_ok_and(|begins| {
            begins.fast == look.fast
                && begins.fallbacks == look.fallbacks
                && begins.advice == look.advice
        });
        let model = about.choice.model.as_deref().map(Text::new);
        if !is_shown || model.as_ref() != Some(&look.model) || about.choice.effort != look.effort {
            return Err(COSTS.to_owned());
        }
        let about = About {
            workspace,
            first_prompt: shown_prompt(part.text.as_str()),
            last_used: now(),
            directory: None,
            choice: about.choice,
            approvals: 0,
            from: None,
            apart: Some(apart),
            part: Some(membership),
        };
        // about.json last: from then on the list has it.
        let written = held
            .write_name(part.title.as_str())
            .and_then(|()| held.write_about_on_disk(&about));
        written.map_err(|error| format!("파트를 저장하지 못했습니다: {error}"))
    }

    fn take_back(&self, share: Option<u64>) {
        if let Some(share) = share {
            self.team.division.take_back(share);
        }
    }
}
