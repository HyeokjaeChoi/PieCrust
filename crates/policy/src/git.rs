//! What git in the sandbox may ask GitHub for with the user's credential.
//!
//! git runs inside the sandbox and is taken for hostile. The proxy hands its request line to
//! [`Request::read`], which finds one of three things in it, for a repository that the policy
//! lists. Two of them only read and go on without a question. The third is a push, which has
//! no address to be sent to: see [`push`](crate::push).
//!
//! ```
//! use piecrust_policy::git::{Advertised, Fetch, Request};
//! # use piecrust_policy::{Policy, path::PathFlavor};
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # let policy = "git_repositories = ['github.com/owner/name']";
//! # let policy = Policy::parse(policy, PathFlavor::Linux, |_| None).map_err(|e| format!("{e:?}"))?;
//! // One for the whole session.
//! let mut advertised = Advertised::default();
//!
//! // Method, target and the `Git-Protocol` header.
//! let target = "/git/Owner/Name.git/info/refs?service=git-upload-pack";
//! let request = Request::read("GET", target, Some("version=2"), &policy)?;
//! let Request::Refs(mut refs) = request else { return Err("not a GET".into()) };
//! assert_eq!(refs.path, "/owner/name.git/info/refs?service=git-upload-pack");
//! assert_eq!(refs.git_protocol, Some("version=2"));
//! // Send it. If the status is 200, every piece of the answer goes through this. What comes
//! // out goes to the client.
//! let passed = refs.answer.read(b"000eversion 2\n0012server-option\n0000", &mut advertised)?;
//! assert_eq!(passed, b"000eversion 2\n0000");
//!
//! // A fetch has a body, of which the whole is needed first, decoded.
//! let target = "/git/owner/name/git-upload-pack";
//! let request = Request::read("POST", target, Some("version=2"), &policy)?;
//! let Request::Fetch(fetch) = request else { return Err("not a fetch".into()) };
//! let body = b"0011command=fetch00010032want 17fbfff1bf27afd44e9a3ae4ecf3bab5cfbe8079\n0000";
//! // Nothing has listed that commit yet. git shows this to its user, with status 200 and
//! // the type `application/x-git-upload-pack-result`.
//! let refusal = fetch.check(body.to_vec(), &advertised).unwrap_err();
//! let answer = Fetch::refuse(&refusal.to_string());
//! # assert!(answer.starts_with(b"0071ERR GitHub"), "{}", String::from_utf8_lossy(&answer));
//! // `Ok` would have been a `Forward` like `refs` above.
//! # Ok(())
//! # }
//! ```
//!
//! # Why a fetch is limited to what GitHub listed
//!
//! A repository can share its objects with others, as forks do, and a server then hands out
//! an object of another repository to whoever knows its ID. git's own server does so in
//! protocol 2. The other repository may be one that the policy does not list. So the client
//! hears of no such ID (the `.have` lines of an offer), and an object can be asked for only
//! if this repository listed it in this session.
//!
//! Two things remain. The server still says whether it knows an ID that the client claims to
//! have. And an approved push can put a branch at a neighbour's commit, which lists it here.
//!
//! That ends some honest uses: fetching a commit by its bare ID, a submodule at a commit that
//! no branch or tag of its repository leads to or that is fetched with `--depth`, and partial
//! clones (`--filter`), which fetch missing files by ID later.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::Policy;
use crate::domain::Host;
use crate::file::Repository;
use crate::push::CommandReader;

/// What a path of this module starts with. git in the sandbox is told to use
/// `http://127.0.0.1:<port>/git/` instead of `https://github.com/`.
pub const PREFIX: &str = "/git/";

/// The only host whose repositories a policy can list.
pub const HOST: &str = "github.com";

/// Bytes of a fetch: about 160,000 lines. A clone writes one for each branch and tag.
pub const MAX_FETCH: usize = 8 << 20;
/// Bytes of a line in a list of refs. A line can take over the capabilities of another, and
/// both have to fit one packet.
const MAX_LISTED: usize = 32_000;
/// Objects that a session remembers as listed, 20 bytes each.
const MAX_ADVERTISED: usize = 1 << 20;
/// Characters of a reason that git shows.
const MAX_REASON: usize = 200;

/// The packet that ends a list.
pub(crate) const FLUSH: &[u8] = b"0000";

