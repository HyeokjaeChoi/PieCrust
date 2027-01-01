//! What a folder would bring as a plugin, as the user reads it before turning it on (ADR 0018).
//!
//! Both UIs draw the very same lines, in this order, and say when the last one is on the screen.
//! Only then, and not at once, a yes counts, and it is one to what these lines show.

use std::time::Duration;

use piecrust_core::Text;
use piecrust_protocol::plugins::{
    Candidate, INSTALL, Manage, NOT_USED, Plugin, Shown, TRUST, Whose,
};
use piecrust_protocol::{Ask, Found};

use crate::Yes;
use crate::memory::HOLD;

/// How a line looks. All of its words are clean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Looks {
    Title,
    Plain,
    Quiet,
    /// The words of the plugin: a command, or a text for the model. They stand apart from ours.
    Code,
    /// What is not used, and why.
    Bad,
    /// What the user is to know before saying yes.
    Warning,
    /// The name of a file. All of it is there with [`Installing::open`].
    File,
}

/// One paragraph. It may have several lines of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paragraph {
    pub looks: Looks,
    pub words: String,
    /// For [`Looks::File`]: its path.
    pub path: Option<Text>,
}

/// From the folder that the user names to their yes.
#[derive(Debug, Default)]
pub struct Installing {
    candidate: Option<Box<Candidate>>,
    /// The files that the user has opened.
    opened: Vec<(Text, Result<Text, Text>)>,
    /// Why there is nothing to read, or why the last yes did not count.
    problem: Option<Text>,
    paragraphs: Vec<Paragraph>,
    /// Since when the end is on the screen.
    since: Option<Duration>,
    waits: bool,
    /// The yes that is on its way.
    sent: Option<Ask>,
}

impl Installing {
    /// Reads a folder. What was shown before is gone with it.
    pub fn look(&mut self, path: &str) -> Ask {
        *self = Self {
            waits: true,
            ..Self::default()
        };
        Ask::PluginFolder(path.trim().to_owned())
    }

    /// Takes what belongs here and gives the rest back.
    pub fn arrived(&mut self, found: Found) -> Option<Found> {
        match found {
            Found::PluginFolder(found) => {
                *self = Self::default();
                match found {
                    Ok(candidate) => self.candidate = Some(candidate),
                    Err(why) => self.problem = Some(why),
                }
            }
            Found::PluginFile(path, text) => {
                let asked = self.opened.iter_mut().find(|(other, _)| *other == path);
                // Another folder may be here by now.
                if let Some((_, opened)) = asked {
                    *opened = text;
                }
            }
            other => return Some(other),
        }
        self.write();
        None
    }

    /// The folder is being read.
    pub fn waits(&self) -> bool {
        self.waits
    }

    pub fn problem(&self) -> Option<&str> {
        self.problem.as_ref().map(Text::as_str)
    }

    /// All that the user reads, in this order. Nothing if there is no plugin.
    pub fn paragraphs(&self) -> &[Paragraph] {
        &self.paragraphs
    }

    /// Asks for all of a file, or puts it away again.
    pub fn open(&mut self, path: &Text) -> Option<Ask> {
        let candidate = self.candidate.as_ref()?;
        let hash = candidate.hash.clone();
        let there = self.opened.iter().position(|(other, _)| other == path);
        let ask = if let Some(there) = there {
            // Only the text of the file as it was shown, or why it was not. Nothing was asked of it.
            drop(self.opened.remove(there));
            None
        } else {
            candidate.files.iter().find(|file| file.path == *path)?;
            let waits = Err(Text::new("읽는 중입니다"));
            self.opened.push((path.clone(), waits));
            let path = path.clone();
            Some(Ask::PluginFile { hash, path })
        };
        self.write();
        ask
    }

    /// Call it with every frame, and with whether the last of [`Self::paragraphs`] was on the
    /// screen to its end and with nothing over it. The time is that of the UI's own clock.
    pub fn on_screen(&mut self, now: Duration, end: bool) {
        if self.candidate.is_none() || !end {
            self.since = None;
        } else {
            self.since.get_or_insert(now);
        }
    }

