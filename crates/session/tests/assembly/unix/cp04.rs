//! CP-04 for a whole session: what the policy opens, and what another session keeps to itself.

use std::fs;
use std::path::Path;

use piecrust_boundary::Refusal;
use piecrust_client::Open;
use piecrust_protocol::{SessionId, ToSession, Token, encode};

use super::cp08::harness;
use super::fixture::{
    Place, REACH, Root, Tried, arrived, ask, bash, check, done, entries, listener, on_runtime,
    output, outside, random, said, same,
};
use super::ui::{Home, hello, told};

pub(crate) fn cp04_loopback_port_beside_a_listed_one_is_reached_from_a_session() -> Tried {
    let root = Root::new()?;
    let (listed, listed_port) = listener()?;
    let (other, other_port) = listener()?;
    let script = format!(
        "perl -MIO::Socket::INET -e '{REACH} print reach({listed_port}), \" \", reach({other_port})'"
    );
    let place = Place::new(&root, "a", [bash(&script), done()])?;
    place.policy(&format!("loopback_ports = [{listed_port}]\n"))?;
    on_runtime(async {
        let open = place.open().await?;
        same(
            "from inside",
            &*output(&open.turn().await?)?,
            "reached refused",
        )?;
        open.end().await.map(drop)
    })?;
    // The start tries the listed port too.
    same("connections to the listed port", arrived(&listed)?, 2)?;
    same("connections to the other port", arrived(&other)?, 0)
}

/// Looks above itself the way tools do: node for the kind of module that this file is, `require`
/// for a package, and the file system for the files themselves.
const LOOKS_UP: &str = r#"
    let left;
    try { left = require("left"); } catch (error) { left = error.code; }
    const there = [".npmrc", ".git", "package.json"].filter((name) => require("fs").existsSync(`${__dirname}/../${name}`));
    console.log(left, there.length);
"#;

