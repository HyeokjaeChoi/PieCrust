//! One `git push` from the sandbox: what it would do, read before anyone is asked.
//!
//! git runs inside the sandbox and is taken for hostile. The proxy holds its request, this
//! module reads the ref updates at the start of the body, and a person sees the [`Push`]
//! that comes out of it: one branch of one listed repository, created at a commit or moved
//! from one commit to another. Everything else is refused without asking.
//!
//! What goes to GitHub after the approval is written from the [`Push`] and not copied. So
//! it does not matter how another reader would have understood the client's bytes.
//!
//! ```
//! use piecrust_policy::push::{CommandReader, Progress, Request, check_pack};
//! # use piecrust_policy::{Policy, path::PathFlavor};
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # let policy = "git_repositories = ['github.com/owner/name']";
//! # let policy = Policy::parse(policy, PathFlavor::Linux, |_| None).map_err(|e| format!("{e:?}"))?;
//! # let body = b"00810000000000000000000000000000000000000000 \
//! #     9e80398ee0a2b268e1a5d309ad0063926cf797d1 refs/heads/fix\0 report-status side-band-64k0000PACK...";
//!
//! // The request line says whether the credential may be used at all.
//! let request = Request::read("POST", "/git/Owner/Name.git/git-receive-pack", &policy)?;
//! assert_eq!(request.upstream(), "/owner/name.git/git-receive-pack");
//!
//! // The decoded body, in whatever pieces it arrives. An error here is an HTTP error.
//! let mut reader = CommandReader::default();
//! let mut pieces = body.chunks(64);
//! let (commands, pack) = loop {
//!     let piece = pieces.next().ok_or("the body ended inside the command list")?;
//!     match reader.read(piece)? {
//!         Progress::More(next) => reader = next,
//!         Progress::Done(commands, pack) => break (commands, pack),
//!     }
//! };
//! assert_eq!(pack, b"PACK..."); // What is left of this piece. Later ones belong to the pack too.
//!
//! // `None` is git's test before a large push. Answer 200 with an empty body.
//! let commands = commands.ok_or("no commands")?;
//! // From here on a refusal is an answer with status 200 that git shows to its user.
//! let push = commands.decide(request.repository());
//! let push = push.map_err(|refusal| { commands.refuse(&refusal.to_string()); refusal })?;
//!
//! // Store the pack and count it. Then show the user every field of `push`.
//! check_pack(4096)?;
//! assert_eq!((push.branch().as_str(), push.old_id()), ("fix", None));
//!
//! // After a no, `commands.refuse("you declined this push")`. After a yes, a new request
//! // whose body is this and then exactly the stored pack:
//! let section = push.command_section(commands.answer());
//! # assert!(section.ends_with(b" report-status side-band-64k object-format=sha1 agent=git/piecrust0000"));
//! # Ok(())
//! # }
//! ```
//!
//! # What an approved push still does not say
//!
//! - **Whether commits are lost.** A forced push has the same form as any other; no client
//!   says which one it is. See [`Push::may_drop_commits`].
//! - **What is in the commit.** The object ID fixes the content, and GitHub refuses a pack
//!   that lacks it. Nobody here has looked at it.
//! - **What else is in the pack.** Objects that the commit does not need reach GitHub too,
//!   where no branch leads to them.

use std::collections::BTreeSet;
use std::fmt;

use crate::Policy;
use crate::file::Repository;
use crate::llm::shown;

/// What a path of this module starts with. git in the sandbox is told to use
/// `http://127.0.0.1:<port>/git/` instead of `https://github.com/`.
pub const PREFIX: &str = "/git/";

/// Bytes of the ref updates in front of a pack, and of the head of GitHub's ref list. git
/// writes about 200 for a push of one branch.
const MAX_SECTION: usize = 32 << 10;
/// Bytes of a full ref name. GitHub refuses a longer one.
const MAX_REF: usize = 255;
/// Characters of a reason that git shows next to the ref.
const MAX_REASON: usize = 200;
/// Bytes of a report in one packet of the side band: git's longest packet without its
/// length and the number of the band.
const MAX_BAND: usize = 65_520 - 5;
/// Header and checksum, which even a pack without objects has.
const MIN_PACK: u64 = 12 + 20;
/// GitHub takes no larger push.
const MAX_PACK: u64 = 2 << 30;

/// The packet that ends a list.
const FLUSH: &[u8] = b"0000";
/// The object ID that stands for "no such branch".
const ZERO: &str = "0000000000000000000000000000000000000000";
const BRANCHES: &str = "refs/heads/";