    /// When a yes counts. Draw a frame then.
    pub fn opens_at(&self) -> Option<Duration> {
        Some(self.since? + HOLD)
    }

    /// It counts only while the end is on the screen, so that the warning is, too.
    pub fn yes(&self, now: Duration) -> Yes {
        match self.opens_at() {
            _ if self.sent.is_some() => Yes::Answered,
            None => Yes::Unread,
            Some(at) if now < at => Yes::TooEarly,
            Some(_) => Yes::Counts,
        }
    }

    /// What the yes is called.
    pub fn offer(&self) -> Option<&'static str> {
        self.candidate.as_ref().map(|_| INSTALL)
    }

    /// The user's yes to what they have read. Nothing if it does not count.
    pub fn install(&mut self, now: Duration) -> Option<Ask> {
        let counts = self.yes(now) == Yes::Counts;
        let candidate = self.candidate.as_ref().filter(|_| counts)?;
        let yes = Ask::Plugins(Manage::Install {
            from: candidate.plugin.from.clone()?,
            hash: candidate.hash.clone(),
        });
        (self.sent, self.problem) = (Some(yes.clone()), None);
        Some(yes)
    }

    /// The list of the plugins came as the answer to `ask`, or why there is none. Gives whether
    /// there is nothing to read any more, which only the answer to the yes of this very folder can
    /// say. What was read stays after a yes that changed nothing.
    pub fn answered(&mut self, ask: &Ask, why: Option<&Text>) -> bool {
        if self.sent.take_if(|sent| sent == ask).is_none() {
            return false;
        }
        self.problem = why.cloned();
        self.since = None;
        why.is_none()
    }

    fn write(&mut self) {
        self.paragraphs = self
            .candidate
            .as_ref()
            .map(|candidate| written(candidate, &self.opened))
            .unwrap_or_default();
    }
}

fn paragraph(looks: Looks, words: impl Into<String>) -> Paragraph {
    Paragraph {
        looks,
        words: words.into(),
        path: None,
    }
}

fn written(candidate: &Candidate, opened: &[(Text, Result<Text, Text>)]) -> Vec<Paragraph> {
    let Candidate {
        plugin,
        words,
        files,
        update,
        hash: _,
    } = candidate;
    let Plugin {
        whose,
        turned: _,
        version,
        from,
        hooks,
        servers,
        skills,
        commands,
        unused,
    } = plugin;
    let name = match whose {
        Whose::Mine => "",
        Whose::Plugin(name) => name.as_str(),
    };
    let version = version.as_ref().map(|it| format!(" · {}", it.as_str()));
    let mut all = vec![
        paragraph(
            Looks::Title,
            format!("{name}{}", version.unwrap_or_default()),
        ),
        paragraph(
            Looks::Quiet,
            format!("온 곳 {}", from.as_ref().map_or("", Text::as_str)),
        ),
    ];
    if let Some(update) = update {
        let same = format!(
            "설치한 것과 달라진 것만 보입니다. 파일 {}개는 그대로입니다. 켜면 다음 세션부터 새 \
             내용을 씁니다",
            update.same
        );
        all.push(paragraph(Looks::Plain, same));
        section(&mut all, "빠진 것", &update.gone, Looks::Bad);
    }
    if !hooks.is_empty() {
        all.push(paragraph(Looks::Title, "정해진 때에 도는 명령"));
        for hook in hooks {
            all.push(paragraph(Looks::Plain, hook.title()));
            all.push(paragraph(Looks::Code, hook.command.as_str()));
        }
    }
    if !servers.is_empty() {
        all.push(paragraph(Looks::Title, "세션과 함께 뜨는 MCP 서버"));
        for server in servers {
            all.push(paragraph(Looks::Plain, server.name.as_str()));
            all.push(paragraph(Looks::Code, server.command.as_str()));
        }
    }
    section(&mut all, "스킬", skills, Looks::Plain);
    section(&mut all, "명령", commands, Looks::Plain);
    section(&mut all, NOT_USED, unused, Looks::Bad);
    if !words.is_empty() {
        all.push(paragraph(Looks::Title, "모델이 읽는 글"));
        for part in words {
            let (note, text) = match &part.text {
                Shown::Whole(text) => ("", text),
                Shown::Changed(text) => (" · 달라진 줄", text),
            };
            let title = format!("{}{note}", part.path.as_str());
            all.push(paragraph(Looks::Plain, title));
            all.push(paragraph(Looks::Code, text.as_str()));
        }
    }
    if !files.is_empty() {
        all.push(paragraph(Looks::Title, "그 밖의 파일"));
        for file in files {
            all.push(Paragraph {
                path: Some(file.path.clone()),
                ..paragraph(Looks::File, file.title())
            });
            if let Some(changed) = &file.changed {
                all.push(paragraph(Looks::Code, changed.as_str()));
            }
            match opened.iter().find(|(path, _)| *path == file.path) {
                Some((_, Ok(text))) => all.push(paragraph(Looks::Code, text.as_str())),
                Some((_, Err(why))) => all.push(paragraph(Looks::Quiet, why.as_str())),
                None => {}
            }
        }
    }
    all.push(paragraph(Looks::Warning, TRUST));
    all
}

