//! What the user wants the agent to go on for by itself, run after run. The session process sends
//! the next run and counts them, so nothing inside can begin a goal or make it longer. That it is
//! reached is only what the agent says.

use serde::{Deserialize, Serialize};

use crate::cost::Cost;
use crate::transcript::Text;

/// Runs that a goal can have, and those of one for which the user names no number.
pub const MOST_RUNS: u32 = 100;
pub const USUAL_RUNS: u32 = 20;
/// Bytes of a goal.
pub const MAX_GOAL: usize = 4 << 10;
/// Bytes of what the agent says of it.
const MAX_WHY: usize = 2 << 10;
/// Characters of the goal in a line that shows more than that.
const SHOWN: usize = 60;

/// The state of the extension in which the agent says how it stands: `reached` or `stuck` in the
/// first line, and why in those after it.
pub(crate) const CLAIM: &str = "goal";

/// What a message to the model begins with that starts a run for a goal, and what stands before
/// the words of the user in it.
const HEAD: &str = "[PieCrust goal, run ";
/// What every message of PieCrust that is none of the user begins with. Side questions have it too.
const OURS: &str = "[PieCrust ";
const WORDS: &str = "\n\nThe goal, in the user's words:\n";
const ABOUT: &str = "PieCrust sends this message, not the user. The user has set a goal, and you \
get the next run by yourself until it is reached or the runs are used up.
- Look at what is done already, then do the next part of it.
- Before you say that it is reached, check it with what is there: run the tests, read the files.
- When it is reached, call goal_report with \"reached\" and what shows it. When you cannot go on \
without the user, call it with \"stuck\" and what you need. Do not call it otherwise.
- A goal is no permission. Pushes, new hosts and host commands are still approved one by one.";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Goal {
    text: Text,
    most: u32,
    /// Those that have begun.
    runs: u32,
    /// What the agent has said since the user said something last.
    claim: Option<Claim>,
    /// Why the last answer came to nothing.
    failed: Option<Text>,
    /// Since the last run began, another request held what was left of the limit.
    crowded: bool,
    /// The last run took the place of one that came to nothing for that.
    again: bool,
    /// The number of the message that began the last run, until it is answered.
    pub(crate) sent: Option<u64>,
    /// Why it does not go on.
    over: Option<Over>,
}

/// It comes from inside, and nobody has checked it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claim {
    /// Or the agent cannot go on without the user.
    pub reached: bool,
    pub why: Text,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Over {
    /// The agent said so. [`Goal::claim`] has what it said.
    Claimed,
    /// The user stopped the work.
    Stopped,
    /// The user ended the goal and let the run go on.
    Ended,
    /// All its runs are used up.
    Runs,
    /// The limit of the costs holds requests back.
    Cost,
    /// [`Goal::failed`] says why.
    Failed,
    /// The user wants a plan.
    Plans,
    /// The session was closed.
    Closed,
}

/// What follows when the session rests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Run,
    End(Over),
}

impl Goal {
    /// `None` for one that is empty or too long, or has no runs or too many.
    pub(crate) fn new(text: &str, most: u32) -> Option<Self> {
        let fits = Self::fits(text) && (1..=MOST_RUNS).contains(&most);
        fits.then(|| Self {
            text: Text::new(text.trim()),
            most,
            runs: 0,
            claim: None,
            failed: None,
            crowded: false,
            again: false,
            sent: None,
            over: None,
        })
    }

    /// Whether this can be a goal.
    pub fn fits(text: &str) -> bool {
        (1..=MAX_GOAL).contains(&text.trim().len())
    }

    /// The words of the user.
    pub fn text(&self) -> &Text {
        &self.text
    }

    pub fn most(&self) -> u32 {
        self.most
    }

    pub fn runs(&self) -> u32 {
        self.runs
    }

    pub fn over(&self) -> Option<Over> {
        self.over
    }

    pub fn goes(&self) -> bool {
        self.over.is_none()
    }

    pub fn claim(&self) -> Option<&Claim> {
        self.claim.as_ref()
    }

    /// What the harness said of the last answer. It comes from inside.
    pub fn failed(&self) -> Option<&Text> {
        self.failed.as_ref()
    }

    /// What follows of it alone, once nothing runs. `None` if it is over, or waits until another
    /// request no longer holds what is left of the limit.
    pub(crate) fn next(&self, cost: &Cost) -> Option<Next> {
        if self.over.is_some() {
            return None;
        }
        let used_up = self.runs >= self.most;
        Some(match self.failed.is_some() {
            _ if self.claim.is_some() => Next::End(Over::Claimed),
            _ if cost.holds_back() => Next::End(Over::Cost),
            true if !self.crowded => Next::End(Over::Failed),
            true if used_up => Next::End(Over::Cost),
            true if cost.held > 0 => return None,
            // Nobody was in the way of that one any more.
            true if self.again => Next::End(Over::Cost),
            false if used_up => Next::End(Over::Runs),
            _ => Next::Run,
        })
    }