/// Why a push is not put to the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Not one of git's four requests.
    Request,
    /// The policy does not list this repository.
    Repository(String),
    /// Not cut into packets as git does it.
    Framing,
    /// The ref updates take more than 32 KiB.
    TooLong,
    /// Not `<old object ID> <new object ID> <ref>` with SHA-1 IDs and a ref name that git
    /// accepts, or an update that changes nothing.
    Command,
    /// A signed push. The signature covers the client's own request and not the new one.
    Signed,
    /// A capability that is unknown, given twice, or changes what the push does. That
    /// covers push options and SHA-256 repositories.
    Capability(String),
    /// The client asked for no report, so a refusal could not reach its user.
    NoReport,
    /// A push from a shallow clone.
    Shallow,
    Several,
    Deletion,
    /// A tag, or a ref in another namespace.
    NotABranch,
    /// git accepts the name, but a person could read it as another one.
    BranchName,
    /// No pack behind the ref updates, or one beyond GitHub's limit.
    Pack,
    /// GitHub's answer is not a list of refs. Not the client's fault.
    Offer,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Request => "only git fetch and git push over smart HTTP are forwarded",
            Self::Repository(name) => {
                return write!(f, "the policy of this session does not list {name}");
            }
            Self::Framing => "the push is not in git's packet format",
            Self::TooLong => "the push updates too many refs",
            Self::Command => "the push has a ref update that is malformed or changes nothing",
            Self::Signed => "signed pushes are not forwarded",
            Self::Capability(name) => {
                return write!(f, "the push asks for '{name}', which is not forwarded");
            }
            Self::NoReport => "the client does not ask for a status report",
            Self::Shallow => {
                "a push from a shallow clone is not forwarded; run git fetch --unshallow first"
            }
            Self::Several => "push one branch at a time",
            Self::Deletion => "branches are not deleted from here",
            Self::NotABranch => "only branches are pushed, no tags or other refs",
            Self::BranchName => {
                "this branch name could be misread; use ASCII or Hangul letters and no name \
                 that starts with '-' or 'refs/' or looks like a commit"
            }
            Self::Pack => "the push has no pack, or one larger than 2 GiB",
            Self::Offer => "GitHub did not answer with a list of refs",
        })
    }
}

impl std::error::Error for Refusal {}

// ---------------------------------------------------------------------------------------
// The request line
// ---------------------------------------------------------------------------------------

/// git's requests over smart HTTP. Everything else that a git server offers is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    /// Asks for the refs before a fetch.
    FetchRefs,
    /// Not limited further: the policy lists the repository, so all of it may be read.
    Fetch,
    /// Asks for the refs before a push. The answer goes through an [`OfferReader`].
    PushRefs,
    /// Carries a push. The body goes through a [`CommandReader`].
    Push,
}

impl Operation {
    const ALL: [Self; 4] = [Self::FetchRefs, Self::Fetch, Self::PushRefs, Self::Push];

    /// The method, and what follows the repository in the target.
    fn spelled(self) -> (&'static str, &'static str) {
        match self {
            Self::FetchRefs => ("GET", "info/refs?service=git-upload-pack"),
            Self::Fetch => ("POST", "git-upload-pack"),
            Self::PushRefs => ("GET", "info/refs?service=git-receive-pack"),
            Self::Push => ("POST", "git-receive-pack"),
        }
    }
}

/// One of git's requests, for a repository that the policy lists. Only for such a request
/// may the user's credential be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    operation: Operation,
    repository: Repository,
}

impl Request {
    /// Reads the request line. `target` is path and query as written there, starting with
    /// [`PREFIX`].
    ///
    /// The repository is found the way GitHub finds it: letters without case, and with or
    /// without `.git` at the end. Any other spelling is refused, percent signs, dot
    /// segments and doubled slashes included.
    pub fn read(method: &str, target: &str, policy: &Policy) -> Result<Self, Refusal> {
        let mut parts = target
            .strip_prefix(PREFIX)
            .ok_or(Refusal::Request)?
            .splitn(3, '/');
        let (Some(owner), Some(name), Some(rest)) = (parts.next(), parts.next(), parts.next())
        else {
            return Err(Refusal::Request);
        };
        let operation = Operation::ALL
            .into_iter()
            .find(|operation| operation.spelled() == (method, rest))
            .ok_or(Refusal::Request)?;
        let name = name.strip_suffix(".git").unwrap_or(name);
        let repository = Repository::new(owner, name).ok_or(Refusal::Request)?;
        if !policy.repositories().contains(&repository) {
            return Err(Refusal::Repository(repository.to_string()));
        }
        Ok(Self {
            operation,
            repository,
        })
    }

    pub fn operation(&self) -> Operation {
        self.operation
    }

