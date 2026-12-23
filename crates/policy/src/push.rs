//! One `git push` from the sandbox: what it would do, read before anyone is asked.
//!
//! git runs inside the sandbox and is taken for hostile. The proxy holds its request, this
//! module reads the ref updates at the start of the body, and a person sees the [`Push`]
//! that comes out of it: one branch of one listed repository, created at a commit or moved
//! from one commit to another, and the size of what is uploaded. Everything else is refused
//! without asking.
//!
//! Of the client's bytes only the pack goes to GitHub. The ref updates are written from the
//! [`Push`], and GitHub's report is read here and written again for the client. So it does
//! not matter how another reader would have understood either.
//!
//! ```
//! use piecrust_policy::git::{Progress, Request};
//! use piecrust_policy::push::{Outcome, Push};
//! # use piecrust_policy::{Policy, path::PathFlavor};
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # let policy = "git_repositories = ['github.com/owner/name']";
//! # let policy = Policy::parse(policy, PathFlavor::Linux, |_| None).map_err(|e| format!("{e:?}"))?;
//! # let body = b"00810000000000000000000000000000000000000000 \
//! #     9e80398ee0a2b268e1a5d309ad0063926cf797d1 refs/heads/fix\0 report-status side-band-64k0000\
//! #     PACK\0\0\0\x02\0\0\0\0\x02\x9d\x08\x82\x3b\xd8\xa8\xea\xb5\x10\xad\x6a\xc7\x5c\x82\x3c\xfd\x3e\xd3\x1e";
//! let request = Request::read("POST", "/git/Owner/Name.git/git-receive-pack", None, &policy)?;
//! let Request::Push(mut reader) = request else { return Err("not a push".into()) };
//!
//! // The decoded body, in whatever pieces it arrives. An error here is an HTTP error.
//! let mut pieces = body.chunks(64);
//! let (commands, rest) = loop {
//!     let piece = pieces.next().ok_or("the body ended inside the ref updates")?;
//!     match reader.read(piece)? {
//!         Progress::More(next) => reader = next,
//!         Progress::Done(commands, rest) => break (commands, rest),
//!     }
//! };
//! // `None` is git's test before a large push. Answer 200 with an empty body.
//! let commands = commands.ok_or("no ref updates")?;
//!
//! // From here on every refusal is an answer that git shows to its user, with status 200:
//! // `answer.refuse(&refusal.to_string())`.
//! let answer = commands.answer();
//! let mut pack = commands.decide()?;
//! // Store each piece once it was let through.
//! pack.add(rest)?;
//! for piece in pieces {
//!     pack.add(piece)?;
//! }
//! let upload = pack.finish()?;
//!
//! // Show every field of this and write them to the journal.
//! let push: &Push = upload.push();
//! assert_eq!((push.branch().as_str(), push.old_id(), push.pack_bytes()), ("fix", None, 32));
//! // What comes back from the journal can be shown and not sent.
//! assert_eq!(Push::from_fields(push.fields().each_ref().map(String::as_str)).as_ref(), Some(push));
//!
//! // After a no, `answer.refuse("you declined this push")`. A yes is an `Approved` of
//! // `policy::approval`, which comes with the intent on the disk. It fits this push alone.
//! # let approved = approve(push.into())?;
//! let mut sending = upload.send(approved).ok_or("the approval of another push")?;
//! // One POST: this body and then exactly the stored pack.
//! assert_eq!(sending.path, "/owner/name.git/git-receive-pack");
//! assert_eq!(sending.content_length, sending.section.len() as u64 + 32);
//!
//! // GitHub's answer, whatever its status is. If the connection breaks, just finish.
//! sending.report.read(b"002d\x01000eunpack ok\n0016ok refs/heads/fix\n00000000");
//! let (outcome, messages) = sending.report.finish(200);
//! assert_eq!(outcome, Outcome::Succeeded);
//! let body = answer.write(&outcome, &messages);
//! # assert_eq!(body, b"002d\x01000eunpack ok\n0016ok refs/heads/fix\n00000000");
//! # Ok(())
//! # }
//! # use piecrust_policy::approval::{self, Action, Answer, Approved, Effect, Event, UiId, step};
//! # fn approve(push: approval::Push) -> Result<Approved<approval::Push>, Box<dyn std::error::Error>> {
//! #     let policy = Policy::parse("", PathFlavor::Linux, |_| None).map_err(|e| format!("{e:?}"))?;
//! #     let past = piecrust_policy::recovery::read(b"").map_err(|e| format!("{e:?}"))?;
//! #     let mut state = piecrust_policy::recovery::recover(past, &policy);
//! #     let ui = UiId(1);
//! #     let _ = step(&mut state, Event::UiAttached(ui));
//! #     let mut shown = step(&mut state, Event::Submitted(Action::Push(push)));
//! #     let Some(Effect::Show { id, .. }) = shown.pop() else { return Err("not shown".into()) };
//! #     let _ = step(&mut state, Event::Answered { ui, id, answer: Answer::Approve });
//! #     match step(&mut state, Event::IntentRecorded(id)).pop() {
//! #         Some(Effect::StartPush(approved)) => Ok(approved),
//! #         _ => Err("not approved".into()),
//! #     }
//! # }
//! ```
//!
//! A push is not a [`Forward`](crate::git::Forward), and has no address before it is sent:
//!
//! ```compile_fail
//! # fn f(request: piecrust_policy::git::Request) {
//! let piecrust_policy::git::Request::Push(push) = request else { return };
//! let path: String = push.path;
//! # }
//! ```
//!
//! It is sent once, whatever it is sent with:
//!
//! ```compile_fail,E0382
//! # use piecrust_policy::approval::{Approved, Push};
//! # fn f(upload: piecrust_policy::push::Upload, one: Approved<Push>, two: Approved<Push>) {
//! let _ = upload.send(one);
//! let _ = upload.send(two);
//! # }
//! ```
//!
//! An approval is used up by it:
//!
//! ```compile_fail,E0382
//! # use piecrust_policy::approval::{Approved, Push};
//! # use piecrust_policy::push::Upload;
//! # fn f(one: Upload, two: Upload, approved: Approved<Push>) {
//! let _ = one.send(approved);
//! let _ = two.send(approved);
//! # }
//! ```
//!
//! And what is only shown cannot be sent:
//!
//! ```compile_fail,E0599
//! # use piecrust_policy::approval::Approved;
//! # fn f(restored: piecrust_policy::push::Push, approved: Approved<piecrust_policy::approval::Push>) {
//! let _ = restored.send(approved);
//! # }
//! ```
//!
//! # What an approved push still does not say
//!
//! Show the first two next to every question.
//!
//! - **What is uploaded.** The pack can hold data that has nothing to do with the commit:
//!   other files, other histories. No branch leads to them, and git's own server keeps them,
//!   also after it has refused the push, and hands them to whoever knows an object ID. Only
//!   the size is known here.
//! - **Whether commits are lost.** A forced push has the same form as any other; no client
//!   says which one it is. See [`Push::may_drop_commits`].
//! - **What is in the commit.** The object ID fixes the content, and nobody here has looked
//!   at it. The object may not even be in the pack, or not be a commit. git's server accepts
//!   the push if it has the object from elsewhere, a neighbour of the repository included. It
//!   refuses one that it lacks or that is no commit. GitHub's was not tested on any of this.

