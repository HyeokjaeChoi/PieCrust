//! A new terminal of the system: the shell inside gets one end, and this process keeps the other.

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;

use rustix::fs::{Mode, OFlags};
use rustix::io::FdFlags;
use rustix::pty::OpenptFlags;
use rustix::termios::{InputModes, OptionalActions, Winsize};

use crate::os;

/// The end that this process keeps: what the programs write comes out, and keys go in.
#[derive(Debug)]
pub struct Terminal(File);

impl Terminal {
    /// The second value is for [`clear_for_terminal`](crate::clear_for_terminal).
    pub fn open(rows: u16, columns: u16) -> io::Result<(Self, OwnedFd)> {
        let outer = rustix::pty::openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY)?;
        rustix::io::fcntl_setfd(&outer, FdFlags::CLOEXEC)?;
        rustix::pty::grantpt(&outer)?;
        rustix::pty::unlockpt(&outer)?;
        let name = rustix::pty::ptsname(&outer, Vec::new())?;
        let flags = OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC;
        let device = rustix::fs::open(&name, flags, Mode::empty())?;
        // So that one key takes away a whole letter of what was typed, and not a byte of it.
        let mut modes = rustix::termios::tcgetattr(&device)?;
        modes.input_modes.insert(InputModes::IUTF8);
        rustix::termios::tcsetattr(&device, OptionalActions::Now, &modes)?;
        // A program that does not read its keys must not hold up who types them.
        rustix::fs::fcntl_setfl(&outer, OFlags::RDWR | OFlags::NONBLOCK)?;
        let terminal = Self(File::from(outer));
        terminal.resize(rows, columns)?;
        Ok((terminal, device))
    }

    /// Tells the programs of a new size.
    pub fn resize(&self, rows: u16, columns: u16) -> io::Result<()> {
        let size = Winsize {
            ws_row: rows,
            ws_col: columns,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        Ok(rustix::termios::tcsetwinsize(&self.0, size)?)
    }

    /// Waits for what the programs write. 0 once the last of them has let go of the terminal.
    pub fn read(&self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            os::readable([Some(&self.0), None], None)?;
            match (&self.0).read(buffer) {
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) => {}
                // How Linux says it.
                Err(error) if error.raw_os_error() == Some(libc::EIO) => return Ok(0),
                read => return read,
            }
        }
    }

    /// Types as much of this as there is room for, and says how much that was.
    pub fn write(&self, keys: &[u8]) -> io::Result<usize> {
        match (&self.0).write(keys) {
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(0),
            written => written,
        }
    }
}