    pub fn repository(&self) -> &Repository {
        &self.repository
    }

    /// Path and query for `https://github.com`. The method stays the same.
    pub fn upstream(&self) -> String {
        let (_, rest) = self.operation.spelled();
        self.repository.path(rest)
    }
}

// ---------------------------------------------------------------------------------------
// git's packets
// ---------------------------------------------------------------------------------------

#[derive(Debug)]
enum Packet {
    Line(Vec<u8>),
    Flush,
}

/// Cuts a stream into packets: four hexadecimal digits that count themselves, and a line.
#[derive(Debug, Default)]
struct Packets {
    /// What has arrived of the next packet.
    held: Vec<u8>,
    /// Bytes of the packets before it.
    total: usize,
}

impl Packets {
    /// The next packet, or `None` once `piece` is used up in the middle of one.
    fn next(&mut self, piece: &mut &[u8]) -> Result<Option<Packet>, Refusal> {
        self.fill(piece, 4);
        let Some(digits) = self.held.first_chunk() else {
            return Ok(None);
        };
        let size = packet_size(digits).ok_or(Refusal::Framing)?;
        if self.total + size > MAX_SECTION {
            return Err(Refusal::TooLong);
        }
        self.fill(piece, size);
        if self.held.len() < size {
            return Ok(None);
        }
        self.total += size;
        let line = self.held.split_off(4);
        self.held.clear();
        Ok(Some(match size {
            0 => Packet::Flush,
            _ => Packet::Line(line),
        }))
    }

    /// Moves bytes over until `size` of them are held.
    fn fill(&mut self, piece: &mut &[u8], size: usize) {
        let missing = size.saturating_sub(self.held.len());
        let (taken, rest) = piece.split_at(missing.min(piece.len()));
        self.held.extend_from_slice(taken);
        *piece = rest;
    }
}

/// 0 is the flush packet. 1 to 3 have a meaning in protocol 2 only, which no push uses, and
/// 4 is a line without content.
fn packet_size(digits: &[u8; 4]) -> Option<usize> {
    let text = std::str::from_utf8(digits)
        .ok()
        .filter(|_| is_hex(digits))?;
    let size = usize::from_str_radix(text, 16).ok()?;
    (!(1..=4).contains(&size)).then_some(size)
}

/// Every packet written here is short enough: refs, reasons and bands have limits, and so
/// has what [`Packets`] lets in.
fn packet(line: &[u8]) -> Vec<u8> {
    let mut packet = format!("{:04x}", line.len() + 4).into_bytes();
    packet.extend_from_slice(line);
    packet
}

