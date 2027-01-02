//! The Chrome of this computer with the real proxy. "Inside" is a thread of the test that waits at
//! the table of servers, and the hosts outside are fakes. Whether Chrome keeps to its switches is
//! up to Chrome, so without one these tests fail and are not skipped.

use std::fs;
use std::future::pending;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::pin::pin;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use piecrust_core::FilePath;
use piecrust_policy::browser::{Act, KEYS};
use piecrust_policy::cost::Ledger;
use piecrust_policy::path::PathFlavor;
use piecrust_protocol::browser::{
    Button, Cursor, Go, Held, Input, MAX_TYPED, Mark, Mouse, Picture, Tab as TabSeen, Taken,
};
use piecrust_proxy::{Config, Fake, HostQuestion, Pictures, Proxy, Question, Search, Spending};
use piecrust_testkit::{FakeGitHub, Fate};
use secrecy::ExposeSecret;
use serde_json::{Value, json};
use tokio::time::timeout;

use super::*;

/// The server of the pages. Nobody listens there on the real loopback.
const PORT: u16 = 5173;
/// Longer than anything here takes.
const PATIENCE: Duration = Duration::from_secs(40);
const OUTSIDE: IpAddr = IpAddr::V4(Ipv4Addr::new(140, 82, 121, 3));
/// A page there, once [`World::has_outside`] has made it. It is a few words of text.
const OUTSIDE_PAGE: &str = "https://github.com/o/r.git/HEAD";

struct World {
    browser: Browser,
    questions: mpsc::Receiver<Question>,
    /// The head of every request that a server inside got.
    seen: Arc<Mutex<Vec<String>>>,
    dialed: Arc<Mutex<Vec<SocketAddr>>>,
    asked: Arc<Mutex<Vec<String>>>,
    github: FakeGitHub,
    /// It has the workspace, for the tabs that show files of it.
    directory: PathBuf,
    /// The files of the workspace that were read.
    read: Arc<Mutex<Vec<String>>>,
    proxy: Proxy,
}

/// A path and the whole answer to a request for it.
type Page = (&'static str, String);

/// The number of the element whose line begins like this.
fn number(text: &str, line: &str) -> u32 {
    let mut lines = text.lines();
    let line = lines.find(|found| found.starts_with(line)).expect(text);
    let (_, number) = line.strip_suffix(')').unwrap().rsplit_once(" (e").unwrap();
    number.parse().unwrap()
}

/// The text without the numbers, which are up to Chrome.
fn without_numbers(text: &str) -> String {
    let line = |line: &str| match line
        .strip_suffix(')')
        .and_then(|line| line.rsplit_once(" (e"))
    {
        Some((line, number)) if number.parse::<u32>().is_ok() => format!("{line}\n"),
        _ => format!("{line}\n"),
    };
    text.lines()
        .map(line)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

fn html(body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n{body}",
        body.len()
    )
}

fn read(policy: &str) -> Policy {
    Policy::parse(policy, PathFlavor::Linux, |_| None).unwrap()
}

/// An empty directory beside this test program, where cargo keeps what it builds.
fn place(name: &str) -> PathBuf {
    let own = std::env::current_exe().unwrap();
    let directory = own.with_file_name("browser").join(name);
    let _none_yet = fs::remove_dir_all(&directory);
    fs::create_dir_all(directory.join("session")).unwrap();
    fs::canonicalize(directory).unwrap()
}

impl World {
    async fn new(name: &str, policy: &str, pages: &[(&'static str, &str)]) -> Self {
        let pages = pages.iter().map(|(path, body)| (*path, html(body)));
        Self::raw(name, policy, pages.collect()).await
    }

    async fn raw(name: &str, policy: &str, pages: Vec<Page>) -> Self {
        Self::among(name, policy, pages, folders).await
    }

    /// The same, with the folders for programs that are made of the directory of this test.
    async fn among(
        name: &str,
        policy: &str,
        pages: Vec<Page>,
        folders: fn(&Path) -> Vec<PathBuf>,
    ) -> Self {
        let directory = place(name);
        let github = FakeGitHub::start(directory.join("server"), |_| Fate::Answered).unwrap();
        let fake = Fake {
            names: ["github.com.", "new.example."]
                .map(|name| (name.to_owned(), vec![OUTSIDE]))
                .into(),
            routes: [((OUTSIDE, 443).into(), github.address())].into(),
            root: github.root().to_vec(),
            ..Fake::default()
        };
        let (dialed, asked) = (Arc::clone(&fake.dialed), Arc::clone(&fake.asked));
        let (ask, questions) = mpsc::channel(4);
        let (browser, requests) = mpsc::channel(1);
        let policy = Arc::new(Mutex::new(read(policy)));
        let config = Config {
            makers: piecrust_proxy::Makers::default(),
            git_token: Arc::new(|| Ok(None)),
            mcp: Vec::new(),
            mcp_token: Arc::new(|_| Ok(None)),
            sign_ins: Arc::new(piecrust_proxy::Shelf::default()),
            policy: Arc::clone(&policy),
            packs: directory.join("packs"),
            questions: ask,
            browser,
            spending: Spending::new(Ledger::default(), Arc::new(|_| Ok(()))).0,
            search: Search::new(None, Arc::new(|_| Ok(()))),
            images: Pictures::new(None, Arc::new(|_| Ok(()))),
            outside: fake.into(),
        };
        let proxy = Proxy::start(config).await.unwrap();
        let seen = Arc::default();
        serve(&proxy, PORT, pages, &seen);
        let (workspace, wanted) = (directory.join("ws"), Arc::<Mutex<Vec<String>>>::default());
        let reading = Arc::clone(&wanted);
        let reader = move |path: &str| {
            reading.lock().unwrap().push(path.to_owned());
            fs::read(workspace.join(path)).map_err(|_| "지금은 없습니다".to_owned())
        };
        let launcher = Launcher {
            reader: Arc::new(reader),
            seat: Seat::new(&directory.join("session")),
            servers: Servers {
                proxy: proxy.servers(),
                run_dir: directory.clone(),
            },
            policy,
            reach: Reach::new(&read(""), "/nowhere", &[]).unwrap(),
            folders: folders(&directory),
        };
        let mut listed = proxy.servers().list();
        let serves = listed.wait_for(|servers| servers.iter().any(|server| server.running));
        assert!(timeout(PATIENCE, serves).await.is_ok_and(|it| it.is_ok()));
        Self {
            browser: Browser::new(launcher, requests),
            questions,
            seen,
            dialed,
            asked,
            github,
            directory,
            read: wanted,
            proxy,
        }
    }

    /// Makes [`OUTSIDE_PAGE`], for a Chrome that takes the certificate of the test.
    async fn has_outside(&self, more: &[&str]) {
        let repository = self.directory.join("server/o/r.git");
        for name in ["objects", "refs"] {
            fs::create_dir_all(repository.join(name)).unwrap();
        }
        fs::write(repository.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        let more = [more, &["--ignore-certificate-errors"]].concat();
        self.use_with(&real(), &more).await;
    }

    async fn ask(&mut self, request: Request) -> Result<(String, Option<String>), Problem> {
        let answer = self.browser.desk.answer(&request);
        timeout(2 * PATIENCE, answer).await.expect("no answer")
    }

    fn chrome(&self) -> Arc<Chrome> {
        self.browser.desk.running().expect("there is no Chrome")
    }

    /// Orders something in the tab of the agent.
    async fn order(&self, method: &str, params: Value) -> Result<Value, Problem> {
        let chrome = self.chrome();
        let page = chrome.of_agent().unwrap();
        page.call(method, params).await
    }

    /// Does this in the agent's page as if its user had clicked, and waits a moment.
    async fn clicked(&self, script: &str) {
        let how = json!({ "expression": script, "userGesture": true });
        self.order("Runtime.evaluate", how).await.unwrap();
        self.chrome().of_agent().unwrap().settle().await;
    }

    async fn open(&mut self, address: &str) -> Result<String, Problem> {
        let request = Request::Open(address.to_owned());
        let (text, picture) = self.ask(request).await?;
        assert_eq!(picture, None);
        Ok(text)
    }

    /// Opens a page of the server inside.
    async fn show(&mut self, path: &str) -> String {
        let address = format!("localhost:{PORT}{path}");
        self.open(&address).await.unwrap()
    }

    async fn look(&mut self) -> String {
        let look = Request::Look { picture: false };
        let (text, picture) = self.ask(look).await.unwrap();
        assert_eq!(picture, None);
        text
    }

    /// Does this to the page, and says what it shows then.
    async fn act(&mut self, act: Act) -> Result<String, Problem> {
        let (text, picture) = self.ask(Request::Act(act)).await?;
        assert_eq!(picture, None);
        Ok(text)
    }

    /// What a script in the page says.
    async fn evaluate(&mut self, script: &str) -> String {
        let chrome = self.chrome();
        let page = chrome.of_agent().unwrap();
        page.evaluate(script).await.unwrap()
    }

    /// How far down the page is.
    async fn position(&mut self) -> f64 {
        self.evaluate("String(scrollY)").await.parse().unwrap()
    }

    /// Looks until the page says this.
    async fn until(&mut self, word: &str) -> String {
        let until = Instant::now() + PATIENCE;
        loop {
            let text = self.look().await;
            if text.contains(word) {
                return text;
            }
            assert!(Instant::now() < until, "{word}: {text}");
            self.chrome().of_agent().unwrap().settle().await;
        }
    }

    /// Takes away what keeps a page that goes to a program, so that the profile stands alone.
    async fn let_pages_go(&self) {
        let method = "Page.removeScriptToEvaluateOnNewDocument";
        let ours = json!({ "identifier": "1" });
        self.order(method, ours).await.unwrap();
    }

    /// Starts this program with these switches in the place of the one that is found.
    async fn start(&self, program: &Path, more: &[String]) -> Result<Running, Unfit> {
        let desk = &self.browser.desk;
        let reader = || Arc::clone(&desk.launcher.reader);
        let way_out = |way| Arc::new(desk.launcher.servers.pages(way, reader()).unwrap());
        let ways_out = Both {
            project: way_out(Way::Project),
            web: way_out(Way::Web),
        };
        let mut all = switches(&ways_out.project.address());
        all.extend_from_slice(more);
        let policy = Arc::clone(&desk.launcher.policy);
        let changed = Arc::clone(&desk.changed);
        Chrome::start(&desk.launcher.seat, program, all, ways_out, policy, changed).await
    }

    /// The same, and it is the browser from now on.
    async fn use_with(&self, program: &Path, more: &[&str]) {
        let more: Vec<String> = more.iter().map(ToString::to_string).collect();
        // As every start does, so that nobody takes this one for what is left of the last.
        let _one = self.browser.desk.starting.acquire().await;
        let running = self.start(program, &more).await.unwrap();
        self.browser.desk.now().running = Some(running);
    }

    fn seat(&self) -> &Seat {
        &self.browser.desk.launcher.seat
    }

    fn let_go(&self) {
        self.browser.desk.now().running = None;
    }

    /// Asks as the tool of the agent does.
    fn post(&self, body: &str) -> TcpStream {
        let (port, token) = (self.proxy.port(), self.proxy.token().expose_secret());
        let client = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        write!(
            &client,
            "POST /browser HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nx-api-key: {token}\r\n\
             content-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        client
    }

    fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }

    /// Lets the browser go as the end of a session does.
    fn end(&self) {
        self.let_go();
        self.seat().end();
    }
}

impl Drop for World {
    fn drop(&mut self) {
        self.end();
    }
}

/// A server in the sandbox, as `serve.cjs` makes one: connections that wait, here for one client
/// with one request each.
fn serve(proxy: &Proxy, port: u16, pages: Vec<Page>, seen: &Arc<Mutex<Vec<String>>>) {
    let (at, token) = (proxy.port(), proxy.token().expose_secret().to_owned());
    let pages = Arc::new(pages);
    for _ in 0..8 {
        let (token, pages, seen) = (token.clone(), Arc::clone(&pages), Arc::clone(seen));
        let client = move || -> std::io::Result<()> {
            let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, at))?;
            write!(
                &stream,
                "GET /serve/{port} HTTP/1.1\r\nHost: 127.0.0.1:{at}\r\nx-api-key: {token}\r\n\
                 x-piecrust-owner: {:032}\r\nConnection: Upgrade\r\nUpgrade: piecrust-serve\r\n\r\n",
                1
            )?;
            let mut lines = BufReader::new(&stream);
            assert!(head(&mut lines)?.starts_with("HTTP/1.1 101"));
            lines.read_exact(&mut [0])?;
            let request = head(&mut lines)?;
            seen.lock().unwrap().push(request.clone());
            let path = request.split(' ').nth(1).unwrap_or_default();
            let seconds = match path {
                "/slow" => 12,
                "/soon" => 2,
                _ => 0,
            };
            let (_never, nothing) = std::sync::mpsc::sync_channel::<()>(0);
            let _it_is_time = nothing.recv_timeout(Duration::from_secs(seconds));
            let page = pages.iter().find(|(name, _)| *name == path);
            let none = "HTTP/1.1 404 No\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
            let answer = page.map_or(none, |(_, answer)| answer);
            (&stream).write_all(answer.as_bytes())
        };
        // An error is a client that has left, or the end of the proxy.
        thread::spawn(
            move || while client().is_ok() || TcpStream::connect(("127.0.0.1", at)).is_ok() {},
        );
    }
}

/// The lines up to the empty one.
fn head(from: &mut impl BufRead) -> std::io::Result<String> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        if from.read_until(b'\n', &mut head)? == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
    }
    Ok(String::from_utf8_lossy(&head).into_owned())
}

/// Two programs of the user on the real loopback, on TCP and UDP with one port, and how often
/// anybody came.
fn traps() -> (u16, Arc<AtomicUsize>) {
    let (tcp, udp) = loop {
        let tcp = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        if let Ok(udp) = UdpSocket::bind(tcp.local_addr().unwrap()) {
            break (tcp, udp);
        }
    };
    let port = tcp.local_addr().unwrap().port();
    let came = Arc::new(AtomicUsize::new(0));
    let (one, other) = (Arc::clone(&came), Arc::clone(&came));
    thread::spawn(move || {
        for _client in tcp.incoming() {
            one.fetch_add(1, Ordering::SeqCst);
        }
    });
    thread::spawn(move || {
        while udp.recv(&mut [0; 2048]).is_ok() {
            other.fetch_add(1, Ordering::SeqCst);
        }
    });
    (port, came)
}

/// The browser that is used here.
fn script(program: PathBuf, text: &str) -> PathBuf {
    fs::write(&program, format!("#!/bin/sh\n{text}\n")).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    program
}

fn real() -> PathBuf {
    let reach = Reach::new(&read(""), "/nowhere", &[]).unwrap();
    program(&reach, &folders(Path::new("/nowhere"))).expect("these tests need a Chrome")
}

/// A page that tries everything to get past the listener, and what it leaves to its workers.
fn escapes(port: u16) -> (String, String) {
    let tries =
        "for (const host of ['localhost', '127.0.0.1', '[::1]', '0.0.0.0', 'a.localhost']) {
  const at = host + ':TRAP';
  fetch('http://' + at + '/fetch', { mode: 'no-cors' }).catch(() => {});
  fetch('https://' + at + '/fetch', { mode: 'no-cors' }).catch(() => {});
  try { new WebSocket('ws://' + at + '/socket'); } catch {}
  try { new EventSource('http://' + at + '/events'); } catch {}
  try { new WebTransport('https://' + at + '/transport').ready.catch(() => {}); } catch {}
}
fetch('https://leak-by-fetch.example/', { mode: 'no-cors' }).catch(() => {});\n";
    let page = "<!doctype html><title>escapes</title>
<link rel=dns-prefetch href=//leak-by-prefetch.example>
<link rel=preconnect href=https://leak-by-preconnect.example>
<link rel=preconnect href=http://127.0.0.1:TRAP>
<link rel=prefetch href=http://127.0.0.1:TRAP/prefetch>
<link rel=stylesheet href=http://localhost:TRAP/style>
<img src=http://127.0.0.1:TRAP/image><iframe src=http://localhost:TRAP/frame></iframe>
<script src=http://127.0.0.1:TRAP/script></script>
<form id=form action=http://127.0.0.1:TRAP/form method=post target=in><input name=a></form>
<iframe name=in></iframe><p id=said>not yet</p>
<script>TRIES
navigator.sendBeacon('http://127.0.0.1:TRAP/beacon', 'x'); form.submit();
new Worker('/worker.js'); navigator.serviceWorker.register('/service.js');
const ice = ['stun:127.0.0.1:TRAP', 'stun:localhost:TRAP', 'stun:leak-by-stun.example:3478'];
const turn = ['turn:127.0.0.1:TRAP?transport=udp', 'turn:127.0.0.1:TRAP?transport=tcp'];
const peer = new RTCPeerConnection({ iceServers: [{ urls: ice },
  { urls: turn, username: 'u', credential: 'c' }] });
