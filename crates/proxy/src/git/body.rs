//! The body of one of git's requests, decoded.

use std::io::Write;
use std::mem;

use flate2::write::GzDecoder;
use http_body_util::BodyExt;
use hyper::body::{Buf, Bytes, Incoming};
use hyper::header::{CONTENT_ENCODING, HeaderMap, TRANSFER_ENCODING};

use crate::sole;

pub(super) const BROKEN: &str = "the body of the request is broken";

/// A body comes with a length or in chunks, and is compressed with gzip or not at all. Anything
/// else could have two readings.
pub(super) struct Body {
    incoming: Option<Incoming>,
    /// Keeps what it has decoded until it is taken out: 32 KiB at most for one `write`,
    /// however far the input expands.
    gzip: Option<Box<GzDecoder<Vec<u8>>>>,
    /// Has arrived and is not decoded yet.
    packed: Bytes,
}

impl Body {
    pub(super) fn new(headers: &HeaderMap, incoming: Incoming) -> Result<Self, &'static str> {
        // hyper drops a length next to chunks without a word. The body is the chunks then, and
        // nobody reads these bytes a second time: what goes on is written anew.
        let is_chunked = |value: &[u8]| value.eq_ignore_ascii_case(b"chunked");
        if headers.contains_key(TRANSFER_ENCODING)
            && !sole(headers, TRANSFER_ENCODING.as_str()).is_some_and(is_chunked)
        {
            return Err("the request has a transfer encoding that git does not use");
        }
        let gzip = match sole(headers, CONTENT_ENCODING.as_str()) {
            Some(b"gzip") => Some(Box::new(GzDecoder::new(Vec::new()))),
            None if !headers.contains_key(CONTENT_ENCODING) => None,
            _ => return Err("the request has an encoding that git does not use"),
        };
        Ok(Self {
            incoming: Some(incoming),
            gzip,
            packed: Bytes::new(),
        })
    }

    /// The next piece, which is not empty, or `None` once the whole body was read and its
    /// checksum was right. An error is final.
    pub(super) async fn next(&mut self) -> Result<Option<Bytes>, &'static str> {
        loop {
            if let Some(gzip) = self.gzip.as_mut().filter(|_| !self.packed.is_empty()) {
                let count = gzip.write(&self.packed).map_err(|_| BROKEN)?;
                // The one member has ended, and this is behind it.
                if count == 0 {
                    return Err(BROKEN);
                }
                self.packed.advance(count);
                let piece = mem::take(gzip.get_mut());
                if !piece.is_empty() {
                    return Ok(Some(piece.into()));
                }
                continue;
            }
            let Some(incoming) = &mut self.incoming else {
                return Ok(None);
            };
            let Some(frame) = incoming.frame().await else {
                self.incoming = None;
                let Some(mut gzip) = self.gzip.take() else {
                    return Ok(None);
                };
                gzip.try_finish().map_err(|_| BROKEN)?;
                let last = mem::take(gzip.get_mut());
                return Ok((!last.is_empty()).then(|| last.into()));
            };
            // Trailers are the other kind of frame. git sends none.
            let data = frame.map_err(|_| BROKEN)?.into_data().map_err(|_| BROKEN)?;
            match self.gzip {
                Some(_) => self.packed = data,
                None if data.is_empty() => {}
                None => return Ok(Some(data)),
            }
        }
    }
}