/// Lower case, as git writes it.
fn is_hex(text: &[u8]) -> bool {
    text.iter()
        .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// How far a reader has come with a stream.
#[derive(Debug, PartialEq, Eq)]
pub enum Progress<'a, Reader, Value> {
    /// Give the next piece to this reader. A stream that ends here is refused.
    More(Reader),
    /// The value, and what is left of the last piece.
    Done(Value, &'a [u8]),
}

// ---------------------------------------------------------------------------------------
// The ref updates
// ---------------------------------------------------------------------------------------

/// A Git object ID of a commit, 40 lower-case hexadecimal digits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectId(String);

impl ObjectId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The inner `None` is [`ZERO`].
fn object_id(text: &[u8]) -> Option<Option<ObjectId>> {
    let text = std::str::from_utf8(text).ok()?;
    let valid = text.len() == ZERO.len() && is_hex(text.as_bytes());
    valid.then(|| (text != ZERO).then(|| ObjectId(text.to_owned())))
}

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
    /// makes no branch with one of the first two names, and GitHub takes none with one of
    /// the last two.
    fn parse(name: &[u8]) -> Option<Self> {
        let name = std::str::from_utf8(name).ok()?;
        let has_one_look = |c: char| c.is_ascii() || ('가'..='힣').contains(&c);
        let looks_like_another = name.starts_with('-')
            || name == "HEAD"
            || name.starts_with("refs/")
            || name.len() == ZERO.len() && name.bytes().all(|byte| byte.is_ascii_hexdigit());
        (name.chars().all(has_one_look) && !looks_like_another).then(|| Self(name.to_owned()))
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

/// How the client wants to be told the result. It has no part in what the push does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answer {
    /// The second form of the report. It differs from the first only for a push that
    /// succeeded, and wins where both are asked for.
    second_form: bool,
    side_band: bool,
    /// Without progress messages.
    quiet: bool,
}

/// Whether the client is offered this capability and may ask for it. None of them has a
/// part in what a push of one branch does.
///
/// git never asks for `delete-refs`. It is offered so that a deletion gets here and is
/// refused with a reason; without the offer git says nothing but "remote rejected".
fn is_known(capability: &[u8]) -> bool {
    let known: [&[u8]; 8] = [
        b"report-status",
        b"report-status-v2",
        b"side-band-64k",
        b"quiet",
        b"atomic",
        b"ofs-delta",
        b"delete-refs",
        b"object-format=sha1",
    ];
    let names: [&[u8]; 2] = [b"agent=", b"session-id="];
    known.contains(&capability)
        || names
            .iter()
            .filter_map(|name| capability.strip_prefix(*name))
            .any(|value| !value.is_empty() && value.iter().all(u8::is_ascii_graphic))
}

fn words(capabilities: &[u8]) -> impl Iterator<Item = &[u8]> {
    capabilities
        .split(|byte| *byte == b' ')
        .filter(|word| !word.is_empty())
}

impl Answer {
    fn parse(capabilities: &[u8]) -> Result<Self, Refusal> {
        let mut names = BTreeSet::new();
        for word in words(capabilities) {
            let name = word.split(|byte| *byte == b'=').next();
            if !is_known(word) || !names.insert(name) {
                return Err(Refusal::Capability(shown(&String::from_utf8_lossy(word))));
            }
        }
        let asked = |name: &[u8]| names.contains(&Some(name));
        if !asked(b"report-status") && !asked(b"report-status-v2") {
            return Err(Refusal::NoReport);
        }
        Ok(Self {
            second_form: asked(b"report-status-v2"),
            side_band: asked(b"side-band-64k"),
            quiet: asked(b"quiet"),
        })
    }
}

/// Reads the ref updates at the start of a push. The result does not depend on how the
/// body was cut into pieces.
#[derive(Debug, Default)]
pub struct CommandReader {
    packets: Packets,
    shallow: bool,
    answer: Option<Answer>,
    list: Vec<Command>,
}

impl CommandReader {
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
            let Packet::Line(line) = packet else {
                let (shallow, list) = (self.shallow, self.list);
                let commands = self.answer.map(|answer| Commands {
                    shallow,
                    answer,
                    list,
                });
                return Ok(Progress::Done(commands, piece));
            };
            // git reads a line the same with and without the line feed.
            self.line(line.strip_suffix(b"\n").unwrap_or(&line))?;
        }
        Ok(Progress::More(self))
    }

    /// The first command carries the capabilities behind a NUL. Shallow lines come before.
    fn line(&mut self, line: &[u8]) -> Result<(), Refusal> {
        let mut command = line;
        if self.answer.is_none() {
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
            self.answer = Some(Answer::parse(parts.next().unwrap_or_default())?);
        }
        self.list
            .push(Command::parse(command).ok_or(Refusal::Command)?);
        Ok(())
    }
}

/// The ref updates of one push, well formed and not yet judged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commands {
    shallow: bool,
    answer: Answer,
    /// At least one.
    list: Vec<Command>,
}

impl Commands {
    /// Decides whether the push may be put to the user. `Ok` is the only answer that may.
    pub fn decide(&self, repository: &Repository) -> Result<Push, Refusal> {
        if self.shallow {
            return Err(Refusal::Shallow);
        }
        let [command] = self.list.as_slice() else {
            return Err(Refusal::Several);
        };
        let new = command.new.clone().ok_or(Refusal::Deletion)?;
        let name = command.name.strip_prefix(BRANCHES.as_bytes());
        let name = name.ok_or(Refusal::NotABranch)?;
        Ok(Push {
            repository: repository.clone(),
            branch: Branch::parse(name).ok_or(Refusal::BranchName)?,
            old: command.old.clone(),
            new,
        })
    }

    pub fn answer(&self) -> Answer {
        self.answer
    }

    /// The body of an answer that rejects every ref with this reason. It goes with status
    /// 200 and the type `application/x-git-receive-pack-result`; git loses the reason of
    /// any other status. git then prints `! [remote rejected] main -> main (<reason>)`.
    ///
    /// With the side band it may follow messages that were already sent on band 2.
    pub fn refuse(&self, reason: &str) -> Vec<u8> {
        let reason: String = reason
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_REASON)
            .collect();
        let mut report = packet(b"unpack ok\n");
        for command in &self.list {
            let line = [b"ng ", &command.name[..], b" ", reason.as_bytes(), b"\n"].concat();
            report.extend(packet(&line));
        }
        report.extend_from_slice(FLUSH);
        if !self.answer.side_band {
            return report;
        }
        let bands = report.chunks(MAX_BAND);
        let mut answer: Vec<u8> = bands
            .flat_map(|band| packet(&[&[1], band].concat()))
            .collect();
        answer.extend_from_slice(FLUSH);
        answer
    }
}

