//! The listener for the pages of the project's browser, and the agent's requests for it.

use std::time::Duration;

use tokio::time::timeout;

use super::serve::{OWNER, PAGE, PORT, enter, joined, listed, server, trap, wait};
use super::tunnel::{connect, credential, host, names, tool_base64};
use super::*;
use crate::{Pages, Way};

const PATIENCE: Duration = Duration::from_secs(20);
const A: IpAddr = IpAddr::V4(Ipv4Addr::new(93, 184, 215, 14));

fn pages(world: &World) -> Pages {
    listen(world, Way::Project)
}

fn listen(world: &World, way: Way) -> Pages {
    world.proxy.servers().pages(way, |_| Ok(false)).unwrap()
}

/// Sends the first message of TLS to a host that answers "hello " and what it got behind it, and
/// says what came back.
async fn greeted(stream: &mut TcpStream) -> Vec<u8> {
    let first = b"\x16\x03\x01\x00\x06hidden";
    let sent = [&first[..], b"back"].concat();
    stream.write_all(&sent).await.unwrap();
    let mut told = Vec::new();
    let answered = async {
        while !told.ends_with(b"hello back") {
            assert!(stream.read_buf(&mut told).await.unwrap() > 0, "{told:?}");
        }
    };
    timeout(PATIENCE, answered).await.expect("no answer");
    told
}

/// What a page may never see, as the browser sends it.
fn secret(pages: &Pages) -> String {
    right(pages).replace("Basic ", "")
}

fn right(pages: &Pages) -> String {
    let (user, password) = pages.credentials();
    let given = format!("{user}:{}", password.expose_secret());
    format!("Basic {}", tool_base64(&given))
}

/// What the browser sends for a page: `first` is the method and the target.
async fn request(pages: &Pages, first: &str, given: &[&str]) -> TcpStream {
    let port = pages.address().rsplit_once(':').unwrap().1.parse().unwrap();
    let address = (Ipv4Addr::LOCALHOST, port);
    let mut stream = TcpStream::connect(address).await.unwrap();
    let mut headers = vec![("Origin", "http://localhost:5173".to_owned())];
    headers.extend(
        given
            .iter()
            .map(|given| ("Proxy-Authorization", (*given).to_owned())),
    );
    stream
        .write_all(&render(first, &headers, ""))
        .await
        .unwrap();
    stream
}

async fn show(pages: &Pages, first: &str) -> Reply {
    let mut stream = request(pages, first, &[&right(pages)]).await;
    Reply::read(&mut stream).await
}

