//! Cuts a byte stream into lines, at LF only.

/// Bytes in one record. pi repeats images as base64, and one takes up to 6.3 MB.
pub const MAX_LINE: usize = 16 << 20;

/// How much of a skipped line is still shown to the caller.
const START: usize = 64;

pub(crate) enum Line<'a> {
    Whole(&'a [u8]),
    /// Its first bytes. The rest was not stored.
    TooLong {
        start: &'a [u8],
    },
}

#[derive(Debug, Default)]
pub(crate) struct Lines {
    /// The start of a line whose end has not come yet. After it grew too long, [`START`] bytes.
    pending: Vec<u8>,
    skipping: bool,
}

impl Lines {
    pub(crate) fn feed(&mut self, bytes: &[u8], mut on_line: impl FnMut(Line<'_>)) {
        for piece in bytes.split_inclusive(|byte| *byte == b'\n') {
            let (piece, ends) = match piece.strip_suffix(b"\n") {
                Some(piece) => (piece, true),
                None => (piece, false),
            };
            self.add(piece);
            if ends {
                let line = std::mem::take(&mut self.pending);
                on_line(if std::mem::take(&mut self.skipping) {
                    Line::TooLong { start: &line }
                } else {
                    Line::Whole(&line)
                });
            }
        }
    }

    fn add(&mut self, piece: &[u8]) {
        if self.skipping {
            return;
        }
        if piece.len() > MAX_LINE - self.pending.len() {
            self.skipping = true;
            self.pending.extend(piece.iter().take(START));
            self.pending.truncate(START);
            self.pending.shrink_to_fit();
        } else {
            self.pending.extend_from_slice(piece);
        }
    }
}