mod sha1;

use std::collections::BTreeSet;

use crate::approval::{self, Approved};
use crate::file::Repository;
use crate::git::{
    FLUSH, ObjectId, PUSH_CAPABILITIES, Packet, Packets, Progress, Refusal, chomp, is_known,
    object_id, one_line, packet, words,
};
use crate::llm::shown;
use sha1::Sha1;

/// Bytes of the ref updates in front of a pack. git writes about 200 for one branch.
const MAX_SECTION: usize = 32 << 10;
/// Bytes of a full ref name. Longer ones are said to be refused by GitHub ("refs longer than
/// 255 bytes are not allowed"), which its documentation does not mention.
const MAX_REF: usize = 255;
/// Bytes of a report in one packet of the side band: git's longest packet without its
/// length and the number of the band.
const MAX_BAND: usize = 65_520 - 5;
/// Bytes of GitHub's report on one ref, and of the messages beside it. git writes about 50.
const MAX_REPORT: usize = 4 << 10;
const MAX_MESSAGES: usize = 64 << 10;
/// GitHub documents this as the limit of one push.
const MAX_PACK: u64 = 2 << 30;
/// The start of a pack of version 2. git writes no other.
const PACK: &[u8; 8] = b"PACK\0\0\0\x02";
/// Start, number of objects and checksum.
const MIN_PACK: u64 = 8 + 4 + 20;