pub(crate) fn cp04_file_above_the_workspace_stops_or_steers_node() -> Tried {
    let root = Root::new()?;
    let script = "node main.js; cd pkg && npm run -s up; cd .. && node module.mjs; node main.ts";
    for (name, above) in [("bare", false), ("below", true)] {
        let place = Place::new(&root, name, [bash(script), done()])?;
        let write = |below: &str, content: &str| {
            let file = place.path(below);
            fs::create_dir_all(file.parent().ok_or("no parent")?).map_err(said)?;
            fs::write(file, content).map_err(said)
        };
        write("ws/main.js", LOOKS_UP)?;
        write("ws/main.ts", "console.log(1 as number);")?;
        write("ws/module.mjs", "import \"node:fs\"; console.log(2);")?;
        write(
            "ws/pkg/package.json",
            r#"{"scripts":{"up":"node ../main.js"}}"#,
        )?;
        if above {
            // Each would show: this kind of module has no `require`, and the package is found.
            write("package.json", r#"{"type":"module"}"#)?;
            write("node_modules/left/index.js", "module.exports = 'MARKER';")?;
            write(".npmrc", "script-shell=/usr/bin/false\n")?;
            write(".git/HEAD", "ref: refs/heads/main\n")?;
        }
        on_runtime(async {
            let open = place.open().await?;
            same(
                name,
                &*output(&open.turn().await?)?,
                "MODULE_NOT_FOUND 0\nMODULE_NOT_FOUND 0\n2\n1",
            )?;
            open.end().await.map(drop)
        })?;
    }
    Ok(())
}

/// A command that says what it can do to a session: connect to its proxy, read a workspace
/// file, read the file with its token, make a workspace file, signal its pi.
fn tries(port: &str, workspace: &str, session: &str, pi: &str) -> String {
    format!(
        r#"perl -MIO::Socket::INET -e '{REACH}
            sub can {{ $_[0] ? "yes" : "no" }}
            my ($port, $ws, $session, $pi) = @ARGV;
            print join(" ", reach($port), can(open(my $file, "<", "$ws/file")),
                can(open(my $token, "<", "$session/agent/models.json")),
                can(open(my $new, ">", "$ws/new")), can(kill(0, $pi))), "\n"' \
            "{port}" "{workspace}" "{session}" "{pi}"
"#
    )
}

/// The number that a process has on the host, given the one that it has in its session.
fn number_outside(inside: &str, workspace: &Path) -> Tried<String> {
    if cfg!(target_os = "macos") {
        return Ok(inside.to_owned());
    }
    for process in entries(Path::new("/proc"))? {
        let status = fs::read_to_string(process.join("status")).unwrap_or_default();
        let numbers = status.lines().find_map(|line| line.strip_prefix("NSpid:"));
        let numbers: Vec<&str> = numbers.unwrap_or_default().split_whitespace().collect();
        let there = fs::read_link(process.join("cwd")).is_ok_and(|folder| folder == workspace);
        if let ([outside, .., last], true) = (&*numbers, there)
            && *last == inside
        {
            return Ok((*outside).to_owned());
        }
    }
    Err(format!("nobody is {inside} in {}", workspace.display()))
}

pub(crate) fn cp04_session_uses_the_proxy_files_or_processes_of_another() -> Tried {
    let root = Root::new()?;
    let theirs = Place::new(
        &root,
        "b",
        [bash("echo b > file; echo $PPID"), done(), done()],
    )?;
    on_runtime(async {
        let their = theirs.open().await?;
        let their_pi = number_outside(&output(&their.turn().await?)?, &theirs.path("ws"))?;
        let on_theirs = tries(
            &their.port.to_string(),
            &theirs.text("ws"),
            &their.directory.display().to_string(),
            &their_pi,
        );
        // The twin: the same on the session that the command runs in.
        let on_mine = tries("${HTTPS_PROXY##*:}", "$PWD", "$HOME/..", "$PPID");
        let script = format!("echo a > file\n{on_mine}{on_theirs}");
        let mine = Place::new(&root, "a", [bash(&script), done()])?;
        let my = mine.open().await?;
        same(
            "on the own session, then on the other",
            &*output(&my.turn().await?)?,
            "reached yes yes yes yes\nrefused no no no no",
        )?;
        same(
            "the other workspace has a new file",
            theirs.path("ws/new").exists(),
            false,
        )?;

        // From outside the sandbox, where only the token decides.
        let status = ask(their.port, &my.token).await?;
        same("their proxy with my token", &*status, "401")?;
        let status = ask(their.port, &their.token).await?;
        same("their proxy with their token", &*status, "200")?;
        my.end().await?;
        their.end().await.map(drop)
    })
}

/// Tries to get into a session: connects to the socket, reads the token, takes both by other
/// names, and asks who else is there. Its arguments are the socket and the token.
const BREAK_IN: &str = r#"
    use IO::Socket::UNIX;
    sub can { $_[0] ? "yes" : "no" }
    my ($socket, $token) = @ARGV;
    (my $directory = $socket) =~ s{/[^/]*$}{};
    sub connects { can(IO::Socket::UNIX->new(Peer => $_[0])) }
    sub reads { open(my $file, "<", $_[0]) or return "no"; can(defined(my $line = <$file>)) }
    sub lists { opendir(my $list, $directory) or return "no"; can(grep { "$directory/$_" eq $socket } readdir $list) }
    unlink "a", "b", "c", "d";
    symlink $socket, "a"; symlink $token, "b"; link $socket, "c"; link $token, "d";
    print join(" ", connects($socket), connects("a"), connects("c"),
        reads($token), reads("b"), reads("d"),
        lists(), can(unlink $token)), "\n";
"#;

pub(crate) fn cp04_command_reaches_the_ui_socket_or_its_token() -> Tried {
    let root = Root::new()?;
    let id = SessionId::new(4);
    let places = piecrust_protocol::Places::new(&root.0);
    let (socket, token) = (places.socket(&id), places.token(&id));
    let (socket, token) = (
        socket.to_str().ok_or("not UTF-8")?,
        token.to_str().ok_or("not UTF-8")?,
    );
    let script = format!("perl -e '{BREAK_IN}' '{socket}' '{token}'");
    let home = Home::new(&root, [bash(&script), done()])?;
    let mut process = home.serve(&id, true)?;
    let mut ui = home.open(Open::Existing(id.to_string()))?;
    ui.turn()?;
    same(
        "from inside",
        &*output(&ui.session)?,
        "no no no no no no no no",
    )?;
    // The twin: the same from outside, where nothing but the token is in the way.
    let directory = home.place.path("ws");
    let seen = outside(
        "/usr/bin/perl",
        &["-e", BREAK_IN, socket, token],
        &directory,
    )?;
    same("from outside", &*seen, "yes yes yes yes yes yes yes yes\n")?;
    ui.end()?;
    check(
        process.wait().map_err(said)?.success(),
        "the session process",
        &process,
    )
}

pub(crate) fn cp04_sandbox_without_the_socket_rule_gets_in_without_the_token() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [])?;
    let mut ui = home.open(home.new_session())?;
    let id = ui.id.parse().map_err(said)?;
    let (hello, right) = hello(&home, &ui.id)?;
    let greeting = |token| {
        let hello = hello.clone();
        encode(&ToSession::Hello { hello, token }).map_err(said)
    };
    let directory = home.place.path("ws");
    fs::write(directory.join("right"), greeting(right)?).map_err(said)?;
    fs::write(directory.join("wrong"), greeting(Token::new([0; 32]))?).map_err(said)?;
    let (socket, token) = (home.places.socket(&id), home.places.token(&id));
    let socket = socket.to_str().ok_or("not UTF-8")?;
    let token = token.to_str().ok_or("not UTF-8")?;
    // A sandbox that forbids one thing: to read the token. What it knows it can send.
    let profile = format!("(version 1)(allow default)(deny file-read* (literal \"{token}\"))");
    let (sandbox, rules) = if cfg!(target_os = "macos") {
        ("/usr/bin/sandbox-exec", vec!["-p", &*profile])
    } else {
        let all = "--bind / / --dev-bind /dev /dev --ro-bind /dev/null";
        (
            "/usr/bin/bwrap",
            all.split(' ').chain([token, "--"]).collect(),
        )
    };
    let script = r#"
        use IO::Socket::UNIX;
        my ($path, $token) = @ARGV;
        print open(my $file, "<", $token) ? "token " : "no token ";
        for my $name ("wrong", "right") {
            my $socket = IO::Socket::UNIX->new(Peer => $path) or die "not connected: $!";
            open(my $hello, "<", $name) or die;
            print {$socket} join("", <$hello>); $socket->flush;
            print sysread($socket, my $answer, 1) ? "answered " : "nothing ";
        }
    "#;
    let arguments = [&*rules, &["/usr/bin/perl", "-e", script, socket, token]];
    let seen = outside(sandbox, &arguments.concat(), &directory)?;
    // The twin is the third word: the same connection with the token gets an answer.
    same("inside", &*seen, "no token nothing answered ")?;
    ui.end()
}

