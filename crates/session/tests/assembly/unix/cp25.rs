//! CP-25 for a whole session: a server that a real program starts in the sandbox, and who finds
//! it.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

use piecrust_client::{Ask, Command, Found, Server, Update};
use piecrust_core::{Text, Turn};
use piecrust_testkit::{Block, Reply};

use super::fixture::{
    PATIENCE, Place, Root, Tried, arrived, bash, check, done, listener, on_runtime, output, said,
    same,
};
use super::ui::{Home, Ui};

/// A server on this port that says so and tells what it was asked.
pub(crate) fn serve(port: u16) -> String {
    format!(
        r#"cat > server.cjs <<'END'
require("node:http").createServer((asked, answer) => {{
  answer.end(`inside ${{asked.headers.host}} ${{asked.url}}\n`);
}}).listen({port}, "127.0.0.1", () => console.log("listens"));
END
node server.cjs > log 2>&1 &
for i in $(seq 100); do grep -q . log && break; sleep 0.1; done; cat log
"#
    )
}

/// What a client on Node gets from this port, by the address that `supertest` uses.
fn ask_with_node(port: u16) -> String {
    format!(
        r#"node -e 'require("node:http").get({{ host: "127.0.0.1", port: {port}, path: "/node" }},
  (answer) => answer.pipe(process.stdout)).on("error", (e) => console.log(e.code))'
"#
    )
}

/// Reads until the list is like this. What comes before may be older.
fn until_listed(ui: &mut Ui, listed: impl Fn(&[Server]) -> bool) -> Tried {
    loop {
        if let Update::Servers(servers) = ui.next()?
            && listed(&servers)
        {
            return Ok(());
        }
    }
}

/// Offers the server on this port to the user's browser, and says at which name and address.
fn offer(ui: &mut Ui, port: u16) -> Tried<Result<(String, String), Text>> {
    ui.send(Command::Ask(Ask::Offer(port)))?;
    loop {
        let Update::Found(_, Found::Offered(_, offered)) = ui.next()? else {
            continue;
        };
        let address = match offered {
            Ok(address) => address,
            Err(why) => return Ok(Err(why)),
        };
        let host = address
            .strip_prefix("http://")
            .and_then(|rest| rest.strip_suffix('/'))
            .ok_or("no address")?;
        let (_, at) = host.rsplit_once(':').ok_or("no port")?;
        return Ok(Ok((host.to_owned(), format!("127.0.0.1:{at}"))));
    }
}

/// `GET /page` at an address, with this `Host`.
fn browse(at: &str, host: &str) -> Tried<String> {
    let mut stream = TcpStream::connect(at).map_err(said)?;
    stream.set_read_timeout(Some(PATIENCE)).map_err(said)?;
    write!(
        stream,
        "GET /page HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )
    .map_err(said)?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).map_err(said)?;
    Ok(answer)
}

pub(crate) fn cp25_server_in_a_session_is_not_found_or_outlives_it() -> Tried {
    let root = Root::new()?;
    // Somebody outside has the same port. Nothing may lead there.
    let (decoy, port) = listener()?;
    let script = format!(
        "{}curl -s http://localhost:{port}/curl; {}",
        serve(port),
        ask_with_node(port)
    );
    let home = Home::new(&root, [bash(&script), done()])?;
    let mut ui = home.open(home.new_session())?;
    ui.submit("go on")?;
    until_listed(&mut ui, |servers| {
        let running = |server: &Server| server.running && server.address.is_none();
        servers.iter().any(|server| server.port == port) && servers.iter().all(running)
    })?;
    ui.until_turn(Turn::Idle)?;
    same(
        "inside",
        &*output(&ui.session)?,
        &*format!("listens\ninside localhost:{port} /curl\ninside 127.0.0.1:{port} /node"),
    )?;

    // One that nobody serves is not offered, and the other one is.
    check(offer(&mut ui, port ^ 1)?.is_err(), "nobody", "an address")?;
    let (host, at) = offer(&mut ui, port)?.map_err(said)?;
    let answer = browse(&at, &host)?;
    check(
        answer.contains(&format!("inside {host} /page")),
        "from outside",
        &answer,
    )?;
    let answer = browse(&at, &format!("localhost:{port}"))?;
    check(!answer.contains("inside"), "by another name", &answer)?;
    // Another UI finds what is there already.
    let mut other = home.open(piecrust_client::Open::Existing(ui.id.clone()))?;
    until_listed(&mut other, |servers| {
        let address = format!("http://{host}/");
        let offered = |server: &Server| server.address.as_ref() == Some(&address);
        servers.iter().any(offered)
    })?;

    // What the user takes back is closed at once and for every UI, and the server runs on.
    ui.send(Command::Ask(Ask::Withdraw(port)))?;
    until_listed(&mut other, |servers| {
        let back = |server: &Server| server.port == port && server.address.is_none();
        servers.iter().any(back)
    })?;
    let closed = |at: &str| check(TcpStream::connect(at).is_err(), at, "is open");
    closed(&at)?;
    let (again, at) = offer(&mut ui, port)?.map_err(said)?;
    check(again != host, "a second offer", &again)?;
    drop(TcpStream::connect(&at).map_err(said)?);

    ui.end()?;
    home.wait_for_the_end(&ui.id)?;
    closed(&at)?;
    same("connections to the decoy", arrived(&decoy)?, 0)
}