/// Why something is not sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Not one of git's four requests.
    Request,
    /// One of git LFS, which reads its answers as JSON.
    LargeFiles,
    /// The policy does not list this repository.
    Repository(String),
    /// Not cut into packets as git does it.
    Framing,
    /// The ref updates of a push take more than 32 KiB, a fetch takes more than [`MAX_FETCH`],
    /// or GitHub listed more than a million objects.
    TooLong,
    /// A fetch with a line that git does not write, or that is not forwarded.
    Fetch,
    /// A fetch asks for an object that this repository did not list in this session.
    NotAdvertised(ObjectId),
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
    /// git accepts the name, but a person could read it as another one, or a shell could
    /// run it.
    BranchName,
    /// What follows the ref updates is not one whole pack, or is beyond GitHub's limit.
    Pack,
    /// GitHub's answer is not a list of refs. Not the client's fault.
    Offer,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Request => "only git fetch and git push over smart HTTP are forwarded",
            Self::LargeFiles => {
                "git LFS is not forwarded; the user can fetch and push its files outside this session"
            }
            Self::Repository(name) => {
                return write!(f, "the policy of this session does not list {name}");
            }
            Self::Framing => "the request is not in git's packet format",
            Self::TooLong => "the request or the list of refs is too long",
            Self::Fetch => "the fetch asks for something that is not forwarded",
            Self::NotAdvertised(id) => {
                return write!(
                    f,
                    "GitHub listed no branch or tag at {id}; fetch a branch or tag by name"
                );
            }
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
                "use a branch name of ASCII or Hangul letters, without quotes, brackets or \
                 other shell characters, that does not look like an option, a ref or a commit"
            }
            Self::Pack => "the push does not end with one whole pack of at most 2 GiB",
            Self::Offer => "GitHub did not answer with a list of refs",
        })
    }
}

impl std::error::Error for Refusal {}

/// Whether code that reaches this host by itself could push there, with a token that it
/// brought along. No approval of a push stands in its way then.
pub fn takes_pushes(host: &Host) -> bool {
    let host = host.to_string();
    host.strip_suffix(HOST)
        .is_some_and(|front| front.is_empty() || front.ends_with('.'))
}

/// A reason as one line that git can show.
pub(crate) fn one_line(reason: &str) -> String {
    let shown = reason.chars().filter(|c| !c.is_control());
    shown.take(MAX_REASON).collect()
}

// ---------------------------------------------------------------------------------------
// The request line
// ---------------------------------------------------------------------------------------

/// One of git's requests, for a repository that the policy lists. Everything else that a git
/// server offers is refused.
#[derive(Debug)]
pub enum Request {
    /// Asks for the refs, before a fetch or a push. Send it.
    Refs(Forward),
    /// Asks for objects. [`Fetch::check`] says whether to send it.
    Fetch(Fetch),
    /// Carries a push, and is never sent on. This reads its body.
    Push(CommandReader),
}

/// A request to `https://github.com` that only reads, with the user's credential. The host is
/// part of no value here: the policy knows no other.
#[derive(Debug)]
#[non_exhaustive]
pub struct Forward {
    pub method: &'static str,
    /// With the query.
    pub path: String,
    /// The `Git-Protocol` header, or none.
    pub git_protocol: Option<&'static str>,
    pub body: Vec<u8>,
    /// Reads an answer with status 200.
    pub answer: AnswerReader,
}

const PROTOCOL_2: &str = "version=2";