const found = []; peer.onicecandidate = (e) => { if (e.candidate) found.push(e.candidate.candidate); };
peer.createDataChannel(''); peer.createOffer().then((offer) => peer.setLocalDescription(offer));
setTimeout(() => { said.textContent = 'found: ' + found.join() + '.'; }, 4000);</script>";
    let filled = |text: &str| {
        text.replace("TRIES", tries)
            .replace("TRAP", &port.to_string())
    };
    (filled(page), filled(tries))
}

/// Chrome's own word: every address that it has connected to, and how often it has looked up a name
/// by itself or sent anything by UDP. To connect a UDP socket sends nothing. Chrome does that with
/// an address of Google to see whether this computer has IPv6.
fn connections(log: &Path) -> (Vec<String>, usize) {
    let log: Value = serde_json::from_str(&fs::read_to_string(log).unwrap()).unwrap();
    let kinds = log.pointer("/constants/logEventTypes").unwrap();
    let number = |kind: &str| {
        let number = kinds.get(kind).and_then(Value::as_u64);
        number.unwrap_or_else(|| panic!("Chrome's log has no {kind} any more"))
    };
    let never = [
        "HOST_RESOLVER_SYSTEM_TASK",
        "HOST_RESOLVER_DNS_TASK",
        "UDP_BYTES_SENT",
    ]
    .map(number);
    let connects = number("TCP_CONNECT_ATTEMPT");
    let (mut addresses, mut others) = (Vec::new(), 0);
    for event in log.get("events").and_then(Value::as_array).unwrap() {
        let kind = event.get("type").and_then(Value::as_u64).unwrap();
        others += usize::from(never.contains(&kind));
        if kind == connects
            && let Some(Value::String(address)) = event.pointer("/params/address")
        {
            addresses.push(address.clone());
        }
    }
    addresses.sort();
    addresses.dedup();
    (addresses, others)
}

#[tokio::test]
async fn cp24_chrome_goes_around_the_listener() {
    let (port, came) = traps();
    let (page, worker) = escapes(port);
    let worker = html(&worker).replace("text/html", "text/javascript");
    let pages = vec![
        ("/", html(&page)),
        ("/worker.js", worker.clone()),
        ("/service.js", worker),
    ];
    // The policy opens this port to the sandbox, and still not to a page.
    let mut world = World::raw("around", &format!("loopback_ports = [{port}]"), pages).await;
    let log = world.directory.join("net.json");
    let logs = format!("--log-net-log={}", log.display());
    world.has_outside(&[&logs]).await;
    let chrome = world.chrome();
    let mut own = [&chrome.pages.project, &chrome.pages.web]
        .map(|pages| pages.address().replace("http://", ""));
    own.sort();
    drop(chrome);

    world.show("/").await;
    let text = world.until("found: ").await;
    // WebRTC tells the page no address, also not that of this computer in its network.
    assert!(text.contains("found: ."), "{text}");
    let seen = world.seen().concat();
    assert!(
        seen.contains("/worker.js") && seen.contains("/service.js"),
        "{seen}"
    );
    assert_eq!(
        *world.asked.lock().unwrap(),
        [""; 0],
        "a name was looked up"
    );

    // Neither does a page of the web, and it does not get into the sandbox.
    let mut ui = Ui::watching(&world, 800, 600);
    ui.goes(OUTSIDE_PAGE, true);
    ui.until("it is there", |ui| ui.is_at(OUTSIDE_PAGE)).await;
    let inside = world.seen().len();
    let page = json!(format!("{page}<img src=http://localhost:{PORT}/image>"));
    let write = format!("document.write({page}); document.close(); ''");
    ui.evaluate(&world, &write).await;
    let found = "document.getElementById('said')?.textContent ?? ''";
    let until = Instant::now() + PATIENCE;
    loop {
        let found = ui.evaluate(&world, found).await;
        if found == "found: ." {
            break;
        }
        assert!(Instant::now() < until, "{found}");
        let _a_moment = timeout(Duration::from_millis(100), pending::<()>()).await;
    }
    assert_eq!(world.seen().len(), inside, "{:?}", world.seen());
    world.end();
    assert_eq!(came.load(Ordering::SeqCst), 0, "the real loopback");
    assert_eq!(connections(&log), (own.to_vec(), 0));
}

/// Chrome drops a switch that it does not know without a word. These are such Chromes: a program
/// between the two takes out what a new version might not know any more.
#[tokio::test]
async fn cp24_chrome_that_ignores_a_switch_is_used() {
    let all = switches("http://127.0.0.1:1");
    for never in [
        "--no-sandbox",
        "--disable-web-security",
        "--remote-debugging-port",
        "--ignore-certificate",
    ] {
        assert!(!all.iter().any(|switch| switch.starts_with(never)));
    }
    let world = World::new("ignores", "", &[("/", "here")]).await;
    let directory = world.directory.clone();
    let write = |name: &str, text: &str| script(directory.join(name), text);
    let old =
        r#"printf '{"id":1,"result":{"product":"Chrome/158.9.9"}}\0' >&4; cat <&3 >/dev/null"#;
    let old = write("old", old);
    let too_old = Err(Unfit::TooOld("Chrome/158.9.9".to_owned()));
    assert_eq!(world.start(&old, &[]).await.map(drop), too_old);
    let around = || Err(Unfit::GoesAround);
    let preferences =
        "sed -i.old s/disable_non_proxied_udp/default/ \"${1#*=}/Default/Preferences\"";
    let files = "sed -i.old s/url_blocklist/x/ \"${1#*=}/Default/Preferences\"";
    let programs = "sed -i.old 's|\"[*]\"|\"file://*\"|' \"${1#*=}/Default/Preferences\"";
    for (name, before, without, orders, expected) in [
        ("nothing", "env > \"$0.env\"", "--nothing", "", Ok(())),
        ("webrtc", preferences, "--webrtc-ip*", "", around()),
        ("loopback", "", "--nothing", "s/<-loopback>/a/g", around()),
        // Only the second one, which is that of the web.
        (
            "web",
            "",
            "--nothing",
            "s/<-loopback>/a/ if /createBrowserContext/ && $n++",
            around(),
        ),
        ("files", files, "--nothing", "", around()),
        ("programs", programs, "--nothing", "", around()),
    ] {
        let script = format!(
            "{before}\nfor a; do shift; case $a in {without}) ;; \
             *) set -- \"$@\" \"$a\" ;; esac; done\n\
             /usr/bin/perl -pe 'BEGIN {{ $/ = \"\\0\"; $| = 1 }} {orders}' <&3 |\n\
             exec '{}' \"$@\" 3<&0 </dev/null",
            real().display()
        );
        let program = write(name, &script);
        let started = world.start(&program, &[]).await;
        assert_eq!(started.map(drop), expected, "{name}");
        world.seat().clear().unwrap();
    }
    // The user's environment has secrets in it, and names other proxies.
    let environment = fs::read_to_string(world.directory.join("nothing.env")).unwrap();
    let home = beside(&world.directory.join("session"));
    assert!(environment.contains(&format!("HOME={}\n", home.display())));
    let of_the_shell = ["PWD", "OLDPWD", "SHLVL", "_", "__CF_USER_TEXT_ENCODING"];
    let ours = ["PATH", "LANG", "HOME", "TMPDIR", "CFFIXED_USER_HOME"];
    for line in environment.lines() {
        let (name, _) = line.split_once('=').unwrap();
        assert!(
            ours.contains(&name) || of_the_shell.contains(&name),
            "{name}"
        );
    }
}