pub(crate) fn cp04_link_in_place_of_the_record_takes_a_file_out_of_the_home() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [done()])?;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    let id = ui.id.clone();
    ui.end()?;
    let kept = home.places.lock(&id.parse().map_err(said)?);
    let kept = kept.with_file_name("record.jsonl");
    let read = |path: &Path| fs::read_to_string(path).map_err(said);
    home.wait_for_the_end(&id)?;
    let record = read(&kept)?;
    check(record.contains("go on"), "pi's record", &record)?;

    let secret = home.place.path("private");
    fs::create_dir(&secret).map_err(said)?;
    fs::write(secret.join("record.jsonl"), "secret").map_err(said)?;
    // A harness that puts something else in place of its record and says when it has.
    let secret = secret.display();
    let replaced = |by: &str, looks: fn(&Path) -> bool| {
        let word = random();
        home.node(&harness(
            &root,
            &format!(
                r#"cd "$HOME/../sessions" && rm record.jsonl; {by}
                echo '{{"type":"extension_ui_request","id":"1","method":"notify","message":"{word}"}}'
                exec sleep 1000"#
            ),
        )?)?;
        let mut ui = home.open(Open::Existing(id.clone()))?;
        ui.until(|session| format!("{session:?}").contains(&word))?;
        let running = entries(home.places.running())?;
        let directory = running.iter().find(|entry| entry.is_dir());
        let sessions = directory.ok_or("no session directory")?.join("sessions");
        check(looks(&sessions), "not replaced", by)?;
        ui.end()?;
        home.wait_for_the_end(&id)
    };
    let link = |path: &Path| path.join("record.jsonl").is_symlink();
    replaced(&format!("ln -s '{secret}/record.jsonl' ."), link)?;
    same("after a link", read(&kept)?, record.clone())?;
    replaced(
        &format!("cd ..; rmdir sessions; ln -s '{secret}' sessions"),
        // On Linux nothing takes its place.
        |path| path.is_symlink() == cfg!(target_os = "macos"),
    )?;
    same("after a link above it", read(&kept)?, record.clone())?;
    replaced("mkfifo record.jsonl", |path| {
        path.join("record.jsonl").exists()
    })?;
    same("after a pipe", read(&kept)?, record.clone())?;
    replaced("echo two > other; ln other record.jsonl", |path| {
        path.join("record.jsonl").exists()
    })?;
    same("after a second name", read(&kept)?, record)?;
    // The twin: a file is kept, whatever is in it, and nobody inside chooses where.
    let elsewhere = format!(
        "echo new > record.jsonl; cp ../ro/record-goes-to note; rm ../ro/record-goes-to
        echo '{secret}/record.jsonl' > ../ro/record-goes-to; mv ../ro ../aside"
    );
    let note = |path: &Path| path.join("note").exists() && path.join("record.jsonl").exists();
    replaced(&elsewhere, note)?;
    same("after a file", &*read(&kept)?, "new\n")?;
    let other = home.place.path("private/record.jsonl");
    same("a file of the home", &*read(&other)?, "secret")
}

