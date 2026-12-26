//! The Chrome of this computer with the real proxy. "Inside" is a thread of the test that waits at
//! the table of servers, and the hosts outside are fakes. Whether Chrome keeps to its switches is
//! up to Chrome, so without one these tests fail and are not skipped.

use std::fs;
use std::future::pending;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use piecrust_policy::cost::Ledger;
use piecrust_policy::path::PathFlavor;
use piecrust_proxy::{Config, Fake, HostQuestion, Proxy, Question, Search, Spending};
use piecrust_testkit::{FakeGitHub, Fate};
use secrecy::ExposeSecret;
use serde_json::Value;
use tokio::time::timeout;

use super::*;

/// The server of the pages. Nobody listens there on the real loopback.
const PORT: u16 = 5173;
/// Longer than anything here takes.
const PATIENCE: Duration = Duration::from_secs(20);
const OUTSIDE: IpAddr = IpAddr::V4(Ipv4Addr::new(140, 82, 121, 3));

struct World {
    launcher: Launcher,
    chrome: Option<Chrome>,
    questions: mpsc::Receiver<Question>,
    /// What the agent asks by way of the proxy. Only one test has somebody who reads it.
    requests: Option<mpsc::Receiver<PageRequest>>,
    /// The head of every request that a server inside got.
    seen: Arc<Mutex<Vec<String>>>,
    dialed: Arc<Mutex<Vec<SocketAddr>>>,
    asked: Arc<Mutex<Vec<String>>>,
    github: FakeGitHub,
    directory: PathBuf,
    proxy: Proxy,
}

