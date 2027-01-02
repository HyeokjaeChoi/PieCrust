//! Opening a pull request and reading its CI, for the user and out here (ADR 0023).
//! `piecrust_policy::pull` writes every request and reads every answer.
//!
//! The listener has no route that leads here, so nothing in the sandbox causes a request. The
//! token goes to one constant host. Requests go out one after another, a redirect is followed for
//! logs alone and without the token, and a pull request is sent once: after a lost answer this
//! module looks whether it is there, and only the user can send it again.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use hyper::header::{
    ACCEPT, ACCEPT_ENCODING, AUTHORIZATION, CONTENT_ENCODING, CONTENT_TYPE, ETAG, HOST, HeaderMap,
    HeaderValue, IF_NONE_MATCH, LOCATION, RETRY_AFTER, USER_AGENT,
};
use hyper::{Method, Request};
use piecrust_policy::display::quoted;
use piecrust_policy::domain::Host;
use piecrust_policy::git::ObjectId;
use piecrust_policy::mcp::oauth::Url;
use piecrust_policy::pull::{
    self, About, Answer, Checks, Draft, HOST as API, Head, MAX_FAILED, Pull, Sent, Standing,
    Trouble, VERSION,
};
use secrecy::SecretString;
use tokio::sync::Semaphore;
use tokio::time::timeout;

use crate::{Outside, Shared, git, random, sole, tunnel};

/// Forms that can still be sent, and branches whose CI is remembered. There is one of each for
/// every window at most.
const FORMS: usize = 8;
const READ: usize = 4;
/// Bytes of the answers that are kept so that GitHub need not send them again.
const MAX_KEPT: usize = 8 << 20;

/// The pull requests of a session, for its owner. It goes on as the proxy does.
#[derive(Clone)]
pub struct Pulls {
    shared: Weak<Shared>,
    desk: Arc<Desk>,
}

impl fmt::Debug for Pulls {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Pulls")
    }
}

struct Desk {
    /// Held for as long as something is asked, so there is one request at a time.
    turn: Semaphore,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// GitHub wants no request before.
    paused: Option<Instant>,
    /// The last answer to each target, with its `ETag`.
    kept: BTreeMap<String, (HeaderValue, String)>,
    /// The newest one last.
    forms: VecDeque<Filled>,
    read: VecDeque<Read>,
}

/// A form that the user has seen.
#[derive(Clone)]
struct Filled {
    head: Head,
    form: Form,
    /// What came of it. Whoever sends it again gets that.
    sent: Option<Opening>,
}

/// The CI of a branch as it was read last.
#[derive(Clone)]
struct Read {
    head: Head,
    /// The second since 1970, for the user.
    at: u64,
    /// The same moment, for the pause until the next time.
    since: Instant,
    checks: Result<Checks, Trouble>,
}

/// What the user has to see of a branch before they open a pull request for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Form {
    /// Goes back in [`Wanted::form`]. Nobody can guess one.
    pub id: String,
    pub about: About,
    /// Where the branch is on GitHub.
    pub commit: ObjectId,
    /// The pull request that it has already. Then there is none to open.
    pub open: Option<Pull>,
}

/// What the user wants to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub form: String,
    pub base: String,
    pub title: String,
    pub body: String,
    pub draft: bool,
}

/// What came of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opening {
    /// Nothing was sent, for this reason.
    NotSent(Trouble),
    /// The same, and the user can change that. A sentence for them.
    Wrong(String),
    /// Nothing was sent: the branch has moved since the user saw the form, or has a pull request.
    /// This is what there is now.
    Changed(Box<Form>),
    /// It is open. `moved` if its commit is not the one that the user saw.
    Opened {
        pull: Pull,
        moved: bool,
    },
    Refused(Trouble),
    /// It may be open, and GitHub does not show it yet.
    Unknown,
}

/// The CI of a branch, as it is shown now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Looked {
    pub checks: Result<Checks, Trouble>,
    /// The second since 1970 at which it was read.
    pub at: u64,
    /// Nothing is asked before this one, because GitHub wants a pause.
    pub paused: Option<u64>,
    /// Whether asking again later can show something new.
    pub goes_on: bool,
}

impl Pulls {
    pub(crate) fn new(shared: &Arc<Shared>) -> Self {
        Self {
            shared: Arc::downgrade(shared),
            desk: Arc::new(Desk {
                turn: Semaphore::new(1),
                state: Mutex::default(),
            }),
        }
    }

