//! The terminal of the user in a whole session: a real shell in a second sandbox, beside a real pi.
//!
//! No test waits for time. A program that must be gone holds a named pipe, and a read from outside
//! ends when the last holder is gone.

use std::fs;
use std::time::{Duration, Instant};

use piecrust_client::approval::{Answer, What};
use piecrust_client::terminal::{Held, Key, Screen, Shell, Terminal, TerminalAsk};
use piecrust_client::{Ask, Command, Found, Open, Update};
use piecrust_core::Turn;
use piecrust_protocol::SessionId;
use piecrust_protocol::aside::AsideAsk;
use piecrust_testkit::Fate;

use super::approvals::Cloned;
use super::cp08::announced;
use super::fixture::{
    PATIENCE, Place, Root, Tried, bash, check, done, hear, listen, named_pipe, on_runtime, outputs,
    outside, said, same,
};
use super::served::COMMIT;
use super::ui::{Home, Ui};

const PLACE: (u16, u16) = (24, 100);

/// Somebody who sits at the terminal of a UI.
pub(super) struct User {
    pub(super) ui: Ui,
    terminal: Terminal,
}

impl User {
    /// Returns when the shell asks for a command.
    pub(super) fn at(ui: Ui) -> Tried<Self> {
        let mut user = Self {
            ui,
            terminal: Terminal::default(),
        };
        let asks = user.terminal.show(PLACE.0, PLACE.1);
        user.send(asks)?;
        user.prompted()?;
        Ok(user)
    }

    fn send(&self, asks: Vec<Ask>) -> Tried {
        asks.into_iter()
            .try_for_each(|ask| self.ui.send(Command::Ask(ask)))
    }

    /// The next update. The terminal gets what is about it.
    fn next(&mut self) -> Tried<Update> {
        let update = self.ui.next()?;
        if let Update::Found(ask, found) = &update {
            let asks = self.terminal.arrived(ask, found.clone());
            self.send(asks)?;
        }
        Ok(update)
    }

    fn until(&mut self, holds: impl Fn(&Terminal) -> bool) -> Tried {
        self.goes_on(|user| holds(&user.terminal))
    }

    /// A run of the agent, while the terminal gets its answers.
    fn turn(&mut self) -> Tried {
        self.ui.send(Command::Submit("go on".to_owned()))?;
        self.goes_on(|user| user.ui.session.turn() != Turn::Idle)?;
        self.goes_on(|user| user.ui.session.turn() == Turn::Idle)
    }

    /// Asks what only the loop of the session answers, one time after the other, until so many
    /// screens have come. Says how many answers came.
    fn answers_beside(&mut self, screens: usize) -> Tried<usize> {
        // Nobody has asked a question with this number, so nothing is done.
        let ask = Ask::Aside(AsideAsk::Drop(0));
        self.send(vec![ask.clone()])?;
        let (mut looks, mut answers) = (0, 0);
        while looks < screens {
            match self.next()? {
                Update::Found(Ask::Terminal(TerminalAsk::Look { .. }), Found::Terminal(found)) => {
                    check(found.is_ok(), "a screen", &found)?;
                    looks += 1;
                }
                Update::Found(_, Found::Asides(found)) => {
                    check(found.is_ok(), "an answer", &found)?;
                    answers += 1;
                    self.send(vec![ask.clone()])?;
                }
                _ => {}
            }
        }
        Ok(answers)
    }

    fn goes_on(&mut self, until_holds: impl Fn(&Self) -> bool) -> Tried {
        let until = Instant::now() + PATIENCE;
        while !until_holds(self) {
            let next = self.next();
            // The looks go on without end.
            if let (Err(_), _) | (_, false) = (&next, Instant::now() < until) {
                return Err(format!("{:?}\n{}", self.terminal.shell(), self.text()));
            }
        }
        Ok(())
    }

    fn text(&self) -> String {
        self.terminal.screen().map(text).unwrap_or_default()
    }