/// A path and the whole answer to a request for it.
type Page = (&'static str, String);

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
            outside: fake.into(),
        };
        let proxy = Proxy::start(config).await.unwrap();
        let seen = Arc::default();
        serve(&proxy, PORT, pages, &seen);
        let launcher = Launcher {
            seat: Seat::new(&directory.join("session")),
            servers: Servers {
                proxy: proxy.servers(),
                run_dir: directory.clone(),
            },
            policy,
            reach: Reach::new(&read(""), "/nowhere", &[]).unwrap(),
            home: directory.clone(),
        };
        let mut listed = proxy.servers().list();
        let serves = listed.wait_for(|servers| servers.iter().any(|server| server.running));
        assert!(timeout(PATIENCE, serves).await.is_ok_and(|it| it.is_ok()));
        Self {
            launcher,
            chrome: None,
            questions,
            requests: Some(requests),
            seen,
            dialed,
            asked,
            github,
            directory,
            proxy,
        }
    }

    async fn ask(&mut self, request: Request) -> Result<(String, Option<String>), Problem> {
        let answer = self.launcher.answer(&mut self.chrome, &request);
        timeout(3 * PATIENCE, answer).await.expect("no answer")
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

    /// Looks until the page says this.
    async fn until(&mut self, word: &str) -> String {
        let until = Instant::now() + PATIENCE;
        loop {
            let text = self.look().await;
            if text.contains(word) {
                return text;
            }
            assert!(Instant::now() < until, "{word}: {text}");
            self.chrome.as_mut().unwrap().settle().await.unwrap();
        }
    }

    /// Runs this in the page as if the user had clicked.
    async fn click(&mut self, script: &str) {
        let how = serde_json::json!({ "expression": script, "userGesture": true });
        let chrome = self.chrome.as_mut().unwrap();
        chrome.tab("Runtime.evaluate", how).await.unwrap();
        chrome.settle().await.unwrap();
    }

    /// Takes away what keeps a page that goes to a program, so that the profile stands alone.
    async fn let_pages_go(&mut self) {
        let ours = serde_json::json!({ "identifier": "1" });
        let chrome = self.chrome.as_mut().unwrap();
        let ours = chrome.tab("Page.removeScriptToEvaluateOnNewDocument", ours);
        ours.await.unwrap();
    }

    /// Starts this program with these switches in the place of the one that is found.
    async fn start(&mut self, program: &Path, more: &[String]) -> Result<Chrome, Problem> {
        let way_out = Arc::new(self.launcher.servers.pages().unwrap());
        let mut all = switches(&way_out.address());
        all.extend_from_slice(more);
        let policy = Arc::clone(&self.launcher.policy);
        Chrome::start(&self.launcher.seat, program, all, way_out, policy).await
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
    fn end(&mut self) {
        self.chrome = None;
        self.launcher.seat.end();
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
    let logs = [format!("--log-net-log={}", log.display())];
    let chrome = world.start(&real(), &logs).await.unwrap();
    let own = chrome.pages().address().replace("http://", "");
    world.chrome = Some(chrome);

    world.show("/").await;
    let text = world.until("found: ").await;
    // WebRTC tells the page no address, also not that of this computer in its network.
    assert!(text.contains("found: ."), "{text}");
    let seen = world.seen().concat();
    assert!(
        seen.contains("/worker.js") && seen.contains("/service.js"),
        "{seen}"
    );
    world.end();
    assert_eq!(came.load(Ordering::SeqCst), 0, "the real loopback");
    assert_eq!(
        *world.asked.lock().unwrap(),
        [""; 0],
        "a name was looked up"
    );
    assert_eq!(connections(&log), (vec![own], 0));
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
    let mut world = World::new("ignores", "", &[("/", "here")]).await;
    let directory = world.directory.clone();
    let write = |name: &str, text: &str| script(directory.join(name), text);
    let old =
        r#"printf '{"id":1,"result":{"product":"Chrome/158.9.9"}}\0' >&4; cat <&3 >/dev/null"#;
    let old = write("old", old);
    let too_old = "the browser is too old: Chrome/158.9.9. It has to be 159 or newer";
    assert_eq!(world.start(&old, &[]).await.map(drop), Err(said(too_old)));
    let around = || Err(said("this Chrome does not keep to PieCrust's limits"));
    let preferences =
        "sed -i.old s/disable_non_proxied_udp/default/ \"${1#*=}/Default/Preferences\"";
    let files = "sed -i.old s/url_blocklist/x/ \"${1#*=}/Default/Preferences\"";
    let programs = "sed -i.old 's|\"[*]\"|\"file://*\"|' \"${1#*=}/Default/Preferences\"";
    for (name, before, without, orders, expected) in [
        ("nothing", "env > \"$0.env\"", "--nothing", "", Ok(())),
        ("webrtc", preferences, "--webrtc-ip*", "", around()),
        ("loopback", "", "--nothing", "s/<-loopback>/a/g", around()),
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
        world.launcher.seat.clear().unwrap();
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
<script>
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

    let text = world.show("/a?b=1").await;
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
    for old in ["broken", "not-open", "stop", mark.as_str()] {
        assert!(!text.contains(old), "{old}: {text}");
    }
    let picture = picture.expect("no picture");
    assert!(picture.starts_with("/9j/"), "it is no JPEG");
    // What Chrome still says of a tab that is closed is not about this one.
    let crash = serde_json::json!({ "sessionId": "a", "method": "Inspector.targetCrashed" });
    assert_eq!(world.chrome.as_mut().unwrap().hear(&crash), Ok(()));
    // Another place in the same page is there at once.
    let begun = Instant::now();
    let text = world.show("/a?b=1#late").await;
    assert!(
        text.contains("address: http://localhost:5173/a?b=1#late\n"),
        "{text}"
    );
    assert!(begun.elapsed() < chrome::PATIENCE, "it waits to load");
    let text = world.show("/other").await;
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

    let (launcher, questions) = (&world.launcher, &mut world.questions);
    let no = async {
        let question = host(questions.recv().await);
        assert_eq!(question.host().to_string(), "new.example");
        question.answer(Err("the user refused it"));
    };
    let (answer, ()) = tokio::join!(launcher.answer(&mut world.chrome, &request), no);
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
    let (launcher, questions) = (&world.launcher, &mut world.questions);
    let yes = async {
        let question = host(questions.recv().await);
        *launcher.policy.lock().unwrap() = read("domains = ['new.example']");
        question.answer(Ok(()));
    };
    let (answer, ()) = tokio::join!(launcher.answer(&mut world.chrome, &request), yes);
    let untrusted = "the page did not open: net::ERR_CERT_AUTHORITY_INVALID";
    assert_eq!(answer, Err(said(untrusted)));
    // Chrome's page about it, which comes later than its answer, has no way on.
    let way_on = "String(loadTimeData.getBoolean('overridable'))";
    let look = serde_json::json!({ "expression": way_on });
    let chrome = world.chrome.as_mut().unwrap();
    let until = Instant::now() + PATIENCE;
    let told = loop {
        let told = chrome.tab("Runtime.evaluate", look.clone()).await.unwrap();
        if let Some(told) = told.pointer("/result/value").and_then(|told| told.as_str()) {
            break told.to_owned();
        }
        assert!(
            Instant::now() < until,
            "Chrome has no page about it: {told}"
        );
        chrome.settle().await.unwrap();
    };
    assert_eq!(told, "false");
    assert!(!world.dialed.lock().unwrap().is_empty());
    assert_eq!(world.github.requests().len(), 0);

    // The same with a Chrome that takes every certificate, to see that nothing else stops it.
    world.chrome = None;
    world.launcher.seat.clear().unwrap();
    let trusts = ["--ignore-certificate-errors".to_owned()];
    world.chrome = Some(world.start(&real(), &trusts).await.unwrap());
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
    let (answer, ()) = tokio::join!(world.launcher.answer(&mut world.chrome, &request), later);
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
    let click = serde_json::json!({ "expression": "a.click()" });
    let chrome = world.chrome.as_mut().unwrap();
    chrome.tab("Runtime.evaluate", click).await.unwrap();
    chrome.settle().await.unwrap();
    let text = world.look().await;
    assert!(text.contains("the server has not answered yet"), "{text}");
    let text = world.look().await;
    assert!(text.contains("\ntext \"there\"\n"), "{text}");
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
        // Chrome keeps the others back by itself.
        world.click(script).await;
    }
    let text = world.look().await;
    for expected in [
        "address: http://localhost:5173/\n",
        "which was not opened: http://localhost:5173/by-script\n",
        "which was not opened: http://localhost:5173/by-link\n",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    let seen = world.seen().concat();
    assert!(!seen.contains("/by-"), "{seen}");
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
        world.chrome = Some(world.start(&with("lets", lets), &[]).await.unwrap());
        world.let_pages_go().await;
        world.show("/").await;
        world.click("location = 'mailto:a@b.example'").await;
        let until = Instant::now() + PATIENCE;
        while !opened.exists() {
            assert!(Instant::now() < until, "Chrome does not start it here");
            world.chrome.as_mut().unwrap().settle().await.unwrap();
        }
        world.chrome = None;
        world.launcher.seat.clear().unwrap();
        let calls = fs::read_to_string(&opened).unwrap();
        assert_eq!(calls, "mailto:a@b.example\n");
        fs::remove_file(&opened).unwrap();
        world.chrome = Some(world.start(&with("forbids", ""), &[]).await.unwrap());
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
                world.click(&script).await;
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
    // Nothing else tells that a page has made its request, once it is loaded.
    world.click("b.click()").await;
    let text = world.look().await;
    assert!(
        text.contains("not made: http://localhost:5173/file\n"),
        "{text}"
    );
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
    while answer.is_ok() {
        assert!(begun.elapsed() < PATIENCE, "it does not hang");
        let look = world.ask(Request::Look { picture: false }).await;
        answer = look.map(|(text, _)| text);
    }
    assert_eq!(answer, Err(Problem::Gone));
    let text = world.show("/").await;
    assert!(text.contains("\"good\""), "{text}");

    // Nor does one that crashes.
    let chrome = world.chrome.as_mut().unwrap();
    let begun = Instant::now();
    let crash = chrome.tab("Page.crash", serde_json::json!({})).await;
    assert_eq!(crash, Err(Problem::Gone));
    // Chrome on Linux did not say so in 10 seconds, and nobody waits for longer than that.
    let limit = match cfg!(target_os = "linux") {
        true => chrome::PATIENCE * 3 / 2,
        false => chrome::PATIENCE,
    };
    assert!(begun.elapsed() < limit, "{:?}", begun.elapsed());
    let look = world.ask(Request::Look { picture: false }).await;
    assert_eq!(look, Err(Problem::Gone));
    let text = world.show("/").await;
    assert!(text.contains("\"good\""), "{text}");
}

#[tokio::test]
async fn cp24_question_about_a_host_outlives_whoever_asked_for_it() {
    let mut world = World::new("leaver", "", &[("/", "here")]).await;
    let launcher = Launcher {
        seat: world.launcher.seat.clone(),
        servers: world.launcher.servers.clone(),
        policy: Arc::clone(&world.launcher.policy),
        reach: world.launcher.reach.clone(),
        home: world.launcher.home.clone(),
    };
    let _browser = Browser::new(launcher, world.requests.take().unwrap());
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

#[tokio::test]
async fn cp24_chrome_outlives_its_session() {
    let mut world = World::new("outlives", "", &[("/", "here"), ("/hangs", HANGS)]).await;
    let profile = beside(&world.directory.join("session"));
    for (path, over) in [("/", false), ("/hangs", true)] {
        world.show(path).await;
        assert!(processes(&profile) > 0);
        let mode = fs::metadata(&profile).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        let begun = Instant::now();
        world.chrome = None;
        match over {
            true => world.launcher.seat.end(),
            false => world.launcher.seat.clear().unwrap(),
        }
        let took = begun.elapsed();
        assert!(took < Duration::from_secs(10), "{path}: {took:?}");
        assert_eq!(processes(&profile), 0, "{path}");
        // Chrome started one more program up to a second after its end.
        let _late = timeout(Duration::from_millis(1500), pending::<()>()).await;
        assert_eq!(find(&profile, &[]), "", "{path}");
    }
    // The session is over, and nothing starts any more.
    let late = world.open("localhost:5173/").await;
    let over = "the browser did not start: the session is over";
    assert_eq!(late, Err(said(over)));
    assert!(!profile.exists());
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