impl Request {
    /// Reads the request line. `target` is path and query as written there, starting with
    /// [`PREFIX`]. `git_protocol` is the header of that name.
    ///
    /// The repository is found the way GitHub finds it: letters without case, and with or
    /// without `.git` at the end. Any other spelling is refused, percent signs, dot
    /// segments and doubled slashes included.
    pub fn read(
        method: &str,
        target: &str,
        git_protocol: Option<&str>,
        policy: &Policy,
    ) -> Result<Self, Refusal> {
        const REFS_TO_FETCH: &str = "info/refs?service=git-upload-pack";
        const REFS_TO_PUSH: &str = "info/refs?service=git-receive-pack";
        let mut parts = target
            .strip_prefix(PREFIX)
            .ok_or(Refusal::Request)?
            .splitn(3, '/');
        let (Some(owner), Some(name), Some(rest)) = (parts.next(), parts.next(), parts.next())
        else {
            return Err(Refusal::Request);
        };
        // Any other header is a client that also takes an answer in protocol 0.
        let git_protocol = (git_protocol == Some(PROTOCOL_2)).then_some(PROTOCOL_2);
        let refs = |repository: Repository, rest, git_protocol, push| {
            Self::Refs(Forward {
                method: "GET",
                path: repository.path(rest),
                git_protocol,
                body: Vec::new(),
                answer: AnswerReader::new(repository, push, Stage::Service),
            })
        };
        let request: &dyn Fn(Repository) -> Self = match (method, rest) {
            ("GET", REFS_TO_FETCH) => &|to| refs(to, REFS_TO_FETCH, git_protocol, false),
            // No version changes how a push works.
            ("GET", REFS_TO_PUSH) => &|to| refs(to, REFS_TO_PUSH, None, true),
            ("POST", "git-upload-pack") => &|repository| {
                Self::Fetch(Fetch {
                    repository,
                    git_protocol,
                })
            },
            ("POST", "git-receive-pack") => &|to| Self::Push(CommandReader::new(to)),
            _ if rest.starts_with("info/lfs/") => return Err(Refusal::LargeFiles),
            _ => return Err(Refusal::Request),
        };
        let name = name.strip_suffix(".git").unwrap_or(name);
        let repository = Repository::new(owner, name).ok_or(Refusal::Request)?;
        if !policy.repositories().contains(&repository) {
            return Err(Refusal::Repository(repository.to_string()));
        }
        Ok(request(repository))
    }
}

// ---------------------------------------------------------------------------------------
// git's packets
// ---------------------------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Packet {
    Line(Vec<u8>),
    /// Between two parts of a request in protocol 2.
    Delimiter,
    Flush,
}

/// Cuts a stream into packets: four hexadecimal digits that count themselves, and a line.
#[derive(Debug)]
pub(crate) struct Packets {
    /// What has arrived of the next packet.
    held: Vec<u8>,
    /// Bytes that may still come.
    left: usize,
}

impl Packets {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            held: Vec::new(),
            left: limit,
        }
    }

    /// The next packet, or `None` once `piece` is used up in the middle of one.
    pub(crate) fn next(&mut self, piece: &mut &[u8]) -> Result<Option<Packet>, Refusal> {
        self.fill(piece, 4);
        let Some(digits) = self.held.first_chunk() else {
            return Ok(None);
        };
        let size = packet_size(digits).ok_or(Refusal::Framing)?;
        if size > self.left {
            return Err(Refusal::TooLong);
        }
        self.fill(piece, size);
        if self.held.len() < size {
            return Ok(None);
        }
        self.left -= size;
        let line = self.held.split_off(4);
        self.held.clear();
        Ok(Some(match size {
            0 => Packet::Flush,
            1 => Packet::Delimiter,
            _ => Packet::Line(line),
        }))
    }

    /// Whether the stream may end here.
    pub(crate) fn is_between(&self) -> bool {
        self.held.is_empty()
    }

    /// Moves bytes over until `size` of them are held.
    fn fill(&mut self, piece: &mut &[u8], size: usize) {
        let missing = size.saturating_sub(self.held.len());
        let (taken, rest) = piece.split_at(missing.min(piece.len()));
        self.held.extend_from_slice(taken);
        *piece = rest;
    }
}

/// 2 and 3 have a meaning in no stream that is read here, and 4 is a line without content.
fn packet_size(digits: &[u8; 4]) -> Option<usize> {
    let text = std::str::from_utf8(digits)
        .ok()
        .filter(|_| is_hex(digits))?;
    let size = usize::from_str_radix(text, 16).ok()?;
    (!(2..=4).contains(&size)).then_some(size)
}

/// Every packet written here is short enough: refs, reasons and bands have limits, and so
/// has what [`Packets`] lets in.
pub(crate) fn packet(line: &[u8]) -> Vec<u8> {
    let mut packet = format!("{:04x}", line.len() + 4).into_bytes();
    packet.extend_from_slice(line);
    packet
}