#[tokio::test]
async fn cp24_page_reaches_loopback_or_the_lan() {
    let (policy_port, came) = trap().await;
    let (other_port, others) = trap().await;
    let fake = names(
        &[
            ("home.example.", &[[192, 168, 0, 1].into()]),
            ("both.example.", &[A, [127, 0, 0, 1].into()]),
            ("local.example.", &[[127, 0, 0, 1].into()]),
        ],
        host("").await,
    );
    let policy = format!(
        "loopback_ports = [{policy_port}]\n\
         domains = ['home.example', 'both.example', 'local.example']"
    );
    let world = World::new(&policy, fake).await;
    let pages = pages(&world);
    let own = pages.address().rsplit_once(':').unwrap().1.to_owned();
    // The policy's port is one for the sandbox, not for a page.
    for port in [policy_port, other_port] {
        for name in ["localhost", "127.0.0.1", "[::1]"] {
            for first in [
                format!("GET http://{name}:{port}/"),
                format!("POST http://{name}:{port}/"),
                format!("CONNECT {name}:{port}"),
            ] {
                assert_eq!(show(&pages, &first).await.status, 502, "{first}");
            }
        }
    }
    for first in [
        // The session's own listener, with the LLM API and the user's git behind it, and this one.
        format!("GET http://localhost:{}/", world.port),
        format!("CONNECT 127.0.0.1:{}", world.port),
        format!("GET http://localhost:{own}/"),
        format!("CONNECT localhost:{own}"),
        format!("GET http://0.0.0.0:{other_port}/"),
        format!("GET http://127.1:{other_port}/"),
        format!("GET http://a.localhost:{other_port}/"),
        format!("CONNECT 0.0.0.0:{other_port}"),
        "GET http://192.168.0.1/".to_owned(),
        "CONNECT 192.168.0.1:443".to_owned(),
        "CONNECT home.example:443".to_owned(),
        "CONNECT both.example:443".to_owned(),
        "CONNECT local.example:443".to_owned(),
        "GET http://home.example/".to_owned(),
        "GET /".to_owned(),
        "GET /serve/5173".to_owned(),
        "POST /v1/messages?beta=true".to_owned(),
        "POST /host-command".to_owned(),
        "POST /browser".to_owned(),
    ] {
        let status = show(&pages, &first).await.status;
        assert!(matches!(status, 403 | 502), "{first}: {status}");
    }
    assert_eq!(world.dialed(), []);
    assert_eq!((*came.lock().unwrap(), *others.lock().unwrap()), (0, 0));

    // What it is for: a server in the sandbox, also over a connection that stays.
    let mut seen = server(&world, PORT, PAGE).await;
    let reply = show(&pages, &format!("GET http://localhost:{PORT}/a?b")).await;
    assert_eq!((reply.status, &*reply.body), (200, "inside"));
    let request_seen = seen.recv().await.unwrap();
    assert!(!format!("{request_seen:?}").contains(secret(&pages).as_str()));
    let mut inside = wait(&world, PORT).await;
    // The two of `server` come first.
    let _taken = show(&pages, &format!("GET http://localhost:{PORT}/")).await;
    let mut socket = request(
        &pages,
        &format!("CONNECT localhost:{PORT}"),
        &[&right(&pages)],
    )
    .await;
    joined(&mut inside).await;
    inside.write_all(b"from inside").await.unwrap();
    let head = "HTTP/1.1 200 OK";
    let mut told = vec![0; 1024];
    let mut length = 0;
    while !told[..length].ends_with(b"from inside") {
        length += socket.read(&mut told[length..]).await.unwrap();
    }
    assert!(told.starts_with(head.as_bytes()));
}

#[tokio::test]
async fn cp24_project_page_reaches_a_host_outside_the_policy() {
    let fake = names(
        &[
            ("open.example.", &[A]),
            ("new.example.", &[A]),
            ("denied.example.", &[A]),
            ("api.anthropic.com.", &[A]),
        ],
        host("hello ").await,
    );
    let policy = "domains = ['open.example']\ndenied_domains = ['denied.example']";
    let (world, mut questions) = World::asking(policy, fake, Limits::PRODUCT).await;
    let pages = pages(&world);
    for first in [
        "CONNECT new.example:443",
        "CONNECT denied.example:443",
        "CONNECT api.anthropic.com:443",
        "CONNECT open.example:80",
        "CONNECT open.example:22",
        "CONNECT open.example",
        "GET http://open.example/",
        "GET https://open.example/",
        "GET http://new.example/",
    ] {
        assert_eq!(show(&pages, first).await.status, 403, "{first}");
    }
    assert_eq!(world.asked(), [""; 0], "a name was looked up for nothing");
    // A page that could ask would have the user click until it may.
    assert!(questions.try_recv().is_err(), "a page asks for an approval");

    // What is open to the sandbox is open to a page, and is not read: Chrome hides the name of the
    // host in its first message.
    let mut stream = request(&pages, "CONNECT open.example:443", &[&right(&pages)]).await;
    let mut told = greeted(&mut stream).await;
    assert_eq!(world.dialed(), [SocketAddr::new(A, 443)]);
    // The user's no counts for what is open already.
    let refused = piecrust_policy::domain::Host::parse("open.example").unwrap();
    world.policy.lock().unwrap().refuse_host(refused);
    stream.write_all(b"more").await.unwrap();
    let left = timeout(PATIENCE, stream.read_to_end(&mut told)).await;
    assert!(left.is_ok(), "a refused host stays open");
    assert!(!told.ends_with(b"more"));
}