    /// Reads what the form shows. **Only the user may cause this**, and every function below.
    pub async fn form(&self, head: &Head) -> Result<Form, Trouble> {
        let shared = self.shared.upgrade().ok_or(Trouble::Unreachable)?;
        let _turn = self.desk.turn.acquire().await;
        self.desk.form(&shared, head).await
    }

    /// Whose form this is, as long as it can be sent.
    pub fn head(&self, form: &str) -> Option<Head> {
        let state = self.desk.state();
        let mut forms = state.forms.iter();
        let filled = forms.find(|filled| filled.form.id == form);
        filled.map(|filled| filled.head.clone())
    }

    /// Opens the pull request, if everything is as the user has seen it. The same form opens one
    /// at most, however often it comes. `before` gets a line for the conversation, and without its
    /// `true` nothing is sent.
    ///
    /// Whoever asked may leave meanwhile: what was sent is sent.
    pub async fn open<Kept>(
        &self,
        wanted: Wanted,
        before: impl FnOnce(String) -> Kept + Send + 'static,
    ) -> Opening
    where
        Kept: Future<Output = bool> + Send,
    {
        let over = || Opening::NotSent(Trouble::Unreachable);
        let Some(shared) = self.shared.upgrade() else {
            return over();
        };
        let desk = Arc::clone(&self.desk);
        let task = tokio::spawn(async move {
            let mut proxy = shared.proxy.clone();
            let _turn = desk.turn.acquire().await;
            tokio::select! {
                opening = desk.open(&shared, wanted, before) => opening,
                // The session is over, and the token goes nowhere any more.
                _ = proxy.changed() => Opening::Unknown,
            }
        });
        // Nothing is known of what a panic has left.
        task.await.unwrap_or(Opening::Unknown)
    }

    /// The CI of this branch. Call it only as long as somebody looks: GitHub is asked again when
    /// the last time is long enough ago and something can have changed, or when the user has
    /// `pressed`.
    pub async fn checks(&self, head: &Head, pressed: bool) -> Looked {
        let Some(shared) = self.shared.upgrade() else {
            let checks = Err(Trouble::Unreachable);
            return Looked {
                checks,
                at: Outside::real().seconds(),
                paused: None,
                goes_on: false,
            };
        };
        let _turn = self.desk.turn.acquire().await;
        self.desk.look(&shared, head, pressed).await
    }

    /// The end of the log of a failed job that [`checks`](Self::checks) has shown, ready for the
    /// agent: it says whose words these are.
    pub async fn log(&self, head: &Head, job: u64) -> Result<String, Trouble> {
        let shared = self.shared.upgrade().ok_or(Trouble::Unreachable)?;
        let _turn = self.desk.turn.acquire().await;
        let checks = self.desk.read(head).and_then(|read| read.checks.ok());
        let shown = checks.and_then(|checks| Some((checks.commit, checks.job(job)?.clone())));
        let (commit, job) = shown.ok_or(Trouble::Unreadable)?;
        let request = head.ask_log(&job).ok_or(Trouble::Unreadable)?;
        let answer = self.desk.ask(&shared, &request).await?;
        let place = pull::read_log_place(&answer, shared.outside.seconds())?;
        let log = log(&shared, &place).await?;
        Ok(pull::for_agent(&job, commit, &log))
    }
}

impl Read {
    fn is_of(&self, head: &Head) -> bool {
        self.head.repository() == head.repository() && self.head.branch() == head.branch()
    }
}

impl Desk {
    /// After a panic the values are still whole.
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Until when GitHub wants no request, by the clock of the user as it is now.
    fn paused(&self, shared: &Shared) -> Option<u64> {
        let until = self.state().paused?;
        let left = until.saturating_duration_since(shared.outside.instant());
        let left = u64::from(left.subsec_nanos() > 0).saturating_add(left.as_secs());
        (left > 0).then(|| shared.outside.seconds().saturating_add(left))
    }

    /// What was read of this branch last.
    fn read(&self, head: &Head) -> Option<Read> {
        let state = self.state();
        state.read.iter().find(|read| read.is_of(head)).cloned()
    }

