//! The thread behind one recording. It ends when the words are there, when it fails, or when the
//! UI drops its end, and it takes what it started with it.

use std::fs::{self, File};
use std::io::{self, Read, Write};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use super::{Engine, Heard};

/// How often a thread looks whether the UI still wants something.
const TICK: Duration = Duration::from_millis(50);
/// The recording is 16 kHz, 16 bit, one channel.
const RATE: u32 = 16_000;
/// Bytes of one second of it.
const SECOND: u32 = RATE * 2;
/// The most sound that is kept: a little more than the limit.
const MAX_SOUND: u64 = 61 * SECOND as u64;
/// How long whisper may take with it.
const WHISPER: Duration = Duration::from_secs(120);
/// What whisper or the settings may say.
const MAX_SAID: u64 = 64 * 1024;

pub(super) enum End {
    /// The UI has gone on.
    Cancelled,
    Failed(String),
}

fn failed(why: impl Into<String>) -> End {
    End::Failed(why.into())
}

pub(super) fn read_settings(path: &Path) -> Option<Vec<u8>> {
    let mut text = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_SAID)
        .read_to_end(&mut text)
        .ok()?;
    Some(text)
}

pub(super) fn work(
    engine: Engine,
    folder: &Path,
    install: bool,
    limit: Duration,
    stops: &Receiver<()>,
    says: &SyncSender<Heard>,
) {
    #[cfg(unix)]
    sweep(folder);
    let ended = match engine {
        #[cfg(target_os = "macos")]
        Engine::App(app) => helper::listen(&app, folder, install, limit, stops, says),
        #[cfg(not(target_os = "macos"))]
        Engine::App(_) => Err(failed("이 시스템에는 이 음성 입력이 없습니다")),
        Engine::Whisper { .. } if install => Err(failed("모델은 직접 받아서 설정에 적어야 합니다")),
        Engine::Whisper {
            recorder,
            whisper,
            model,
        } => write_down(&recorder, &whisper, &model, folder, limit, stops, says),
    };
    if let Err(End::Failed(why)) = ended {
        // Nobody listens if the UI has gone on.
        drop(says.send(Heard::Failed(why)));
    }
}

/// A folder of this user alone, gone when it is dropped, and locked while it lasts. The lock
/// tells one in use from one that a killed UI left. The number in its name would not: another
/// program may have it by now.
struct Scratch {
    folder: PathBuf,
    _lock: Option<File>,
}

impl Scratch {
    fn new(under: &Path) -> Result<Self, End> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let folder = under.join(format!("voice-{}-{next}", std::process::id()));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        builder.mode(0o700);
        builder
            .recursive(true)
            .create(under)
            // Not recursive: a folder that is already there is somebody else's.
            .and_then(|()| builder.recursive(false).create(&folder))
            .map_err(|error| not_started(&folder, &error))?;
        // Before anything is in it. Where the disk has no locks, nothing is removed either.
        let lock = File::open(&folder).ok();
        if let Some(lock) = &lock {
            lock.lock().ok();
        }
        Ok(Self {
            folder,
            _lock: lock,
        })
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.folder));
    }
}

/// Removes what a UI that was killed left under `under`: a recording, or a socket. Only folders
/// of this user named as [`Scratch`] names them, `voice-<number>-<number>`, and nothing through
/// a link. A user may keep anything else there, as a model for whisper.
#[cfg(unix)]
fn sweep(under: &Path) {
    let Ok(user) = fs::metadata(under).map(|under| under.uid()) else {
        return;
    };
    let Ok(entries) = fs::read_dir(under) else {
        return;
    };
    for entry in entries.flatten() {
        let number = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        let named = entry
            .file_name()
            .to_str()
            .and_then(|name| name.strip_prefix("voice-")?.split_once('-'))
            .is_some_and(|(process, count)| number(process) && number(count));
        // Of the entry itself, also where that is a link.
        let own = |found: fs::Metadata| found.is_dir() && found.uid() == user;
        if !named || !entry.metadata().is_ok_and(own) {
            continue;
        }
        let path = entry.path();
        let Ok(folder) = File::open(&path) else {
            continue;
        };
        // Looked at once the lock is ours. An empty one may be on its way: what is in a folder
        // comes after its lock.
        if folder.try_lock().is_ok()
            && fs::read_dir(&path).is_ok_and(|mut inside| inside.next().is_some())
        {
            drop(fs::remove_dir_all(&path));
        }
    }
}