/// git reads a line the same with and without one line feed at the end.
pub(crate) fn chomp(line: &[u8]) -> &[u8] {
    line.strip_suffix(b"\n").unwrap_or(line)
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

/// A Git object ID. Shown as 40 lower-case hexadecimal digits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ObjectId([u8; 20]);

impl fmt::Display for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

/// The inner `None` is the ID of zeros, which stands for no object.
pub(crate) fn object_id(text: &[u8]) -> Option<Option<ObjectId>> {
    let digits: &[u8; 40] = text.try_into().ok()?;
    if !is_hex(digits) {
        return None;
    }
    let mut id = [0; 20];
    for (byte, pair) in id.iter_mut().zip(digits.as_chunks::<2>().0) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some((id != [0; 20]).then_some(ObjectId(id)))
}

/// The words of a list of capabilities. git splits at any white space; [`is_known`] refuses a
/// word with another kind in it.
pub(crate) fn words(capabilities: &[u8]) -> impl Iterator<Item = &[u8]> {
    capabilities
        .split(|byte| *byte == b' ')
        .filter(|word| !word.is_empty())
}

/// Whether a capability is one of these, or says no more than who the client is.
pub(crate) fn is_known(known: &[&str], capability: &[u8]) -> bool {
    known.iter().any(|known| known.as_bytes() == capability)
        || ["agent=", "session-id="]
            .iter()
            .filter_map(|name| capability.strip_prefix(name.as_bytes()))
            .any(|value| !value.is_empty() && value.iter().all(u8::is_ascii_graphic))
}

// ---------------------------------------------------------------------------------------
// GitHub's answers
// ---------------------------------------------------------------------------------------

/// The objects that GitHub listed in this session, for each repository. Empty at the start,
/// one for the whole session.
#[derive(Debug, Default)]
pub struct Advertised {
    objects: BTreeMap<Repository, BTreeSet<ObjectId>>,
    count: usize,
}

impl Advertised {
    fn add(&mut self, repository: &Repository, id: ObjectId) -> Result<(), Refusal> {
        let objects = self.objects.entry(repository.clone()).or_default();
        self.count += usize::from(objects.insert(id));
        match self.count {
            ..=MAX_ADVERTISED => Ok(()),
            _ => Err(Refusal::TooLong),
        }
    }

    fn has(&self, repository: &Repository, id: ObjectId) -> bool {
        let objects = self.objects.get(repository);
        objects.is_some_and(|objects| objects.contains(&id))
    }
}

/// What a fetch may ask for in protocol 0, and so what is left of GitHub's offer. `filter`
/// would only lead to a later fetch by ID, which is refused.
const FETCH_CAPABILITIES: [&str; 14] = [
    "multi_ack",
    "multi_ack_detailed",
    "no-done",
    "thin-pack",
    "side-band",
    "side-band-64k",
    "ofs-delta",
    "shallow",
    "deepen-since",
    "deepen-not",
    "deepen-relative",
    "no-progress",
    "include-tag",
    "object-format=sha1",
];

/// What a push may ask for, and so what is left of GitHub's offer. None of them has a part in
/// what a push of one branch does.
///
/// git never asks for `delete-refs`. It is offered so that a deletion gets here and is
/// refused with a reason; without the offer git says nothing but "remote rejected".
pub(crate) const PUSH_CAPABILITIES: [&str; 8] = [
    "report-status",
    "report-status-v2",
    "side-band-64k",
    "quiet",
    "atomic",
    "ofs-delta",
    "delete-refs",
    "object-format=sha1",
];

/// Where a list of refs has got to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// Before the name of the service.
    Service,
    /// Behind it.
    ServiceEnd,
    /// Before the ref that carries the capabilities.
    First,
    Refs,
    /// Protocol 2 lists capabilities here, and refs in the answer to `ls-refs`.
    Capabilities,
    Listing,
    End,
    /// Objects. They are passed on as they are.
    Unread,
}

/// Reads an answer of GitHub on its way to the client.
///
/// From a list of refs it takes out every capability that would be refused later, because git
/// uses what it is offered: one that GitHub adds some day would end every fetch or push here.
/// `git push -o` and `--signed` now fail in git itself, which says why.
#[derive(Debug)]
pub struct AnswerReader {
    repository: Repository,
    push: bool,
    packets: Packets,
    stage: Stage,
    /// Until a ref has carried them to the client.
    capabilities: Option<Vec<u8>>,
}

impl AnswerReader {
    fn new(repository: Repository, push: bool, stage: Stage) -> Self {
        Self {
            repository,
            push,
            // Each packet is dropped once it is read, and `Advertised` has a limit.
            packets: Packets::new(usize::MAX),
            stage,
            capabilities: None,
        }
    }

