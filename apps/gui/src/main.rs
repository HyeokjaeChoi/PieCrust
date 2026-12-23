#![forbid(unsafe_code)]

use std::io::{self, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        let version = writeln!(io::stdout(), "piecrust-gui {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::from(u8::from(version.is_err()));
    }
    // M2a brings the client that finds or starts a session process and gives `run` its link.
    let _printed = writeln!(
        io::stderr(),
        "아직 세션 프로세스에 연결할 수 없습니다. 화면만 보려면: \
         cargo run -p piecrust-gui --example gui-replay"
    );
    ExitCode::FAILURE
}