/// The object ID that stands for "no such branch".
const ZERO: &str = "0000000000000000000000000000000000000000";
const BRANCHES: &str = "refs/heads/";

// ---------------------------------------------------------------------------------------
// The ref updates
// ---------------------------------------------------------------------------------------

/// The name of a branch, without `refs/heads/`. It has one look: whoever sees it knows
/// which branch it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch(String);

impl Branch {
    /// `name` is the end of a ref name that git accepts.
    ///
    /// ASCII and Hangul syllables only. Other scripts have letters that look like these,
    /// letters with two encodings, and letters that turn the text around. Nor may the name
    /// look like something else: an option, `HEAD`, a full ref or an object ID. git itself
    /// makes no branch with one of the first two names, and GitHub documents that it takes
    /// none with one of the last two.
    ///
    /// Nor may it hold what a shell obeys. Scripts paste branch names into commands, those of
    /// a workflow on GitHub among them, and `$` and a quote are enough to write one there.
    fn parse(name: &[u8]) -> Option<Self> {
        let name = std::str::from_utf8(name).ok()?;
        let is_plain =
            |c: char| c.is_ascii() && !"$`'\";|&<>(){}".contains(c) || ('가'..='힣').contains(&c);
        let looks_like_another = name.starts_with('-')
            || name == "HEAD"
            || name.starts_with("refs/")
            || name.len() == ZERO.len() && name.bytes().all(|byte| byte.is_ascii_hexdigit());
        (name.chars().all(is_plain) && !looks_like_another).then(|| Self(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Whether git accepts this as the full name of a ref: `git check-ref-format`, and `refs/`
/// in front.
fn is_ref(name: &[u8]) -> bool {
    let has = |two: &[u8; 2]| name.windows(2).any(|pair| pair == two);
    let forbidden = |byte: &u8| byte.is_ascii_control() || b" ~^:?*[\\".contains(byte);
    name.len() <= MAX_REF
        && name.starts_with(b"refs/")
        && !name.ends_with(b".")
        && !has(b"..")
        && !has(b"@{")
        && !name.iter().any(forbidden)
        && name
            .split(|byte| *byte == b'/')
            .all(|part| !part.is_empty() && !part.starts_with(b".") && !part.ends_with(b".lock"))
}

/// One ref update. An object ID of `None` stands for a ref that is not there.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Command {
    old: Option<ObjectId>,
    new: Option<ObjectId>,
    name: Vec<u8>,
}

impl Command {
    fn parse(line: &[u8]) -> Option<Self> {
        let mut parts = line.splitn(3, |byte| *byte == b' ');
        let old = object_id(parts.next()?)?;
        let new = object_id(parts.next()?)?;
        let name = parts.next().filter(|name| is_ref(name))?.to_vec();
        (old != new).then_some(Self { old, new, name })
    }
}

/// Reads the ref updates at the start of a push. The result does not depend on how the
/// body was cut into pieces.
#[derive(Debug)]
pub struct CommandReader {
    repository: Repository,
    packets: Packets,
    shallow: bool,
    side_band: Option<bool>,
    list: Vec<Command>,
}

impl CommandReader {
    pub(crate) fn new(repository: Repository) -> Self {
        Self {
            repository,
            packets: Packets::new(MAX_SECTION),
            shallow: false,
            side_band: None,
            list: Vec::new(),
        }
    }

    /// Takes the next piece of the decoded body. What is left when it is done is the
    /// beginning of the pack, and so is the rest of the body.
    ///
    /// `None` is a list without commands. git sends one before a large push to see whether
    /// the server answers. It does nothing, and whatever follows it can be dropped.
    pub fn read(
        mut self,
        mut piece: &[u8],
    ) -> Result<Progress<'_, Self, Option<Commands>>, Refusal> {
        while let Some(packet) = self.packets.next(&mut piece)? {
            match packet {
                Packet::Line(line) => self.line(chomp(&line))?,
                Packet::Delimiter => return Err(Refusal::Framing),
                Packet::Flush => {
                    let commands = self.side_band.map(|side_band| Commands {
                        repository: self.repository,
                        shallow: self.shallow,
                        side_band,
                        list: self.list,
                    });
                    return Ok(Progress::Done(commands, piece));
                }
            }
        }
        Ok(Progress::More(self))
    }

    /// The first command carries the capabilities behind a NUL. Shallow lines come before.
    fn line(&mut self, line: &[u8]) -> Result<(), Refusal> {
        let mut command = line;
        if self.side_band.is_none() {
            if let Some(id) = line.strip_prefix(b"shallow ") {
                object_id(id).ok_or(Refusal::Command)?;
                self.shallow = true;
                return Ok(());
            }
            let mut parts = line.splitn(2, |byte| *byte == 0);
            command = parts.next().unwrap_or_default();
            if command == b"push-cert" {
                return Err(Refusal::Signed);
            }
            self.side_band = Some(asks_for_side_band(parts.next().unwrap_or_default())?);
        }
        self.list
            .push(Command::parse(command).ok_or(Refusal::Command)?);
        Ok(())
    }
}

/// Checks the capabilities. All that counts of them later is the form of the answer, and the
/// two forms of the report differ in nothing that is written here.
fn asks_for_side_band(capabilities: &[u8]) -> Result<bool, Refusal> {
    let mut names = BTreeSet::new();
    for word in words(capabilities) {
        let name = word.split(|byte| *byte == b'=').next();
        if !is_known(&PUSH_CAPABILITIES, word) || !names.insert(name) {
            return Err(Refusal::Capability(shown(&String::from_utf8_lossy(word))));
        }
    }
    let asked = |name: &[u8]| names.contains(&Some(name));
    if !asked(b"report-status") && !asked(b"report-status-v2") {
        return Err(Refusal::NoReport);
    }
    Ok(asked(b"side-band-64k"))
}

/// The ref updates of one push, well formed and not yet judged.
#[derive(Debug)]
pub struct Commands {
    repository: Repository,
    shallow: bool,
    side_band: bool,
    /// At least one.
    list: Vec<Command>,
}

impl Commands {
    /// Decides whether the push may be put to the user once its pack is here.
    pub fn decide(self) -> Result<PackReader, Refusal> {
        if self.shallow {
            return Err(Refusal::Shallow);
        }
        let [command] = self.list.as_slice() else {
            return Err(Refusal::Several);
        };
        let new = command.new.ok_or(Refusal::Deletion)?;
        let name = command.name.strip_prefix(BRANCHES.as_bytes());
        let name = name.ok_or(Refusal::NotABranch)?;
        Ok(PackReader {
            push: Push {
                repository: self.repository,
                branch: Branch::parse(name).ok_or(Refusal::BranchName)?,
                old: command.old,
                new,
                pack_bytes: 0,
            },
            head: Vec::new(),
            last: Vec::new(),
            sum: Sha1::new(),
        })
    }

    /// Writes the answers to this push, refusals too.
    pub fn answer(&self) -> Answer {
        Answer {
            side_band: self.side_band,
            names: self.list.iter().map(|c| c.name.clone()).collect(),
        }
    }
}

/// Reads the pack while it arrives.
///
/// It must start like a pack and end with the checksum of everything before. That finds a pack
/// that was cut short or damaged, and bytes that somebody added behind one. It is **no proof
/// of a single pack**: a client that adds bytes can add a new checksum too. git's own server
/// stops at the end of the first pack and does nothing with the rest.
#[derive(Debug)]
#[must_use]
pub struct PackReader {
    push: Push,
    head: Vec<u8>,
    /// The last 20 bytes, which may be the checksum.
    last: Vec<u8>,
    /// Of everything before them.
    sum: Sha1,
}

impl PackReader {
    /// Takes the next piece. Do not keep one that is refused, nor what was kept before it.
    pub fn add(&mut self, piece: &[u8]) -> Result<(), Refusal> {
        self.push.pack_bytes += piece.len() as u64;
        let missing = PACK.len() - self.head.len();
        self.head.extend(piece.iter().take(missing));
        self.check()?;
        self.last.extend_from_slice(piece);
        let last = self.last.split_off(self.last.len().saturating_sub(20));
        self.sum.add(&self.last);
        self.last = last;
        Ok(())
    }

    /// The part of the check that does not need the end.
    fn check(&self) -> Result<(), Refusal> {
        match self.push.pack_bytes {
            ..=MAX_PACK if PACK.starts_with(&self.head) => Ok(()),
            _ => Err(Refusal::Pack),
        }
    }

    /// Call it at the end of the body, and only if the body was complete.
    pub fn finish(self) -> Result<Upload, Refusal> {
        self.check()?;
        let is_whole = self.push.pack_bytes >= MIN_PACK && self.sum.finish()[..] == self.last;
        is_whole.then_some(Upload(self.push)).ok_or(Refusal::Pack)
    }
}

// ---------------------------------------------------------------------------------------
// What a person approves
// ---------------------------------------------------------------------------------------

/// One branch of one repository, created or moved, and the size of the upload. The approval is
/// for this value.
///
/// It is for showing, comparing and recording. What can be sent is the [`Upload`] around it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Push {
    repository: Repository,
    branch: Branch,
    old: Option<ObjectId>,
    new: ObjectId,
    pack_bytes: u64,
}

impl Push {
    pub fn repository(&self) -> &Repository {
        &self.repository
    }