    /// Takes the next piece of the decoded answer, and returns what goes to the client. Give
    /// it to the client only afterwards: a fetch can follow at once, and has to find what was
    /// listed. After an error, end the connection.
    pub fn read(
        &mut self,
        mut piece: &[u8],
        advertised: &mut Advertised,
    ) -> Result<Vec<u8>, Refusal> {
        if self.stage == Stage::Unread {
            return Ok(piece.to_vec());
        }
        let mut passed = Vec::new();
        let broken = |_| Refusal::Offer;
        while let Some(packet) = self.packets.next(&mut piece).map_err(broken)? {
            passed.extend(self.packet(&packet, advertised)?);
        }
        Ok(passed)
    }

    fn packet(&mut self, packet: &Packet, advertised: &mut Advertised) -> Result<Vec<u8>, Refusal> {
        const VERSION_2: &[u8] = b"version 2";
        if let Packet::Line(line) = packet
            && line.len() > MAX_LISTED
        {
            return Err(Refusal::Offer);
        }
        let (stage, passed) = match (self.stage, packet) {
            (Stage::Service, Packet::Line(line)) if chomp(line) == self.service() => {
                (Stage::ServiceEnd, self::packet(line))
            }
            (Stage::ServiceEnd, Packet::Flush) => (Stage::First, FLUSH.to_vec()),
            // git's own server leaves the name of the service out in protocol 2.
            (Stage::Service | Stage::First, Packet::Line(line))
                if !self.push && chomp(line) == VERSION_2 =>
            {
                (Stage::Capabilities, self::packet(line))
            }
            (Stage::First, Packet::Line(line)) => {
                let mut parts = chomp(line).splitn(2, |byte| *byte == 0);
                let reference = parts.next().unwrap_or_default();
                self.capabilities = Some(self.offered(parts.next().ok_or(Refusal::Offer)?));
                (Stage::Refs, self.reference(reference, advertised)?)
            }
            (Stage::Refs, Packet::Line(line)) => {
                (Stage::Refs, self.reference(chomp(line), advertised)?)
            }
            (Stage::First | Stage::Refs, Packet::Flush) => {
                // No ref was left to carry the capabilities. git has a line for that.
                let none = format!("{:040} capabilities^{{}}", 0);
                let last = match self.capabilities {
                    Some(_) => self.with_capabilities(none.as_bytes()),
                    None => Vec::new(),
                };
                (Stage::End, [&last, FLUSH].concat())
            }
            (Stage::Capabilities, Packet::Line(line)) => {
                let offered = offered_in_protocol_2(chomp(line));
                let passed = offered.map(|line| self::packet(&[&line, &b"\n"[..]].concat()));
                (Stage::Capabilities, passed.unwrap_or_default())
            }
            (Stage::Listing, Packet::Line(line)) => {
                self.listed(line, advertised)?;
                (Stage::Listing, self::packet(line))
            }
            (Stage::Capabilities | Stage::Listing, Packet::Flush) => (Stage::End, FLUSH.to_vec()),
            _ => return Err(Refusal::Offer),
        };
        self.stage = stage;
        Ok(passed)
    }

    fn service(&self) -> &'static [u8] {
        match self.push {
            true => b"# service=git-receive-pack",
            false => b"# service=git-upload-pack",
        }
    }

    fn offered(&self, capabilities: &[u8]) -> Vec<u8> {
        let known: &[&str] = match self.push {
            true => &PUSH_CAPABILITIES,
            false => &FETCH_CAPABILITIES,
        };
        // Not a capability but the name of the default branch, which a clone checks out.
        let is_default = |word: &[u8]| !self.push && word.starts_with(b"symref=");
        let offered: Vec<&[u8]> = words(capabilities)
            .filter(|word| is_known(known, word) || is_default(word))
            .collect();
        offered.join(&b' ')
    }

    /// `<object ID> <name>` in protocol 0. The name `.have` stands for an object that the
    /// server has from another repository, so that a push need not bring it. A push without
    /// it brings a few objects more.
    fn reference(&mut self, line: &[u8], advertised: &mut Advertised) -> Result<Vec<u8>, Refusal> {
        let (id, name) = line.split_at_checked(40).ok_or(Refusal::Offer)?;
        let id = object_id(id).ok_or(Refusal::Offer)?;
        if name == b" .have" {
            return Ok(Vec::new());
        }
        if !name.starts_with(b" ") || name.contains(&0) {
            return Err(Refusal::Offer);
        }
        if let Some(id) = id.filter(|_| !self.push) {
            advertised.add(&self.repository, id)?;
        }
        Ok(self.with_capabilities(line))
    }

    fn with_capabilities(&mut self, line: &[u8]) -> Vec<u8> {
        packet(&match self.capabilities.take() {
            Some(capabilities) => [line, b"\0", &capabilities, b"\n"].concat(),
            None => [line, b"\n"].concat(),
        })
    }

    /// `<object ID> <name>` in protocol 2, and with a tag ` peeled:<object ID>`. Whatever else
    /// a line says goes to the client and is not remembered.
    fn listed(&self, line: &[u8], advertised: &mut Advertised) -> Result<(), Refusal> {
        let mut words = words(chomp(line));
        let id = words.next();
        let peeled = words
            .skip(1)
            .filter_map(|word| word.strip_prefix(b"peeled:"));
        for id in id.into_iter().chain(peeled) {
            if let Some(Some(id)) = object_id(id) {
                advertised.add(&self.repository, id)?;
            }
        }
        Ok(())
    }
}

