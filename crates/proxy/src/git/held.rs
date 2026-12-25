//! A push that waits for the user: received whole, stored, and sent once or never.

use std::fmt;
use std::fs::OpenOptions;
use std::hash::{BuildHasher, RandomState};
use std::io;
use std::path::Path;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use http_body_util::BodyExt;
use http_body_util::channel::Channel;
use hyper::body::{Bytes, Incoming};
use hyper::header::{CONTENT_LENGTH, HeaderValue};
use piecrust_policy::approval::Approved;
use piecrust_policy::git::{HOST, Progress};
use piecrust_policy::push::{self, CommandReader, Commands, Outcome, Push, ReportReader, Upload};
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, Take};
use tokio::sync::{OwnedSemaphorePermit, mpsc, oneshot};
use tokio::time::{Instant, sleep_until, timeout, timeout_at};

use super::{Body, LATE, Writer, is, post, request, result, stream};
use crate::{Answer, Question, Shared, tunnel};

const RESULT: &str = "application/x-git-receive-pack-result";
/// Bytes of the pack in memory at once.
const PIECE: usize = 64 << 10;

/// A push whose pack is stored and that waits for an answer. Dropping it refuses the push and
/// deletes the pack.
///
/// The pack is a file without a name (on Windows one that goes with its handle), so it is also
/// gone when this process dies.
#[must_use]
pub struct HeldPush {
    upload: Upload,
    pack: File,
    client: Client,
    shared: Arc<Shared>,
    /// Among those with a stored pack.
    _place: OwnedSemaphorePermit,
}

impl fmt::Debug for HeldPush {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("HeldPush").field(self.push()).finish()
    }
}

/// The git in the sandbox that waits for the end of a push.
#[derive(Debug, Clone)]
pub struct Client(mpsc::Sender<(Outcome, Vec<u8>)>);

impl Client {
    /// Returns when git has left, or has been told.
    pub async fn gone(&self) {
        self.0.closed().await;
    }

    /// Tells git how it ended. The messages are those of [`HeldPush::send`], or empty. Only the
    /// first call counts. If every copy is dropped without one, git hears that nobody knows.
    pub fn tell(&self, outcome: Outcome, messages: Vec<u8>) {
        let _gone = self.0.try_send((outcome, messages));
    }
}

/// Reads a push and has it wait. The head of the answer goes out at once and the outcome when
/// it is known: a client that waits for a head may give up, and git shows a first line.
pub(super) async fn receive(shared: &Arc<Shared>, reader: CommandReader, mut body: Body) -> Answer {
    let deadline = Instant::now() + shared.limits.push_time;
    let read = timeout_at(deadline, read(shared, reader, &mut body)).await;
    let (held, answer, mut told) = match read.unwrap_or_else(|_| Err(push::refuse(LATE))) {
        Ok(Some(waiting)) => waiting,
        Ok(None) => return result("receive-pack", Bytes::new()),
        Err(refusal) => {
            // git reads no answer before it has sent everything.
            let rest = async { while let Ok(Some(_)) = body.next().await {} };
            let _read = timeout_at(deadline, rest).await;
            return result("receive-pack", refusal);
        }
    };
    while let Err(turn) = take_turn(shared) {
        sleep_until(turn).await;
    }
    let question = Question::Push(Box::new(held));
    if shared.questions.send(question).await.is_err() {
        let refusal = answer.refuse("nobody can be asked for an approval now");
        return result("receive-pack", refusal);
    }
    stream(RESULT, move |mut writer| async move {
        let waiting = answer.message("PieCrust: this push waits for your approval");
        if !waiting.is_empty() && writer.send_data(waiting.into()).await.is_err() {
            return;
        }
        let (outcome, messages) = told.recv().await.unwrap_or((Outcome::Unknown, Vec::new()));
        let last = answer.write(&outcome, &messages);
        let _gone = writer.send_data(last.into()).await;
    })
}

/// Makes the next question wait, or says when this one may be asked. A client that leaves
/// before its turn costs nobody else a turn.
pub(crate) fn take_turn(shared: &Shared) -> Result<(), Instant> {
    let next = shared.next_question.lock();
    let mut next = next.unwrap_or_else(PoisonError::into_inner);
    let now = Instant::now();
    if *next > now {
        return Err(*next);
    }
    *next = now + shared.limits.question_pause;
    Ok(())
}

type Waiting = (HeldPush, push::Answer, mpsc::Receiver<(Outcome, Vec<u8>)>);

/// Reads the ref updates and stores the pack. `None` is git's test before a large push. An
/// error is the whole answer to git.
async fn read(
    shared: &Arc<Shared>,
    mut reader: CommandReader,
    body: &mut Body,
) -> Result<Option<Waiting>, Vec<u8>> {
    let (commands, first) = loop {
        let piece = body.next().await.map_err(push::refuse)?;
        let piece = piece.ok_or_else(|| push::refuse("the push ends too early"))?;
        let read = reader.read(&piece);
        match read.map_err(|refusal| push::refuse(&refusal.to_string()))? {
            Progress::More(next) => reader = next,
            Progress::Done(None, _) => return Ok(None),
            Progress::Done(Some(commands), rest) => break (commands, piece.slice_ref(rest)),
        }
    };
    let answer = commands.answer();
    let stored = store(shared, commands, first, body).await;
    let (upload, pack, place) = stored.map_err(|reason| answer.refuse(&reason))?;
    let (tell, told) = mpsc::channel(1);
    let held = HeldPush {
        upload,
        pack,
        client: Client(tell),
        shared: shared.clone(),
        _place: place,
    };
    Ok(Some((held, answer, told)))
}