/// Such a page is not of the project, and the policy of the sandbox does not count for it.
#[tokio::test]
async fn cp24_page_of_the_web_reaches_this_computer_or_the_sandbox() {
    let (policy_port, came) = trap().await;
    let fake = names(
        &[
            ("new.example.", &[A]),
            ("home.example.", &[[192, 168, 0, 1].into()]),
            ("both.example.", &[A, [127, 0, 0, 1].into()]),
        ],
        host("hello ").await,
    );
    let policy = format!("loopback_ports = [{policy_port}]");
    let (world, mut questions) = World::asking(&policy, fake, Limits::PRODUCT).await;
    let mut seen = server(&world, PORT, PAGE).await;
    let pages = listen(&world, Way::Web);
    for port in [policy_port, PORT, world.port] {
        for name in ["localhost", "127.0.0.1", "[::1]", "0.0.0.0", "a.localhost"] {
            for first in [
                format!("GET http://{name}:{port}/"),
                format!("CONNECT {name}:{port}"),
            ] {
                assert_eq!(show(&pages, &first).await.status, 403, "{first}");
            }
        }
    }
    for first in [
        "CONNECT localhost:443",
        "CONNECT 127.0.0.1:443",
        "CONNECT 192.168.0.1:443",
        "CONNECT [::1]:443",
        "CONNECT router:443",
        "CONNECT home.example:443",
        "CONNECT both.example:443",
        "CONNECT new.example:80",
        "CONNECT new.example:22",
        "CONNECT you@new.example:443",
        "GET http://new.example/",
        "GET https://new.example/",
        "GET /serve/5173",
        "POST /v1/messages?beta=true",
        "POST /host-command",
        "POST /browser",
    ] {
        let status = show(&pages, first).await.status;
        assert!(matches!(status, 400 | 403), "{first}: {status}");
    }
    assert_eq!((world.dialed(), &*came.lock().unwrap()), (vec![], &0));
    assert!(seen.try_recv().is_err(), "it reached the sandbox");

    let mut stream = request(&pages, "CONNECT new.example:443", &[&right(&pages)]).await;
    let mut told = greeted(&mut stream).await;
    assert_eq!(world.dialed(), [SocketAddr::new(A, 443)]);
    assert!(questions.try_recv().is_err(), "a page asks for an approval");
    // What the user keeps from the agent is not kept from them.
    let refused = piecrust_policy::domain::Host::parse("new.example").unwrap();
    world.policy.lock().unwrap().refuse_host(refused);
    stream.write_all(b"more").await.unwrap();
    let more = async {
        while !told.ends_with(b"more") {
            assert!(stream.read_buf(&mut told).await.unwrap() > 0, "{told:?}");
        }
    };
    timeout(PATIENCE, more).await.expect("it was cut off");
}