    async fn form(&self, shared: &Shared, head: &Head) -> Result<Form, Trouble> {
        let answer = self.ask(shared, &head.ask_repository()).await?;
        let about = head.read_repository(&answer, shared.outside.seconds())?;
        let (commit, open) = self.now(shared, head).await?;
        let id = random::<16>().map_err(|_| Trouble::Unreachable)?;
        let form = Form {
            id,
            about,
            commit,
            open,
        };
        let mut state = self.state();
        if state.forms.len() == FORMS {
            state.forms.pop_front();
        }
        state.forms.push_back(Filled {
            head: head.clone(),
            form: form.clone(),
            sent: None,
        });
        Ok(form)
    }

    /// Where the branch is on GitHub, and its open pull request.
    async fn now(&self, shared: &Shared, head: &Head) -> Result<(ObjectId, Option<Pull>), Trouble> {
        let answer = self.ask(shared, &head.ask_commit()).await?;
        let commit = head.read_commit(&answer, shared.outside.seconds())?;
        Ok((commit, self.pull(shared, head).await?))
    }

    async fn pull(&self, shared: &Shared, head: &Head) -> Result<Option<Pull>, Trouble> {
        let answer = self.ask(shared, &head.ask_open()).await?;
        head.read_open(&answer, shared.outside.seconds())
    }

    async fn open<Kept: Future<Output = bool>>(
        &self,
        shared: &Shared,
        wanted: Wanted,
        before: impl FnOnce(String) -> Kept,
    ) -> Opening {
        let id = wanted.form.clone();
        let filled = {
            let state = self.state();
            let mut forms = state.forms.iter();
            forms.find(|filled| filled.form.id == id).cloned()
        };
        let Some(Filled { head, form, sent }) = filled else {
            return Opening::Wrong("양식이 너무 오래됐습니다. 다시 여세요".to_owned());
        };
        if let Some(sent) = sent {
            return sent;
        }
        let Wanted {
            base, title, body, ..
        } = &wanted;
        let draft = match Draft::new(&head, base, title, body, wanted.draft) {
            Ok(draft) => draft,
            Err(wrong) => return Opening::Wrong(wrong.to_string()),
        };
        let opening = match self.now(shared, &head).await {
            Err(trouble) => return Opening::NotSent(trouble),
            Ok((commit, open)) if commit != form.commit || open.is_some() => {
                match self.form(shared, &head).await {
                    Ok(form) => Opening::Changed(Box::new(form)),
                    Err(trouble) => return Opening::NotSent(trouble),
                }
            }
            Ok(_) => {
                let line = format!(
                    "PR을 여는 요청을 보냅니다 · {}, {} → {}: {}",
                    head.repository(),
                    head.branch().as_str(),
                    draft.base().as_str(),
                    quoted(draft.title())
                );
                if !before(line).await {
                    let why = "대화에 적지 못해 보내지 않았습니다";
                    return Opening::Wrong(why.to_owned());
                }
                // From here on it may be open, whatever happens to this task.
                self.came(&id, Some(Opening::Unknown));
                match self.send(shared, &head, &draft, form.commit).await {
                    Ok(opening) => opening,
                    // It has not left, so the same form is still good.
                    Err(trouble) => {
                        self.came(&id, None);
                        return Opening::NotSent(trouble);
                    }
                }
            }
        };
        self.came(&id, Some(opening.clone()));
        opening
    }

    fn came(&self, id: &str, opening: Option<Opening>) {
        let mut state = self.state();
        let mut forms = state.forms.iter_mut();
        if let Some(filled) = forms.find(|filled| filled.form.id == id) {
            filled.sent = opening;
        }
    }

    /// The one request here that changes something.
    async fn send(
        &self,
        shared: &Shared,
        head: &Head,
        draft: &Draft,
        seen: ObjectId,
    ) -> Result<Opening, Trouble> {
        let answer = self.exchange(shared, &head.ask_to_open(draft)).await?;
        let opened = |pull: Pull| Opening::Opened {
            moved: pull.commit != seen,
            pull,
        };
        Ok(
            match head.read_sent(answer.as_ref(), shared.outside.seconds()) {
                Sent::Opened(pull) => opened(pull),
                Sent::Refused(trouble) => Opening::Refused(trouble),
                // There was none just before, so one that is there now is this one.
                Sent::Unknown => match self.pull(shared, head).await {
                    Ok(Some(pull)) => opened(pull),
                    Ok(None) | Err(_) => Opening::Unknown,
                },
            },
        )
    }