    /// The first reason stays.
    pub(crate) fn end(&mut self, why: Over) {
        self.over.get_or_insert(why);
    }

    /// Begins the next run. Returns the message for it.
    pub(crate) fn begin(&mut self) -> String {
        self.runs += 1;
        self.again = self.failed.take().is_some();
        self.crowded = false;
        let (run, most, text) = (self.runs, self.most, self.text.as_str());
        format!("{HEAD}{run} of {most}]\n{ABOUT}{WORDS}{text}")
    }

    /// What the extension said. One that no run of this goal can have said counts for nothing.
    pub(crate) fn claimed(&mut self, said: &str) {
        let (state, why) = said.split_once('\n').unwrap_or((said, ""));
        let reached = match state {
            "reached" => true,
            "stuck" => false,
            _ => return,
        };
        if self.goes() && self.runs > 0 {
            let why = short(why);
            self.claim = Some(Claim { reached, why });
        }
    }

    /// The user has said something, so what the agent said before is out of date.
    pub(crate) fn spoken_to(&mut self) {
        if self.goes() {
            self.claim = None;
        }
    }

    /// Whether another request holds what is left of the limit.
    pub(crate) fn crowded(&mut self, is: bool) {
        self.crowded = is;
    }

    /// How the last answer ended.
    pub(crate) fn answered(&mut self, failed: Option<&str>) {
        if self.goes() {
            self.failed = failed.map(short);
        }
    }

    /// How it stands, in a few words. What the agent said is told as that.
    pub fn state(&self) -> String {
        match self.why_over() {
            Some(why) => format!("{why} ({})", self.count()),
            None => self.count(),
        }
    }

    /// How many runs there were, and may be.
    pub fn count(&self) -> String {
        match (self.runs, self.over) {
            (0, None) => format!("곧 시작합니다. 실행 {}번까지", self.most),
            _ => format!("실행 {}/{}", self.runs, self.most),
        }
    }

    /// Why it does not go on.
    pub fn why_over(&self) -> Option<&'static str> {
        Some(match self.over? {
            Over::Claimed if self.claim.as_ref().is_some_and(|claim| claim.reached) => {
                "에이전트가 이루었다고 말했습니다. 확인한 것은 아닙니다"
            }
            Over::Claimed => "에이전트가 사용자 없이는 더 못 한다고 말했습니다",
            Over::Stopped => "중단했습니다",
            Over::Ended => "사용자가 끝냈습니다",
            Over::Runs => "정한 횟수를 다 썼습니다",
            Over::Cost => "비용 때문에 멈췄습니다. 비용 패널에서 까닭을 볼 수 있습니다",
            Over::Failed => "모델의 답을 받지 못해 멈췄습니다",
            Over::Plans => "계획 모드를 켜서 끝났습니다",
            Over::Closed => "세션이 닫혀 끝났습니다",
        })
    }

    /// The same with the goal itself, in one line.
    pub fn line(&self) -> String {
        format!("{} · {}", self.named(), self.state())
    }

    /// The beginning of the goal, after the word for it.
    pub fn named(&self) -> String {
        let text = self.text.as_str();
        let first = text.lines().next().unwrap_or_default();
        let mut shown: String = first.chars().take(SHOWN).collect();
        if shown.len() < text.len() {
            shown.push('…');
        }
        let word = if self.goes() {
            "목표"
        } else {
            "끝난 목표"
        };
        format!("{word}: {shown}")
    }
}

fn short(why: &str) -> Text {
    let end = why.floor_char_boundary(MAX_WHY);
    Text::new(why.get(..end).unwrap_or_default())
}

/// What goes to the harness for words that somebody wrote or pasted. The extension knows a message
/// of ours by its very beginning alone, and then asks no hook of the user about it. A line break in
/// front leaves the words as they are and is no such beginning.
pub(crate) fn not_ours(words: String) -> String {
    if words.starts_with(OURS) {
        format!("\n{words}")
    } else {
        words
    }
}

/// Reads a message that began a run for a goal: which run it is, and the words of the user. Code
/// inside can write one too.
pub fn read(message: &str) -> Option<(u32, &str)> {
    let (run, rest) = message.strip_prefix(HEAD)?.split_once(" of ")?;
    let (_, text) = rest.split_once(WORDS)?;
    Some((run.parse().ok()?, text))
}