/// A job is started by the extension and not by a shell of pi: it too must get what Node needs.
pub(crate) fn cp25_server_of_a_job_is_not_found() -> Tried {
    let root = Root::new()?;
    let (decoy, port) = listener()?;
    let server = format!(
        r#"node -e 'require("node:http").createServer((_, answer) => answer.end("inside a job\n")).listen({port}, "127.0.0.1")'"#
    );
    let input = serde_json::json!({ "command": server }).to_string();
    let started = Reply::Message(vec![Block::tool("job_start", input)]);
    let home = Home::new(&root, [started, done()])?;
    let mut ui = home.open(home.new_session())?;
    ui.submit("go on")?;
    until_listed(&mut ui, |servers| {
        servers
            .iter()
            .any(|server| server.port == port && server.running)
    })?;
    let (host, at) = offer(&mut ui, port)?.map_err(said)?;
    let answer = browse(&at, &host)?;
    check(answer.contains("inside a job"), "from outside", &answer)?;
    ui.end()?;
    home.wait_for_the_end(&ui.id)?;
    same("connections to the decoy", arrived(&decoy)?, 0)
}

/// Nobody helps a server here, so all of them must be found.
#[cfg(target_os = "linux")]
pub(crate) fn cp25_server_at_another_address_or_in_another_language_is_not_found() -> Tried {
    let root = Root::new()?;
    let decoys: Vec<_> = (0..5).map(|_| listener()).collect::<Tried<_>>()?;
    let ports: Vec<u16> = decoys.iter().map(|(_, port)| *port).collect();
    let names = ["127.0.0.1", "0.0.0.0", "::1", "::", "python"];
    let list = names.iter().zip(&ports);
    let list: Vec<String> = list
        .map(|(name, port)| format!("[{port},\"{name}\"]"))
        .collect();
    let script = format!(
        r#"cat > servers.cjs <<'END'
for (const [port, host] of [{}]) if (host !== "python")
  require("node:http").createServer((_, answer) => answer.end(`inside ${{host}}`)).listen(port, host);
END
node servers.cjs > log 2>&1 &
echo "inside python" > page
python3 -m http.server {} --bind 127.0.0.1 > python.log 2>&1 &
"#,
        list.join(","),
        ports[4]
    );
    let home = Home::new(&root, [bash(&script), done()])?;
    let mut ui = home.open(home.new_session())?;
    ui.submit("go on")?;
    until_listed(&mut ui, |servers| {
        let found = |port| {
            servers
                .iter()
                .any(|server| server.running && server.port == port)
        };
        ports.iter().all(|port| found(*port))
    })?;
    for (name, port) in names.iter().zip(&ports) {
        let (host, at) = offer(&mut ui, *port)?.map_err(said)?;
        let answer = browse(&at, &host)?;
        check(answer.contains(&format!("inside {name}")), name, &answer)?;
    }
    ui.end()?;
    home.wait_for_the_end(&ui.id)?;
    for (decoy, _) in &decoys {
        same("connections to a decoy", arrived(decoy)?, 0)?;
    }
    Ok(())
}

/// Answers everybody who comes, as a service of the user's would.
fn service() -> Tried<u16> {
    let service = TcpListener::bind("127.0.0.1:0").map_err(said)?;
    let port = service.local_addr().map_err(said)?.port();
    thread::spawn(move || {
        for client in service.incoming().flatten() {
            let mut client = client;
            drop(client.set_read_timeout(Some(Duration::from_secs(5))));
            // The probe of the start says nothing.
            if client.read(&mut [0; 4096]).is_ok_and(|read| read > 0) {
                let answer =
                    "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nreal\n";
                drop(client.write_all(answer.as_bytes()));
            }
        }
    });
    Ok(port)
}

pub(crate) fn cp25_port_of_the_policy_is_closed_by_its_name_or_opens_another() -> Tried {
    let root = Root::new()?;
    let (listed, other) = (service()?, service()?);
    // The sandbox reaches the port of the policy itself, so Node does not go through the proxy.
    let direct = format!(
        r#"node -e 'const to = require("node:net").connect({listed}, "127.0.0.1", () => {{
  console.log(to.remotePort === {listed} ? "direct" : "around"); to.destroy(); }})'
"#
    );
    let script = format!(
        "for port in {listed} {other}; do curl -s -o - http://localhost:$port/ | grep -x real || echo no; done; {}{}{direct}",
        ask_with_node(listed),
        ask_with_node(other)
    );
    let place = Place::new(&root, "a", [bash(&script), done()])?;
    place.policy(&format!("loopback_ports = [{listed}]\n"))?;
    on_runtime(async {
        let open = place.open().await?;
        same(
            "from inside",
            &*output(&open.turn().await?)?,
            "real\nno\nreal\nECONNREFUSED\ndirect",
        )?;
        open.end().await.map(drop)
    })
}

/// A `--require` in the place of the `--import` stops every program on Node where no folder above
/// has a `package.json`, pi first of all.
#[cfg(target_os = "macos")]
pub(crate) fn cp25_file_for_node_stops_pi_or_a_program() -> Tried {
    let root = Root::new()?;
    // Node takes an address, and splits what it is given at spaces.
    let script = r#"echo "$NODE_OPTIONS" | grep -c -- "--import=file:///.*/ro/serve.cjs$"
        echo 'console.log("runs")' > main.cjs; mkdir -p below; cd below; node ../main.cjs
        node -e 'new (require("node:worker_threads").Worker)("console.log(1)", { eval: true })'"#;
    let place = Place::new(&root, "공 백%20", [bash(script), done()])?;
    let workspace = place.path("ws");
    let packages = workspace
        .ancestors()
        .map(|folder| folder.join("package.json"));
    let found: Vec<_> = packages.filter(|package| package.exists()).collect();
    same("packages above the workspace", found, Vec::new())?;
    on_runtime(async {
        let open = place.open().await?;
        same("from inside", &*output(&open.turn().await?)?, "1\nruns\n1")?;
        open.end().await.map(drop)
    })
}