    pub fn branch(&self) -> &Branch {
        &self.branch
    }

    /// Where the branch is now, or `None` if the push creates it.
    pub fn old_id(&self) -> Option<ObjectId> {
        self.old
    }

    /// Where the branch will be.
    pub fn new_id(&self) -> ObjectId {
        self.new
    }

    /// The size of the upload, whatever is in it.
    pub fn pack_bytes(&self) -> u64 {
        self.pack_bytes
    }

    /// Whether commits may disappear from the branch. True for every push that moves one:
    /// a forced push looks like any other, so `true` means "cannot be told". `false` rests on
    /// the server: git's refuses to create a branch that is there. GitHub's was not tested.
    pub fn may_drop_commits(&self) -> bool {
        self.old.is_some()
    }

    /// Every field, for the journal: repository, branch, old and new object ID, bytes of the
    /// pack. None of them holds white space.
    pub fn fields(&self) -> [String; 5] {
        [
            self.repository.to_string(),
            self.branch.as_str().to_owned(),
            self.old.map_or(ZERO.to_owned(), |id| id.to_string()),
            self.new.to_string(),
            self.pack_bytes.to_string(),
        ]
    }

    /// Reads [`fields`](Self::fields) back, and nothing that it could not have written. What
    /// comes out can be shown and compared. Whether the policy still lists the repository is
    /// not asked, so that a push of unknown result does not vanish with a line of the policy.
    pub fn from_fields(fields: [&str; 5]) -> Option<Self> {
        let [repository, branch, old, new, pack_bytes] = fields;
        let name = format!("{BRANCHES}{branch}");
        let push = Self {
            repository: Repository::parse(repository)?,
            branch: Branch::parse(branch.as_bytes()).filter(|_| is_ref(name.as_bytes()))?,
            old: object_id(old.as_bytes())?,
            new: object_id(new.as_bytes())??,
            pack_bytes: pack_bytes.parse().ok()?,
        };
        let is_possible = push.old != Some(push.new)
            && (MIN_PACK..=MAX_PACK).contains(&push.pack_bytes)
            && push.fields() == fields;
        is_possible.then_some(push)
    }
}

/// The part that the approvals keep and compare. The size stays with the [`Upload`] that
/// waits: a journal without it can call a push repeated that differs in size alone.
impl From<&Push> for approval::Push {
    fn from(push: &Push) -> Self {
        let [repository, branch, old, new, _] = push.fields();
        Self {
            repository,
            branch,
            old,
            new,
        }
    }
}

/// A push with a whole pack that can be sent, once.
///
/// **Never send it again**, not even if GitHub's answer got lost. A server refuses the same
/// push as long as the branch is not at [`Push::old_id`], but a branch can come back there, and
/// then the server carries it out a second time.
#[derive(Debug)]
#[must_use]
pub struct Upload(Push);

/// What to send to `https://github.com`: a POST without `Git-Protocol`.
#[derive(Debug)]
#[non_exhaustive]
pub struct Sending {
    pub path: String,
    /// The start of the body. The stored pack follows it at once.
    pub section: Vec<u8>,
    /// Of both.
    pub content_length: u64,
    pub report: ReportReader,
}

impl Upload {
    pub fn push(&self) -> &Push {
        &self.0
    }