    async fn look(&self, shared: &Shared, head: &Head, pressed: bool) -> Looked {
        let (now, since) = (shared.outside.seconds(), shared.outside.instant());
        let old = self.read(head);
        let is_known = old.as_ref().is_some_and(|read| read.head == *head);
        let is_due = old.as_ref().is_none_or(|read| {
            let pause = match pressed {
                true => shared.limits.ci_press,
                false => shared.limits.ci_pause,
            };
            let passed = since.saturating_duration_since(read.since);
            (pressed || pull::goes_on(&read.checks)) && passed >= pause
        });
        let mut read = old;
        // What was seen before says more than that there is a pause.
        if !is_known || is_due && self.paused(shared).is_none() {
            let checks = self.checks(shared, head).await;
            if !is_known || self.paused(shared).is_none() {
                let new = Read {
                    head: head.clone(),
                    at: now,
                    since,
                    checks,
                };
                self.remember(new.clone());
                read = Some(new);
            }
        }
        let (checks, at) = match read {
            Some(read) => (read.checks, read.at),
            None => (Err(Trouble::Unreachable), now),
        };
        Looked {
            goes_on: pull::goes_on(&checks),
            checks,
            at,
            paused: self.paused(shared),
        }
    }

    fn remember(&self, read: Read) {
        let mut state = self.state();
        state.read.retain(|other| !other.is_of(&read.head));
        if state.read.len() == READ {
            state.read.pop_front();
        }
        state.read.push_back(read);
    }

    async fn checks(&self, shared: &Shared, head: &Head) -> Result<Checks, Trouble> {
        let answer = self.ask(shared, &head.ask_commit()).await?;
        let commit = head.read_commit(&answer, shared.outside.seconds())?;
        let open = self.pull(shared, head).await;
        let runs = self.ask(shared, &head.ask_runs(commit)).await;
        let runs =
            runs.and_then(|answer| pull::read_runs(&answer, commit, shared.outside.seconds()));
        let mut failed = Vec::new();
        let all = runs.iter().flat_map(|runs| runs.all.iter().enumerate());
        let red = all.filter(|(_, run)| run.standing == Standing::Failed);
        for (at, run) in red.take(MAX_FAILED) {
            let answer = self.ask(shared, &head.ask_jobs(run)).await;
            let jobs =
                answer.and_then(|answer| pull::read_failed(&answer, shared.outside.seconds()));
            failed.push((at, jobs));
        }
        let statuses = self.ask(shared, &head.ask_statuses(commit)).await;
        let statuses = statuses
            .and_then(|answer| pull::read_statuses(&answer, commit, shared.outside.seconds()));
        Ok(Checks {
            commit,
            open,
            runs,
            failed,
            statuses,
        })
    }

    async fn ask(&self, shared: &Shared, request: &pull::Request) -> Result<Answer, Trouble> {
        let answer = self.exchange(shared, request).await?;
        answer.ok_or(Trouble::Unreachable)
    }

    /// One request to the API. An error says why nothing has left, and `None` is one that left
    /// without a whole answer to it.
    async fn exchange(
        &self,
        shared: &Shared,
        request: &pull::Request,
    ) -> Result<Option<Answer>, Trouble> {
        if let Some(until) = self.paused(shared) {
            return Err(Trouble::Limited(until));
        }
        let authorized = git::authorize(shared).await;
        authorized.map_err(|why| Trouble::NoToken(no_token(&why)))?;
        let bearer = |token: &str| -> SecretString { format!("Bearer {token}").into() };
        let bearer = git::header(shared, bearer);
        let bearer = bearer.ok_or_else(|| Trouble::NoToken(no_token("its form is wrong")))?;
        let fixed = HeaderValue::from_static;
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, bearer);
        headers.insert(ACCEPT, fixed("application/vnd.github+json"));
        headers.insert("x-github-api-version", fixed(VERSION));
        let reads = request.body().is_none();
        let kept = self.state().kept.get(request.target()).cloned();
        let kept = kept.filter(|_| reads);
        if let Some((tag, _)) = &kept {
            headers.insert(IF_NONE_MATCH, tag.clone());
        }
        let most = shared.limits.api_answer;
        let sent = send(shared, API, request.target(), request.body(), headers, most).await?;
        let Some((status, headers, body)) = sent else {
            return Ok(None);
        };
        let text = |name: &str| {
            let value = std::str::from_utf8(sole(&headers, name)?).ok()?;
            Some(value.to_owned())
        };
        let mut answer = Answer {
            status,
            accepted: text("x-accepted-github-permissions"),
            retry_after: text(RETRY_AFTER.as_str()),
            remaining: text("x-ratelimit-remaining"),
            reset: text("x-ratelimit-reset"),
            location: text(LOCATION.as_str()),
            body,
        };
        let now = shared.outside.seconds();
        if let Some(until) = answer.pause(now) {
            let pause = Duration::from_secs(until.saturating_sub(now));
            self.state().paused = shared.outside.instant().checked_add(pause);
        }
        match (status, kept) {
            (304, Some((_, body))) => (answer.status, answer.body) = (200, body),
            (200, _) if reads => {
                if let Some(tag) = headers.get(ETAG) {
                    self.state()
                        .keep(request.target(), tag.clone(), &answer.body);
                }
            }
            _ => {}
        }
        Ok(Some(answer))
    }
}

