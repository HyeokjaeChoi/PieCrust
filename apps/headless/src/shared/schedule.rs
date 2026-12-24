//! The files with which the system of the user runs a prompt at its times. PieCrust has no
//! scheduler and installs nothing.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;

use crate::shared::args::When;

/// One scheduled run.
pub(crate) struct Job<'a> {
    pub(crate) program: &'a str,
    pub(crate) folder: &'a str,
    /// What follows the program.
    pub(crate) arguments: &'a [String],
    pub(crate) when: When,
}

#[derive(Debug)]
pub(crate) struct Written {
    /// The name of each file and what is in it.
    pub(crate) files: Vec<(String, String)>,
    /// How to load and to remove it, for files that lie in `folder`.
    pub(crate) how: String,
}

impl Job<'_> {
    /// The same job has the same name, another one another: two do not overwrite each other.
    fn name(&self) -> String {
        let mut hasher = DefaultHasher::new();
        (self.folder, self.arguments).hash(&mut hasher);
        match self.when {
            When::Daily { hour, minute } => (hour, minute).hash(&mut hasher),
            When::Every(seconds) => seconds.hash(&mut hasher),
        }
        format!("piecrust-{:08x}", hasher.finish() >> 32)
    }

    pub(crate) fn launchd(&self, home: &Path, at: Option<&Path>) -> Result<Written, String> {
        let name = self.name();
        let words = std::iter::once(self.program).chain(self.arguments.iter().map(String::as_str));
        let arguments = words
            .map(|word| Ok(format!("    <string>{}</string>\n", xml(word)?)))
            .collect::<Result<String, String>>()?;
        let when = match self.when {
            When::Daily { hour, minute } => format!(
                "  <key>StartCalendarInterval</key>\n  <dict>\n    <key>Hour</key><integer>{hour}\
                 </integer>\n    <key>Minute</key><integer>{minute}</integer>\n  </dict>\n"
            ),
            When::Every(seconds) => {
                format!("  <key>StartInterval</key><integer>{seconds}</integer>\n")
            }
        };
        let log = home.join("Library/Logs").join(format!("{name}.log"));
        let log = xml(&log.display().to_string())?;
        let folder = xml(self.folder)?;
        let plist = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \
             \"-//Apple//DTD PLIST 1.0//EN\" \
             \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  \
             <key>Label</key><string>{name}</string>\n  <key>ProgramArguments</key>\n  <array>\n\
             {arguments}  </array>\n  <key>WorkingDirectory</key><string>{folder}</string>\n\
             {when}  <key>StandardOutPath</key><string>{log}</string>\n  \
             <key>StandardErrorPath</key><string>{log}</string>\n</dict>\n</plist>\n"
        );
        let file = format!("{name}.plist");
        let here = at.map_or_else(|| file.clone().into(), |at| at.join(&file));
        let here = shell(&here.display().to_string());
        let how = format!(
            "켜기:\n  cp {here} ~/Library/LaunchAgents/\n  \
             launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/{file}\n\
             지우기:\n  launchctl bootout gui/$(id -u)/{name}\n  rm ~/Library/LaunchAgents/{file}\n\
             출력: ~/Library/Logs/{name}.log"
        );
        Ok(Written {
            files: vec![(file, plist)],
            how,
        })
    }

    pub(crate) fn systemd(&self, at: Option<&Path>) -> Result<Written, String> {
        let name = self.name();
        // A line break would begin a new setting, and a `\` at the end would take in the next one.
        let folder = self.folder;
        if folder.contains(char::is_control) || folder.ends_with(['\\', ' ']) {
            return Err(format!(
                "{folder:?}: 이 폴더 이름은 systemd 파일에 쓸 수 없습니다"
            ));
        }
        let folder = folder.replace('%', "%%");
        let words = std::iter::once(self.program).chain(self.arguments.iter().map(String::as_str));
        let mut command = String::new();
        for word in words {
            command.push_str(" \"");
            for c in word.chars() {
                match c {
                    '\\' => command.push_str("\\\\"),
                    '"' => command.push_str("\\\""),
                    '\n' => command.push_str("\\n"),
                    '\t' => command.push_str("\\t"),
                    // Specifiers and variables of systemd.
                    '%' => command.push_str("%%"),
                    '$' => command.push_str("$$"),
                    _ if c.is_control() => {
                        return Err("글에 제어 문자가 있어 예약할 수 없습니다".to_owned());
                    }
                    _ => command.push(c),
                }
            }
            command.push('"');
        }
        let command = command.trim_start();
        let service = format!(
            "[Unit]\nDescription=PieCrust {name}\n\n[Service]\nType=oneshot\n\
             WorkingDirectory={folder}\nExecStart={command}\n"
        );
        let when = match self.when {
            When::Daily { hour, minute } => {
                format!("OnCalendar=*-*-* {hour:02}:{minute:02}:00\nPersistent=true\n")
            }
            When::Every(seconds) => {
                format!("OnActiveSec={seconds}s\nOnUnitActiveSec={seconds}s\n")
            }
        };
        let timer = format!(
            "[Unit]\nDescription=PieCrust {name}\n\n[Timer]\n{when}\n[Install]\n\
             WantedBy=timers.target\n"
        );
        let files = vec![
            (format!("{name}.service"), service),
            (format!("{name}.timer"), timer),
        ];
        let from = at.map_or_else(|| ".".into(), Path::to_path_buf);
        let from = shell(&from.display().to_string());
        let units = "~/.config/systemd/user";
        let how = format!(
            "켜기:\n  mkdir -p {units}\n  cp {from}/{name}.service {from}/{name}.timer {units}/\n  \
             systemctl --user daemon-reload\n  systemctl --user enable --now {name}.timer\n\
             지우기:\n  systemctl --user disable --now {name}.timer\n  \
             rm {units}/{name}.service {units}/{name}.timer\n  systemctl --user daemon-reload\n\
             출력: journalctl --user -u {name}\n\
             로그인하지 않아도 돌리려면 loginctl enable-linger. WSL2는 systemd를 켜야 하고 WSL이 \
             도는 동안만 돕니다"
        );
        Ok(Written { files, how })
    }
}