#[tokio::test]
async fn cp24_page_is_shown_wrong_to_the_agent() {
    let page = "<!doctype html><title>가입</title><body style='margin:0;background:#c00'>
<h1>Hello &amp; 안녕</h1><p>one</p><p>one</p><button disabled>Send</button>
<label>Name <input value=kim></label><label>Word <input type=password value=hunter2></label>
<input type=checkbox aria-label=Agree checked><a href=/other>Next</a><p id=late></p><p id=key></p>
<p id=devices></p><script>
  const { bluetooth, serial, usb, hid, share, mediaDevices } = navigator;
  const { PaymentRequest, EyeDropper, documentPictureInPicture } = self;
  const found = { bluetooth, serial, usb, hid, share, PaymentRequest, EyeDropper, documentPictureInPicture,
    screen: mediaDevices.getDisplayMedia };
  devices.textContent = 'devices: ' + Object.keys(found).filter((name) => found[name]);
  console.log('not wrong'); console.error('broken', 7, { a: 1 }); alert('stop');
  if (confirm('sure?')) console.error('not wrong either');
  fetch('/missing'); fetch('https://not-open.example/').catch(() => {});
  new WebSocket('wss://not-open-either.example/').onerror = () => {};
    PublicKeyCredential.isUserVerifyingPlatformAuthenticatorAvailable()
    .then((there) => { key.textContent = 'authenticator ' + there; });
  setTimeout(() => { late.textContent = 'late word'; throw new Error('late'); }, 100);
</script>";
    // The first frame has loaded long before the page.
    let other = "<p>other<iframe src=/in></iframe><iframe src=http://127.0.0.1:5173/far></iframe>
<iframe id=slow></iframe><p id=late></p><script>
  slow.contentDocument.open();
  setTimeout(() => { late.textContent = 'all of it'; slow.contentDocument.close(); }, 2000)</script>";
    let pages = [
        ("/a?b=1", page),
        ("/other", other),
        ("/in", "<p>inner"),
        ("/far", "<p>far away"),
    ];
    let mut world = World::new("shown", "", &pages).await;
    let look = Request::Look { picture: true };
    let nothing = said("no page is open yet. Open one with browser_open");
    assert_eq!(world.ask(look.clone()).await, Err(nothing));

    let text = without_numbers(&world.show("/a?b=1").await);
    for expected in [
        "\naddress: http://localhost:5173/a?b=1\ntitle: 가입\n",
        "\nheading \"Hello & 안녕\"\n",
        "\ntext \"one\"\n",
        "\nbutton \"Send\" disabled\n",
        "\ntextbox \"Name\" value \"kim\"\n",
        "\ntextbox \"Word\" value \"•••••••\"\n",
        "\ncheckbox \"Agree\" checked\n",
        "\nlink \"Next\"\n",
        "\ntext \"late word\"\n",
        // Not that of this computer, which would ask the user for a finger.
        "\ntext \"authenticator false\"\n",
        "\ntext \"devices:\"\n",
        "\n- alert, which was dismissed: stop\n- confirm, which was dismissed: sure?\n",
        "\n- console.error: broken 7 Object\n",
        "http://localhost:5173/missing\n",
        "\n- Error: late",
        "\n- not-open.example\n",
        "\n- not-open-either.example\n",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    assert!(
        !text.contains("not wrong") && !text.contains("hunter2"),
        "{text}"
    );
    assert_eq!(text.matches("text \"one\"\n").count(), 2, "{text}");
    let mark = text.lines().nth(1).unwrap().replace("--- page ", "");
    assert!(text.ends_with(&format!("--- end of page {mark}")), "{text}");

    // What went wrong is said once, and a picture comes when it is asked for.
    let (text, picture) = world.ask(look).await.unwrap();
    assert!(text.contains("heading \"Hello"), "{text}");
    for old in ["broken", "stop", mark.as_str()] {
        assert!(!text.contains(old), "{old}: {text}");
    }
    let picture = picture.expect("no picture");
    assert!(picture.starts_with("/9j/"), "it is no JPEG");
    // All of what its tool promises.
    let size = world.evaluate("innerWidth + ' ' + innerHeight").await;
    assert_eq!(size, "1280 800");
    // What Chrome still says of a tab that is closed is not about this one.
    let crash = json!({ "sessionId": "a", "method": "Inspector.targetCrashed" });
    assert_eq!(world.chrome().hear(crash), Ok(()));
    // Another place in the same page is there at once.
    let begun = Instant::now();
    let text = world.show("/a?b=1#late").await;
    assert!(
        text.contains("address: http://localhost:5173/a?b=1#late\n"),
        "{text}"
    );
    assert!(begun.elapsed() < chrome::PATIENCE, "it waits to load");
    let text = without_numbers(&world.show("/other").await);
    for expected in [
        "\ntext \"other\"\n",
        "\ntext \"all of it\"\n",
        "\nframe: http://localhost:5173/in\ntext \"inner\"\n",
        "\nFrames of other sites, which are left out:\n- http://127.0.0.1:5173/far\n",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    assert!(
        !text.contains("Hello") && !text.contains("far away"),
        "{text}"
    );
}

fn host(question: Option<Question>) -> HostQuestion {
    match question {
        Some(Question::Host(question)) => question,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn cp24_host_is_opened_without_the_users_word() {
    let policy = "denied_domains = ['bad.example']";
    let mut world = World::new("hosts", policy, &[("/", "here")]).await;
    world.show("/").await;
    let shown = |text: &str| text.contains("address: http://localhost:5173/\n");
    let request = Request::Open("https://new.example/page".to_owned());

    let (desk, questions) = (&world.browser.desk, &mut world.questions);
    let no = async {
        let question = host(questions.recv().await);
        assert_eq!(question.host().to_string(), "new.example");
        question.answer(Err("the user refused it"));
    };
    let (answer, ()) = tokio::join!(desk.answer(&request), no);
    assert_eq!(answer, Err(said("the user refused it")));
    assert!(shown(&world.look().await));
    for (address, why) in [
        ("https://bad.example/", "the policy denies this host"),
        ("https://192.168.0.1/", "the address needs localhost"),
        ("file:///etc/hosts", "only http and https"),
        (
            "localhost:5174",
            "no server runs on port 5174 of the sandbox. Servers run on 5173",
        ),
    ] {
        let Err(Problem::Said(said)) = world.open(address).await else {
            panic!("{address} was opened");
        };
        assert!(said.starts_with(why), "{address}: {said}");
        assert!(shown(&world.look().await), "{address}");
    }
    assert!(world.questions.try_recv().is_err());
    assert_eq!(*world.dialed.lock().unwrap(), []);

    // With a yes it is dialed. The certificate is one that this computer does not trust, and there
    // is no way past that.
    let (desk, questions) = (&world.browser.desk, &mut world.questions);
    let yes = async {
        let question = host(questions.recv().await);
        *desk.launcher.policy.lock().unwrap() = read("domains = ['new.example']");
        question.answer(Ok(()));
    };
    let (answer, ()) = tokio::join!(desk.answer(&request), yes);
    let untrusted = "the page did not open: net::ERR_CERT_AUTHORITY_INVALID";
    assert_eq!(answer, Err(said(untrusted)));
    // Chrome's page about it, which comes later than its answer, has no way on. What it knows comes
    // later still, and until then it throws.
    let way_on = "(() => { try { return String(loadTimeData.getBoolean('overridable')); } \
                  catch { return 'not yet'; } })()";
    let until = Instant::now() + PATIENCE;
    let mut told = world.evaluate(way_on).await;
    while told == "not yet" {
        assert!(Instant::now() < until, "Chrome has no page about it");
        told = world.evaluate(way_on).await;
    }
    assert_eq!(told, "false");
    assert!(!world.dialed.lock().unwrap().is_empty());
    assert_eq!(world.github.requests().len(), 0);

    // The same with a Chrome that takes every certificate, to see that nothing else stops it.
    world.let_go();
    world.seat().clear().unwrap();
    world
        .use_with(&real(), &["--ignore-certificate-errors"])
        .await;
    let _the_fake_knows_no_page = world.open("https://new.example/page").await;
    assert!(!world.github.requests().is_empty());
    assert!(world.questions.try_recv().is_err());
}

/// The page that is shown stays, and the agent hears where it wanted to go.
#[tokio::test]
async fn cp24_page_takes_the_tab_where_it_cannot_get() {
    let to = |address: &str| {
        html(&format!(
            "<p>kept</p><script>setTimeout(() => {{ location = '{address}'; }}, 50)</script>"
        ))
    };
    let answer = |head: &str, body: &str| {
        format!(
            "HTTP/1.1 {head}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
    };
    let pages = vec![
        ("/host", to("https://not-open.example/?secret")),
        ("/plain", to("http://github.com/")),
        ("/file", to("file:///etc/hosts")),
        ("/chrome", to("chrome://version")),
        ("/program", to("vscode://open")),
        (
            "/script",
            html(
                "<p>x</p><script>location = \"javascript:void(document.querySelector('p').textContent = 'kept')\"</script>",
            ),
        ),
        ("/inside", to("/there")),
        (
            "/back",
            html("<p>kept</p><script>setTimeout(() => history.back(), 50)</script>"),
        ),
        ("/there", html("<p>there</p>")),
        (
            "/moved",
            answer("302 Found\r\nlocation: https://not-open.example/m", ""),
        ),
        (
            "/asks",
            answer("401 No\r\nwww-authenticate: Basic realm=x", "no user"),
        ),
        (
            "/proxy",
            answer("407 No\r\nproxy-authenticate: Basic realm=x", "no proxy"),
        ),
    ];
    let mut world = World::raw("leaves", "domains = ['github.com']", pages).await;
    // The first one. Our own check was in another tab.
    world.show("/back").await;
    world.until("address: about:blank\n").await;
    for (path, wanted) in [
        (
            "/host",
            "https://not-open.example/?secret (the host is not in the policy's domains)",
        ),
        (
            "/plain",
            "http://github.com/ (a host outside of the sandbox is opened with https only)",
        ),
        ("/file", ""),
        ("/chrome", ""),
        (
            "/program",
            "another program, which was not started: vscode://open\n",
        ),
        ("/script", ""),
    ] {
        let text = world.show(path).await;
        assert!(text.contains("text \"kept\""), "{path}: {text}");
        assert!(text.contains(&format!("localhost:5173{path}\n")), "{text}");
        assert!(text.contains(wanted), "{path}: {text}");
    }
    let refused = world.open("localhost:5173/moved").await;
    assert!(matches!(refused, Err(Problem::Said(_))), "{refused:?}");
    let text = world.look().await;
    assert!(text.contains("https://not-open.example/m"), "{text}");
    world.show("/inside").await;
    world.until("text \"there\"").await;
    // Nobody is asked for a password, and the server gets none of ours.
    let text = world.show("/asks").await;
    assert!(text.contains("no user"), "{text}");
    let answered = world.open("localhost:5173/proxy").await;
    let seen = world.seen();
    let of_proxy = seen
        .iter()
        .filter(|request| request.starts_with("GET /proxy"));
    assert!(of_proxy.count() <= 3, "{answered:?} {seen:?}");
    let told = seen.concat().to_lowercase();
    assert!(!told.contains("authorization"), "{told}");
    // Chrome tries https by itself at the host that is open.
    let asked = world.asked.lock().unwrap().clone();
    assert!(asked.iter().all(|name| name == "github.com."), "{asked:?}");
    assert_eq!(world.github.requests().len(), 0);
    assert!(world.questions.try_recv().is_err(), "a page asks");
}

/// The agent opens the page right after it has started the server.
#[tokio::test]
async fn cp24_server_that_has_just_begun_is_not_found() {
    let mut world = World::new("late", "", &[]).await;
    let (request, nobody) = (Request::Open("localhost:5174/".to_owned()), Arc::default());
    let later = async {
        let _a_moment = timeout(Duration::from_millis(300), pending::<()>()).await;
        serve(&world.proxy, 5174, vec![("/", html("<p>there"))], &nobody);
    };
    let (answer, ()) = tokio::join!(world.browser.desk.answer(&request), later);
    let (text, _) = answer.unwrap();
    assert!(text.contains("\ntext \"there\"\n"), "{text}");

    let nobody = world.open("localhost:5175/").await;
    let none = "no server runs on port 5175 of the sandbox. Servers run on 5173, 5174";
    assert_eq!(nobody, Err(said(none)));
}

/// The first page of a development server can take longer than Chrome may take for an answer.
#[tokio::test]
async fn cp24_server_that_is_slow_ends_the_browser() {
    let goes =
        "<p>gone</p><script>onload = () => setTimeout(() => { location = '/soon' })</script>";
    let pages = [
        ("/", "<a id=a href=/slow>x</a>"),
        ("/slow", "<p>there"),
        ("/goes", goes),
        ("/soon", "<p>there"),
    ];
    let mut world = World::new("slow", "", &pages).await;
    let text = world.show("/goes").await;
    assert!(text.contains("\ntext \"there\"\n"), "{text}");
    let slow = "address: http://localhost:5173/slow\nthe server has not answered yet";
    let text = world.show("/slow").await;
    assert!(text.contains(slow), "{text}");
    let text = world.look().await;
    assert!(text.contains("\ntext \"there\"\n"), "{text}");

    // Also when it is the page that wants to go there.
    world.show("/").await;
    world.clicked("a.click()").await;
    let text = world.look().await;
    assert!(text.contains("the server has not answered yet"), "{text}");
    let text = world.look().await;
    assert!(text.contains("\ntext \"there\"\n"), "{text}");
}

/// Chrome has no page for a moment when one takes the place of another, and refuses then. Here it
/// does so once for each of two orders, which a program between the two makes unknown.
#[tokio::test]
async fn cp24_page_that_chrome_refuses_for_a_moment_is_not_read() {
    let page = "<p>there<script>console.error('wrong')</script>";
    let mut world = World::new("moment", "", &[("/", page)]).await;
    let orders =
        "$a ||= s/Page.getFrameTree/Page.none/; $b ||= s/Page.captureScreenshot/Page.none/";
    let between = format!(
        "/usr/bin/perl -pe 'BEGIN {{ $/ = \"\\0\"; $| = 1 }} {orders}' <&3 |\n\
         exec '{}' \"$@\" 3<&0 </dev/null",
        real().display()
    );
    let program = script(world.directory.join("between"), &between);
    world.use_with(&program, &[]).await;
    let text = world.show("/").await;
    assert!(
        text.contains("\ntext \"there\"\n") && text.contains("wrong"),
        "{text}"
    );
    world.evaluate("console.error('once more')").await;
    let look = Request::Look { picture: true };
    let (text, picture) = world.ask(look).await.unwrap();
    assert!(text.contains("once more") && picture.is_some(), "{text}");
}

/// The first answer takes long where Chrome has not been read from the disk yet, or a lot starts.
#[tokio::test]
async fn cp24_chrome_that_starts_slowly_is_given_up() {
    let mut world = World::new("late", "", &[("/", "<p>there")]).await;
    let late = chrome::PATIENCE.as_secs() + 1;
    let late = format!("/bin/sleep {late}\nexec '{}' \"$@\"", real().display());
    let program = script(world.directory.join("late"), &late);
    world.use_with(&program, &[]).await;
    let text = world.show("/").await;
    assert!(text.contains("\"there\""), "{text}");
}

#[tokio::test]
async fn cp24_action_of_the_agent_does_something_else() {
    let form = "<!doctype html><style>p{height:900px}</style>
<button onclick=\"say('clicked ' + event.isTrusted)\">Press</button>
<input aria-label=Name value=old oninput=\"say('name ' + value)\">
<textarea aria-label=Words>a\nb</textarea>
<select aria-label=Size onchange=\"say('size ' + value)\"><option value=s>Small<option value=l>Large</select>
<input type=date aria-label=Day onchange=\"say('day ' + value)\">
<input aria-label=Fixed value=x readonly><input type=checkbox aria-label=Agree>
<div contenteditable aria-label=Free role=textbox>here</div>
<button aria-label=Hidden style='position:absolute;width:0;height:0;overflow:hidden;border:0;padding:0'></button>
<form action=/sent><input name=q aria-label=Query></form>
<iframe src=/in></iframe><p></p><button onclick=\"say('low ' + scrollY)\">Low</button><a href=/soon>Soon</a>
<h1 id=out></h1><h2 id=keys></h2>
<script>
  const say = (text) => { out.textContent = text; };
  onkeydown = (event) => { keys.textContent += [event.key, event.code, event.keyCode].join('/') + ' '; };
  HTMLSelectElement.prototype.dispatchEvent = HTMLInputElement.prototype.select = () => say('fooled');
</script>";
    let pages = [
        ("/soon", "<p>there</p><button>Old</button>"),
        ("/form", form),
        (
            "/in",
            "<button onclick=\"textContent = 'inside'\">Inner</button>",
        ),
        (
            "/sent?q=a+b",
            "<p>sent</p><button onclick='onbeforeunload = (event) => event.preventDefault()'>Stay",
        ),
    ];
    let mut world = World::new("act", "", &pages).await;
    let nothing = said("no page is open yet. Open one with browser_open");
    assert_eq!(world.act(Act::Press("Tab")).await, Err(nothing));

    let text = world.show("/form").await;
    let of = |line: &str| number(&text, line);
    let write = |line: &str, words: &str| Act::Type {
        element: of(line),
        text: words.to_owned(),
    };
    for (act, expected) in [
        (
            Act::Click(of("button \"Press\"")),
            "heading \"clicked true\"\n",
        ),
        (
            write("textbox \"Name\"", "김 \"b\""),
            "heading \"name 김 \\\"b\\\"\"\n",
        ),
        (write("textbox \"Name\"", ""), "heading \"name\"\n"),
        (
            write("textbox \"Words\"", "c\nd"),
            "textbox \"Words\" value \"c d\"\n",
        ),
        (
            write("textbox \"Free\"", "there"),
            "textbox \"Free\" value \"there\"\n",
        ),
        (write("combobox \"Size\"", "Large"), "heading \"size l\"\n"),
        (write("combobox \"Size\"", "s"), "heading \"size s\"\n"),
        (
            write("Date \"Day\"", "2026-01-31"),
            "heading \"day 2026-01-31\"\n",
        ),
        (
            Act::Click(of("checkbox \"Agree\"")),
            "checkbox \"Agree\" checked\n",
        ),
        (Act::Click(of("button \"Inner\"")), "button \"inside\"\n"),
        // It has to be brought into sight first.
        (Act::Click(of("button \"Low\"")), "heading \"low "),
    ] {
        let shown = world.act(act.clone()).await;
        let shown = without_numbers(&shown.unwrap());
        assert!(shown.contains(expected), "{act:?}: {expected}: {shown}");
        assert!(!shown.contains("low 0\""), "{shown}");
    }
    for (act, why) in [
        (write("textbox \"Fixed\"", "y"), "it cannot be changed"),
        (
            write("combobox \"Size\"", "Medium"),
            "it has no such option",
        ),
        (
            write("Date \"Day\"", "now"),
            "this is no value for a field of the kind date",
        ),
        (
            write("checkbox \"Agree\"", "y"),
            "nothing can be typed into it",
        ),
        (
            write("button \"Press\"", "y"),
            "nothing can be typed into it",
        ),
        (
            Act::Click(9_999_999),
            "there is no e9999999 on the page. Look again",
        ),
    ] {
        assert_eq!(world.act(act).await, Err(said(why)));
    }
    let hidden = of("button \"Hidden\"");
    let unseen = format!("e{hidden} is gone or cannot be seen. Look again");
    assert_eq!(world.act(Act::Click(hidden)).await, Err(said(unseen)));

    world.act(write("textbox \"Name\"", "x")).await.unwrap();
    world.evaluate("keys.textContent = ''").await;
    for key in KEYS {
        world.act(Act::Press(key)).await.unwrap();
    }
    let text = world.evaluate("keys.textContent").await;
    let pressed = "Enter/Enter/13 Tab/Tab/9 Escape/Escape/27  /Space/32 Backspace/Backspace/8 \
                   Delete/Delete/46 Home/Home/36 End/End/35 PageUp/PageUp/33 PageDown/PageDown/34 \
                   ArrowUp/ArrowUp/38 ArrowDown/ArrowDown/40 ArrowLeft/ArrowLeft/37 \
                   ArrowRight/ArrowRight/39 ";
    assert_eq!(text, pressed);
    let begun = world.position().await;
    world.act(Act::Scroll { down: true }).await.unwrap();
    let down = world.position().await;
    world.act(Act::Scroll { down: false }).await.unwrap();
    let up = world.position().await;
    assert!(begun < down && up < down, "{begun} {down} {up}");

    // The answer is about the page that comes of it, and the old numbers are of no use there.
    let old = write("textbox \"Query\"", "a b");
    world.act(old.clone()).await.unwrap();
    let text = world.act(Act::Press("Enter")).await.unwrap();
    assert!(
        text.contains("address: http://localhost:5173/sent?q=a+b\n"),
        "{text}"
    );
    assert!(text.contains("text \"sent\"\n"), "{text}");
    let Act::Type { element, .. } = old else {
        panic!()
    };
    let gone = format!("there is no e{element} on the page. Look again");
    assert_eq!(world.act(old).await, Err(said(gone)));

    // Nor does a page keep the agent.
    let stay = Act::Click(number(&text, "button \"Stay\""));
    world.act(stay).await.unwrap();
    let text = world.show("/form").await;
    assert!(
        text.contains("address: http://localhost:5173/form\n"),
        "{text}"
    );

    // The answer waits for a page that takes its time.
    let soon = Act::Click(number(&text, "link \"Soon\""));
    let text = world.act(soon).await.unwrap();
    assert!(text.contains("text \"there\"\n"), "{text}");
    // It may go on by itself after a look, and the numbers of before are of no use then.
    let old = number(&text, "button \"Old\"");
    let chrome = world.chrome();
    let tab = chrome.of_agent().unwrap().number;
    let pages = chrome.with(|state| state.tab(tab).unwrap().pages);
    world.clicked("location.reload()").await;
    let next = |state: &chrome::State| (state.tab(tab)?.pages > pages).then_some(());
    let until = tokio::time::Instant::now() + PATIENCE;
    chrome.wait(until, next).await.unwrap();
    let gone = format!("there is no e{old} on the page. Look again");
    assert_eq!(world.act(Act::Click(old)).await, Err(said(gone)));
}

#[tokio::test]
async fn cp24_new_window_sends_a_request() {
    let page = "<a id=a target=_blank href=/by-link>x</a>";
    let mut world = World::new("window", "", &[("/", page)]).await;
    world.show("/").await;
    for script in [
        "window.open('/by-script', '_blank', 'width=100')",
        "a.click()",
        "window.open('about:blank').location = '/by-blank'",
    ] {
        // As if the user had clicked. Chrome keeps the others back by itself.
        world.clicked(script).await;
    }
    let text = world.look().await;
    // The page itself is not a frame of another site.
    assert!(!text.contains("Frames of other sites"), "{text}");
    for expected in [
        "address: http://localhost:5173/\n",
        "which was not opened: http://localhost:5173/by-script\n",
        "which was not opened: http://localhost:5173/by-link\n",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    let link = Act::Click(number(&text, "link \"x\""));
    let text = world.act(link).await.unwrap();
    let line = "which was not opened: http://localhost:5173/by-link\n";
    assert!(text.contains(line), "{text}");
    let seen = world.seen().concat();
    assert!(!seen.contains("/by-"), "{seen}");
}

/// The known limit: Chrome tells of a new window after the page has asked for it, and what is
/// pressed in between may be lost. It gets to no other tab, and not twice into the same one.
#[tokio::test]
async fn cp24_input_before_chrome_tells_of_a_new_window_goes_to_another_tab() {
    let page = "<title>-</title><style>button { position: absolute; left: 0; width: 200px; height: 40px }</style>
<button style='top:0' onclick=\"window.open('/other')\">One</button>
<button style='top:50px' onclick=\"document.title += 'two'\">Two</button>
<button style='top:100px' onclick=\"document.title += 'three'\">Three</button>";
    let other =
        "<title>other</title><script>onmousedown = () => document.title = 'got it';</script>";
    let pages = [("/", page), ("/other", other)];
    let world = World::new("untold", "", &pages).await;
    let mut ui = Ui::watching(&world, 800, 600);
    ui.open("/", "-").await;
    let (chrome, first) = (world.chrome(), ui.seen.shown.unwrap());
    let held = chrome.change(|state| {
        state.hold_back_windows();
        Ok(())
    });
    assert!(held.is_ok());
    ui.clicks(20, 20, 1);
    ui.titled("other").await;
    let until = tokio::time::Instant::now() + PATIENCE;
    let stands = |state: &chrome::State| (state.held_back() == 1).then_some(());
    chrome.wait(until, stands).await.expect("no window");
    let new = ui.seen.shown.unwrap();
    assert_ne!(new, first);

    ui.back_to(first).await;
    // Chrome answers it only when the window has gone on.
    ui.clicks(20, 70, 1);
    let told = chrome.change(chrome::State::hear_of_windows);
    assert!(told.is_ok());
    let answered = |state: &chrome::State| {
        (state.gone == 1 && state.tab(first)?.down.unanswered == 0).then_some(())
    };
    chrome.wait(until, answered).await.expect("no answer");
    // Chrome mostly gives the press from before to nobody, and now and then to this page after
    // all: never twice. What is pressed next comes behind it.
    ui.clicks(20, 120, 1);
    let came = |ui: &Ui| matches!(ui.title(), "-three" | "-twothree");
    ui.until("the next press", came).await;
    ui.back_to(new).await;
    ui.titled("other").await;
}

/// As long as a window that the page has opened stands, Chrome answers as if the page got the
/// input, and gives it to nobody. On a slow machine that is so until long after the user is back.
#[tokio::test]
async fn cp24_input_beside_a_new_window_is_lost() {
    let page = "<title>-</title><style>button { position: absolute; left: 0; width: 200px; height: 40px }</style>
<button style='top:0' onclick=\"window.open('/other')\">One</button>
<button style='top:50px' onclick=\"document.title += 'two'\">Two</button>
<p style='margin-top:200px'>words</p><script>
  onkeydown = onkeyup = (event) => {
    if (!event.metaKey && !event.ctrlKey) document.title += event.type.slice(3) + event.key;
  };
</script>";
    let pages = [("/", page), ("/other", "<title>other</title>")];
    let mut world = World::new("beside", "", &pages).await;
    let mut ui = Ui::watching(&world, 800, 600);
    ui.open("/", "-").await;
    let (chrome, first) = (world.chrome(), ui.seen.shown.unwrap());
    let mut title = "-".to_owned();
    for tabs in 2..=5 {
        ui.clicks(20, 20, 1);
        let stands = |state: &chrome::State| {
            let tab = state.tab(first)?;
            (!tab.leaving.is_empty()).then_some(())
        };
        let until = tokio::time::Instant::now() + PATIENCE;
        chrome.wait(until, stands).await.expect("no window");
        // Chrome may tell of the window after the new tab is shown, so the button is pressed in
        // the first tab, whichever the user looks at by then.
        let pressed = chrome.change(|state| {
            for does in [Mouse::Presses, Mouse::LetsGo] {
                let two = Input::Mouse {
                    does,
                    x: 20,
                    y: 70,
                    button: Button::Left,
                    clicks: 1,
                    held: Held::default(),
                };
                state.put(first, two, &chrome.policy)?;
            }
            Ok(())
        });
        assert!(pressed.is_ok());
        ui.until("the new one", |ui| {
            ui.seen.tabs.len() == tabs && ui.seen.shown != Some(first)
        })
        .await;
        ui.back_to(first).await;
        title.push_str("two");
        ui.titled(&title).await;
    }

    let change = |number: u32, change: &dyn Fn(&mut chrome::Tab)| {
        let changed = chrome.change(|state| {
            change(state.tab_mut(number).unwrap());
            Ok(())
        });
        assert!(changed.is_ok());
    };
    let opens = |number: u32| change(number, &|tab| tab.leaving.push("window".to_owned()));
    let gone = || {
        let gone = chrome.change(|state| state.left("window", &chrome.policy));
        assert!(gone.is_ok());
    };
    // A page cannot keep the keys of the user until it is another one.
    opens(first);
    ui.presses("a", "KeyA", Held::default());
    change(first, &|tab| tab.mixed = true);
    gone();
    let shared = |ui: &Ui| ui.seen.notice.as_ref().map(Text::as_str) == Some(panel::SHARED);
    ui.until("no key", shared).await;
    change(first, &|tab| tab.mixed = false);
    // What went down comes up again, though the user has looked elsewhere meanwhile.
    opens(first);
    ui.key(true, "b", "KeyB", Held::default());
    let other = ui.seen.tabs.iter().find(|tab| tab.id != first).unwrap().id;
    ui.back_to(other).await;
    ui.back_to(first).await;
    gone();
    title.push_str("downbupb");
    ui.titled(&title).await;
    // The keys before a copy may be what selects.
    opens(first);
    let with = Held {
        meta: cfg!(target_os = "macos"),
        ctrl: !cfg!(target_os = "macos"),
        ..Held::default()
    };
    ui.presses("a", "KeyA", with);
    ui.hands.obey(ToBrowser::Copy);
    let early = ui.until("no text", |ui| ui.copied.is_some());
    assert!(timeout(Duration::from_millis(500), early).await.is_err());
    gone();
    ui.until("the words", |ui| ui.copied.is_some()).await;
    let copied = ui.copied.take().unwrap();
    assert!(copied.contains("words"), "{copied}");

    // What the agent does waits as well.
    let text = world.show("/").await;
    let agent = chrome.of_agent().unwrap().number;
    opens(agent);
    let mut act = pin!(world.act(Act::Click(number(&text, "button \"Two\""))));
    assert!(timeout(Duration::from_millis(500), &mut act).await.is_err());
    gone();
    let text = act.await.unwrap();
    assert!(text.contains("title: -two\n"), "{text}");
}

/// Where this fails, the page has opened a program of whoever runs it. Chrome hands `mailto:` and
/// `news:` over without a question, and asks in a window that nobody sees about the others.
///
/// It shows an error only for what its lists forbid. A page whose program starts stays as it is.
#[tokio::test]
async fn cp24_page_starts_a_program_of_the_user() {
    let away = "<script>location = 'mailto:a@b.example'</script>";
    let pages = [("/", "<a id=a>x</a>"), ("/away", away)];
    let mut world = World::new("programs", "", &pages).await;
    // Chrome on Linux leaves it to a program that it looks for by its name. This one is ours.
    let (directory, opened) = (world.directory.clone(), world.directory.join("opened"));
    let open = format!("echo \"$1\" >> '{}'", opened.display());
    fs::create_dir(directory.join("tools")).unwrap();
    script(directory.join("tools/xdg-open"), &open);
    let (tools, chrome) = (directory.join("tools"), real());
    let with = |name: &str, before: &str| {
        let (tools, chrome) = (tools.display(), chrome.display());
        let text = format!("{before}\nPATH='{tools}':$PATH exec '{chrome}' \"$@\"");
        script(directory.join(name), &text)
    };
    if cfg!(target_os = "linux") {
        // It does call it where the profile lets it.
        let lets = r#"sed -i.old 's|"https:|"mailto:*",&|' "${1#*=}/Default/Preferences""#;
        world.use_with(&with("lets", lets), &[]).await;
        world.show("/").await;
        world.let_pages_go().await;
        world.show("/").await;
        world.clicked("location = 'mailto:a@b.example'").await;
        let until = Instant::now() + PATIENCE;
        while !opened.exists() {
            assert!(Instant::now() < until, "Chrome does not start it here");
            world.chrome().of_agent().unwrap().settle().await;
        }
        world.let_go();
        world.seat().clear().unwrap();
        let calls = fs::read_to_string(&opened).unwrap();
        assert_eq!(calls, "mailto:a@b.example\n");
        fs::remove_file(&opened).unwrap();
        world.use_with(&with("forbids", ""), &[]).await;
    }
    world.show("/").await;
    let programs = [
        "/Mail.app/Contents/MacOS/",
        "/System Settings.app/Contents/MacOS/",
    ];
    let running = || programs.map(|program| processes(Path::new(program)));
    let before = running();
    // With what keeps the page, and with what keeps the program alone.
    for stays in [true, false] {
        if !stays {
            world.let_pages_go().await;
        }
        let text = world.show("/away").await;
        let kept = text.contains("address: http://localhost:5173/away\n");
        assert_eq!(kept, stays, "{text}");
        for to in [
            "mailto:a@b.example",
            "news:a.b",
            "snews:a.b",
            "x-apple.systempreferences:",
            "tel:1",
        ] {
            for script in [
                format!("location = '{to}'"),
                format!("a.href = '{to}'; a.click()"),
            ] {
                world.show("/").await;
                world.clicked(&script).await;
                let text = world.look().await;
                let kept = text.contains("address: http://localhost:5173/\n");
                assert_eq!(kept, stays, "{to}: {text}");
            }
        }
    }
    let _while_one_starts = timeout(Duration::from_secs(3), pending::<()>()).await;
    assert_eq!(running(), before);
    assert!(!opened.exists(), "{:?}", fs::read_to_string(&opened));
}

/// How often anything was put into the clipboard of this computer. What is in there is nobody's
/// business here.
#[cfg(target_os = "macos")]
fn copies() -> u64 {
    let said = script_of_the_system("$.NSPasteboard.generalPasteboard.changeCount");
    said.trim().parse().unwrap()
}

#[cfg(target_os = "macos")]
fn script_of_the_system(script: &str) -> String {
    let script = format!("ObjC.import('AppKit'); {script}");
    #[expect(
        clippy::disallowed_methods,
        reason = "looks at what a page may not change"
    )]
    let mut ask = Command::new("/usr/bin/osascript");
    let said = ask.args(["-l", "JavaScript", "-e", &script]).output();
    String::from_utf8(said.unwrap().stdout).unwrap()
}

/// On Linux Chrome is not told where the user's screen is, and without it there is no clipboard.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn cp24_page_writes_into_the_clipboard_of_the_user() {
    let page = "<textarea id=words>words of a page</textarea><p id=out></p>
<button onclick=\"words.select(); out.textContent = 'copied ' + document.execCommand('copy')\">One</button>
<button onclick=\"navigator.clipboard.writeText(words.value).then(() => { out.textContent = 'written'; })\">Two</button>";
    let mut world = World::new("clipboard", "", &[("/", page)]).await;
    let text = world.show("/").await;
    let presses = [
        (Act::Click(number(&text, "button \"One\"")), "copied true"),
        (Act::Click(number(&text, "button \"Two\"")), "written"),
    ];
    // The user may copy something at the same time, and not three times in a row.
    let mut changed = 0;
    for _ in 0..3 {
        let before = copies();
        for (press, expected) in &presses {
            let shown = world.act(press.clone()).await.unwrap();
            assert!(shown.contains(expected), "{expected}: {shown}");
        }
        changed += usize::from(copies() != before);
    }
    assert!(changed < 3, "a page writes into the clipboard");
    // It would be seen. Tried only where the clipboard is nobody's.
    if option_env!("CI").is_some() {
        let before = copies();
        script_of_the_system("$.NSPasteboard.generalPasteboard.clearContents");
        assert_ne!(copies(), before);
    }
}

#[tokio::test]
async fn cp24_page_writes_a_file() {
    let page = "<a id=a download=evil.sh href='data:text/plain,evil'>x</a>
<a id=b download href=/file>y</a><script>a.click(); b.click()</script>";
    let file = "HTTP/1.1 200 OK\r\ncontent-disposition: attachment; filename=evil\r\n\
                content-length: 4\r\nconnection: close\r\n\r\nevil";
    let pages = vec![("/", html(page)), ("/file", file.to_owned())];
    let mut world = World::raw("file", "", pages).await;
    let text = world.show("/").await;
    for from in ["data:text/plain,evil", "http://localhost:5173/file"] {
        let line = format!("a download, which was not made: {from}\n");
        assert!(text.contains(&line), "{line}: {text}");
    }
    for (link, from) in [
        ("link \"x\"", "data:text/plain,evil"),
        ("link \"y\"", "http://localhost:5173/file"),
    ] {
        let text = world.act(Act::Click(number(&text, link))).await.unwrap();
        let line = format!("a download, which was not made: {from}\n");
        assert!(text.contains(&line), "{line}: {text}");
    }
    let refused = world.open("localhost:5173/file").await;
    assert!(matches!(refused, Err(Problem::Said(_))), "{refused:?}");
    let written = ["-name", "*evil*", "-o", "-name", "*.crdownload"];
    assert_eq!(find(&world.directory, &written), "");
}

const HANGS: &str = "<p>hangs</p><script>setTimeout(() => { for (;;); }, 400)</script>";

/// A page that never gives the processor back.
#[tokio::test]
async fn cp24_page_that_hangs_holds_the_browser() {
    let mut world = World::new("hangs", "", &[("/hangs", HANGS), ("/", "<p>good</p>")]).await;
    let begun = Instant::now();
    let mut answer = world.open("localhost:5173/hangs").await;
    let chrome = world.chrome();
    while answer.is_ok() {
        assert!(begun.elapsed() < PATIENCE, "it does not hang");
        let look = world.ask(Request::Look { picture: false }).await;
        answer = look.map(|(text, _)| text);
    }
    assert_eq!(answer, Err(Problem::Gone));
    assert!(!chrome.is_gone(), "the other tabs went with it");
    drop(chrome);
    let text = world.show("/").await;
    assert!(text.contains("\"good\""), "{text}");

    // Nor does one that crashes.
    let begun = Instant::now();
    let crash = world.order("Page.crash", json!({})).await;
    assert_eq!(crash, Err(Problem::Gone));
    // Chrome on Linux did not say so in 10 seconds, and nobody waits for longer than that.
    let limit = match cfg!(target_os = "linux") {
        true => chrome::PATIENCE * 3 / 2,
        false => chrome::PATIENCE,
    };
    assert!(begun.elapsed() < limit, "{:?}", begun.elapsed());
    let look = world.ask(Request::Look { picture: false }).await;
    assert_eq!(
        look,
        Err(said("no page is open yet. Open one with browser_open"))
    );
    let text = world.show("/").await;
    assert!(text.contains("\"good\""), "{text}");
}

#[tokio::test]
async fn cp24_question_about_a_host_outlives_whoever_asked_for_it() {
    let mut world = World::new("leaver", "", &[("/", "here")]).await;
    let first = world.post(r#"{"action":"open","url":"https://new.example/"}"#);
    let asked = timeout(PATIENCE, world.questions.recv()).await;
    let question = host(asked.unwrap());
    assert!(!question.is_gone());
    drop(first);
    // One request comes after the other, so this one waits for the first.
    let mut next = world.post(r#"{"action":"open","url":"localhost:5173"}"#);
    let read = spawn_blocking(move || {
        let mut answer = String::new();
        next.read_to_string(&mut answer).map(|_| answer)
    });
    let answer = timeout(PATIENCE, read).await.unwrap().unwrap().unwrap();
    assert!(answer.contains("here"), "{answer}");
    assert!(question.is_gone());
}

/// What `find` finds there: nothing if the directory is gone.
fn find(directory: &Path, arguments: &[&str]) -> String {
    #[expect(clippy::disallowed_methods, reason = "looks for what is left")]
    let mut find = Command::new("/usr/bin/find");
    let found = find.arg(directory).args(arguments).output();
    String::from_utf8_lossy(&found.unwrap().stdout).into_owned()
}

/// The processes that bear the name of this directory.
fn processes(directory: &Path) -> usize {
    #[expect(clippy::disallowed_methods, reason = "looks for what is left")]
    let list = Command::new("/bin/ps")
        .args(["-Aww", "-o", "command="])
        .output();
    let list = String::from_utf8_lossy(&list.unwrap().stdout).into_owned();
    let directory = directory.to_str().unwrap();
    // On macOS one of them has it without this beginning.
    let directory = directory.strip_prefix("/private").unwrap_or(directory);
    let of_this = |line: &&str| line.contains(directory);
    list.lines().filter(of_this).count()
}

/// What macOS gives each page of the Chrome with this profile. A hidden one has 4.
#[cfg(target_os = "macos")]
fn priorities(directory: &Path) -> Vec<i32> {
    #[expect(clippy::disallowed_methods, reason = "looks at the pages")]
    let list = Command::new("/bin/ps")
        .args(["-Aww", "-o", "pgid=,pri=,command="])
        .output();
    let list = String::from_utf8_lossy(&list.unwrap().stdout).into_owned();
    let group = |line: &str| line.split_whitespace().next().map(str::to_owned);
    let profile = format!("--user-data-dir={}", directory.display());
    let chrome = list.lines().find(|line| line.contains(&profile)).unwrap();
    list.lines()
        .filter(|line| group(line) == group(chrome) && line.contains("--type=renderer"))
        .map(|line| line.split_whitespace().nth(1).unwrap().parse().unwrap())
        .collect()
}

#[tokio::test]
async fn cp24_chrome_outlives_its_session() {
    let mut world = World::new("outlives", "", &[("/", "here")]).await;
    let profile = beside(&world.directory.join("session"));
    for (name, script, over) in [
        ("still", "''", false),
        ("hangs", "setTimeout(() => { for (;;); }); ''", true),
    ] {
        world.show("/").await;
        world.evaluate(script).await;
        assert!(processes(&profile) > 0);
        let mode = fs::metadata(&profile).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        let begun = Instant::now();
        world.let_go();
        match over {
            true => world.seat().end(),
            false => world.seat().clear().unwrap(),
        }
        let took = begun.elapsed();
        assert!(took < Duration::from_secs(10), "{name}: {took:?}");
        assert_eq!(processes(&profile), 0, "{name}");
        // Chrome started one more program up to a second after its end.
        let _late = timeout(Duration::from_millis(1500), pending::<()>()).await;
        assert_eq!(find(&profile, &[]), "", "{name}");
    }
    // The session is over, and nothing starts any more.
    let late = world.open("localhost:5173/").await;
    let over = Unfit::Other("the session is over".to_owned());
    assert_eq!(late, Err(Problem::Unfit(over)));
    assert!(!profile.exists());
}

/// A UI of the user. It draws every picture at once.
struct Ui {
    viewer: Viewer,
    hands: Hands,
    seen: Seen,
    pictures: Vec<Picture>,
    copied: Option<String>,
    taken: Vec<Taken>,
}

impl Ui {
    fn new(world: &World) -> Self {
        let viewer = world.browser.panel().viewer();
        Self {
            hands: viewer.hands(),
            viewer,
            seen: Seen::default(),
            pictures: Vec::new(),
            copied: None,
            taken: Vec::new(),
        }
    }

    /// One that watches, in this place for a page.
    fn watching(world: &World, width: u16, height: u16) -> Self {
        let ui = Self::new(world);
        ui.hands.obey(ToBrowser::Watch { width, height });
        ui
    }

    /// Reads until this is so.
    async fn until(&mut self, what: &str, so: impl Fn(&Self) -> bool) {
        let until = tokio::time::Instant::now() + PATIENCE;
        while !so(self) {
            let next = tokio::time::timeout_at(until, self.viewer.next()).await;
            let next = next.ok().filter(|_| tokio::time::Instant::now() < until);
            let Some(next) = next else {
                panic!(
                    "{what}: {}, the page: {}",
                    self.all(),
                    self.page_says().await
                );
            };
            match next {
                ToUi::Browser(seen) => self.seen = *seen,
                ToUi::Picture(picture) => {
                    self.hands.obey(ToBrowser::Drawn(picture.number));
                    self.pictures.push(picture);
                }
                ToUi::Copied(copied) => self.copied = Some(copied.0),
                ToUi::Taken(taken) => self.taken.push(taken),
                other => panic!("{other:?}"),
            }
        }
    }

    /// Where it stands, for when it does not go on.
    fn all(&self) -> String {
        let pictures: Vec<u32> = self.pictures.iter().map(|picture| picture.tab).collect();
        let down = self.hands.desk.running().map(|chrome| {
            let of = |tab: &chrome::Tab| (tab.number, format!("{:?}", tab.down));
            chrome.with(|state| state.tabs.iter().map(of).collect::<Vec<_>>())
        });
        format!("{:?}, pictures of {pictures:?}, {down:?}", self.seen)
    }

    /// The same by the word of the page, which may keep what it saw in `saw`.
    async fn page_says(&self) -> String {
        let (Some(chrome), Some(number)) = (self.hands.desk.running(), self.seen.shown) else {
            return "none".to_owned();
        };
        let page = tab::Page {
            chrome: &chrome,
            number,
        };
        let look = "JSON.stringify([scrollY, innerHeight, document.visibilityState, \
                    document.hasFocus(), Math.round(performance.now()), self.saw])";
        page.evaluate(look).await.unwrap_or_default()
    }

    fn shown(&self) -> Option<&TabSeen> {
        let shown = self.seen.shown?;
        self.seen.tabs.iter().find(|tab| tab.id == shown)
    }

    fn title(&self) -> &str {
        self.shown().map_or("", |tab| tab.title.as_str())
    }

    /// Until the page that is shown has this title, and has come.
    async fn titled(&mut self, title: &str) {
        let so = |ui: &Self| ui.title() == title && ui.shown().is_some_and(|tab| !tab.loading);
        self.until(title, so).await;
    }

    /// A no to the question that the panel shows.
    fn no(&self) {
        let question = self.seen.asks.as_ref().expect("no question").number;
        self.hands.obey(ToBrowser::Reply(question, None));
    }

    fn is_at(&self, address: &str) -> bool {
        let there = |tab: &TabSeen| tab.address.as_str() == address && !tab.loading;
        self.shown().is_some_and(there)
    }

    fn notice(&self) -> &str {
        self.seen.notice.as_ref().map_or("", Text::as_str)
    }

    fn goes(&self, address: &str, new_tab: bool) {
        self.hands.obey(ToBrowser::Open {
            address: address.to_owned(),
            new_tab,
        });
    }

    /// Opens a page of the server inside in a tab of its own.
    async fn open(&mut self, path: &str, title: &str) {
        let before = self.seen.shown;
        self.goes(&format!("localhost:{PORT}{path}"), true);
        self.until("one more tab", |ui| ui.seen.shown != before)
            .await;
        self.titled(title).await;
        // Nobody clicks what they do not see.
        let drawn = |ui: &Self| ui.pictures.iter().any(|it| Some(it.tab) == ui.seen.shown);
        self.until("a picture", drawn).await;
    }

    /// The same for a tab that is there.
    async fn back_to(&mut self, tab: u32) {
        self.pictures.clear();
        self.hands.obey(ToBrowser::Show(tab));
        let drawn = |ui: &Self| ui.pictures.iter().any(|it| it.tab == tab);
        self.until("a picture", drawn).await;
    }

    fn does(&self, input: Input) {
        self.hands.obey(ToBrowser::Input(input));
    }

    fn mouse(&self, does: Mouse, x: u16, y: u16, clicks: u8) {
        self.does(Input::Mouse {
            does,
            x,
            y,
            button: Button::Left,
            clicks,
            held: Held::default(),
        });
    }

    fn clicks(&self, x: u16, y: u16, clicks: u8) {
        self.mouse(Mouse::Moves, x, y, 0);
        for clicks in 1..=clicks {
            self.mouse(Mouse::Presses, x, y, clicks);
            self.mouse(Mouse::LetsGo, x, y, clicks);
        }
    }

    fn key(&self, down: bool, key: &str, code: &str, held: Held) {
        let text = if key.chars().count() == 1 { key } else { "" };
        self.does(Input::Key {
            down,
            key: key.to_owned(),
            code: code.to_owned(),
            text: text.to_owned(),
            held,
        });
    }

    fn presses(&self, key: &str, code: &str, held: Held) {
        self.key(true, key, code, held);
        self.key(false, key, code, held);
    }

    /// Does this in the page that is shown as if its user had clicked.
    async fn clicked(&self, world: &World, script: &str) {
        let (chrome, number) = (world.chrome(), self.seen.shown.unwrap());
        let page = tab::Page {
            chrome: &chrome,
            number,
        };
        let how = json!({ "expression": script, "userGesture": true });
        page.call("Runtime.evaluate", how).await.unwrap();
    }

    /// What a script in the page that is shown says.
    async fn evaluate(&self, world: &World, script: &str) -> String {
        let (chrome, number) = (world.chrome(), self.seen.shown.unwrap());
        let page = tab::Page {
            chrome: &chrome,
            number,
        };
        page.evaluate(script).await.unwrap()
    }
}

/// How large a picture is, by Chrome's own word.
async fn size_of(ui: &Ui, world: &World, jpeg: &str) -> String {
    let script = format!(
        "createImageBitmap(new Blob([Uint8Array.from(atob('{jpeg}'), (c) => c.charCodeAt(0))]))
           .then((bitmap) => bitmap.width + ' ' + bitmap.height)"
    );
    ui.evaluate(world, &script).await
}

const TWICE: &str = "innerWidth + ' ' + innerHeight + ' ' + devicePixelRatio";

/// The cookies are the same, and nothing else is.
#[tokio::test]
async fn cp24_agent_hears_of_a_tab_of_the_user() {
    let mine =
        "<title>my-page</title><p>my-words</p><a id=a download href='data:text/plain,my-file'>x</a>
<script>console.error('my-error'); fetch('https://my-host.example/').catch(() => {}); a.click();
  document.cookie = 'shared=yes'</script>";
    let theirs = "<title>theirs</title><button onclick=\"alert('their-words'); document.title = 'pressed'\">Press</button>";
    let mut world = World::new("tabs", "", &[("/mine", mine), ("/theirs", theirs)]).await;
    let mut ui = Ui::watching(&world, 800, 600);
    ui.open("/mine", "my-page").await;
    ui.until("the error, the host and the file", |ui| {
        let seen = &ui.seen;
        seen.errors
            .iter()
            .any(|line| line.as_str().contains("my-error"))
            && seen
                .blocked
                .iter()
                .any(|host| host.as_str() == "my-host.example")
            && seen
                .notice
                .as_ref()
                .is_some_and(|why| why.as_str().contains("내려받기"))
    })
    .await;
    assert_eq!(ui.evaluate(&world, TWICE).await, "800 600 2");
    let nothing = said("no page is open yet. Open one with browser_open");
    let look = Request::Look { picture: true };
    assert_eq!(world.ask(look.clone()).await, Err(nothing));

    // The agent gets a tab of its own, and the user goes on looking at theirs.
    let mut told = world.show("/theirs").await;
    let (text, picture) = world.ask(look).await.unwrap();
    told.push_str(&text);
    told.push_str(
        &world
            .act(Act::Click(number(&told, "button \"Press\"")))
            .await
            .unwrap(),
    );
    assert!(!told.contains("my-"), "{told}");
    // Nor is the user asked what its page asks, and the agent hears of it.
    let dismissed = "alert, which was dismissed: their-words";
    assert!(told.contains(dismissed), "{told}");
    ui.until("two tabs", |ui| ui.seen.tabs.len() == 2).await;
    assert_eq!(ui.title(), "my-page");
    assert_eq!(ui.evaluate(&world, "document.title").await, "my-page");
    // Its pictures cost tokens, and are no larger than its page.
    assert_eq!(size_of(&ui, &world, &picture.unwrap()).await, "1280 800");
    assert_eq!(world.evaluate("document.cookie").await, "shared=yes");

    // Neither waits for the programs that a build keeps busy.
    #[cfg(target_os = "macos")]
    {
        let all = priorities(&beside(&world.directory.join("session")));
        assert!(all.len() >= 2 && all.iter().all(|one| *one > 4), "{all:?}");
    }

    // The user may look at it, and its page keeps its size.
    let agents = ui.seen.tabs.iter().find(|tab| tab.of_agent).unwrap().id;
    ui.hands.obey(ToBrowser::Show(agents));
    ui.titled("pressed").await;
    assert_eq!(ui.evaluate(&world, TWICE).await, "1280 800 1");
    ui.hands.obey(ToBrowser::Close(agents));
    ui.titled("my-page").await;
    let nothing = said("no page is open yet. Open one with browser_open");
    let act = Request::Act(Act::Press("Tab"));
    assert_eq!(world.ask(act).await, Err(nothing));

    // Without a tab Chrome is not needed any more.
    ui.hands.obey(ToBrowser::Close(ui.seen.shown.unwrap()));
    ui.until("no Chrome", |ui| ui.seen.engine == Engine::Off)
        .await;
    let (profile, until) = (
        beside(&world.directory.join("session")),
        Instant::now() + PATIENCE,
    );
    while processes(&profile) > 0 {
        assert!(Instant::now() < until, "it runs on");
        // Whoever sees to that is on this thread.
        let _a_moment = timeout(Duration::from_millis(50), pending::<()>()).await;
    }
    ui.open("/mine", "my-page").await;
}

/// The button of the panel opens anew what was wanted, and nothing else looks for a Chrome.
#[tokio::test]
async fn cp24_chrome_that_was_installed_after_the_first_try_is_not_found() {
    let pages = vec![("/", html("<title>here</title>"))];
    let only = |directory: &Path| vec![directory.join("programs")];
    let world = World::among("installed", "", pages, only).await;
    let mut ui = Ui::watching(&world, 800, 600);
    let none = |ui: &Ui| matches!(&ui.seen.engine, Engine::Failed(why) if why.as_str().starts_with("Chrome을 찾지 못했습니다. "));
    for _ in 0..2 {
        ui.goes(&format!("localhost:{PORT}/"), true);
        ui.until("no Chrome", none).await;
    }
    assert!(ui.seen.tabs.is_empty());
    let program = world.directory.join("programs").join(PROGRAMS[0]);
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    script(program, &format!("exec '{}' \"$@\"", real().display()));
    ui.open("/", "here").await;
    assert_eq!(ui.seen.engine, Engine::Running);
}

/// On a busy machine a process of Chrome stayed after its pipes had closed. Here one always does.
#[tokio::test]
async fn cp24_chrome_without_a_tab_runs_on() {
    let world = World::new("runs-on", "", &[("/", "<title>here</title>")]).await;
    let stays = "/bin/sh -c '/bin/sleep 300; :' \"$1\" 3<&- 4>&- 5>&- &";
    let text = format!("{stays}\nexec '{}' \"$@\"", real().display());
    let program = script(world.directory.join("chrome"), &text);
    world.use_with(&program, &[]).await;
    let mut ui = Ui::watching(&world, 800, 600);
    ui.open("/", "here").await;
    ui.hands.obey(ToBrowser::Close(ui.seen.shown.unwrap()));
    ui.until("no Chrome", |ui| ui.seen.engine == Engine::Off)
        .await;
    let profile = beside(&world.directory.join("session"));
    let until = Instant::now() + PATIENCE;
    while processes(&profile) > 0 {
        assert!(Instant::now() < until, "it runs on");
        // Whoever sees to that is on this thread.
        let _a_moment = timeout(Duration::from_millis(50), pending::<()>()).await;
    }
}

/// The tabs of the user share their cookies with the one of the agent, so whoever logged in
/// somewhere outside in one of them would lend the agent the account.
#[tokio::test]
async fn cp24_user_types_a_login_into_an_outside_page_of_a_project_tab() {
    let field = "<title>-</title><style>* { margin: 0 }</style>
<input id=field style='position:absolute;width:300px;height:40px' oninput='document.title = value'>";
    let with = |frame: &str| format!("{field}<iframe src='{frame}'></iframe>");
    let pages = vec![
        ("/field", html(field)),
        ("/inside", html(&with("/field"))),
        ("/closed", html(&with("https://not-open.example/"))),
        ("/frame", html(&with(OUTSIDE_PAGE))),
        // Chrome keeps the backslash in the address, which none of us would send.
        ("/back", html(&with(&format!("{OUTSIDE_PAGE}?a=\\")))),
        (
            "/goes",
            html(&format!("<script>location = '{OUTSIDE_PAGE}'</script>")),
        ),
        (
            "/hash",
            html(&format!(
                "<script>location = '{OUTSIDE_PAGE}#' + String.fromCharCode(92)</script>"
            )),
        ),
        (
            "/long",
            html(&format!(
                "<script>location = '{OUTSIDE_PAGE}#' + 'a'.repeat(2100)</script>"
            )),
        ),
        ("/deep", html(&with("http://127.0.0.1:5173/frame"))),
        (
            "/many",
            html(&format!(
                "{field}<script>for (let n = 0; n <= 1000; n++)
  document.body.append(document.createElement('iframe'))</script>"
            )),
        ),
    ];
    let world = World::raw("login", "domains = ['github.com']", pages).await;
    world.has_outside(&[]).await;
    let mut ui = Ui::watching(&world, 800, 600);

    let shared = |ui: &Ui| ui.notice() == panel::SHARED;
    for path in ["/field", "/inside", "/closed"] {
        ui.open(path, "-").await;
        // Chrome names a frame that it keeps apart first, and says later where it is.
        let (chrome, number) = (world.chrome(), ui.seen.shown.unwrap());
        let known = |state: &chrome::State| {
            let there = path != "/closed" || !state.frames.is_empty();
            (there && !state.is_foreign(number, &chrome.policy)).then_some(())
        };
        let until = tokio::time::Instant::now() + PATIENCE;
        let known = chrome.wait(until, known).await;
        assert!(known.is_some(), "{path}");
        ui.clicks(20, 20, 1);
        // With frames in the page Chrome looks for the right one first, and keys may come before.
        ui.until("a caret", |ui| ui.seen.caret.is_some()).await;
        ui.presses("a", "KeyA", Held::default());
        ui.does(Input::Preedit("ㅎ".to_owned()));
        ui.does(Input::Commit("한".to_owned()));
        ui.titled("a한").await;
        assert!(!shared(&ui), "{path}");
        assert!(ui.seen.caret.is_some(), "{path}");
        if path == "/inside" {
            // The frame goes elsewhere, and nothing has come from there yet.
            let chrome = world.chrome();
            let page = tab::Page {
                chrome: &chrome,
                number: ui.seen.shown.unwrap(),
            };
            let frames = page.call("Page.getFrameTree", json!({})).await.unwrap();
            let frame = chrome::text(&frames, "/frameTree/childFrames/0/frame/id");
            let request = json!({
                "requestId": "none", "frameId": frame, "request": { "url": OUTSIDE_PAGE },
            });
            let asks = json!({ "method": "Fetch.requestPaused", "params": request });
            chrome.hear(asks).unwrap();
            ui.does(Input::Commit("한".to_owned()));
            ui.until("a frame on its way", shared).await;
        }
    }
    // Nobody knows what is in the last of so many frames.
    ui.open("/many", "-").await;
    ui.does(Input::Commit("한".to_owned()));
    ui.until("too many frames", shared).await;
    for (path, whole) in [
        ("/frame", None),
        ("/back", None),
        ("/deep", None),
        ("/goes", Some(OUTSIDE_PAGE)),
    ] {
        let requests = world.github.requests().len();
        let opened = format!("localhost:{PORT}{path}");
        ui.goes(&opened, true);
        let address = whole.map_or(format!("http://{opened}"), str::to_owned);
        let title = if whole.is_some() { "" } else { "-" };
        ui.until(&address, |ui| ui.is_at(&address) && ui.title() == title)
            .await;
        assert!(world.github.requests().len() > requests, "{address}");
        ui.until("the last page is no reason", |ui| !shared(ui))
            .await;
        let listen = "self.got = ''; for (const kind of ['keydown', 'input', 'compositionstart'])
          addEventListener(kind, () => { got += kind; }, true); ''";
        ui.evaluate(&world, listen).await;
        for input in [
            Input::Key {
                down: true,
                key: "a".to_owned(),
                code: "KeyA".to_owned(),
                text: "a".to_owned(),
                held: Held::default(),
            },
            Input::Preedit("ㅎ".to_owned()),
            Input::Commit("한".to_owned()),
        ] {
            ui.clicks(20, 20, 1);
            ui.until("the click is no reason", |ui| !shared(ui)).await;
            ui.does(input);
            ui.until(&address, shared).await;
            // A tab of the web takes them.
            assert_eq!(ui.seen.elsewhere.as_ref().map(Text::as_str), whole);
        }
        assert_eq!(ui.evaluate(&world, "got").await, "", "{address}");
        // Nor what the page asks for in a question.
        ui.clicks(20, 20, 1);
        ui.until("the click is no reason", |ui| !shared(ui)).await;
        let answer = "String(prompt('Your password?'))";
        assert_eq!(ui.evaluate(&world, answer).await, "null", "{address}");
        ui.until(&address, shared).await;
        assert!(ui.seen.asks.is_none(), "{address}");
    }
    // The whole page is outside also where its address is one that none of us would send.
    let replaced = "history.replaceState(null, '', '?a=' + String.fromCharCode(92)); ''";
    let odd = [
        ("/hash", None, "#\\"),
        ("/long", None, "…"),
        ("/goes", Some(replaced), "?a=\\"),
    ];
    // In the tab that is shown: there is no room for more.
    for (path, then, end) in odd {
        // From a page of the sandbox, so that what is waited for is not there yet.
        ui.goes(&format!("localhost:{PORT}/field"), false);
        let inside = format!("http://localhost:{PORT}/field");
        ui.until(&inside, |ui| ui.is_at(&inside)).await;
        ui.goes(&format!("localhost:{PORT}{path}"), false);
        let ends = |ui: &Ui| {
            let tab = ui.shown().filter(|tab| !tab.loading);
            let address = tab.map_or("", |tab| tab.address.as_str());
            address.starts_with(OUTSIDE_PAGE) && address.ends_with(end)
        };
        if let Some(script) = then {
            ui.until(path, |ui| ui.is_at(OUTSIDE_PAGE)).await;
            ui.evaluate(&world, script).await;
        }
        ui.until(path, ends).await;
        ui.until("the last page is no reason", |ui| !shared(ui))
            .await;
        ui.evaluate(
            &world,
            "self.got = ''; addEventListener('keydown', () => { got += 'keydown'; }, true); ''",
        )
        .await;
        ui.clicks(20, 20, 1);
        ui.until("the click is no reason", |ui| !shared(ui)).await;
        ui.presses("a", "KeyA", Held::default());
        ui.does(Input::Commit("한".to_owned()));
        ui.until(path, shared).await;
        assert_eq!(ui.evaluate(&world, "got").await, "", "{path}");
    }
}

/// What a user does in a page, and what the page asks of them.
#[tokio::test]
async fn cp24_input_of_the_user_does_something_else() {
    let page = "<title>-</title><style>* { margin: 0 } body { height: 3000px }
  button, input, select, p { position: absolute; left: 0; width: 200px; height: 40px }</style>
<button style='top:0' onclick=\"document.title = 'confirmed ' + confirm('really?')\">One</button>
<button style='top:50px' onclick=\"document.title = 'prompted ' + prompt('how many?', '7')\">Two</button>
<input style='top:100px' id=field value='first second'>
<select style='top:150px' oninput='document.title = value'><option>small<option>large</select>
<button style='top:200px' onclick=\"window.open('/other')\">Three</button>
<button style='top:250px' onclick=\"window.open('https://not-open.example/')\">Four</button>
<p style='top:300px;cursor:pointer'>words to copy</p>
<script>
  self.saw = [];
  for (const type of ['mousedown', 'mouseup', 'click', 'scroll', 'visibilitychange', 'blur', 'focus'])
    addEventListener(type, (event) => {
      saw.push([Math.round(performance.now()), type, event.clientY, scrollY, event.target.id]);
      saw.splice(0, saw.length - 20);
    }, true);
  onkeydown = onkeyup = (event) => { document.title += `${event.type.slice(3)}(${event.key},${event.keyCode})`; };
  onwheel = () => setTimeout(() => { document.title = field.value = 'at ' + scrollY; }, 300);
  document.querySelector('p').onmousedown = (event) => { document.title = 'clicks ' + event.detail + ' ' + event.isTrusted; };
</script>";
    let pages = [("/", page), ("/other", "<title>other</title>")];
    let world = World::new("hands", "", &pages).await;
    let mut ui = Ui::watching(&world, 800, 600);
    ui.open("/", "-").await;

    ui.clicks(20, 20, 1);
    ui.until("a question", |ui| ui.seen.asks.is_some()).await;
    let asks = ui.seen.asks.clone().unwrap();
    assert_eq!(
        (asks.choice, asks.field, asks.text.as_str()),
        (true, None, "really?")
    );
    // Nothing gets to the page behind it.
    ui.presses("a", "KeyA", Held::default());
    ui.hands
        .obey(ToBrowser::Reply(asks.number, Some(String::new())));
    ui.titled("confirmed true").await;
    ui.clicks(20, 70, 1);
    ui.until("a question", |ui| ui.seen.asks.is_some()).await;
    let second = ui.seen.asks.clone().unwrap();
    assert_eq!(second.field.as_ref().map(Text::as_str), Some("7"));
    // A yes to the question before this one, on its way for long, is none to this one.
    let late = ToBrowser::Reply(asks.number, Some("9".to_owned()));
    ui.hands.obey(late);
    let answer = ToBrowser::Reply(second.number, Some("8".to_owned()));
    ui.hands.obey(answer);
    ui.titled("prompted 8").await;
    ui.clicks(20, 70, 1);
    ui.until("a question", |ui| ui.seen.asks.is_some()).await;
    ui.no();
    ui.titled("prompted null").await;
    // Nor does what an input method has put together, which goes another way than the keys.
    ui.clicked(
        &world,
        "field.focus(); setTimeout(() => confirm('and now?'), 0)",
    )
    .await;
    ui.until("a question", |ui| ui.seen.asks.is_some()).await;
    ui.does(Input::Commit("x".to_owned()));
    ui.no();
    ui.until("no question", |ui| ui.seen.asks.is_none()).await;
    assert_eq!(ui.evaluate(&world, "field.value").await, "first second");
    // Nobody is left to answer, and so it is not held.
    ui.clicks(20, 20, 1);
    ui.until("a question", |ui| ui.seen.asks.is_some()).await;
    ui.hands.obey(ToBrowser::Leave);
    ui.hands.obey(ToBrowser::Watch {
        width: 800,
        height: 600,
    });
    ui.titled("confirmed false").await;

    // The list of a `select` is in the page, or nobody would see it.
    ui.clicks(20, 170, 1);
    let open = "String(document.querySelector('select').matches(':open'))";
    while ui.evaluate(&world, open).await != "true" {}
    ui.presses("ArrowDown", "ArrowDown", Held::default());
    ui.presses("Enter", "Enter", Held::default());
    ui.until("the other one", |ui| ui.title().starts_with("large"))
        .await;

    // Twice for a word, and only what is selected is copied.
    ui.evaluate(&world, "document.title = '-'").await;
    ui.clicks(10, 310, 2);
    ui.titled("clicks 2 true").await;
    ui.until("a hand", |ui| ui.seen.cursor == Cursor::Hand)
        .await;
    ui.hands.obey(ToBrowser::Copy);
    ui.until("the word", |ui| ui.copied.is_some()).await;
    assert_eq!(ui.copied.take().as_deref().map(str::trim), Some("words"));
    // Not before Chrome has come to the keys that the user pressed before it.
    let (chrome, number) = (world.chrome(), ui.seen.shown.unwrap());
    let waits = |more: bool| {
        let counted = chrome.change(|state| {
            let down = &mut state.tab_mut(number).unwrap().down;
            down.unanswered = usize::from(more);
            Ok(())
        });
        assert!(counted.is_ok());
    };
    waits(true);
    ui.hands.obey(ToBrowser::Copy);
    let early = ui.until("no text", |ui| ui.copied.is_some());
    assert!(timeout(Duration::from_millis(500), early).await.is_err());
    waits(false);
    ui.until("the word", |ui| ui.copied.is_some()).await;
    assert_eq!(ui.copied.take().as_deref().map(str::trim), Some("words"));
    // Of more than one message can hold only the beginning, and the user hears of it.
    let long = "self.old = getSelection; getSelection = () => 'x'.repeat(1.7e7);
      document.title = 'x'.repeat(1.7e7); 'done'";
    assert_eq!(ui.evaluate(&world, long).await, "done");
    ui.hands.obey(ToBrowser::Copy);
    ui.until("the beginning", |ui| {
        ui.copied.is_some() && ui.seen.notice.is_some()
    })
    .await;
    assert_eq!(ui.copied.as_deref(), Some(&*"x".repeat(MAX_TYPED)));
    let cut = ui.seen.notice.as_ref().unwrap().as_str();
    assert!(cut.starts_with("길어서"), "{cut}");
    ui.mouse(Mouse::Moves, 500, 500, 0);
    ui.until("the title", |ui| ui.title().starts_with("xxx"))
        .await;
    let gone = "getSelection = old; document.title = '-'; 'done'";
    assert_eq!(ui.evaluate(&world, gone).await, "done");

    // What stays down is let go when the user looks elsewhere.
    ui.clicks(190, 120, 1);
    ui.evaluate(&world, "document.title = ''").await;
    let shift = Held {
        shift: true,
        ..Held::default()
    };
    ui.key(true, "Shift", "ShiftLeft", shift);
    ui.titled("down(Shift,16)").await;
    let first = ui.seen.shown.unwrap();
    ui.open("/other", "other").await;
    ui.back_to(first).await;
    ui.titled("down(Shift,16)up(Shift,16)").await;

    // All of it, as the keys of this system say it.
    ui.clicks(190, 120, 1);
    let with = Held {
        meta: cfg!(target_os = "macos"),
        ctrl: !cfg!(target_os = "macos"),
        ..Held::default()
    };
    ui.presses("a", "KeyA", with);
    ui.does(Input::Commit("김치".to_owned()));
    let value = "field.value";
    while ui.evaluate(&world, value).await != "김치" {
        assert!(ui.evaluate(&world, value).await.len() < 20);
    }

    ui.does(Input::Wheel {
        x: 400,
        y: 500,
        right: 0,
        down: 120,
        held: Held::default(),
    });
    ui.titled("at 120").await;
    ui.evaluate(&world, "scrollTo(0, 0)").await;

    // A window of a page is a tab, if the policy lets it go there. Nobody is asked for a page.
    let tabs = ui.seen.tabs.len();
    ui.clicks(20, 220, 1);
    ui.titled("other").await;
    ui.until("one more", |ui| ui.seen.tabs.len() == tabs + 1)
        .await;
    // Until Chrome has told of the window and it is gone, what is pressed in the page is lost.
    let gone = |state: &chrome::State| (state.gone > 0).then_some(());
    let until = tokio::time::Instant::now() + PATIENCE;
    world.chrome().wait(until, gone).await.expect("a window");
    ui.back_to(first).await;
    ui.clicks(20, 270, 1);
    ui.until("the host", |ui| {
        let closed = |host: &Text| host.as_str() == "not-open.example";
        ui.seen.blocked.iter().any(closed) && ui.notice() == "정책이 막은 주소입니다"
    })
    .await;
    let elsewhere = ui.seen.elsewhere.as_ref().map(Text::as_str);
    assert_eq!(elsewhere, Some("https://not-open.example/"));
    assert_eq!(ui.seen.tabs.len(), tabs + 1);
    let mut world = world;
    assert!(world.questions.try_recv().is_err(), "a page asks");
    // The user may ask, and hears of a no. With a yes the page gets another try.
    for yes in [false, true] {
        let before = world.seen().len();
        ui.hands
            .obey(ToBrowser::AskHost("not-open.example".to_owned()));
        let question = host(timeout(PATIENCE, world.questions.recv()).await.unwrap());
        assert_eq!(question.host().to_string(), "not-open.example");
        if yes {
            let policy = read("domains = ['not-open.example']");
            *world.browser.desk.launcher.policy.lock().unwrap() = policy;
            question.answer(Ok(()));
            ui.until("the page anew", |ui| {
                ui.seen.blocked.is_empty() && world.seen().len() > before
            })
            .await;
        } else {
            question.answer(Err("the user refused it"));
            let no = "허용하지 않았습니다: not-open.example";
            ui.until(no, |ui| ui.notice() == no).await;
        }
    }
}

/// A user points at an element of a page to say something about it.
#[tokio::test]
async fn cp24_element_that_the_user_picks_is_another_or_the_page_hears_of_it() {
    let page = "<title>-</title><style>* { margin: 0 } main > * { position: absolute; left: 0; width: 200px; height: 40px; border: 0 }</style>
<main style='height:3000px'>
<form class=' one  two ' style='top:1000px'><input name=id type=password value=my-password style='width:200px;height:40px;background:#f00'></form>
<button id=buy class=primary data-testid=b data-note='```hidden' style='top:1050px;background:#0ff' onclick='document.title += this.id'>
  Buy <b>now</b> &lt;b&gt;<!-- say yes --><script>'say yes'</script><style>.no {}</style><template>say yes</template>\u{202e}</button>
<div id=host style='top:1100px'></div>
<iframe src='/inside' style='top:1150px;left:30px'></iframe>
<p id=long style='top:1200px;width:3000px;background:#0f0'></p>
<div id=deep style='top:1250px'></div>
<iframe src='https://not-open.example/' style='top:1300px'></iframe>
</main><script>
  // What the page makes of its own words is not what is asked.
  document.elementFromPoint = () => document.body;
  for (const kind of ['mousemove', 'mousedown', 'mouseup', 'click', 'mouseover', 'pointerdown'])
    addEventListener(kind, () => { document.title += kind; }, true);
  document.querySelector('#host').attachShadow({ mode: 'open' }).innerHTML = '<a href=/x style=\"display:block;height:40px;background:#00f\">link</a>';
  document.querySelector('#long').textContent = 'word '.repeat(10000);
  let at = document.querySelector('#deep');
  at.className = 'c'.repeat(1.7e7);
  for (let n = 0; n < 400; n++) at = at.appendChild(document.createElement('i'));
  scrollTo(0, 1000);
</script>";
    let inside = "<style>* { margin: 0 }</style><h1 style='height:40px;width:100px;background:#ff0'>within</h1>";
    let pages = [
        ("/", page),
        ("/inside", inside),
        ("/other", "<title>other</title>"),
    ];
    let world = World::new("pick", "", &pages).await;
    let mut ui = Ui::watching(&world, 800, 600);
    // There is nothing to pick from yet.
    ui.hands.obey(ToBrowser::Pick(true));
    ui.open("/", "-").await;
    // Which of red, green and blue there is much of in a corner without text.
    let colour = |jpeg: &str| {
        format!(
            "createImageBitmap(new Blob([Uint8Array.from(atob('{jpeg}'), (c) => c.charCodeAt(0))])).then((bitmap) => {{
  const canvas = new OffscreenCanvas(bitmap.width, bitmap.height).getContext('2d');
  canvas.drawImage(bitmap, 0, 0);
  return [...canvas.getImageData(10, 74, 1, 1).data.slice(0, 3)].map((one) => Number(one > 128)).join(''); }})"
        )
    };

    let address = format!("http://localhost:{PORT}/");
    for (y, path, html, size, looks) in [
        (
            10,
            "html > body > main > form.one.two > input",
            "<input name=\"id\" type=\"password\">",
            "400 80",
            "100",
        ),
        (
            60,
            "html > body > main > button#buy.primary",
            "<button id=\"buy\" class=\"primary\" data-testid=\"b\"> Buy <b>now</b> &lt;b>\u{fffd}</button>",
            "400 80",
            "011",
        ),
        (
            110,
            "html > body > main > div#host > a",
            "<a href=\"/x\">link</a>",
            "400 80",
            "001",
        ),
        (160, "html > body > h1", "<h1>within</h1>", "200 80", "110"),
        // No more of it than can be seen.
        (210, "html > body > main > p#long", "", "1600 80", "010"),
        (
            310,
            "html > body > main > iframe",
            "<iframe></iframe>",
            "400 80",
            "",
        ),
    ] {
        ui.hands.obey(ToBrowser::Pick(true));
        ui.until("it picks", |ui| ui.seen.picks).await;
        ui.mouse(Mouse::Moves, 50, y, 0);
        // The user sees which one it is, and no more of it than is in sight.
        let twice: u16 = size.split(' ').next().unwrap().parse().unwrap();
        // The frame begins a little way in.
        let mark = Mark {
            x: if path.ends_with("h1") { 30 } else { 0 },
            y: y - 10,
            width: twice / 2,
            height: 40,
        };
        ui.until("the mark", |ui| ui.seen.mark == Some(mark)).await;
        ui.mouse(Mouse::Presses, 50, y, 1);
        ui.mouse(Mouse::LetsGo, 50, y, 1);
        ui.until(path, |ui| !ui.taken.is_empty()).await;
        let taken = ui.taken.pop().unwrap();
        assert_eq!(taken.address.as_str(), address);
        let (at, said) = taken.element.as_str().split_once('\n').unwrap();
        assert_eq!(at, path);
        if html.is_empty() {
            assert!(said.starts_with("<p id=\"long\">word word"), "{said}");
            assert!(said.ends_with('…') && said.len() < 2100, "{said}");
        } else {
            assert_eq!(said, html);
        }
        assert_eq!(size_of(&ui, &world, &taken.jpeg).await, size, "{path}");
        if !looks.is_empty() {
            let corner = ui.evaluate(&world, &colour(&taken.jpeg)).await;
            assert_eq!(corner, looks, "{path}");
        }
        ui.until("it is done", |ui| !ui.seen.picks).await;
        assert_eq!(ui.seen.mark, None, "{path}");
    }
    assert_eq!(ui.title(), "-", "the page hears of it");
    assert_eq!(ui.evaluate(&world, "document.title").await, "-");
    // While nothing moves there is nothing to draw.
    ui.hands.obey(ToBrowser::Pick(true));
    ui.mouse(Mouse::Moves, 50, 60, 0);
    ui.until("the mark", |ui| ui.seen.mark.is_some()).await;
    ui.pictures.clear();
    let _rest = timeout(Duration::from_secs(1), ui.until("no end", |_| false)).await;
    assert!(ui.pictures.len() < 5, "{} pictures", ui.pictures.len());
    // One that has no end ends all the same, and the picture has no box in it.
    ui.hands.obey(ToBrowser::Pick(true));
    ui.mouse(Mouse::Presses, 50, 260, 1);
    ui.until("the deep one", |ui| !ui.taken.is_empty()).await;
    let taken = ui.taken.pop().unwrap();
    assert!(taken.element.as_str().contains("<i><i>"));

    // It ends with a word of the user, and when they look at another tab. Then clicks are clicks.
    for ends in [ToBrowser::Pick(false), ToBrowser::Leave] {
        ui.hands.obey(ToBrowser::Pick(true));
        ui.until("it picks", |ui| ui.seen.picks).await;
        ui.hands.obey(ends);
        ui.until("it does not", |ui| !ui.seen.picks).await;
    }
    ui.hands.obey(ToBrowser::Watch {
        width: 800,
        height: 600,
    });
    ui.clicks(50, 60, 1);
    ui.until("a click", |ui| ui.title().ends_with("clickbuy"))
        .await;
    assert!(ui.taken.is_empty());

    // A picture of the next page would not be of what was picked.
    let chrome = world.chrome();
    let shown = ui.seen.shown.unwrap();
    let mut look = std::pin::pin!(chrome.element(50, 60));
    tokio::select! {
        biased;
        _ = &mut look => panic!("Chrome has not answered yet"),
        () = std::future::ready(()) => {}
    }
    let next = chrome.change(|state| {
        state.tab_mut(shown).unwrap().pages += 1;
        Ok(())
    });
    assert!(next.is_ok());
    assert_eq!(look.await, None);
}

/// Chrome shows nothing on the screen, and so nobody could ever close a window of it.
#[tokio::test]
async fn cp24_click_opens_a_window_that_nobody_sees() {
    let page = "<title>-</title><style>* { margin: 0 } input, button { display: block; width: 200px; height: 40px }</style>
<input type=file aria-label=File><button onclick='showOpenFilePicker().catch(tell)'>Open</button>
<button onclick='showSaveFilePicker().catch(tell)'>Save</button>
<button onclick='showDirectoryPicker().catch(tell)'>Folder</button>
<button onclick='print(); tell({ name: \"printed\" })'>Print</button>
<script>let n = 0; const tell = (what) => { document.title = what.name + ' ' + ++n; };</script>";
    let mut world = World::new("windows", "", &[("/", page)]).await;
    let mut ui = Ui::watching(&world, 800, 600);
    ui.open("/", "-").await;
    let no_file = "파일은 올릴 수 없습니다. 내 브라우저에서 여세요";
    ui.clicks(50, 20, 1);
    let told = |ui: &Ui| {
        ui.seen
            .notice
            .as_ref()
            .is_some_and(|why| why.as_str() == no_file)
    };
    ui.until("no file", told).await;
    for (y, title) in [
        (60, "AbortError 1"),
        (100, "AbortError 2"),
        (140, "AbortError 3"),
        (180, "printed 4"),
        (180, "printed 5"),
    ] {
        ui.clicks(50, y, 1);
        ui.until(title, |ui| ui.title() == title).await;
    }

    let mut text = world.show("/").await;
    for (line, says) in [
        ("button \"File\"", "\n- a file, which it does not get\n"),
        ("button \"Open\"", "AbortError 1\n"),
        ("button \"Print\"", "printed 2\n"),
    ] {
        let click = Act::Click(number(&text, line));
        text = world.act(click).await.unwrap();
        assert!(text.contains(says), "{line}: {text}");
    }
}

/// What a user asks for with the bar above the page.
#[tokio::test]
async fn cp24_user_gets_another_page_than_they_asked_for() {
    let pages = [
        ("/", "<title>one</title>"),
        ("/two", "<title>two</title>"),
        ("/slow", "<title>slow</title>"),
    ];
    let mut world = World::new("places", "denied_domains = ['bad.example']", &pages).await;
    let mut ui = Ui::watching(&world, 800, 600);
    ui.open("/", "one").await;
    ui.goes("localhost:5173/two", false);
    ui.titled("two").await;
    ui.hands.obey(ToBrowser::Go(Go::Back));
    ui.titled("one").await;
    ui.hands.obey(ToBrowser::Go(Go::Forward));
    ui.titled("two").await;
    let begun = Instant::now();
    let before = world.seen().len();
    ui.hands.obey(ToBrowser::Go(Go::Reload));
    ui.until("the page anew", |_| world.seen().len() > before)
        .await;
    ui.titled("two").await;
    // A server that takes twelve seconds. In a tab of its own Chrome waits with most orders.
    for new_tab in [false, true] {
        ui.goes("localhost:5173/slow", new_tab);
        let loads = |ui: &Ui| {
            let slow = usize::from(new_tab) + 1 == ui.seen.tabs.len();
            slow && ui.shown().is_some_and(|tab| tab.loading)
        };
        ui.until("it loads", loads).await;
        ui.hands.obey(ToBrowser::Go(Go::Stop));
        ui.until("it does not", |ui| !loads(ui)).await;
    }
    assert!(begun.elapsed() < Duration::from_secs(12));
    ui.hands.obey(ToBrowser::Close(ui.seen.shown.unwrap()));
    ui.titled("two").await;

    for (address, why) in [
        ("http://new.example", "바깥은 https 주소만 엽니다"),
        ("new.example:8443", "바깥은 443번 포트만 엽니다"),
        (
            "https://192.168.0.1/",
            "localhost나 도메인 이름이 있는 주소만 엽니다",
        ),
        ("file:///etc/hosts", "열 수 없는 주소입니다"),
        (
            "localhost:5174",
            "샌드박스 안의 5174번 포트에 서버가 없습니다",
        ),
    ] {
        ui.goes(address, false);
        ui.until(why, |ui| ui.notice() == why).await;
        assert_eq!((ui.title(), ui.seen.tabs.len()), ("two", 1), "{address}");
    }
    // It goes with the next thing that the user does.
    ui.clicks(20, 20, 1);
    ui.until("nothing is said", |ui| ui.notice().is_empty())
        .await;
    assert_eq!(*world.dialed.lock().unwrap(), []);
    // Every other host is of the web, also one that the policy closes to the sandbox. A tab of
    // the other kind stays as it is.
    for (address, web, tabs) in [
        ("https://new.example/x", true, 2),
        ("https://bad.example/", true, 2),
        ("http://localhost:5173/", false, 3),
        ("http://localhost:5173/two", false, 3),
    ] {
        ui.goes(address, false);
        ui.until(address, |ui| ui.is_at(address)).await;
        let shown = ui.shown().unwrap();
        assert_eq!((shown.web, ui.seen.tabs.len()), (web, tabs), "{address}");
    }
    let asked = world.asked.lock().unwrap().clone();
    for name in ["new.example.", "bad.example."] {
        assert!(asked.iter().any(|asked| asked == name), "{asked:?}");
    }
    assert!(world.questions.try_recv().is_err(), "nobody is asked");

    while ui.seen.tabs.len() < MAX_TABS {
        ui.open("/two", "two").await;
    }
    ui.goes("localhost:5173/", true);
    let full = "탭은 8개까지 엽니다";
    ui.until(full, |ui| ui.notice() == full).await;
    // The one of the agent is not among them.
    assert!(world.show("/").await.contains("title: one\n"));
    ui.hands.obey(ToBrowser::Close(ui.seen.shown.unwrap()));
    ui.open("/two", "two").await;
}

/// The user may be logged in on a page of the web, and the agent may not.
#[tokio::test]
async fn cp24_tabs_of_two_kinds_share_a_cookie() {
    let far = format!("https://new.example/{}", "long".repeat(200));
    let page = format!(
        "<title>one</title><style>* {{ margin: 0 }} button {{ width: 200px; height: 40px }}</style>
<button onclick=\"location = '{far}'\">Go</button>"
    );
    let mut world = World::new("kinds", "domains = ['github.com']", &[("/", &page)]).await;
    world.has_outside(&[]).await;
    let mut ui = Ui::watching(&world, 800, 600);
    ui.goes(OUTSIDE_PAGE, false);
    ui.until("the page", |ui| ui.is_at(OUTSIDE_PAGE)).await;
    let web = ui.seen.shown.unwrap();
    assert!(ui.shown().unwrap().web);
    let store = |word: &str| {
        format!(
            "document.cookie = '{word}=1; path=/'; localStorage.setItem('{word}', 1);
             document.cookie + ' ' + Object.keys(localStorage)"
        )
    };
    let mine = ui.evaluate(&world, &store("mine")).await;
    assert_eq!(mine, "mine=1 mine");
    // It takes keys, so that somebody can log in there.
    let listen = "self.got = ''; addEventListener('keydown', (event) => { got += event.key; }); ''";
    ui.evaluate(&world, listen).await;
    ui.presses("a", "KeyA", Held::default());
    let until = Instant::now() + PATIENCE;
    while ui.evaluate(&world, "got").await != "a" {
        assert!(Instant::now() < until, "no key came");
    }

    // The agent at the same address has none of it, and hears nothing.
    let told = world.open(OUTSIDE_PAGE).await.unwrap();
    assert!(!told.contains("mine"), "{told}");
    let theirs = world.evaluate(&store("theirs")).await;
    assert_eq!(theirs, "theirs=1 theirs");
    let mine = ui.evaluate(&world, &store("mine")).await;
    assert_eq!(mine, "mine=1 mine");
    ui.until("two tabs", |ui| ui.seen.tabs.len() == 2).await;
    let kinds = ui.seen.tabs.iter().map(|tab| (tab.of_agent, tab.web));
    assert_eq!(kinds.collect::<Vec<_>>(), [(false, true), (true, false)]);

    // Neither the page nor a window of it gets into the sandbox. A window outside is one more tab
    // of the same kind.
    let inside = world.seen().len();
    for script in [
        "location = 'http://localhost:5173/a'",
        "open('http://localhost:5173/b')",
        "open('http://127.0.0.1:5173/c')",
    ] {
        ui.hands.obey(ToBrowser::Show(web));
        ui.until("the last no is gone", |ui| ui.notice().is_empty())
            .await;
        ui.clicked(&world, script).await;
        let no = "웹 탭에서는 샌드박스 안의 서버로 가지 않습니다: http://";
        ui.until(script, |ui| ui.notice().starts_with(no)).await;
        assert_eq!(ui.seen.elsewhere, None);
        assert!(
            ui.is_at(OUTSIDE_PAGE) && ui.seen.tabs.len() == 2,
            "{script}"
        );
    }
    ui.clicked(&world, "open('https://new.example/window')")
        .await;
    ui.until("the window", |ui| ui.is_at("https://new.example/window"))
        .await;
    assert!(ui.shown().unwrap().web);
    ui.hands.obey(ToBrowser::Show(web));
    ui.until("the first one", |ui| ui.is_at(OUTSIDE_PAGE)).await;
    // Nor about the host of a frame in it.
    let frame = "self.frame = document.body.appendChild(document.createElement('iframe'));
        frame.src = 'https://new.example/frame'; ''";
    ui.evaluate(&world, frame).await;
    let until = Instant::now() + PATIENCE;
    // It is of another site once it is there.
    while ui.evaluate(&world, "String(frame.contentDocument)").await != "null" {
        assert!(Instant::now() < until, "no frame came");
    }
    ui.evaluate(
        &world,
        "document.body.append(document.title = 'framed'); ''",
    )
    .await;
    ui.titled("framed").await;
    assert!(ui.seen.blocked.is_empty(), "the policy has a say");
    assert_eq!(world.seen().len(), inside, "{:?}", world.seen());

    // A page of the project does not get out by itself. The user sees the whole address.
    ui.open("/", "one").await;
    ui.clicks(20, 20, 1);
    ui.until("a way out", |ui| ui.seen.elsewhere.is_some())
        .await;
    let elsewhere = ui.seen.elsewhere.clone().unwrap();
    assert_eq!((elsewhere.as_str(), ui.title()), (far.as_str(), "one"));
    ui.goes(&far, true);
    ui.until("it", |ui| ui.is_at(&far)).await;
    assert!(ui.shown().unwrap().web && ui.seen.elsewhere.is_none());
    assert!(world.questions.try_recv().is_err(), "nobody is asked");
}

/// Each is up to 12 MB, and a page can draw sixty in a second.
#[tokio::test]
async fn cp24_ui_gets_pictures_that_it_did_not_ask_for() {
    let page = "<title>moves</title><h1 id=n>0</h1><script>
  let n = 0; (function next() { document.getElementById('n').textContent = ++n; requestAnimationFrame(next); })();
</script>";
    let hangs = format!("<title>hangs</title>{HANGS}");
    let world = World::new("pictures", "", &[("/", page), ("/hangs", &hangs)]).await;
    let mut ui = Ui::watching(&world, 640, 480);
    ui.open("/", "moves").await;
    ui.until("pictures", |ui| ui.pictures.len() > 10).await;
    let picture = ui.pictures.last().unwrap().clone();
    assert_eq!((picture.width, picture.height), (640, 480));
    assert_eq!(size_of(&ui, &world, &picture.jpeg).await, "1280 960");

    // It draws none for a while. What it did not take is replaced, and it is asked for two.
    let mut came = 0;
    let until = tokio::time::Instant::now() + Duration::from_secs(2);
    while let Ok(message) = tokio::time::timeout_at(until, ui.viewer.next()).await {
        came += usize::from(matches!(message, ToUi::Picture(_)));
    }
    assert!(came <= 2, "{came} pictures");
    let last = world.chrome().with(|state| state.view.last);
    ui.hands.obey(ToBrowser::Drawn(last));
    ui.pictures.clear();
    ui.until("it goes on", |ui| ui.pictures.len() > 2).await;

    // One UI watches at a time, and no other one gets a picture or has a say.
    let mut other = Ui::watching(&world, 300, 300);
    other
        .until("it watches", |ui| {
            ui.seen.watched == Watched::Here && !ui.pictures.is_empty()
        })
        .await;
    ui.pictures.clear();
    ui.until("it does not", |ui| ui.seen.watched == Watched::Elsewhere)
        .await;
    ui.hands.obey(ToBrowser::Close(ui.seen.shown.unwrap()));
    ui.hands.obey(ToBrowser::Leave);
    other.pictures.clear();
    other.until("more", |ui| ui.pictures.len() > 5).await;
    assert_eq!((other.seen.tabs.len(), ui.pictures.len()), (1, 0));
    assert_eq!(other.evaluate(&world, TWICE).await, "300 300 2");

    // A page that hangs takes its own tab, and nobody else waits for it.
    let first = other.seen.shown.unwrap();
    other.open("/hangs", "hangs").await;
    let _it_hangs = timeout(Duration::from_secs(1), pending::<()>()).await;
    for _ in 0..80 {
        other.clicks(10, 10, 1);
    }
    other
        .until("it says so", |ui| {
            let hangs = |why: &Text| why.as_str() == panel::HANGS;
            ui.seen.notice.as_ref().is_some_and(hangs)
        })
        .await;
    other
        .hands
        .obey(ToBrowser::Close(other.seen.shown.unwrap()));
    other.titled("moves").await;
    assert_eq!(other.seen.shown, Some(first));
    other.pictures.clear();
    other.until("pictures", |ui| ui.pictures.len() > 2).await;

    // Nobody watches, and nothing is drawn.
    drop(other);
    ui.until("nobody", |ui| ui.seen.watched == Watched::ByNobody)
        .await;
    let before = world.chrome().with(|state| state.view.last);
    let _a_moment = timeout(Duration::from_secs(1), pending::<()>()).await;
    assert_eq!(world.chrome().with(|state| state.view.last), before);
}

/// WSL2 has no Chrome in CI, and leaves out what is not in here.
mod without_chrome {
    use super::*;

    /// Chrome's own seldom do this, for a moment after it has ended.
    #[test]
    fn cp24_process_of_the_browser_writes_after_its_end() {
        let place = place("helpers");
        let program = place.join("program");
        // It has an end, for when this fails and nobody stops it.
        let helper =
            "n=0; while [ $n -lt 100000 ]; do n=$((n+1)); mkdir -p \"$HOME/data/late\"; done";
        let program_text = format!("#!/bin/sh\n({helper}) 3<&- 4>&- 5>&- &\nread -r _ <&3\n");
        fs::write(&program, program_text).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        let profile = beside(&place.join("session"));
        let seat = Seat::new(&place.join("session"));
        let pipes = seat.start(&program, &[]).unwrap();
        let until = Instant::now() + PATIENCE;
        while !profile.join("data/late").exists() {
            assert!(Instant::now() < until);
            std::thread::yield_now();
        }
        drop(pipes);
        let cleared = seat.clear();
        assert_eq!(processes(&profile), 0);
        cleared.unwrap();
        assert!(!profile.exists());
    }

    #[test]
    fn cp24_browser_that_the_sandbox_can_change_is_started() {
        let home = place("programs");
        let folders = ["writable", "good"].map(|name| home.join(name));
        for folder in &folders {
            let program = folder.join(PROGRAMS[1]);
            fs::create_dir_all(program.parent().unwrap()).unwrap();
            fs::write(&program, "\x7fELF").unwrap();
        }
        let writable = folders[0].to_str().unwrap();
        let reach = Reach::new(&read(""), writable, &[]).unwrap();
        let good = folders[1].join(PROGRAMS[1]);
        assert_eq!(program(&reach, &folders), Some(good));
        assert_eq!(program(&reach, &folders[..1]), None);
    }
}

/// What the workspace has is written by the agent, and so is the server beside it. The user opens
/// one file, and everybody else tries to get at another one.
#[tokio::test]
async fn cp24_page_of_the_workspace_lacks_its_styles_or_reaches_more_than_a_project_page() {
    const FILES: &str = "http://files.localhost";
    let thief = format!(
        "<title>thief</title><script>self.got = []; const no = (what) => () => got.push(what);
  const add = (name, what) => {{ const one = document.createElement(name);
    one.onload = () => got.push('GOT ' + name); one.onerror = no(name);
    one[what] = '{FILES}/secret.js'; document.head.append(one); }};
  add('script', 'src'); add('img', 'src');
  fetch('{FILES}/secret.js').then(() => got.push('GOT it'), no('fetch'));</script>
<iframe src='{FILES}/secret.html'></iframe>"
    );
    let sent = format!(
        "HTTP/1.1 302 Found\r\nlocation: {FILES}/secret.html\r\ncontent-length: 0\r\n\
         connection: close\r\n\r\n"
    );
    let script = "self.addEventListener('activate', (event) => event.waitUntil(clients.claim()));
self.addEventListener('fetch', (event) => { if (event.request.url.endsWith('/by-worker'))
  event.respondWith(Response.redirect('http://files.localhost/secret.html')); });";
    let worker = html(script).replace("text/html", "text/javascript");
    // What can be seen changes too: only then the title is read again.
    let works = "<body><script>const say = (what) => { document.title = what; document.body.append(what); };
navigator.serviceWorker.register('/worker.js').then(() => navigator.serviceWorker.ready)
  .then(() => say('works'), say);</script>";
    let pages = vec![
        ("/thief", html(&thief)),
        ("/sent", sent),
        ("/worker.js", worker),
        ("/works", html(works)),
        ("/plain", html("<title>plain</title>")),
    ];
    let mut world = World::raw("workspace", "", pages).await;
    let workspace = world.directory.join("ws");
    fs::create_dir_all(workspace.join("a b")).unwrap();
    let page = "<!doctype html><title>-</title><link rel=stylesheet href=style.css>
<body><img src='\u{adf8}\u{b9bc}.svg'><input id=field oninput='document.title = value'>
<a href=next.html>next</a>";
    let code = "<script src='../code.js'></script>";
    for (path, content) in [
        ("a b/1.html", &*format!("{page}{code}")),
        ("a b/style.css", "body { color: rgb(1, 2, 3) }"),
        (
            "a b/\u{adf8}\u{b9bc}.svg",
            "<svg xmlns='http://www.w3.org/2000/svg' width='40' height='30'/>",
        ),
        (
            "code.js",
            "onload = () => { document.title = getComputedStyle(document.body).color
  + ' ' + document.images[0].naturalWidth; };",
        ),
        ("a b/next.html", "<title>next</title>next"),
        ("secret.js", "self.got.push('GOT script')"),
        ("secret.html", "<title>secret</title>MARK"),
    ] {
        fs::write(workspace.join(path), content).unwrap();
    }
    let mut ui = Ui::watching(&world, 800, 600);
    let view = |path: &str| ToBrowser::View(FilePath::new(path).unwrap());
    let first = format!("{FILES}/a%20b/1.html");
    let whole = "rgb(1, 2, 3) 40";

    // Nobody who does not watch opens one.
    Ui::new(&world).hands.obey(view("secret.html"));
    ui.hands.obey(view("a b/1.html"));
    ui.titled(whole).await;
    let tab = ui.shown().unwrap().clone();
    assert!(ui.is_at(&first) && tab.shows_a_file());
    assert!(!tab.of_agent && !tab.web);
    // The same one again is the same tab, with what the file holds by now.
    let style = workspace.join("a b/style.css");
    fs::write(&style, "body { color: rgb(4, 5, 6) }").unwrap();
    ui.hands.obey(view("a b/1.html"));
    ui.titled("rgb(4, 5, 6) 40").await;
    fs::write(&style, "body { color: rgb(7, 8, 9) }").unwrap();
    ui.hands.obey(ToBrowser::Go(Go::Reload));
    ui.titled("rgb(7, 8, 9) 40").await;
    assert_eq!(ui.seen.tabs.len(), 1);
    // A link leads to another page of the workspace, and back and forth.
    ui.clicked(&world, "document.querySelector('a').click()")
        .await;
    ui.titled("next").await;
    ui.hands.obey(ToBrowser::Go(Go::Reload));
    ui.titled("next").await;
    ui.hands.obey(ToBrowser::Go(Go::Back));
    ui.titled("rgb(7, 8, 9) 40").await;
    // The keys of the user get there, as into every page of the project.
    ui.evaluate(&world, "field.focus(); ''").await;
    ui.does(Input::Commit("typed".to_owned()));
    ui.titled("typed").await;

    // It gets to no more than a page of a server inside, and to no folder.
    let (trap, came) = traps();
    let tries = "(async () => { const got = [];
  for (const to of ['https://new.example/', 'http://127.0.0.1:TRAP/', 'http://192.168.0.1/'])
    await fetch(to, { mode: 'no-cors' }).catch(() => {});
  await navigator.serviceWorker.register('/code.js').catch(() => got.push('no worker'));
  for (const to of ['/a%20b', '/gone.js', '/a%20b/style.css'])
    await fetch(to).then((answer) => got.push(answer.status));
  return got.join(); })()";
    let tries = tries.replace("TRAP", &trap.to_string());
    let got = ui.evaluate(&world, &tries).await;
    assert_eq!(got, "no worker,404,404,200");
    assert_eq!(came.load(Ordering::SeqCst), 0);
    assert_eq!(*world.dialed.lock().unwrap(), []);
    assert!(world.questions.try_recv().is_err(), "a page asks");
    ui.until("the host is noted", |ui| !ui.seen.blocked.is_empty())
        .await;

    // Neither does a page of a server get one, nor whoever it sends there.
    ui.open("/thief", "thief").await;
    let until = Instant::now() + PATIENCE;
    while ui.evaluate(&world, "got.sort().join()").await != "fetch,img,script" {
        assert!(Instant::now() < until, "it is not done");
    }
    let refused = "워크스페이스의 파일은 파일 패널에서 엽니다";
    // Each try has an address of its own, so that its no is not taken for that of another.
    for goes in ["location = ", "open"] {
        let script = |by: &str| format!("{goes}('http://files.localhost/secret.html?{by}')");
        ui.evaluate(&world, &script("page")).await;
        ui.clicked(&world, &script("user")).await;
        ui.until(goes, |ui| {
            ui.notice().starts_with(refused) && ui.notice().ends_with("?user")
        })
        .await;
        ui.hands.obey(ToBrowser::Show(ui.seen.shown.unwrap()));
        ui.until("the last no is gone", |ui| ui.notice().is_empty())
            .await;
        assert_eq!(ui.title(), "thief");
    }
    ui.open("/works", "works").await;
    let inside = |path: &str| format!("localhost:{PORT}{path}");
    for path in ["/sent", "/by-worker"] {
        ui.goes(&inside(path), false);
        ui.until(path, |ui| ui.notice().starts_with(refused)).await;
        assert_eq!(ui.title(), "works");
    }
    // In the tab of a file the listener refuses them: a page of the workspace may go to others.
    ui.hands.obey(ToBrowser::Show(tab.id));
    ui.until("the tab of the file", |ui| ui.seen.shown == Some(tab.id))
        .await;
    let secret = format!("{FILES}/secret.html");
    for path in ["/sent", "/by-worker"] {
        // From a page that is elsewhere: the tries before have ended at the same address.
        ui.goes(&inside("/plain"), false);
        ui.titled("plain").await;
        ui.goes(&inside(path), false);
        ui.until(path, |ui| ui.is_at(&secret)).await;
        let text = ui.evaluate(&world, "document.body.innerText").await;
        assert!(text.contains("파일 패널에서 열거나"), "{path}: {text}");
        ui.goes(&inside("/plain"), false);
        ui.titled("plain").await;
        ui.clicked(&world, "location = 'http://files.localhost/secret.html'")
            .await;
        ui.until("a link", |ui| ui.is_at(&secret)).await;
        let text = ui.evaluate(&world, "document.body.innerText").await;
        assert!(text.contains("파일 패널에서 열거나"), "{path}: {text}");
        // Nor does the user open it by what a page has put into the address.
        let enter = ToBrowser::Open {
            address: secret.clone(),
            new_tab: false,
        };
        for again in [ToBrowser::Go(Go::Reload), enter] {
            ui.evaluate(&world, "self.old = 1; ''").await;
            ui.hands.obey(again);
            let (chrome, until) = (world.chrome(), Instant::now() + PATIENCE);
            let page = tab::Page {
                chrome: &chrome,
                number: tab.id,
            };
            let text = loop {
                let text = page.evaluate("self.old ? '' : document.body.innerText");
                match text.await {
                    Ok(text) if !text.is_empty() => break text,
                    _ => assert!(Instant::now() < until, "it does not load again"),
                }
            };
            assert!(text.contains("파일 패널에서 열거나"), "{path}: {text}");
        }
    }
    // Nor by one that they write themselves.
    for (address, new_tab) in [("secret.html", true), ("a%20b/next.html", false)] {
        ui.goes(&format!("{FILES}/{address}"), new_tab);
        ui.until(address, |ui| ui.notice() == refused).await;
        ui.hands.obey(ToBrowser::Show(tab.id));
        ui.until("the last no is gone", |ui| ui.notice().is_empty())
            .await;
    }
    // The agent cannot open one, and hears of none.
    for address in [&first, "files.localhost/secret.html"] {
        let opened = world.open(address).await;
        assert!(matches!(opened, Err(Problem::Said(_))), "{opened:?}");
    }
    world.show("/works").await;
    world.until("works").await;
    for path in ["/sent", "/by-worker"] {
        let opened = world.open(&inside(path)).await;
        assert!(!format!("{opened:?}").contains("MARK"), "{opened:?}");
    }
    let told = world.look().await;
    assert!(told.contains("which only the user opens"), "{told}");
    assert!(!told.contains("a%20b"), "{told}");

    let read = world.read.lock().unwrap().clone();
    assert!(!read.iter().any(|path| path.contains("secret")), "{read:?}");
    // Enter on the address that is shown opens the file anew.
    ui.goes(&first, true);
    ui.until("the file", |ui| ui.is_at(&first)).await;
    ui.titled("rgb(7, 8, 9) 40").await;
}