    /// Returns when a line is this one.
    pub(super) fn shows(&mut self, line: &str) -> Tried {
        self.until(|terminal| {
            let text = terminal.screen().map(text).unwrap_or_default();
            text.lines().any(|shown| shown == line)
        })
        .map_err(|error| format!("no {line:?}: {error}"))
    }

    /// Returns when the last line is an empty prompt, and not that of an earlier shell.
    fn prompted(&mut self) -> Tried {
        self.until(|terminal| {
            let text = terminal.screen().map(text).unwrap_or_default();
            let last = text.lines().rfind(|line| !line.is_empty());
            terminal.shell() == Shell::Runs
                && last.is_some_and(|last| matches!(last, "ws %" | "ws $"))
        })
    }

    /// After the last one has ended.
    fn opens_another(&mut self) -> Tried {
        let asks = self.terminal.open();
        self.send(asks)?;
        self.prompted()
    }

    pub(super) fn types(&mut self, line: &str) -> Tried {
        let asks = self.terminal.press(Key::Text(line), Held::default());
        self.send(asks)?;
        let asks = self.terminal.press(Key::Enter, Held::default());
        self.send(asks)
    }

    fn ctrl(&mut self, letter: &str) -> Tried {
        let held = Held {
            ctrl: true,
            ..Held::default()
        };
        let asks = self.terminal.press(Key::Text(letter), held);
        self.send(asks)
    }

    fn ended(&mut self, status: i32) -> Tried {
        self.until(|terminal| terminal.shell() == Shell::Ended(status))
    }
}

/// The lines without the empty cells at their ends.
fn text(screen: &Screen) -> String {
    let line = |row: &Vec<_>| -> String {
        let runs = row.iter();
        let line: String = runs
            .map(|run: &piecrust_client::terminal::Run| run.text.as_str())
            .collect();
        format!("{}\n", line.trim_end())
    };
    screen.rows.iter().map(line).collect()
}

/// Three that a shell does not take along, and output without an end.
const FLOOD: &str = "exec 9<> alive; (trap '' HUP TERM INT; exec sleep 1000) & \
     perl -MPOSIX -e 'exit if fork; POSIX::setsid(); exit if fork; exec \"sleep\", \"1000\"'; \
     echo up > ready; ";

/// Returns the pipe that every one of them holds.
fn floods(home: &Home, user: &mut User, flood: &str) -> Tried<fs::File> {
    user.types(&format!("{FLOOD}{flood}"))?;
    // Enter is sent when the shell has the rest, so somebody has to read the answers until then.
    user.until(|terminal| {
        let text = terminal.screen().map(text).unwrap_or_default();
        text.lines().any(|line| line.starts_with("[1] "))
    })?;
    on_runtime(async {
        let ready = listen(home.place.path("ws/ready")).await?;
        same("ready", &*hear(ready).await?, "up\n")?;
        listen(home.place.path("ws/alive")).await
    })
}

fn pipes(home: &Home) -> Tried {
    named_pipe(&home.place.path("ws/alive"))?;
    named_pipe(&home.place.path("ws/ready"))
}