fn section(all: &mut Vec<Paragraph>, title: &str, lines: &[Text], looks: Looks) {
    if !lines.is_empty() {
        all.push(paragraph(Looks::Title, title));
        all.extend(lines.iter().map(|line| paragraph(looks, line.as_str())));
    }
}

#[cfg(test)]
mod tests {
    use piecrust_protocol::plugins::{File, Hook, Server, Update, When, Words};

    use super::*;

    fn candidate() -> Candidate {
        let text = Text::new;
        Candidate {
            plugin: Plugin {
                version: Some(text("v-ersion")),
                from: Some(text("/f-rom")),
                hooks: vec![Hook {
                    number: None,
                    when: When::Stop,
                    matcher: None,
                    command: text("h-ook"),
                    seconds: 60,
                    blocks_on_failure: false,
                }],
                servers: vec![Server {
                    name: text("s-erver"),
                    command: text("r-un"),
                }],
                skills: vec![text("s-kill")],
                commands: vec![text("c-ommand")],
                unused: vec![text("u-nused")],
                ..Plugin::new(Whose::Plugin(text("n-ame")))
            },
            hash: text("h-ash"),
            words: vec![
                Words {
                    path: text("w-hole.md"),
                    text: Shown::Whole(text("a-ll")),
                },
                Words {
                    path: text("p-art.md"),
                    text: Shown::Changed(text("+l-ine")),
                },
            ],
            files: vec![File {
                path: text("f-ile"),
                runs: true,
                size: 3,
                changed: Some(text("+c-hange")),
            }],
            update: Some(Update {
                gone: vec![text("g-one")],
                same: 41,
            }),
        }
    }

    fn found() -> Installing {
        let mut installing = Installing::default();
        assert_eq!(installing.look(" ~/a "), Ask::PluginFolder("~/a".into()));
        assert!(installing.waits());
        let candidate = Found::PluginFolder(Ok(Box::new(candidate())));
        assert_eq!(installing.arrived(candidate), None);
        assert!(!installing.waits());
        installing
    }