/// Whether the bytes behind the ref updates can be a pack, by their number alone.
pub fn check_pack(bytes: u64) -> Result<(), Refusal> {
    match bytes {
        MIN_PACK..=MAX_PACK => Ok(()),
        _ => Err(Refusal::Pack),
    }
}

// ---------------------------------------------------------------------------------------
// What a person approves
// ---------------------------------------------------------------------------------------

/// One branch of one listed repository, created or moved. The approval is for this value,
/// and it only comes from [`Commands::decide`].
///
/// GitHub carries it out only if the branch is still at [`old_id`](Self::old_id) and the pack
/// leads to [`new_id`](Self::new_id). After that the branch has moved on, so the same push cannot
/// be carried out a second time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Push {
    repository: Repository,
    branch: Branch,
    old: Option<ObjectId>,
    new: ObjectId,
}

impl Push {
    pub fn repository(&self) -> &Repository {
        &self.repository
    }

    pub fn branch(&self) -> &Branch {
        &self.branch
    }

    /// Where the branch is now, or `None` if the push creates it.
    pub fn old_id(&self) -> Option<&ObjectId> {
        self.old.as_ref()
    }

    /// Where the branch will be.
    pub fn new_id(&self) -> &ObjectId {
        &self.new
    }

    /// Whether commits may disappear from the branch. True for every push that moves one:
    /// a forced push looks like any other, so `true` means "cannot be told". `false` is
    /// certain, because GitHub refuses to create a branch that is there.
    pub fn may_drop_commits(&self) -> bool {
        self.old.is_some()
    }

    /// The start of the body to send to GitHub. The stored pack follows it at once.
    ///
    /// Only the form of the report is the client's choice, because GitHub's report goes
    /// back to it. Its agent and its session ID are not passed on.
    pub fn command_section(&self, answer: Answer) -> Vec<u8> {
        let old = self.old.as_ref().map_or(ZERO, ObjectId::as_str);
        let (new, branch) = (self.new.as_str(), self.branch.as_str());
        let report = match answer.second_form {
            true => "report-status-v2",
            false => "report-status",
        };
        let side_band = if answer.side_band {
            " side-band-64k"
        } else {
            ""
        };
        let quiet = if answer.quiet { " quiet" } else { "" };
        let command = format!(
            "{old} {new} {BRANCHES}{branch}\0 {report}{side_band}{quiet} \
             object-format=sha1 agent=git/piecrust"
        );
        [&packet(command.as_bytes()), FLUSH].concat()
    }
}

// ---------------------------------------------------------------------------------------
// What the client is offered
// ---------------------------------------------------------------------------------------

/// Reads the head of GitHub's answer to [`Operation::PushRefs`] and takes out every
/// capability that [`CommandReader`] would refuse.
///
/// git uses what it is offered. Without this, a capability that GitHub adds one day would
/// end every push here. And `git push -o` and `--signed` now fail in git itself, which says
/// why.
#[derive(Debug, Default)]
pub struct OfferReader {
    packets: Packets,
    seen: Vec<Packet>,
}

impl OfferReader {
    /// Takes the next piece of the decoded answer. When it is done, send the value and then
    /// everything that is left, unchanged: the other refs.
    ///
    /// The request must go without `Git-Protocol`. No version changes how a push works, and
    /// the answer to version 1 is refused here.
    pub fn read(mut self, mut piece: &[u8]) -> Result<Progress<'_, Self, Vec<u8>>, Refusal> {
        while let Some(packet) = self.packets.next(&mut piece)? {
            self.seen.push(packet);
            if self.seen.len() == 3 {
                let head = offer(&self.seen).ok_or(Refusal::Offer)?;
                return Ok(Progress::Done(head, piece));
            }
        }
        Ok(Progress::More(self))
    }
}

fn offer(head: &[Packet]) -> Option<Vec<u8>> {
    const SERVICE: &[u8] = b"# service=git-receive-pack\n";
    let [Packet::Line(service), Packet::Flush, Packet::Line(first)] = head else {
        return None;
    };
    let end = first.iter().position(|byte| *byte == 0)?;
    let (reference, capabilities) = first.split_at_checked(end + 1)?;
    let capabilities = capabilities.trim_ascii_end();
    let known: Vec<&[u8]> = words(capabilities).filter(|word| is_known(word)).collect();
    let first = [reference, &known.join(&b' '), b"\n"].concat();
    (service == SERVICE).then(|| [&packet(SERVICE), FLUSH, &packet(&first)].concat())
}