    /// What to send now that this very push was approved. `None` if the approval is one of
    /// another push: nothing may be sent then.
    ///
    /// Nothing in it is the client's choice. GitHub is always asked in the same form.
    pub fn send(self, approved: Approved<approval::Push>) -> Option<Sending> {
        let (_, approved) = approved.into_parts();
        if approved != approval::Push::from(&self.0) {
            return None;
        }
        let [_, branch, old, new, _] = self.0.fields();
        let command = format!(
            "{old} {new} {BRANCHES}{branch}\0 report-status side-band-64k quiet \
             object-format=sha1 agent=git/piecrust"
        );
        let section = [&packet(command.as_bytes()), FLUSH].concat();
        Some(Sending {
            path: self.0.repository.path("git-receive-pack"),
            content_length: section.len() as u64 + self.0.pack_bytes,
            section,
            report: ReportReader {
                name: format!("{BRANCHES}{branch}"),
                packets: Packets::new(usize::MAX),
                state: State::Open,
                report: Vec::new(),
                messages: Vec::new(),
            },
        })
    }
}

// ---------------------------------------------------------------------------------------
// GitHub's report
// ---------------------------------------------------------------------------------------

/// What became of a push that was sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The branch is at the new commit.
    Succeeded,
    /// The branch is where it was, for this reason. The upload may still be there.
    Refused(String),
    /// GitHub may have done it or not. Say so, and do not try again.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Open,
    Ended,
    /// Not the answer that was asked for. Nothing in it counts any more.
    Broken,
}