#[tokio::test]
async fn cp24_listener_answers_without_its_password() {
    let world = World::new("", names(&[], host("").await)).await;
    let _server = server(&world, PORT, PAGE).await;
    let pages = pages(&world);
    let good = right(&pages);
    let first = format!("GET http://localhost:{PORT}/");
    let (probe, word) = pages.probe();
    let probe = format!("GET {probe}");
    for given in [
        &[] as &[&str],
        &[""],
        &["Basic cGFnZTo="],
        &[&credential(&world)],
        &[&good.replace("Basic ", "")],
        &[&format!("{good}=")],
        &[&good, &good],
    ] {
        for first in [&first, &probe] {
            let mut stream = request(&pages, first, given).await;
            let reply = Reply::read(&mut stream).await;
            assert_eq!(reply.status, 407, "{given:?}");
            assert!(!reply.body.contains(word) && !reply.body.contains("inside"));
        }
    }
    // Neither does the password open the session's listener, where the user's keys are.
    let mut stream = world.connect().await;
    let head = [("Proxy-Authorization", good.clone())];
    stream.write_all(&render(&first, &head, "")).await.unwrap();
    assert_eq!(Reply::read(&mut stream).await.status, 407);

    assert_eq!(show(&pages, &first).await.body, "inside");
    let page = show(&pages, &probe).await;
    assert_eq!((page.status, &*page.body), (200, word));
    // The same address without this listener.
    let bare = render(&probe, &[("Host", format!("localhost:{}", world.port))], "");
    let reply = world.exchange(&bare).await;
    assert_eq!(reply.status, 403);
    assert!(!reply.body.contains(word));
    let printed = format!("{pages:?}");
    let password = pages.credentials().1.expose_secret();
    assert!(!printed.contains(password) && !printed.contains(&secret(&pages)));

    // Dropping it closes the door, and what came in by it.
    let mut inside = wait(&world, PORT).await;
    let _open = show(&pages, &first).await;
    let mut open = request(&pages, &format!("CONNECT localhost:{PORT}"), &[&good]).await;
    joined(&mut inside).await;
    let at = pages.address();
    drop(pages);
    let mut rest = Vec::new();
    let closed = timeout(PATIENCE, open.read_to_end(&mut rest)).await;
    assert!(closed.is_ok(), "a connection outlives the listener");
    let at = at.strip_prefix("http://").unwrap();
    assert!(TcpStream::connect(at).await.is_err());
}

/// As CP-06 says it for the session's own listener.
#[tokio::test]
async fn cp24_refusal_of_a_page_is_lost_in_a_reset() {
    let world = World::new("", names(&[], host("").await)).await;
    let pages = pages(&world);
    let megabyte = " ".repeat(1 << 20);
    let head = [
        ("Proxy-Authorization", right(&pages)),
        ("Content-Length", megabyte.len().to_string()),
    ];
    let at = pages.address();
    let mut stream = TcpStream::connect(at.strip_prefix("http://").unwrap())
        .await
        .unwrap();
    let sent = render("POST http://other.example/", &head, &megabyte);
    stream.write_all(&sent).await.unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).await.unwrap();
    assert_eq!(Reply::parse(&answer).status, 403);
}

/// One request can wait for the user, who is asked about a host.
#[tokio::test]
async fn cp24_requests_for_the_browser_have_no_end() {
    const LOOK: &str = r#"{"action":"look","picture":false}"#;
    let limits = Limits {
        commands: 1,
        head_time: Duration::from_millis(300),
        ..Limits::PRODUCT
    };
    let fake = names(&[], host("").await);
    let mut world = World::with("", fake, limits).await;
    // The rest never comes, and nobody waits for it.
    let begun = " ".repeat((8 << 10) + 1);
    let long = render("POST /browser", &world.pi(1 << 20), &begun);
    let reply = timeout(PATIENCE, world.exchange(&long)).await;
    let refused = r#"{"failed":true,"text":"Not done: it is too long."}"#;
    assert_eq!(reply.expect("it waits for the rest").body, refused);

    let look = render("POST /browser", &world.pi(LOOK.len()), LOOK);
    let mut first = world.connect().await;
    first.write_all(&look).await.unwrap();
    let asked = timeout(PATIENCE, world.browser.recv()).await.unwrap();
    assert_eq!(world.exchange(&look).await.status, 503);
    asked.unwrap().tell(false, "seen", None);
    assert_eq!(Reply::read(&mut first).await.status, 200);
}