/// A child that does not outlive the recording.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

/// The user reads this, so only the last name of the path is in it.
fn not_started(path: &Path, error: &io::Error) -> End {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    failed(format!(
        "받아쓰기 프로그램을 시작하지 못했습니다 ({name}: {error})"
    ))
}

/// Starts a program of the user's, and reads up to `most` bytes of what it writes.
#[expect(
    clippy::disallowed_methods,
    reason = "this crate starts the recorder and whisper, and reads what PulseAudio needs"
)]
fn start(program: &Path, args: &[&str], most: u64) -> Result<(Running, Receiver<Vec<u8>>), End> {
    let mut command = Command::new(program);
    command
        .args(args)
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // Where the sound server is, under WSLg for example.
    for name in ["HOME", "PULSE_SERVER", "XDG_RUNTIME_DIR"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    let mut child = command
        .spawn()
        .map_err(|error| not_started(program, &error))?;
    let stdout = child.stdout.take();
    let (send, read) = sync_channel(1);
    thread::spawn(move || {
        let mut said = Vec::new();
        if let Some(mut stdout) = stdout {
            drop(stdout.by_ref().take(most).read_to_end(&mut said));
            // So that it is never held up.
            drop(io::copy(&mut stdout, &mut io::sink()));
        }
        drop(send.send(said));
    });
    Ok((Running(child), read))
}

fn write_down(
    recorder: &Path,
    whisper: &Path,
    model: &Path,
    folder: &Path,
    limit: Duration,
    stops: &Receiver<()>,
    says: &SyncSender<Heard>,
) -> Result<(), End> {
    let tell = |heard| says.send(heard).map_err(|_| End::Cancelled);
    let raw = ["--format=s16le", "--rate=16000", "--channels=1"];
    let (mut running, sound) = start(recorder, &raw, MAX_SOUND)?;
    tell(Heard::Listening)?;
    let since = Instant::now();
    while since.elapsed() < limit {
        match stops.recv_timeout(TICK) {
            Ok(()) => break,
            Err(RecvTimeoutError::Disconnected) => return Err(End::Cancelled),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if !matches!(running.0.try_wait(), Ok(None)) {
            return Err(failed("녹음 프로그램이 끝났습니다. 마이크를 확인하세요"));
        }
    }
    drop(running);
    let sound = sound
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| failed("녹음을 읽지 못했습니다"))?;
    // Less than a tenth of a second says nothing.
    if sound.len() < SECOND as usize / 10 {
        return tell(Heard::Text(String::new()));
    }
    let scratch = Scratch::new(folder)?;
    let wav = scratch.folder.join("said.wav");
    write_wav(&wav, &sound).map_err(|error| failed(error.to_string()))?;
    let (Some(model), Some(file)) = (model.to_str(), wav.to_str()) else {
        return Err(failed("모델이나 폴더의 경로가 글이 아닙니다"));
    };
    let args = ["-m", model, "-l", "ko", "-nt", "-np", "-f", file];
    let (mut running, words) = start(whisper, &args, MAX_SAID)?;
    let since = Instant::now();
    let status = loop {
        match stops.recv_timeout(TICK) {
            Err(RecvTimeoutError::Disconnected) => return Err(End::Cancelled),
            Ok(()) | Err(RecvTimeoutError::Timeout) => {}
        }
        if let Ok(Some(status)) = running.0.try_wait() {
            break status;
        }
        if since.elapsed() > WHISPER {
            return Err(failed("whisper가 너무 오래 걸립니다"));
        }
    };
    // The recording is gone before the words are there.
    drop(scratch);
    let words = words
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| failed("whisper의 답을 읽지 못했습니다"))?;
    if !status.success() {
        return Err(failed("whisper가 실패했습니다. 모델 파일을 확인하세요"));
    }
    let words = String::from_utf8_lossy(&words);
    tell(Heard::Text(
        words.split_whitespace().collect::<Vec<_>>().join(" "),
    ))
}