/// Reads GitHub's answer to a push.
///
/// The report is on band 1 and has three packets: `unpack ok`, one line about the branch, and
/// the end. Anything else is [`Outcome::Unknown`]. Band 2 has text for people, in which names
/// that the client chose come up. It goes to the client and is never searched.
#[derive(Debug)]
pub struct ReportReader {
    /// Of the ref.
    name: String,
    packets: Packets,
    state: State,
    report: Vec<u8>,
    messages: Vec<u8>,
}

impl ReportReader {
    /// Takes the next piece of the decoded answer.
    pub fn read(&mut self, mut piece: &[u8]) {
        loop {
            self.state = match (self.state, self.packets.next(&mut piece)) {
                (_, Ok(None)) => return,
                (State::Open, Ok(Some(Packet::Line(line)))) => self.band(&line),
                (State::Open, Ok(Some(Packet::Flush))) => State::Ended,
                (_, Ok(Some(_))) => State::Broken,
                (_, Err(_)) => {
                    self.state = State::Broken;
                    return;
                }
            };
        }
    }

    fn band(&mut self, line: &[u8]) -> State {
        match line.split_first() {
            Some((1, report)) => {
                self.report.extend_from_slice(report);
                if self.report.len() > MAX_REPORT {
                    return State::Broken;
                }
                State::Open
            }
            Some((2, text)) => {
                let left = MAX_MESSAGES - self.messages.len();
                self.messages.extend(text.iter().take(left));
                State::Open
            }
            // Band 3 ends an answer with an error, which may have come before or after.
            _ => State::Broken,
        }
    }