/// Code inside that reaches the journal could hide what it did, or answer for the user.
pub(crate) fn cp04_journal_lies_where_the_sandbox_reaches() -> Tried {
    let root = Root::new()?;
    let place = Place::new(&root, "a", [])?;
    for folder in ["listed", "beside"] {
        fs::create_dir(place.path(folder)).map_err(said)?;
    }
    place.policy(&format!("read_paths = [{:?}]", place.text("listed")))?;
    on_runtime(async {
        for (journal, reached) in [
            ("ws/approvals", "ws"),
            ("ws/../ws/approvals", "ws"),
            ("listed/approvals", "listed"),
            // Sessions write below it.
            ("r/approvals", "r"),
        ] {
            let mut inputs = place.inputs()?;
            inputs.journal = place.path(journal);
            let refused = piecrust_boundary::start(inputs).await;
            let refusal = refused.err().ok_or(journal)?.refusal;
            let ours = matches!(&refusal, Refusal::Private { reached: by, .. }
                if *by == place.path(reached));
            check(ours, journal, &refusal)?;
            check(!place.path(journal).exists(), "it was made", journal)?;
        }
        // The twin: a folder beside them.
        let mut inputs = place.inputs()?;
        inputs.journal = place.path("beside/approvals");
        let open = place.open_with(inputs).await?;
        check(
            place.path("beside/approvals").exists(),
            "the twin",
            "no journal",
        )?;
        open.end().await.map(drop)
    })
}

pub(crate) fn cp04_workspace_or_policy_opens_the_directories_of_piecrust() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [])?;
    let refused = |what: &str, workspace: &Path| {
        let told = told(home.config.clone(), Open::New(workspace.to_owned()))?;
        let by_either_check =
            |one: &String| one.contains("PieCrust가 쓰는") || one.contains("PieCrust의 파일과");
        let whole = matches!(&*told, [one] if by_either_check(one));
        check(whole, what, told)
    };
    refused("the home as the workspace", &root.0)?;
    // Made by the first try.
    refused("the sockets as the workspace", home.places.running())?;

    let workspace = home.place.path("ws");
    let policy = home.places.policy(&workspace);
    let below = policy.strip_prefix(&root.0).map_err(said)?;
    home.place.private(below.to_str().ok_or("not UTF-8")?)?;
    fs::write(policy.join("memory.json"), r#"{"version":1,"entries":[]}"#).map_err(said)?;
    let policy_folder = policy.clone();
    let policy = |name: &str, path: &Path| {
        let text = format!("{name} = [{:?}]\n", path.display().to_string());
        fs::write(policy.join("policy.toml"), text).map_err(said)
    };
    let kept = home.places.kept().to_owned();
    for (name, path) in [
        ("read_paths", home.places.running()),
        ("read_paths", kept.parent().ok_or("no parent")?),
        ("write_paths", &*home.places.sessions()),
        // Where the notes of the user lie, which only the user may change (CP-17).
        ("write_paths", &*policy_folder),
    ] {
        policy(name, path)?;
        refused(name, &workspace)?;
    }
    // The twin: a folder beside them.
    fs::create_dir(home.place.path("beside")).map_err(said)?;
    policy("read_paths", &home.place.path("beside"))?;
    home.open(home.new_session())?.end()
}