/// The raw sound with the header that says what it is, readable by this user alone.
fn write_wav(path: &Path, sound: &[u8]) -> io::Result<()> {
    let length = u32::try_from(sound.len()).map_err(io::Error::other)?;
    let header: [&[u8]; 13] = [
        b"RIFF",
        &(length + 36).to_le_bytes(),
        b"WAVE",
        b"fmt ",
        &16_u32.to_le_bytes(),
        // PCM, one channel.
        &1_u16.to_le_bytes(),
        &1_u16.to_le_bytes(),
        &RATE.to_le_bytes(),
        &SECOND.to_le_bytes(),
        &2_u16.to_le_bytes(),
        &16_u16.to_le_bytes(),
        b"data",
        &length.to_le_bytes(),
    ];
    let mut new = fs::OpenOptions::new();
    new.write(true).create_new(true);
    #[cfg(unix)]
    new.mode(0o600);
    let mut file = new.open(path)?;
    file.write_all(&header.concat())?;
    file.write_all(sound)
}

/// The helper app of macOS and the socket between it and the UI.
#[cfg(target_os = "macos")]
pub(super) mod helper {
    use std::os::unix::net::{UnixListener, UnixStream};

    use std::sync::mpsc::TryRecvError;

    use serde_json::Value;

    use super::*;

    /// How long LaunchServices may take until the helper calls.
    const STARTUP: Duration = Duration::from_secs(10);
    /// How long the words may take after the end of the recording.
    const PATIENCE: Duration = Duration::from_secs(15);
    const MAX_LINE: usize = 64 * 1024;

    pub(super) fn listen(
        app: &Path,
        folder: &Path,
        install: bool,
        limit: Duration,
        stops: &Receiver<()>,
        says: &SyncSender<Heard>,
    ) -> Result<(), End> {
        with(
            folder,
            |socket| open(app, socket, install),
            limit,
            stops,
            says,
        )
    }