    /// Says what became of the push, once the answer has ended or the connection has. The
    /// second value is GitHub's text for the user, for [`Answer::write`].
    ///
    /// A status is no outcome: git's server answers 200 to a push that it refuses. A status
    /// from 400 to 499 says that the request was not accepted; after any other, nobody knows.
    pub fn finish(self, status: u16) -> (Outcome, Vec<u8>) {
        let outcome = match status {
            200 if self.state == State::Ended && self.packets.is_between() => {
                self.outcome().unwrap_or(Outcome::Unknown)
            }
            400..=499 => Outcome::Refused(format!("GitHub answered with status {status}")),
            _ => Outcome::Unknown,
        };
        (outcome, self.messages)
    }

    fn outcome(&self) -> Option<Outcome> {
        let mut packets = Packets::new(MAX_REPORT);
        let mut rest = self.report.as_slice();
        let mut next = || packets.next(&mut rest).ok().flatten();
        let (Packet::Line(unpack), Packet::Line(line), Packet::Flush) = (next()?, next()?, next()?)
        else {
            return None;
        };
        let unpacked = chomp(&unpack).strip_prefix(b"unpack ")? == b"ok";
        let line = std::str::from_utf8(chomp(&line)).ok()?;
        let (result, line) = line.split_once(' ')?;
        let reason = line.strip_prefix(self.name.as_str())?;
        match (result, reason) {
            _ if !rest.is_empty() => None,
            ("ok", "") if unpacked => Some(Outcome::Succeeded),
            ("ng", reason) => Some(Outcome::Refused(one_line(reason.strip_prefix(' ')?))),
            _ => None,
        }
    }
}

/// The body of the answer to a push whose ref updates could not be read, so that nobody
/// knows which refs to reject. git prints `remote: <reason>` and fails.
pub fn refuse(reason: &str) -> Vec<u8> {
    let line = [&[3], one_line(reason).as_bytes()].concat();
    [&packet(&line), FLUSH].concat()
}

/// Writes the body of every answer to a push, in the form that its client asked for. It goes
/// with status 200 and the type `application/x-git-receive-pack-result`; git loses the reason
/// of any other status.
#[derive(Debug, Clone)]
pub struct Answer {
    side_band: bool,
    /// Of every ref that the client wants to update.
    names: Vec<Vec<u8>>,
}

impl Answer {
    /// Rejects every ref with this reason. git then prints
    /// `! [remote rejected] main -> main (<reason>)`.
    pub fn refuse(&self, reason: &str) -> Vec<u8> {
        self.write(&Outcome::Refused(reason.to_owned()), b"")
    }

    /// A line that git shows at once, to be sent before the answer. Empty if the client did
    /// not ask for the side band.
    pub fn message(&self, text: &str) -> Vec<u8> {
        if !self.side_band {
            return Vec::new();
        }
        packet(&[&[2], one_line(text).as_bytes(), b"\n"].concat())
    }

    /// Reports this outcome, and shows these messages if the client can take them.
    pub fn write(&self, outcome: &Outcome, messages: &[u8]) -> Vec<u8> {
        let (result, reason) = match outcome {
            Outcome::Succeeded => ("ok ", String::new()),
            Outcome::Refused(reason) => ("ng ", format!(" {}", one_line(reason))),
            Outcome::Unknown => (
                "ng ",
                " the result is unknown; look at the branch on GitHub before you push again"
                    .to_owned(),
            ),
        };
        let mut report = packet(b"unpack ok\n");
        for name in &self.names {
            let line = [result.as_bytes(), name, reason.as_bytes(), b"\n"].concat();
            report.extend(packet(&line));
        }
        report.extend_from_slice(FLUSH);
        if !self.side_band {
            return report;
        }
        let band = |number: u8, text: &[u8]| -> Vec<u8> {
            let parts = text.chunks(MAX_BAND);
            parts
                .flat_map(|part| packet(&[&[number], part].concat()))
                .collect()
        };
        [&band(2, messages), &band(1, &report), FLUSH].concat()
    }
}