impl State {
    fn keep(&mut self, target: &str, tag: HeaderValue, body: &str) {
        let held: usize = self.kept.values().map(|(_, body)| body.len()).sum();
        if held + body.len() > MAX_KEPT {
            self.kept.clear();
        }
        self.kept.insert(target.to_owned(), (tag, body.to_owned()));
    }
}

/// For the user. Whoever reads the token speaks to git too, in English.
fn no_token(why: &str) -> String {
    if why == git::NO_TOKEN {
        "이 세션에는 GitHub의 token이 없습니다".to_owned()
    } else {
        format!("GitHub의 token을 읽지 못했습니다: {why}")
    }
}

/// Reads a log. The token is not in the request.
async fn log(shared: &Shared, place: &Url) -> Result<String, Trouble> {
    let host = place.host().to_string();
    let most = shared.limits.log_answer;
    let sent = send(shared, &host, place.target(), None, HeaderMap::new(), most).await?;
    match sent {
        Some((200, _, log)) => Ok(log),
        Some((300..=399, ..)) => Err(Trouble::Moved),
        Some((status, ..)) => Err(Trouble::Failed(status)),
        None => Err(Trouble::Unreachable),
    }
}

/// One request over a connection of its own: to port 443 of a public address that has proved its
/// name. It follows nothing. An error says why nothing has left, and `None` is one that left
/// without a whole answer of at most `most` bytes.
async fn send(
    shared: &Shared,
    host: &str,
    target: &str,
    body: Option<&str>,
    headers: HeaderMap,
    most: usize,
) -> Result<Option<(u16, HeaderMap, String)>, Trouble> {
    let name = Host::parse(host).map_err(|_| Trouble::Unreachable)?;
    if tunnel::is_denied(shared, &name) {
        return Err(Trouble::Denied(host.to_owned()));
    }
    let fixed = HeaderValue::from_static;
    let content = Bytes::from(body.unwrap_or_default().to_owned());
    let mut request = Request::new(Full::new(content));
    *request.uri_mut() = target.parse().map_err(|_| Trouble::Unreachable)?;
    *request.headers_mut() = headers;
    let headers = request.headers_mut();
    let named = HeaderValue::from_str(host).map_err(|_| Trouble::Unreachable)?;
    headers.insert(HOST, named);
    let agent = concat!("PieCrust/", env!("CARGO_PKG_VERSION"));
    headers.insert(USER_AGENT, fixed(agent));
    headers.insert(ACCEPT_ENCODING, fixed("identity"));
    if body.is_some() {
        headers.insert(CONTENT_TYPE, fixed("application/json"));
        *request.method_mut() = Method::POST;
    }
    let connected = tunnel::https::<Full<Bytes>>(shared, host).await;
    let (mut sender, _connection) = connected.map_err(|_| Trouble::Unreachable)?;
    let answered = async {
        let (head, body) = sender.send_request(request).await.ok()?.into_parts();
        let body = Limited::new(body, most).collect().await.ok()?;
        let is_plain = !head.headers.contains_key(CONTENT_ENCODING);
        let body = is_plain.then(|| String::from_utf8_lossy(&body.to_bytes()).into_owned())?;
        Some((head.status.as_u16(), head.headers, body))
    };
    let in_time = timeout(shared.limits.api_time, answered).await;
    Ok(in_time.ok().flatten())
}
