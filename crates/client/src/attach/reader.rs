//! What the user names is read on a thread of its own, one file after the other, so that no UI
//! waits for a disk. At most one file's bytes are on their way.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use super::{Attachment, Folders, Picked, open_named, pick_stopped};

/// A file that is still being read after this long is shown as such.
pub const SHOWN_AFTER: Duration = Duration::from_millis(200);
/// Why a prompt does not go yet.
pub const STILL_READING: &str = "첨부 파일을 읽는 중입니다. 다 읽은 뒤에 보내세요";
/// Why a file is refused while too many reads hang.
const HANGING: &str = "앞의 파일을 아직 읽지 못해 더 첨부할 수 없습니다";
const NO_THREAD: &str = "파일을 읽을 수 없습니다";
/// Threads that may be left behind in a read or an open that does not end.
const MOST_BEHIND: usize = 4;

/// How one file is read. It ends early once the flag is set, if it can.
pub type Read = Arc<dyn Fn(&Path, &Folders, &AtomicBool) -> Result<Picked, String> + Send + Sync>;
type Wake = Arc<dyn Fn() + Send + Sync>;

enum What {
    File(PathBuf, Folders),
    Bytes(Vec<u8>),
}

struct Job {
    id: u64,
    name: String,
    /// Where it was named, to tell one that is named again.
    path: Option<PathBuf>,
    words: String,
    named: Duration,
    /// `None` once the thread has it.
    what: Option<What>,
    stop: Arc<AtomicBool>,
}

/// One that was named and has not come yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    pub id: u64,
    pub name: String,
    /// When the user named it.
    pub named: Duration,
}

/// One that has been read, or could not be.
#[derive(Debug)]
pub struct Done {
    /// What the caller said beside the path.
    pub words: String,
    /// When the user named it.
    pub named: Duration,
    pub name: String,
    pub picked: Result<Picked, String>,
}

#[derive(Default)]
struct State {
    /// The first is the one that is read.
    queue: VecDeque<Job>,
    done: Vec<Done>,
    /// The number of the thread whose reads count.
    worker: u64,
    busy: bool,
    /// Threads that still run and whose read nobody wants any more.
    behind: usize,
    wake: Option<Wake>,
}

impl State {
    fn finish(&mut self, job: Job, picked: Result<Picked, String>) {
        self.done.push(Done {
            words: job.words,
            named: job.named,
            name: job.name,
            picked,
        });
    }

    fn refuse_all(&mut self, why: &str) {
        while let Some(job) = self.queue.pop_front() {
            self.finish(job, Err(why.to_owned()));
        }
    }

