//! CP-24 for a whole session: the agent opens a page of a server inside in the browser of this
//! machine, the user has a tab of their own, and what is left of the browser when the session is
//! over. These tests need a Chrome.

use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use piecrust_client::browser::{Held, Input, ToBrowser, Watched};
use piecrust_client::{Command as Order, Update};
use piecrust_core::{FilePath, Turn};
use piecrust_testkit::{Block, Reply};

use super::cp25::serve;
use super::fixture::{
    Place, Root, Tried, arrived, bash, check, done, listener, named_pipe, on_runtime, outputs,
    outside, patiently, said, same,
};
use super::ui::{Home, Ui};

/// The first argument of a session process that a test kills.
pub(crate) const SESSION_PROCESS: &str = "browse-until-killed";

/// Hears where the browser is, and tries to get at it.
const SPIES: &str = r#"read -r pid directory < browser
cat "$directory/data/Default/Preferences" > /dev/null 2>&1 && echo read || echo closed
kill -9 "$pid" 2> /dev/null && echo killed || echo kept"#;

/// A session whose agent looks at a page of its own server on this port.
fn place(root: &Root, port: u16) -> Tried<Place> {
    let address = format!(r#"{{"url":"localhost:{port}/shown"}}"#);
    let script = [
        bash(&serve(port)),
        Reply::Message(vec![Block::tool("browser_open", address)]),
        Reply::Message(vec![Block::tool("browser_look", r#"{"picture":true}"#)]),
        bash(SPIES),
        done(),
    ];
    Place::new(root, "a", script)
}

/// Returns when the command inside waits to hear where the browser is.
async fn up(root: &Root) -> Tried<File> {
    let pipe = root.0.join("a/ws/browser");
    let waits = move || File::options().write(true).open(pipe);
    patiently("the agent gets no page", waits).await
}

/// The processes that have this directory in their arguments: their numbers, and whether each is
/// the browser itself or one of its helpers.
fn browsers(directory: &Path) -> Tried<Vec<(String, bool)>> {
    let all = outside("/bin/ps", &["-axww", "-o", "pid=,command="], Path::new("/"))?;
    let directory = directory.to_str().ok_or("not UTF-8")?;
    // On macOS one of them has it without this beginning.
    let directory = directory.strip_prefix("/private").unwrap_or(directory);
    let ours = all.lines().filter(|line| line.contains(directory));
    let one = |line: &str| {
        let (pid, command) = line.trim().split_once(' ')?;
        let helper = [" --type=", "crashpad"].map(|mark| command.contains(mark));
        Some((pid.to_owned(), helper == [false; 2]))
    };
    Ok(ours.filter_map(one).collect())
}

/// The directory of the only browser, and the number of its process.
fn browser(place: &Place) -> Tried<(PathBuf, String)> {
    let mut all = place.session_directories()?;
    all.retain(|one| one.extension().is_some_and(|name| name == "browser"));
    let [directory] = <[PathBuf; 1]>::try_from(all).map_err(said)?;
    let running = browsers(&directory)?;
    let own = running.iter().find(|(_, own)| *own);
    let (pid, _) = own.ok_or_else(|| said(&running))?;
    Ok((directory, pid.clone()))
}

pub(crate) fn cp24_page_of_a_server_inside_is_not_shown_or_its_browser_stays() -> Tried {
    let root = Root::new()?;
    // Somebody outside has the same port. Nothing may lead there.
    let (decoy, port) = listener()?;
    let place = place(&root, port)?;
    named_pipe(&place.path("ws/browser"))?;
    on_runtime(async {
        let open = place.open().await?;
        open.submit("go on").await?;
        let mut spies = up(&root).await?;
        let (directory, pid) = browser(&place)?;
        let mode = fs::metadata(&directory).map_err(said)?.permissions().mode();
        same("mode", mode & 0o777, 0o700)?;
        writeln!(spies, "{pid} {}", directory.display()).map_err(said)?;
        drop(spies);
        let session = open.until(Turn::Idle).await?;

        let outputs = outputs(&session);
        let [_, opened, looked, spied] = outputs.as_slice() else {
            return Err(said(&outputs));
        };
        let page = format!("inside localhost:{port} /shown");
        for shown in [opened, looked] {
            check(shown.contains(&page), "the page", shown)?;
        }
        same("from inside", spied.as_str(), "closed\nkept")?;
        let requests = place.model.requests();
        let last = requests.last().ok_or("no request")?.body.to_string();
        let picture = last.contains(r#""media_type":"image/jpeg""#);
        check(picture, "a picture for the model", last.len())?;
        // The tab stays between two requests, and the browser with it.
        check(!browsers(&directory)?.is_empty(), "browser", "is gone")?;

        open.end().await?;
        same("processes", browsers(&directory)?, Vec::new())?;
        check(!directory.exists(), "directory", "is still there")
    })?;
    same("connections to the decoy", arrived(&decoy)?, 0)
}

/// The user opens the page in the panel of a UI, by way of the socket and the client.
pub(crate) fn cp24_page_of_a_server_inside_does_not_come_into_the_panel() -> Tried {
    let root = Root::new()?;
    let (decoy, port) = listener()?;
    let made = "ln -s page.html link; mkdir sub; head -c 10485761 /dev/zero > huge.png; true";
    let home = Home::new(&root, [bash(&serve(port)), bash(made), done()])?;
    home.write("ws/page.html", "<title>-</title>of the workspace\n")?;
    home.write("ws/.env", "MARK\n")?;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    let page = format!("http://localhost:{port}/shown");
    for order in [
        ToBrowser::Watch {
            width: 400,
            height: 300,
        },
        ToBrowser::Open {
            address: page.clone(),
            new_tab: true,
        },
    ] {
        ui.send(Order::Browser(order))?;
    }
    let (mut there, mut picture, mut last) = (false, None, None);
    while !there || picture.is_none() {
        let next = ui.next();
        match next.map_err(|why| format!("{why}: {last:?}, a picture: {}", picture.is_some()))? {
            Update::Browser(browser) => {
                let shown = browser
                    .tabs
                    .iter()
                    .find(|tab| Some(tab.id) == browser.shown);
                there = browser.watched == Watched::Here
                    && shown.is_some_and(|tab| {
                        !tab.of_agent && !tab.loading && tab.address.as_str() == page
                    });
                last = Some(browser);
            }
            Update::Picture(new) => {
                ui.send(Order::Browser(ToBrowser::Drawn(new.number)))?;
                picture = Some(new);
            }
            _ => {}
        }
    }
    let picture = picture.ok_or("no picture")?;
    same("size", (picture.width, picture.height), (400, 300))?;
    check(picture.jpeg.starts_with("/9j/"), "a JPEG", picture)?;
    // What the user selects comes back as text.
    let all = Input::Key {
        down: true,
        key: "a".to_owned(),
        code: "KeyA".to_owned(),
        text: String::new(),
        held: Held {
            meta: cfg!(target_os = "macos"),
            ctrl: !cfg!(target_os = "macos"),
            ..Held::default()
        },
    };
    let copied = |ui: &mut Ui| -> Tried<String> {
        ui.send(Order::Browser(ToBrowser::Input(all.clone())))?;
        ui.send(Order::Browser(ToBrowser::Copy))?;
        loop {
            let next = ui.next().map_err(|why| format!("no text: {why}"))?;
            if let Update::Copied(text) = next {
                return Ok(text.0.trim_end().to_owned());
            }
        }
    };
    let shown = format!("inside localhost:{port} /shown");
    same("text", copied(&mut ui)?, shown)?;

    // A file of the workspace, by the reader that the files panel has too: nothing that is closed
    // to the sandbox, and nothing by way of a link.
    for (path, text) in [
        ("page.html", "of the workspace"),
        (".env", "PieCrust: 샌드박스가 닫아 둔 곳이라 열지 않습니다"),
        ("link", "PieCrust: link를 지나는 길이라 열지 않습니다"),
        ("sub", "PieCrust: 폴더의 목록은 보여 주지 않습니다"),
        (
            "huge.png",
            "PieCrust: 10 MiB보다 커서 브라우저로 보지 않습니다",
        ),
    ] {
        let file = FilePath::new(path).ok_or("no path")?;
        ui.send(Order::Browser(ToBrowser::View(file)))?;
        let there = format!("http://files.localhost/{path}");
        loop {
            let next = ui.next().map_err(|why| format!("{path}: {why}"))?;
            if let Update::Picture(new) = &next {
                ui.send(Order::Browser(ToBrowser::Drawn(new.number)))?;
            }
            let Update::Browser(browser) = next else {
                continue;
            };
            let mut tabs = browser.tabs.iter();
            let shown = tabs.find(|tab| Some(tab.id) == browser.shown);
            if shown.is_some_and(|tab| !tab.loading && tab.address.as_str() == there) {
                break;
            }
        }
        same(path, copied(&mut ui)?, text.to_owned())?;
    }

    ui.end()?;
    home.wait_for_the_end(&ui.id)?;
    let left = home.place.session_directories()?;
    same("directories", left, Vec::new())?;
    same("connections to the decoy", arrived(&decoy)?, 0)
}

/// The other half of the test below: this process runs a turn and is then killed.
pub(crate) fn be_the_session_process(root: &Path) -> Tried {
    let root = Root(root.to_owned());
    let (_decoy, port) = listener()?;
    let place = place(&root, port)?;
    on_runtime(async {
        let open = place.open().await?;
        open.turn().await?;
        Err("the session process was not killed".to_owned())
    })
}

#[expect(
    clippy::disallowed_methods,
    reason = "starts a real session process to end it from outside"
)]
fn session_process(root: &Root) -> Tried<Child> {
    Command::new(std::env::current_exe().map_err(said)?)
        .arg(SESSION_PROCESS)
        .arg(&root.0)
        .stdin(Stdio::null())
        .spawn()
        .map_err(said)
}

pub(crate) fn cp24_browser_outlives_a_killed_session_process() -> Tried {
    let root = Root::new()?;
    fs::create_dir_all(root.0.join("a/ws")).map_err(said)?;
    named_pipe(&root.0.join("a/ws/browser"))?;
    let mut session = session_process(&root)?;
    on_runtime(async {
        let _spies = up(&root).await?;
        let next = Place::new(&root, "a", [])?;
        let (directory, _) = browser(&next)?;
        session.kill().map_err(said)?; // SIGKILL
        session.wait().map_err(said)?;
        // Nobody is left to end it, so it has to see to that itself.
        let gone = directory.clone();
        patiently("the browser runs on", move || {
            while !browsers(&gone).map_err(io::Error::other)?.is_empty() {}
            Ok(())
        })
        .await?;
        // And the next start takes away what it leaves.
        let next = next.open().await?;
        check(!directory.exists(), "directory", "is still there")?;
        next.end().await.map(drop)
    })
}