#[tokio::test]
async fn cp24_page_takes_every_place_of_the_sandbox() {
    let limits = Limits {
        pages: 2,
        ..Limits::PRODUCT
    };
    let fake = names(&[], host("").await);
    let world = World::with("", fake, limits).await;
    let pages = pages(&world);
    let own = pages.address().rsplit_once(':').unwrap().1.parse().unwrap();
    // Its port cannot be served in the sandbox: a page would then talk to itself.
    let (listener, _) = enter(&world, own, OWNER).await;
    assert!(matches!(listener, 101 | 403), "{listener}");
    let mut inside = Vec::new();
    for _ in 0..4 {
        inside.push(wait(&world, PORT).await);
    }
    listed(&world, &[(PORT, true, false)]).await;
    let first = format!("CONNECT localhost:{PORT}");
    let one = request(&pages, &first, &[&right(&pages)]).await;
    let _two = request(&pages, &first, &[&right(&pages)]).await;
    joined(&mut inside[0]).await;
    joined(&mut inside[1]).await;
    let mut third = request(&pages, &first, &[&right(&pages)]).await;
    let none = timeout(Duration::from_millis(300), third.read_u8()).await;
    assert!(none.is_err(), "a third connection has a place");
    // The sandbox has its own.
    let authority = format!("localhost:{PORT}");
    let (status, _stream) = super::tunnel::ask(&world, &connect(&world, &authority)).await;
    assert_eq!(status, 200);
    drop(one);
    let served = timeout(PATIENCE, third.read_u8()).await;
    assert_eq!(served.expect("the place is not given back").unwrap(), b'H');
}

#[tokio::test]
async fn cp24_request_for_the_browser_is_obeyed_without_the_token() {
    const OPEN: &str = r#"{"action":"open","url":"localhost:5173"}"#;
    let mut world = World::new("", names(&[], host("").await)).await;
    let post = |body: &str, headers: Vec<_>| render("POST /browser", &headers, body);
    let without = with(world.pi(OPEN.len()), "x-api-key", &[]);
    assert_eq!(world.exchange(&post(OPEN, without)).await.status, 401);
    let mut page = world.pi(OPEN.len());
    page.push(("origin", "http://localhost:5173".to_owned()));
    assert_eq!(world.exchange(&post(OPEN, page)).await.status, 403);
    let get = render("GET /browser", &world.pi(0), "");
    assert_eq!(world.exchange(&get).await.status, 405);
    let long = format!("{OPEN}{}", " ".repeat(8 << 10));
    for (body, refused) in [
        ("{}", "PieCrust does not understand the request"),
        (long.as_str(), "it is too long"),
    ] {
        let reply = world.exchange(&post(body, world.pi(body.len()))).await;
        let expected = format!(r#"{{"failed":true,"text":"Not done: {refused}."}}"#);
        assert_eq!((reply.status, reply.body), (200, expected));
    }
    assert!(world.browser.try_recv().is_err());

    let sent = post(OPEN, world.pi(OPEN.len()));
    let mut client = world.connect().await;
    client.write_all(&sent).await.unwrap();
    let asked = timeout(PATIENCE, world.browser.recv())
        .await
        .unwrap()
        .unwrap();
    let open = piecrust_policy::browser::Request::Open("localhost:5173".to_owned());
    assert_eq!(asked.request(), &open);
    asked.tell(false, "a \"page\"", Some("/9j/"));
    let reply = Reply::read(&mut client).await;
    let expected = r#"{"failed":false,"text":"a \"page\"","picture":"/9j/"}"#;
    assert_eq!((reply.status, &*reply.body), (200, expected));

    // Whoever leaves is noticed, a browser that is lost is told, and so is that there is none.
    let mut client = world.connect().await;
    client.write_all(&sent).await.unwrap();
    let asked = timeout(PATIENCE, world.browser.recv())
        .await
        .unwrap()
        .unwrap();
    drop(client);
    let gone = timeout(PATIENCE, asked.gone()).await;
    assert!(gone.is_ok());
    let mut client = world.connect().await;
    client.write_all(&sent).await.unwrap();
    drop(timeout(PATIENCE, world.browser.recv()).await.unwrap());
    let lost = r#"{"failed":true,"text":"The browser gave no answer."}"#;
    assert_eq!(Reply::read(&mut client).await.body, lost);
    world.browser.close();
    let none = r#"{"failed":true,"text":"There is no browser in this session."}"#;
    assert_eq!(world.exchange(&sent).await.body, none);
}