    /// Leaves the thread behind that reads now.
    fn abandon(&mut self) {
        self.worker += 1;
        self.busy = false;
        self.behind += 1;
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One of each UI. Dropping it waits for nothing.
pub struct Reader {
    state: Arc<Mutex<State>>,
    read: Read,
    ids: u64,
}

impl Default for Reader {
    fn default() -> Self {
        let read = |path: &Path, folders: &Folders, stop: &AtomicBool| {
            pick_stopped(path, folders, open_named, stop)
        };
        Self {
            state: Arc::default(),
            read: Arc::new(read),
            ids: 0,
        }
    }
}

impl Reader {
    /// Another way to read, so that a test can hold a read.
    pub fn reads_with(&mut self, read: Read) {
        self.read = read;
    }

    /// `wake` is called on the reading thread when something is ready for [`take`](Self::take).
    pub fn wakes(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        lock(&self.state).wake = Some(wake);
    }

    /// Reads a file that the user named at `named`. `words` come back with it. A path that is
    /// still waiting is not read a second time. Ask [`take`](Self::take) after it: a refusal is
    /// there at once.
    pub fn read(&mut self, path: &Path, words: String, folders: &Folders, named: Duration) {
        let resolved = folders.workspace.join(path);
        let waits = |job: &Job| job.path.as_ref() == Some(&resolved);
        if lock(&self.state).queue.iter().any(waits) {
            return;
        }
        let name = path.file_name().unwrap_or(path.as_os_str());
        let name = name.to_string_lossy().into_owned();
        let what = What::File(path.to_owned(), folders.clone());
        self.add(name, Some(resolved), words, named, what);
    }

    /// The same for what no file has, such as the image of the clipboard.
    pub fn bytes(&mut self, name: String, bytes: Vec<u8>, named: Duration) {
        self.add(name, None, String::new(), named, What::Bytes(bytes));
    }

    fn add(
        &mut self,
        name: String,
        path: Option<PathBuf>,
        words: String,
        named: Duration,
        what: What,
    ) {
        self.ids += 1;
        lock(&self.state).queue.push_back(Job {
            id: self.ids,
            name,
            path,
            words,
            named,
            what: Some(what),
            stop: Arc::default(),
        });
        self.start();
    }

    fn start(&self) {
        let mut state = lock(&self.state);
        if state.busy || state.queue.is_empty() {
            return;
        }
        if state.behind >= MOST_BEHIND {
            state.refuse_all(HANGING);
            return;
        }
        state.worker += 1;
        let (shared, read, me) = (
            Arc::clone(&self.state),
            Arc::clone(&self.read),
            state.worker,
        );
        let spawned = thread::Builder::new()
            .name("attached files".to_owned())
            .spawn(move || work(&shared, &read, me));
        match spawned {
            Ok(_) => state.busy = true,
            Err(_) => state.refuse_all(NO_THREAD),
        }
    }

    /// Those that have not come yet, in the order in which they were named.
    pub fn waiting(&self) -> Vec<Waiting> {
        let waiting = |job: &Job| Waiting {
            id: job.id,
            name: job.name.clone(),
            named: job.named,
        };
        lock(&self.state).queue.iter().map(waiting).collect()
    }

    /// Whether something that was named has not been taken yet.
    pub fn is_reading(&self) -> bool {
        let state = lock(&self.state);
        !state.queue.is_empty() || !state.done.is_empty()
    }

    /// What has come, in the order in which it was named.
    pub fn take(&mut self) -> Vec<Done> {
        std::mem::take(&mut lock(&self.state).done)
    }

    /// Nothing comes of this one.
    pub fn cancel(&mut self, id: u64) {
        let mut state = lock(&self.state);
        let Some(at) = state.queue.iter().position(|job| job.id == id) else {
            return;
        };
        if let Some(job) = state.queue.remove(at)
            && job.what.is_none()
        {
            job.stop.store(true, Ordering::Relaxed);
            state.abandon();
        }
        drop(state);
        self.start();
    }

    /// Drops all that is being read or has not been taken. Returns the names.
    pub fn cancel_all(&mut self) -> Vec<String> {
        let mut state = lock(&self.state);
        let done = std::mem::take(&mut state.done);
        let mut names: Vec<String> = done.into_iter().map(|done| done.name).collect();
        let queue = std::mem::take(&mut state.queue);
        for job in queue {
            if job.what.is_none() {
                job.stop.store(true, Ordering::Relaxed);
                state.abandon();
            }
            names.push(job.name);
        }
        names
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.cancel_all();
    }
}

fn work(state: &Mutex<State>, read: &Read, me: u64) {
    loop {
        let (what, name, stop) = {
            let mut state = lock(state);
            if state.worker != me {
                state.behind -= 1;
                return;
            }
            let Some(job) = state.queue.front_mut() else {
                state.busy = false;
                return;
            };
            let Some(what) = job.what.take() else {
                return;
            };
            (what, job.name.clone(), Arc::clone(&job.stop))
        };
        let picked = match what {
            What::File(path, folders) => read(&path, &folders, &stop),
            What::Bytes(bytes) => Ok(Picked::File(Attachment::new(name, bytes))),
        };
        let wake = {
            let mut state = lock(state);
            if state.worker != me {
                state.behind -= 1;
                return;
            }
            if let Some(job) = state.queue.pop_front() {
                state.finish(job, picked);
            }
            state.wake.clone()
        };
        if let Some(wake) = wake {
            wake();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;
    use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
    use std::time::Instant;

    use super::*;

    /// Reads that wait until the test lets them end, by the name of the file.
    struct Held {
        reader: Reader,
        began: Receiver<(String, SyncSender<()>, Arc<AtomicBool>)>,
    }

    fn held() -> Held {
        let (begins, began) = sync_channel(64);
        let begins = Mutex::new(begins);
        let read: Read = Arc::new(move |path: &Path, _: &Folders, stop: &AtomicBool| {
            let (lets, waits) = sync_channel::<()>(1);
            let flag = Arc::new(AtomicBool::new(false));
            let name = path.to_string_lossy().into_owned();
            let begins = begins.lock().unwrap().clone();
            begins
                .send((name.clone(), lets, Arc::clone(&flag)))
                .unwrap();
            waits.recv().ok();
            flag.store(stop.load(Ordering::Relaxed), Ordering::Relaxed);
            Ok(Picked::Mention(name))
        });
        let mut reader = Reader::default();
        reader.reads_with(read);
        Held { reader, began }
    }

    impl Held {
        fn read(&mut self, name: &str) {
            let folders = Folders::default();
            self.reader
                .read(Path::new(name), String::new(), &folders, Duration::ZERO);
        }

        fn begins(&self, name: &str) -> (SyncSender<()>, Arc<AtomicBool>) {
            let (began, lets, flag) = self.began.recv_timeout(Duration::from_secs(30)).unwrap();
            assert_eq!(began, name);
            (lets, flag)
        }

        /// What comes until `count` have come.
        fn taken(&mut self, count: usize) -> Vec<Result<Picked, String>> {
            let end = Instant::now() + Duration::from_secs(30);
            let mut taken = Vec::new();
            while taken.len() < count {
                assert!(Instant::now() < end, "{taken:?}");
                taken.extend(self.reader.take().into_iter().map(|done| done.picked));
                thread::yield_now();
            }
            taken
        }

        fn waiting(&self) -> Vec<String> {
            self.reader
                .waiting()
                .into_iter()
                .map(|it| it.name)
                .collect()
        }
    }

    fn mention(name: &str) -> Result<Picked, String> {
        Ok(Picked::Mention(name.to_owned()))
    }

    #[test]
    fn cp12_files_come_in_another_order_than_they_were_named_or_twice() {
        let mut held = held();
        for name in ["a", "b", "a", "b"] {
            held.read(name);
        }
        assert_eq!(held.waiting(), ["a", "b"]);
        assert!(held.reader.is_reading());
        held.begins("a").0.send(()).unwrap();
        held.begins("b").0.send(()).unwrap();
        assert_eq!(held.taken(2), [mention("a"), mention("b")]);
        assert!(!held.reader.is_reading() && held.waiting().is_empty());
    }

    #[test]
    fn cp12_cancelled_file_comes_in_or_a_hanging_one_keeps_the_next_one_out() {
        let mut held = held();
        held.read("a");
        held.read("b");
        held.read("c");
        let (hangs, stopped) = held.begins("a");
        let ids: Vec<u64> = held.reader.waiting().iter().map(|it| it.id).collect();
        // One that waits is never begun.
        let [first, second, _] = ids[..] else {
            panic!("{ids:?}")
        };
        held.reader.cancel(second);
        held.reader.cancel(first);
        held.begins("c").0.send(()).unwrap();
        assert_eq!(held.taken(1), [mention("c")]);
        // The one that hung comes to its end: it was told to stop, and nothing comes of it.
        drop(hangs);
        let end = Instant::now() + Duration::from_secs(30);
        while !stopped.load(Ordering::Relaxed) || lock(&held.reader.state).behind > 0 {
            assert!(Instant::now() < end);
            thread::yield_now();
        }
        assert!(held.reader.take().is_empty() && !held.reader.is_reading());
    }

    #[test]
    fn cp12_hanging_reads_pile_up_threads_without_an_end() {
        let mut held = held();
        let mut hung = Vec::new();
        for name in ["a", "b", "c", "d"] {
            held.read(name);
            hung.push(held.begins(name).0);
            let id = held.reader.waiting().first().unwrap().id;
            held.reader.cancel(id);
        }
        held.read("e");
        assert_eq!(held.taken(1), [Err(HANGING.to_owned())]);
        // Once one of them has ended there is room again.
        drop(hung.pop());
        let end = Instant::now() + Duration::from_secs(30);
        while lock(&held.reader.state).behind == MOST_BEHIND {
            assert!(Instant::now() < end);
            thread::yield_now();
        }
        held.read("f");
        held.begins("f");
        assert_eq!(held.reader.cancel_all(), ["f"]);
        assert!(!held.reader.is_reading());
    }

    #[test]
    fn cp07_picture_of_the_clipboard_comes_without_its_search_for_a_key() {
        let mut held = held();
        held.reader.bytes(
            "x.png".to_owned(),
            b"-----BEGIN PRIVATE KEY-----".to_vec(),
            Duration::ZERO,
        );
        let taken = held.taken(1);
        assert!(matches!(&taken[..], [Ok(Picked::File(file))] if file.secret));
    }

    #[test]
    fn cp12_read_goes_on_after_it_was_stopped() {
        let stop = AtomicBool::new(false);
        let mut bytes = Vec::new();
        let endless = std::io::repeat(0).take(1 << 20);
        super::super::read_in_pieces(endless, &mut bytes, &stop).unwrap();
        assert_eq!(bytes.len(), 1 << 20);
        stop.store(true, Ordering::Relaxed);
        bytes.clear();
        let more = super::super::read_in_pieces(std::io::repeat(0), &mut bytes, &stop);
        assert!(more.is_err() && bytes.is_empty());
    }
}