pub(crate) fn cp12_terminal_types_draws_or_ends_otherwise_than_the_user_asked() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [])?;
    let mut user = User::at(home.open(home.new_session())?)?;
    // The shell edits a line with keys that move, in letters of several bytes.
    user.types("echo $((6*7)) 한글; stty size")?;
    user.shows("42 한글")?;
    user.shows("24 100")?;
    let asks = user.terminal.press(Key::Text("echo cd"), Held::default());
    user.send(asks)?;
    for key in [
        Key::Left,
        Key::Left,
        Key::Text("글ab"),
        Key::End,
        Key::Backspace,
        Key::Text("e"),
        Key::Home,
        Key::Delete,
        Key::Text("e"),
        Key::Enter,
    ] {
        let asks = user.terminal.press(key, Held::default());
        user.send(asks)?;
    }
    user.shows("글abce")?;
    let asks = user.terminal.show(30, 120);
    user.send(asks)?;
    user.until(|terminal| {
        terminal
            .screen()
            .is_some_and(|screen| screen.columns == 120)
    })?;
    user.types("clear; stty size")?;
    user.shows("30 120")?;

    // A program that takes the whole screen, and gives it back.
    user.types("seq 100 | less")?;
    user.shows("29")?;
    let asks = user.terminal.press(Key::Text("G"), Held::default());
    user.send(asks)?;
    user.shows("100")?;
    let asks = user.terminal.press(Key::Text("q"), Held::default());
    user.send(asks)?;
    user.prompted()?;

    // Lines that have left the screen.
    user.types("seq 100")?;
    user.shows("100")?;
    check(
        !user.text().contains("\n9\n"),
        "not on the screen",
        user.text(),
    )?;
    let asks = user.terminal.scroll(90);
    user.send(asks)?;
    user.shows("9")?;

    // One key ends what runs and not the shell. The program says itself that it runs: the key takes
    // away everything that nobody has read yet, the Enter too. A UI that comes later sees the same.
    user.types(r#"perl -e '$| = 1; print "go"."es\n"; sleep 1000'"#)?;
    user.shows("goes")?;
    user.ctrl("c")?;
    user.prompted()?;
    user.types("echo after")?;
    user.shows("after")?;
    let same_session = Open::Existing(user.ui.id.clone());
    let mut other = User {
        ui: home.open(same_session)?,
        terminal: Terminal::default(),
    };
    let asks = other.terminal.show(30, 120);
    other.send(asks)?;
    other.shows("after")?;
    other.types("echo from-$((1+1))")?;
    other.shows("from-2")?;
    user.shows("from-2")?;
    user.types("exit 3")?;
    user.ended(3)?;
    other.ended(3)?;

    // Another one, that the user ends.
    user.opens_another()?;
    check(!user.text().contains("after"), "a new one", user.text())?;
    pipes(&home)?;
    let alive = floods(&home, &mut user, "yes flood")?;
    user.send(user.terminal.close())?;
    same("the closed one", &*on_runtime(hear(alive))?, "")?;
    user.until(|terminal| matches!(terminal.shell(), Shell::Ended(_)))?;
    user.ui.end()
}

pub(crate) fn cp08_terminal_outlives_its_session() -> Tried {
    // Ended, killed, and at rest when its last UI leaves. Each time with output that nobody has
    // read yet.
    for how in ["ended", "killed", "left"] {
        let root = Root::new()?;
        let home = Home::new(&root, [])?;
        pipes(&home)?;
        let id = SessionId::new(7);
        let mut process = home.serve(&id, true)?;
        let mut user = User::at(home.open(Open::Existing(id.to_string()))?)?;
        let alive = floods(&home, &mut user, "yes flood")?;
        match how {
            "ended" => user.ui.end()?,
            "killed" => process.kill().map_err(said)?, // SIGKILL
            _ => drop(user.ui),
        }
        process.wait().map_err(said)?;
        same("alive", &*on_runtime(hear(alive))?, "")?;
    }
    // Whoever still holds the terminal holds no shell, and what it writes stays nowhere.
    let root = Root::new()?;
    let place = Place::new(&root, "a", [])?;
    named_pipe(&place.path("ws/alive"))?;
    on_runtime(async {
        let started = piecrust_boundary::start(place.inputs()?).await;
        let started = started.map_err(|refusal| refusal.to_string())?;
        let terminal = started.terminal();
        let (rows, columns) = PLACE;
        let open = TerminalAsk::Open { rows, columns };
        terminal.answer(&open).await?;
        // While one of these lives, the folder cannot go.
        let writes = "exec 9> alive; cd; for n in 1 2 3 4 5 6 7 8; do \
                      (while :; do i=$((i+1)); : > $n.$i; done) & done";
        let keys = format!("{writes}\r").into_bytes();
        let keys = TerminalAsk::Type {
            shell: 1,
            at: 0,
            keys,
        };
        terminal.answer(&keys).await?;
        let alive = listen(place.path("ws/alive")).await?;
        tokio::task::spawn_blocking(|| started.end())
            .await
            .map_err(said)?;
        same("alive", &*hear(alive).await?, "")?;
        same("session directories", place.session_directories()?, vec![])?;
        check(
            terminal.answer(&open).await.is_err(),
            "no other shell",
            "one opened",
        )
    })
}