async fn store(
    shared: &Shared,
    commands: Commands,
    first: Bytes,
    body: &mut Body,
) -> Result<(Upload, File, OwnedSemaphorePermit), String> {
    let mut pack = commands.decide().map_err(|refusal| refusal.to_string())?;
    let place = shared.pushes.clone().try_acquire_owned();
    let place = place.map_err(|_| "too many pushes wait already")?;
    let no_room = |_| "PieCrust has no room to store the push";
    let mut file = File::from_std(unnamed(&shared.packs).map_err(no_room)?);
    let mut next = Some(first);
    while let Some(piece) = next {
        pack.add(&piece).map_err(|refusal| refusal.to_string())?;
        file.write_all(&piece).await.map_err(no_room)?;
        next = body.next().await?;
    }
    file.flush().await.map_err(no_room)?;
    let upload = pack.finish().map_err(|refusal| refusal.to_string())?;
    Ok((upload, file, place))
}

/// A new file that only this process can read, and that the system deletes when it is closed.
fn unnamed(directory: &Path) -> io::Result<std::fs::File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    // FILE_FLAG_DELETE_ON_CLOSE. Nobody else may open it.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0400_0000).share_mode(0);
    }
    let name = format!("{:016x}.pack", RandomState::new().hash_one(0_u8));
    let path = directory.join(name);
    let file = options.open(&path)?;
    #[cfg(unix)]
    std::fs::remove_file(&path)?;
    Ok(file)
}

impl HeldPush {
    /// What the user has to see. The approval is compared with it.
    pub fn push(&self) -> &Push {
        self.upload.push()
    }

    pub fn client(&self) -> Client {
        self.client.clone()
    }

    /// Carries the push out: one request to GitHub, which is connected to only now. The second
    /// value is GitHub's text for the user of git.
    ///
    /// The outcome is a refusal if nothing was sent. From the first byte on it is unknown
    /// until GitHub has reported, and it stays unknown if this is dropped. Nothing is ever sent
    /// again.
    pub async fn send(self, approved: Approved<Push>) -> (Outcome, Vec<u8>) {
        let not_sent = |reason: &str| (Outcome::Refused(reason.to_owned()), Vec::new());
        let Self {
            upload,
            mut pack,
            shared,
            ..
        } = self;
        let Some(sending) = upload.send(approved) else {
            return not_sent("the approval was for another push");
        };
        if pack.rewind().await.is_err() {
            return not_sent("the stored push cannot be read");
        }
        let (writer, content) = Channel::new(1);
        let made = request(&shared, &sending.path, content);
        let Ok(mut request) = made.and_then(|mut request| {
            post(&mut request, "receive-pack")?;
            Ok(request)
        }) else {
            return not_sent("the request cannot be written");
        };
        let length = HeaderValue::from(sending.content_length);
        request.headers_mut().insert(CONTENT_LENGTH, length);
        let connected = tunnel::https(&shared, HOST).await;
        let Ok((mut sender, _connection)) = connected else {
            return not_sent("GitHub could not be reached, and nothing was sent");
        };

        let idle = shared.limits.git_idle;
        let (over, sent) = oneshot::channel::<()>();
        let left = sending.content_length - sending.section.len() as u64;
        let feeding = async {
            feed(sending.section, pack.take(left), writer, idle).await;
            drop(over);
            // The answer decides when this is over.
            std::future::pending::<()>().await;
        };
        let mut report = sending.report;
        let answering = async {
            let mut answer = std::pin::pin!(sender.send_request(request));
            // There may be one before everything is sent. After that, the wait has a limit.
            let answer = tokio::select! {
                answer = &mut answer => answer.ok()?,
                _ = sent => timeout(idle, answer).await.ok()?.ok()?,
            };
            let status = answer.status().as_u16();
            if status == 200 && !is(answer.headers(), RESULT) {
                return None;
            }
            listen(answer.into_body(), &mut report, idle).await;
            Some(status)
        };
        let status = tokio::select! {
            status = answering => status,
            () = feeding => None,
        };
        // No status is 0, so without one the outcome is unknown.
        report.finish(status.unwrap_or(0))
    }
}

/// Sends the ref updates and exactly the stored pack. If either side fails, the request stays
/// incomplete.
async fn feed(section: Vec<u8>, mut pack: Take<File>, mut to: Writer, idle: Duration) {
    let mut piece = section;
    while !piece.is_empty() {
        let sent = timeout(idle, to.send_data(piece.into())).await;
        if !matches!(sent, Ok(Ok(()))) {
            return to.abort(io::ErrorKind::TimedOut.into());
        }
        piece = Vec::with_capacity(PIECE);
        if pack.read_buf(&mut piece).await.is_err() {
            return to.abort(io::ErrorKind::UnexpectedEof.into());
        }
    }
}

/// Reads GitHub's report to its end, or to the point where the connection breaks.
async fn listen(mut body: Incoming, report: &mut ReportReader, idle: Duration) {
    while let Ok(Some(Ok(frame))) = timeout(idle, body.frame()).await {
        report.read(&frame.into_data().unwrap_or_default());
    }
}