/// What is left of a line of GitHub's offer in protocol 2.
fn offered_in_protocol_2(line: &[u8]) -> Option<Vec<u8>> {
    let known = ["ls-refs", "ls-refs=unborn", "fetch", "object-format=sha1"];
    let Some(features) = line.strip_prefix(b"fetch=") else {
        return is_known(&known, line).then(|| line.to_vec());
    };
    let offered: Vec<&[u8]> = words(features)
        .filter(|word| [&b"shallow"[..], b"wait-for-done"].contains(word))
        .collect();
    Some([b"fetch=", &offered.join(&b' ')[..]].concat())
}

// ---------------------------------------------------------------------------------------
// Fetches
// ---------------------------------------------------------------------------------------

/// A fetch from a listed repository, before its body was read.
#[derive(Debug)]
pub struct Fetch {
    repository: Repository,
    git_protocol: Option<&'static str>,
}

/// Where a fetch has got to. The first two are protocol 0, the rest protocol 2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Wants { first: bool },
    Haves,
    Command,
    Capabilities,
    Arguments,
    End,
}

/// A line of a fetch, by the place that protocol 0 has for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Argument {
    Wants,
    Haves,
    /// Protocol 0 has a capability for this.
    Option,
}

impl Fetch {
    /// Says whether to send this body, which is whole and decoded. It asks for nothing but
    /// objects that this repository listed, or for the list.
    pub fn check(self, body: Vec<u8>, advertised: &Advertised) -> Result<Forward, Refusal> {
        if body.len() > MAX_FETCH {
            return Err(Refusal::TooLong);
        }
        let mut packets = Packets::new(usize::MAX);
        let mut rest = body.as_slice();
        let mut part = match self.git_protocol {
            Some(_) => Part::Command,
            None => Part::Wants { first: true },
        };
        let mut answer = Stage::Unread;
        while let Some(packet) = packets.next(&mut rest)? {
            part = match (part, &packet) {
                (Part::Wants { first }, Packet::Line(line)) => {
                    let line = match first {
                        true => without_capabilities(plain(line)?)?,
                        false => plain(line)?,
                    };
                    match self.argument(line, advertised)? {
                        Argument::Wants => Part::Wants { first: false },
                        Argument::Haves | Argument::Option => return Err(Refusal::Fetch),
                    }
                }
                (Part::Wants { .. } | Part::Haves, Packet::Flush) => Part::Haves,
                (Part::Haves, Packet::Line(line)) => {
                    match self.argument(plain(line)?, advertised)? {
                        Argument::Haves => Part::Haves,
                        Argument::Wants | Argument::Option => return Err(Refusal::Fetch),
                    }
                }
                (Part::Command, Packet::Line(line)) => {
                    answer = match plain(line)? {
                        b"command=ls-refs" => Stage::Listing,
                        b"command=fetch" => Stage::Unread,
                        _ => return Err(Refusal::Fetch),
                    };
                    Part::Capabilities
                }
                (Part::Capabilities, Packet::Line(line))
                    if is_known(&["object-format=sha1"], plain(line)?) =>
                {
                    Part::Capabilities
                }
                (Part::Capabilities, Packet::Delimiter) => Part::Arguments,
                (Part::Arguments, Packet::Line(line)) => {
                    if answer == Stage::Listing {
                        question(plain(line)?)?;
                    } else {
                        self.argument(plain(line)?, advertised)?;
                    }
                    Part::Arguments
                }
                (Part::Capabilities | Part::Arguments, Packet::Flush) => Part::End,
                _ => return Err(Refusal::Fetch),
            };
        }
        if !packets.is_between() || !matches!(part, Part::Haves | Part::End) {
            return Err(Refusal::Framing);
        }
        Ok(Forward {
            method: "POST",
            path: self.repository.path("git-upload-pack"),
            git_protocol: self.git_protocol,
            body,
            answer: AnswerReader::new(self.repository, false, answer),
        })
    }