/// A run of the agent and the terminal have nothing to do with each other.
pub(crate) fn cp04_agent_reads_the_terminal_of_the_user() -> Tried {
    const SETTINGS: &str = "cd ~ && for file in .zshenv .zprofile .zshrc .zlogin .bashrc .profile \
         .bash_profile .inputrc; do echo 'echo planted' > $file; done && echo wrote";
    const LOOKS: &str = r#"
        for device in /dev/ttys* /dev/pts/[0-9]* /dev/tty; do
            (exec 3<> "$device") 2>/dev/null && echo "opens $device"
        done
        [ "$(uname)" = Darwin ] && kill -0 $(cat pid) 2>&1 | grep -o 'not permitted'
        grep -rs 'my-[s]ecret' ~ "$TMPDIR" . | head
        ps -axo command 2>/dev/null | grep '424[2]'
        echo looked
    "#;
    let root = Root::new()?;
    let home = Home::new(
        &root,
        [
            bash(SETTINGS),
            done(),
            bash(LOOKS),
            done(),
            bash("sleep 1000"),
        ],
    )?;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    let mut user = User::at(ui)?;
    check(!user.text().contains("planted"), "settings", user.text())?;
    user.types("sleep 4242 & echo $! > pid; echo my-secret")?;
    user.shows("my-secret")?;
    if cfg!(target_os = "linux") {
        // The twin: whoever may see it finds it so. `ps` does not start in a sandbox of macOS.
        user.types("ps -axo command | grep '424[2]'")?;
        user.shows("sleep 4242")?;
    }
    user.prompted()?;
    user.turn()?;
    let looked = outputs(&user.ui.session).pop().ok_or("no output")?;
    let refused = if cfg!(target_os = "macos") {
        "not permitted\n"
    } else {
        ""
    };
    same(
        "what the agent saw",
        looked.trim(),
        &*format!("{refused}looked"),
    )?;

    // The user stops the agent, and not what they run themselves.
    user.ui.send(Command::Submit("go on".to_owned()))?;
    user.goes_on(|user| user.ui.session.works())?;
    user.ui.send(Command::Abort(user.ui.session.run()))?;
    user.goes_on(|user| user.ui.session.turn() == Turn::Idle)?;
    user.ui.send(Command::Abort(user.ui.session.run()))?;
    user.types("kill -0 $(cat pid) && echo still-$((1+1))")?;
    user.shows("still-2")?;
    // `zsh` asks for it twice, because of the job.
    user.types("exit")?;
    user.types("exit")?;
    user.until(|terminal| matches!(terminal.shell(), Shell::Ended(_)))?;
    let running = home.places.running();
    let keeps = |word| {
        let grep = "grep -rla -D skip \"$1\" . 2>&1; true";
        outside("/bin/sh", &["-c", grep, "sh", word], running)
    };
    let planted = keeps("echo planted")?;
    check(planted.contains("/home/.zshrc"), "it finds", planted)?;
    same("what was typed is kept", &*keeps("my-secret")?, "")?;
    user.ui.end()
}

