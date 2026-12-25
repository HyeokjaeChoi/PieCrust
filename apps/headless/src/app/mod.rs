//! What `piecrust -p` does.

mod run;

use std::ffi::OsString;
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::shared::args::{self, Args, Schedule, USAGE};
use crate::shared::schedule::{Job, Written};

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
    // Without the `.` of `--out .`.
    let at = wanted
        .out
        .as_ref()
        .map(|out| folder.join(out).components().collect::<PathBuf>());
    let Written { files, how } = if wanted.systemd {
        job.systemd(at.as_deref())?
    } else {
        let home = std::env::home_dir().ok_or("이 사용자에게 홈 폴더가 없습니다")?;
        job.launchd(&home, at.as_deref())?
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
                    drop(writeln!(io::stderr(), "아래 내용을 {name} 로 저장하세요."));
                }
                out.write_all(content.as_bytes()).map_err(error)?;
            }
        }
    }
    out.flush().map_err(error)?;
    if at.is_none() && files.len() > 1 {
        drop(writeln!(
            io::stderr(),
            "파일로 받으려면 --out <폴더> 를 붙이세요."
        ));
    }
    drop(writeln!(
        io::stderr(),
        "아직 아무것도 설치하지 않았습니다.\n{how}"
    ));
    Ok(())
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