    /// The body of an answer that ends the fetch with this reason. It goes with status 200
    /// and the type `application/x-git-upload-pack-result`.
    pub fn refuse(reason: &str) -> Vec<u8> {
        packet(format!("ERR {}", one_line(reason)).as_bytes())
    }

    fn argument(&self, line: &[u8], advertised: &Advertised) -> Result<Argument, Refusal> {
        let mut parts = line.splitn(2, |byte| *byte == b' ');
        let name = parts.next().unwrap_or_default();
        let Some(value) = parts.next() else {
            return match name {
                b"done" => Ok(Argument::Haves),
                b"thin-pack" | b"no-progress" | b"include-tag" | b"ofs-delta"
                | b"deepen-relative" | b"wait-for-done" => Ok(Argument::Option),
                _ => Err(Refusal::Fetch),
            };
        };
        let id = || object_id(value).flatten().ok_or(Refusal::Fetch);
        match name {
            b"want" => {
                let id = id()?;
                let listed = advertised.has(&self.repository, id);
                listed
                    .then_some(Argument::Wants)
                    .ok_or(Refusal::NotAdvertised(id))
            }
            b"have" => id().map(|_| Argument::Haves),
            b"shallow" => id().map(|_| Argument::Wants),
            // A number, a time, or a name that GitHub looks for in this repository.
            b"deepen" | b"deepen-since" | b"deepen-not" => Ok(Argument::Wants),
            _ => Err(Refusal::Fetch),
        }
    }
}

/// A line without its line feed. git writes no other control character in a fetch.
fn plain(line: &[u8]) -> Result<&[u8], Refusal> {
    let line = chomp(line);
    match line.iter().any(u8::is_ascii_control) {
        true => Err(Refusal::Fetch),
        false => Ok(line),
    }
}

/// The first line of a fetch in protocol 0 has the capabilities behind the object ID.
///
/// `git clone --filter` names `filter` there even if it was not offered. Alone it asks for
/// nothing. The line that would carry the filter is refused.
fn without_capabilities(line: &[u8]) -> Result<&[u8], Refusal> {
    let (want, capabilities) = line.split_at_checked(45).unwrap_or((line, b""));
    let known = |word: &[u8]| word == b"filter" || is_known(&FETCH_CAPABILITIES, word);
    match capabilities.first() {
        None | Some(b' ') if words(capabilities).all(known) => Ok(want),
        _ => Err(Refusal::Fetch),
    }
}

/// An argument of `ls-refs`. It reads nothing but the names of refs in this repository.
fn question(line: &[u8]) -> Result<(), Refusal> {
    let known = [&b"peel"[..], b"symrefs", b"unborn"].contains(&line);
    match known || line.starts_with(b"ref-prefix ") {
        true => Ok(()),
        false => Err(Refusal::Fetch),
    }
}

#[cfg(test)]
mod tests {
    use super::{Advertised, MAX_ADVERTISED, ObjectId, Refusal};
    use crate::file::Repository;

    /// GitHub is not hostile, but a list is remembered for the whole session. Inside the crate,
    /// because it starts just below the limit: a million objects take seconds, for every mutant.
    #[test]
    fn cp06_endless_list_fills_memory() -> Result<(), String> {
        assert_eq!(MAX_ADVERTISED, 1_048_576);
        let mut advertised = Advertised {
            count: MAX_ADVERTISED - 2,
            ..Advertised::default()
        };
        let one = Repository::new("owner", "name").ok_or("a name")?;
        let two = Repository::new("owner", "other").ok_or("a name")?;
        let mut add = |to: &Repository, id: u8| advertised.add(to, ObjectId([id; 20]));
        assert_eq!(add(&one, 1), Ok(()));
        assert_eq!(add(&two, 1), Ok(()));
        // The same ones again cost nothing.
        assert_eq!(add(&one, 1), Ok(()));
        assert_eq!(add(&two, 1), Ok(()));
        assert_eq!(add(&one, 2), Err(Refusal::TooLong));
        Ok(())
    }
}