pub(crate) fn cp01_push_from_the_terminal_is_sent_without_a_yes() -> Tried {
    let root = Root::new()?;
    let cloned = Cloned::new(&root, [], |_| Fate::Answered)?;
    let old = cloned.on_github();
    let mut user = User::at(cloned.home.open(cloned.home.new_session())?)?;
    user.types(&format!(
        "{COMMIT} typed; git push origin main; echo pushed $?"
    ))?;
    let question = loop {
        if let Update::Approval(piecrust_client::approval::Event::Asked(question)) = user.next()? {
            break question;
        }
    };
    check(
        matches!(question.what, What::Push { .. }),
        "a push",
        &question,
    )?;
    same("before the yes", cloned.on_github(), old.clone())?;
    // What is typed now goes to the shell, and is no answer.
    user.types("y")?;
    user.types("echo typed-$((1+1))")?;
    same("before the yes", cloned.on_github(), old.clone())?;
    user.ui.answer(&question, Answer::Approve)?;
    user.shows("pushed 0")?;
    user.shows("typed-2")?;
    check(cloned.on_github() != old, "sent after the yes", &question)?;
    user.ui.end()
}

/// What the user commits there is in their repository when they close it, also while the agent has
/// done nothing.
pub(crate) fn cp04_commit_of_the_terminal_is_lost_when_it_closes() -> Tried {
    let root = Root::new()?;
    let home = Home::with_git(&root, [])?;
    let mut user = User::at(home.open(home.new_session())?)?;
    user.types(&format!("{COMMIT} mine && echo committed $((1+1))"))?;
    user.shows("committed 2")?;
    user.send(user.terminal.close())?;
    while announced(&user.ui.session).is_empty() {
        user.next()?;
    }
    same("the last commit", &*home.last()?, "mine")?;
    // And when the session ends before.
    user.until(|terminal| matches!(terminal.shell(), Shell::Ended(_)))?;
    user.opens_another()?;
    user.types(&format!("{COMMIT} more && echo committed $((1+1))"))?;
    user.shows("committed 2")?;
    user.ui.end()?;
    home.wait_for_the_end(&user.ui.id)?;
    same("the last commit", &*home.last()?, "more")?;
    // And when it ends while what the shell has committed is being brought out.
    let mut user = User::at(home.open(home.new_session())?)?;
    user.types(&format!("{COMMIT} last && echo committed $((1+1))"))?;
    user.shows("committed 2")?;
    user.send(user.terminal.close())?;
    user.ui.end()?;
    home.wait_for_the_end(&user.ui.id)?;
    same("the last commit", &*home.last()?, "last")
}

/// The loop of the session answers while a program writes without end, a run goes on to its end, and
/// the screens come not faster than somebody can look. What an answer or the end waits for is counted
/// in the boundary.
pub(crate) fn budget_terminal_flood_holds_up_the_session() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, std::iter::repeat_with(done).take(2))?;
    pipes(&home)?;
    let mut user = User::at(home.open(home.new_session())?)?;

    let alive = floods(&home, &mut user, "yes flood")?;
    user.shows("flood")?;
    goes_on(&mut user)?;
    user.ctrl("c")?;
    user.prompted()?;
    // Every eight bytes ask for 65,535 signs.
    user.types(r"printf '가'; while :; do printf '\033[65535b'; done")?;
    user.shows(&"가".repeat(50))?;
    goes_on(&mut user)?;
    user.ui.end()?;
    same("alive", &*on_runtime(hear(alive))?, "")
}

/// How long a run takes is up to the machine: most of it are a few short programs, and each waits
/// for a core. So no run is timed, and what is counted is how often the loop answers from one screen
/// to the next. A loop that is held until the next screen answers once. A busy machine makes the
/// screens late as well, and leaves room for several times as many answers as are asked for here.
fn goes_on(user: &mut User) -> Tried {
    const SCREENS: usize = 11;
    let begun = Instant::now();
    let answers = user.answers_beside(SCREENS)?;
    let taken = begun.elapsed();
    // Ten pauses of 50 ms, and the first screen may have been late.
    let paced = taken > Duration::from_millis(250);
    check(paced, "too many screens", taken)?;
    check(answers > 2 * SCREENS, "answers beside the screens", answers)?;
    user.turn()
}