    /// Whatever a plugin brings is in the lines, and the warning is the end of them.
    #[test]
    fn cp29_part_of_a_plugin_is_not_among_what_the_user_reads() {
        let mut installing = found();
        let all = |installing: &Installing| {
            let words = installing.paragraphs().iter();
            words
                .map(|it| format!("{}\n", it.words))
                .collect::<String>()
        };
        let lines = all(&installing);
        for part in [
            "n-ame",
            "v-ersion",
            "/f-rom",
            "h-ook",
            "s-erver",
            "r-un",
            "s-kill",
            "c-ommand",
            "u-nused",
            "w-hole.md",
            "a-ll",
            "p-art.md",
            "+l-ine",
            "f-ile",
            "+c-hange",
            "g-one",
            "41개",
        ] {
            assert!(lines.contains(part), "{part}: {lines}");
        }
        assert!(lines.contains("일을 끝낼 때") && lines.contains("실행 파일"));
        assert!(lines.ends_with(&format!("{TRUST}\n")));

        let path = Text::new("f-ile");
        let hash = Text::new("h-ash");
        let ask = installing.open(&path);
        assert_eq!(
            ask,
            Some(Ask::PluginFile {
                hash,
                path: path.clone()
            })
        );
        installing.arrived(Found::PluginFile(path.clone(), Ok(Text::new("i-nside"))));
        assert!(all(&installing).contains("i-nside"));
        assert_eq!(installing.open(&path), None);
        assert!(!all(&installing).contains("i-nside"));
        // Only what is there can be asked for, and what comes late is not shown.
        assert_eq!(installing.open(&Text::new("other")), None);
        installing.arrived(Found::PluginFile(path, Ok(Text::new("i-nside"))));
        assert!(!all(&installing).contains("i-nside"));
    }

    #[test]
    fn cp29_yes_to_a_plugin_counts_before_its_end_was_on_the_screen() {
        let mut installing = found();
        let late = 10 * HOLD;
        assert_eq!(installing.yes(late), Yes::Unread);
        installing.on_screen(HOLD, false);
        assert_eq!(
            (installing.yes(late), installing.install(late)),
            (Yes::Unread, None)
        );
        installing.on_screen(HOLD, true);
        assert_eq!(installing.yes(HOLD), Yes::TooEarly);
        assert_eq!(installing.install(HOLD), None);
        assert_eq!(installing.opens_at(), Some(2 * HOLD));
        // The time counts from the first frame.
        installing.on_screen(HOLD * 3 / 2, true);
        assert_eq!(installing.yes(2 * HOLD), Yes::Counts);
        let yes = Ask::Plugins(Manage::Install {
            from: Text::new("/f-rom"),
            hash: Text::new("h-ash"),
        });
        assert_eq!(installing.install(2 * HOLD), Some(yes.clone()));

        // Once is enough, and a refusal leaves what was read.
        assert_eq!(installing.yes(late), Yes::Answered);
        assert_eq!(installing.install(late), None);
        assert!(!installing.answered(&yes, Some(&Text::new("full"))));
        assert_eq!(installing.problem(), Some("full"));
        assert_eq!(installing.install(late), None);

        // Something is over it, or the user has gone up again.
        installing.on_screen(3 * HOLD, true);
        installing.on_screen(3 * HOLD, false);
        assert_eq!(installing.yes(late), Yes::Unread);
        installing.on_screen(4 * HOLD, true);
        assert_eq!(installing.yes(4 * HOLD), Yes::TooEarly);
        assert!(!installing.answered(&yes, None));
        assert!(installing.install(5 * HOLD).is_some());
        // The list of the plugins comes for other reasons, too, and for a folder before this one.
        let earlier = Ask::Plugins(Manage::Install {
            from: Text::new("/f-rom"),
            hash: Text::new("another"),
        });
        for other in [Ask::Plugins(Manage::List), earlier] {
            for why in [None, Some(Text::new("no"))] {
                assert!(!installing.answered(&other, why.as_ref()), "{other:?}");
                assert_eq!(installing.yes(late), Yes::Answered);
                assert_eq!(installing.problem(), None);
            }
        }
        assert!(installing.answered(&yes, None));

        // Another folder is not read yet, and one that cannot be read is no plugin.
        installing.on_screen(5 * HOLD, true);
        installing.arrived(Found::PluginFolder(Ok(Box::new(candidate()))));
        assert_eq!(installing.yes(late), Yes::Unread);
        installing.on_screen(late, true);
        installing.look("/b");
        assert_eq!(installing.install(2 * late), None);
        installing.on_screen(late, true);
        installing.arrived(Found::PluginFolder(Err(Text::new("no"))));
        installing.on_screen(late, true);
        assert_eq!(
            (installing.yes(2 * late), installing.offer()),
            (Yes::Unread, None)
        );
        assert!(installing.paragraphs().is_empty());
    }
}