/// Text in an element. XML 1.0 has no way to write most control characters.
fn xml(text: &str) -> Result<String, String> {
    if text
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err("글이나 경로에 제어 문자가 있어 예약할 수 없습니다".to_owned());
    }
    let text = text.replace('&', "&amp;");
    Ok(text.replace('<', "&lt;").replace('>', "&gt;"))
}

/// One word of a command line that the user copies.
fn shell(word: &str) -> String {
    format!("'{}'", word.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cp12_scheduled_run_is_not_the_prompt_and_folder_that_were_named() {
        let prompt = "a \"b\" \\ $HOME %h\n[Service]\nExecStart=/bin/x </string>&";
        let arguments = ["-p".to_owned(), prompt.to_owned()];
        let job = Job {
            program: "/opt/pie crust/piecrust",
            folder: "/work/100%",
            arguments: &arguments,
            when: When::Daily { hour: 9, minute: 5 },
        };
        let unit = job.systemd(None).unwrap();
        let service = &unit.files[0].1;
        // The prompt stays one word on one line, whatever it holds.
        assert!(service.ends_with(
            "WorkingDirectory=/work/100%%\nExecStart=\"/opt/pie crust/piecrust\" \"-p\" \
             \"a \\\"b\\\" \\\\ $$HOME %%h\\n[Service]\\nExecStart=/bin/x </string>&\"\n"
        ));
        assert!(unit.files[1].1.contains("OnCalendar=*-*-* 09:05:00"));
        let plist = job.launchd(Path::new("/home/u"), None).unwrap();
        let plist = &plist.files[0].1;
        assert!(plist.contains("ExecStart=/bin/x &lt;/string&gt;&amp;</string>"));
        assert_eq!(plist.matches("</string>").count(), 7);
        // Another prompt is another job.
        let other = ["-p".to_owned(), "c".to_owned()];
        let other = Job {
            arguments: &other,
            ..job
        };
        assert_ne!(other.systemd(None).unwrap().files[0].0, unit.files[0].0);
        for folder in ["/a\nExecStart=x", "/a\\"] {
            assert!(
                Job {
                    folder,
                    ..job_of(&arguments)
                }
                .systemd(None)
                .is_err()
            );
        }
        let control = ["-p".to_owned(), "\u{1b}".to_owned()];
        assert!(job_of(&control).systemd(None).is_err());
        assert!(job_of(&control).launchd(Path::new("/h"), None).is_err());
    }

    fn job_of(arguments: &[String]) -> Job<'_> {
        Job {
            program: "/p",
            folder: "/f",
            arguments,
            when: When::Every(60),
        }
    }
}
