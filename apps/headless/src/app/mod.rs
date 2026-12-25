//! What `piecrust -p` does.

mod run;

use std::ffi::OsString;
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

use piecrust_client::attach;

use crate::shared::args::{self, Args, Schedule, USAGE};
use crate::shared::schedule::{Job, Put, Written};

/// Wrong arguments. The other codes are those of a run.
const WRONG: u8 = 2;
/// Bytes of a prompt that are read from stdin. The session takes less and says so.
const MAX_STDIN: u64 = 1 << 20;

/// `piecrust` with these arguments, one of which is `-p`.
pub fn run(arguments: &[OsString]) -> ExitCode {
    let args = match args::read(arguments) {
        Ok(args) => args,
        Err(problem) => return wrong(&format!("{problem}\n\n{USAGE}")),
    };
    let prompt = match prompt(&args) {
        Ok(prompt) => prompt,
        Err(problem) => return wrong(&problem),
    };
    match &args.schedule {
        Some(wanted) => match schedule(&args, wanted, &prompt) {
            Ok(()) => ExitCode::SUCCESS,
            Err(problem) => wrong(&problem),
        },
        None => run::run(args, prompt),
    }
}

fn wrong(problem: &str) -> ExitCode {
    drop(writeln!(io::stderr(), "{problem}"));
    ExitCode::from(WRONG)
}

fn prompt(args: &Args) -> Result<String, String> {
    let prompt = match &args.prompt {
        Some(prompt) => prompt.clone(),
        None if io::stdin().is_terminal() => return Err("-p 뒤에 글이 없습니다".to_owned()),
        None => {
            let mut prompt = String::new();
            let read = io::stdin().take(MAX_STDIN).read_to_string(&mut prompt);
            read.map_err(|error| format!("표준 입력을 읽지 못했습니다: {error}"))?;
            prompt
        }
    };
    if prompt.trim().is_empty() {
        return Err("글이 비어 있습니다".to_owned());
    }
    Ok(prompt)
}

fn schedule(args: &Args, wanted: &Schedule, prompt: &str) -> Result<(), String> {
    let error = |error: io::Error| error.to_string();
    let folder = piecrust_client::here().ok_or(run::NOT_HERE)?;
    let program = std::env::current_exe().map_err(error)?;
    let utf8 = |path: &Path| {
        let path = path.to_str().map(str::to_owned);
        path.ok_or_else(|| "경로가 UTF-8이 아닙니다".to_owned())
    };
    let (program, folder_name) = (utf8(&program)?, utf8(&folder)?);
    #[expect(clippy::disallowed_methods, reason = "writes it into the file")]
    let path = std::env::var_os("PATH").unwrap_or_default();
    let path = utf8(Path::new(&path))?;
    let mut arguments = vec!["-p".to_owned(), prompt.to_owned()];
    arguments.extend(args.carried.iter().cloned());
    let job = Job {
        program: &program,
        folder: &folder_name,
        path: &path,
        arguments: &arguments,
        when: wanted.when,
    };
    let home = std::env::home_dir().ok_or("이 사용자에게 홈 폴더가 없습니다")?;
    let at = wanted.out.as_deref().map(|out| under(&folder, out));
    // What the sandbox can change here later runs outside it, at the next time of the schedule.
    if let Some(at) = &at
        && attach::reached_from_inside(at, &home, &folder)?
    {
        return Err(format!(
            "{}: 샌드박스 안의 코드가 쓸 수 있는 곳이라 예약 파일을 두지 않습니다. 안에서 바꾼 \
             파일을 켜면 샌드박스 밖에서 승인 없이 돕니다. 작업 폴더 밖의 폴더를 --out 으로 \
             주세요",
            at.display()
        ));
    }
    // Where launchd and systemd read the files of this user.
    let own = home.join(if wanted.systemd {
        ".config/systemd/user"
    } else {
        "Library/LaunchAgents"
    });
    let put = match &at {
        None => Put::Printed,
        Some(at) if attach::same_folder(at, &own) => Put::Installed,
        Some(at) => Put::Written(at),
    };
    let Written { files, how } = if wanted.systemd {
        job.systemd(put)?
    } else {
        job.launchd(&home, put)?
    };
    let mut out = io::stdout().lock();
    for (name, content) in &files {
        match &at {
            Some(at) => {
                let path = at.join(name);
                write_new(&path, content).map_err(|why| format!("{}: {why}", path.display()))?;
                drop(writeln!(io::stderr(), "썼습니다: {}", path.display()));
            }
            None => {
                if files.len() > 1 {
                    writeln!(out, "# ---- {name}").map_err(error)?;
                } else {
                    let to = format!("~/Library/LaunchAgents/{name}");
                    drop(writeln!(io::stderr(), "아래 내용을 {to} 로 저장하세요."));
                }
                out.write_all(content.as_bytes()).map_err(error)?;
            }
        }
    }
    out.flush().map_err(error)?;
    let state = match put {
        Put::Installed if wanted.systemd => "파일을 넣었고 아직 켜지 않았습니다.",
        Put::Installed => "파일을 넣었습니다. 지금 켜지 않아도 다음 로그인부터 launchd가 돌립니다.",
        Put::Printed | Put::Written(_) => "아직 아무것도 설치하지 않았습니다.",
    };
    drop(writeln!(io::stderr(), "{state}\n{how}"));
    Ok(())
}

/// `--out` as the shell means it. The folder of a shell has no link in it, so a `..` that leaves
/// it leaves what stands there, and the way does not lead through the folder.
fn under(folder: &Path, out: &Path) -> PathBuf {
    let mut at = folder.to_path_buf();
    let mut leaving = true;
    for part in out.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir if leaving => {
                at.pop();
            }
            part => {
                leaving = false;
                at.push(part);
            }
        }
    }
    at
}

/// Never over a file that is there.
#[expect(
    clippy::disallowed_types,
    reason = "writes the files that the user asked for, where they asked"
)]
fn write_new(path: &Path, content: &str) -> io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    let mut file = options.write(true).create_new(true).open(path)?;
    file.write_all(content.as_bytes())
}