    /// `launch` makes the helper call the socket that it is given.
    pub(in crate::voice) fn with(
        folder: &Path,
        launch: impl FnOnce(&Path) -> Result<(), End>,
        limit: Duration,
        stops: &Receiver<()>,
        says: &SyncSender<Heard>,
    ) -> Result<(), End> {
        let broken = |error: io::Error| failed(format!("음성 입력을 시작하지 못했습니다: {error}"));
        let scratch = Scratch::new(folder)?;
        let socket = scratch.folder.join("s");
        let listener = UnixListener::bind(&socket).map_err(broken)?;
        listener.set_nonblocking(true).map_err(broken)?;
        launch(&socket)?;
        let since = Instant::now();
        let stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(broken(error)),
            }
            if since.elapsed() > STARTUP {
                return Err(failed("음성 입력 프로그램이 대답하지 않습니다"));
            }
            // Ending it before it has begun is giving it up.
            if stops.recv_timeout(TICK) != Err(RecvTimeoutError::Timeout) {
                return Err(End::Cancelled);
            }
        };
        stream.set_nonblocking(false).map_err(broken)?;
        let owner = fs::metadata(&scratch.folder).map_err(broken)?.uid();
        let stream = from_user(stream, owner).map_err(broken)?;
        talk(stream, limit, stops, says)
    }

    /// The stream, if a process of this user is at its other end.
    fn from_user(stream: UnixStream, user: u32) -> io::Result<UnixStream> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .build()?;
        let _inside = runtime.enter();
        stream.set_nonblocking(true)?;
        let stream = tokio::net::UnixStream::from_std(stream)?;
        if stream.peer_cred()?.uid() != user {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        let stream = stream.into_std()?;
        stream.set_nonblocking(false)?;
        Ok(stream)
    }

    /// Not a child of this process: what LaunchServices starts is responsible for itself.
    #[expect(
        clippy::disallowed_methods,
        reason = "this crate opens the voice helper and nothing else with it"
    )]
    fn open(app: &Path, socket: &Path, install: bool) -> Result<(), End> {
        let status = Command::new("/usr/bin/open")
            // A helper of its own for each recording, and the window stays where it is.
            .args(["-n", "-g"])
            .arg(app)
            .args(["--args", "--connect"])
            .arg(socket)
            .arg("ko-KR")
            .args(install.then_some("--install"))
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        match status {
            Ok(status) if status.success() => Ok(()),
            _ => Err(failed(
                "음성 입력 프로그램을 열 수 없습니다. macOS 26 이상이 필요합니다",
            )),
        }
    }

    fn talk(
        mut stream: UnixStream,
        limit: Duration,
        stops: &Receiver<()>,
        says: &SyncSender<Heard>,
    ) -> Result<(), End> {
        let broken = |_: io::Error| failed("음성 입력이 끊겼습니다");
        stream.set_read_timeout(Some(TICK)).map_err(broken)?;
        let (mut since, mut stopped) = (None::<Instant>, None::<Instant>);
        let mut waiting = Vec::new();
        loop {
            let asked = match stops.try_recv() {
                Ok(()) => true,
                Err(TryRecvError::Empty) => false,
                Err(TryRecvError::Disconnected) => return Err(End::Cancelled),
            };
            let over = since.is_some_and(|since| since.elapsed() >= limit);
            if stopped.is_none() && (asked || over) {
                stream.write_all(b"stop\n").map_err(broken)?;
                stopped = Some(Instant::now());
            }
            if stopped.is_some_and(|at| at.elapsed() > PATIENCE) {
                return Err(failed("글로 바꾸지 못했습니다"));
            }
            let mut chunk = [0; 4096];
            match stream.read(&mut chunk) {
                Ok(0) => return Err(failed("음성 입력이 끊겼습니다")),
                Ok(read) => waiting.extend_from_slice(chunk.get(..read).unwrap_or_default()),
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) => {}
                Err(error) => return Err(broken(error)),
            }
            while let Some(end) = waiting.iter().position(|byte| *byte == b'\n') {
                let line: Vec<u8> = waiting.drain(..=end).collect();
                let heard = parse(&line).ok_or_else(|| failed("음성 입력의 답이 이상합니다"))?;
                if matches!(heard, Heard::Listening) {
                    since = Some(Instant::now());
                }
                let last = !matches!(heard, Heard::Listening | Heard::Partial(_));
                says.send(heard).map_err(|_| End::Cancelled)?;
                if last {
                    return Ok(());
                }
            }
            if waiting.len() > MAX_LINE {
                return Err(failed("음성 입력의 답이 이상합니다"));
            }
        }
    }

    fn parse(line: &[u8]) -> Option<Heard> {
        let value: Value = serde_json::from_slice(line).ok()?;
        let text = || Some(value.get("text")?.as_str()?.to_owned());
        Some(match value.get("event")?.as_str()? {
            "listening" => Heard::Listening,
            "partial" => Heard::Partial(text()?),
            "final" => Heard::Text(text()?),
            "installed" => Heard::Installed,
            "error" => match value.get("code")?.as_str()? {
                "no_model" => Heard::NoModel,
                "mic_denied" => Heard::Failed(
                    "마이크를 쓸 수 없습니다. 시스템 설정 > 개인정보 보호 및 보안 > 마이크에서 PieCrustVoice를 허용하세요"
                        .into(),
                ),
                "no_input" => Heard::Failed("마이크가 없습니다".into()),
                "unsupported" => {
                    Heard::Failed("이 Mac은 기기 안 음성 인식을 지원하지 않습니다".into())
                }
                _ => Heard::Failed("음성 인식에 실패했습니다".into()),
            },
            _ => return None,
        })
    }
}
