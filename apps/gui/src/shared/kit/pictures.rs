//! Small pictures of the images that the user attached, and the picture that the browser of the
//! session process takes of a page. Nothing else is ever decoded: not what the model, a tool or a
//! page names.

use std::cell::{OnceCell, RefCell};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use rune::{
    ImageCache, ImageLimits, RasterFormat, SurfaceFit, Waker, el, probe_raster_with_format,
    raster_rgba_contain,
};

use super::theme;

/// A file that claims more is not decoded.
const MOST_SIDE: u32 = 16 << 10;
const MOST_PIXELS: u64 = 40_000_000;
/// What decoding one file may take on the way. Without this an interlaced file of 155 KB takes
/// 240 MB. One that needs more has no picture.
const MOST_DECODE: u64 = 64 << 20;
/// A camera's photo is larger than that, as a JPEG, which takes three bytes for a pixel.
const MOST_DECODE_JPEG: u64 = 3 * MOST_PIXELS;

/// The longest side of the picture of a page. Its page has at most 3000 points, and twice as many
/// pixels would be more than any screen shows.
const MOST_PAGE_SIDE: u32 = 4096;

/// Width, height and the pixels, as `Pixels` takes them.
pub(crate) type Raw = (u32, u32, Vec<u8>);

/// Reads a JPEG of at most [`MOST_PAGE_SIDE`] a side. The caller has looked at the bytes that it
/// is one, and this is not for the thread of the window.
pub(crate) fn page_picture(jpeg: &[u8]) -> Option<Raw> {
    let side = u64::from(MOST_PAGE_SIDE);
    let limits = ImageLimits::new()
        .with_max_source_side(MOST_PAGE_SIDE)
        .with_max_source_pixels(side * side)
        .with_first_frame_only(true);
    raster_rgba_contain(jpeg, MOST_PAGE_SIDE, MOST_PAGE_SIDE, limits).ok()
}

struct Slot {
    bytes: Arc<[u8]>,
    limits: ImageLimits,
    /// Empty until its turn has come.
    image: OnceCell<rune::Image>,
}

/// The small picture of one file, which may not be there yet.
#[derive(Clone)]
pub(crate) struct Picture(Rc<Slot>);

impl Picture {
    /// Whether decoding it has come to an end.
    fn is_done(&self) -> bool {
        let image = self.0.image.get();
        image.is_some_and(|image| image.is_ready() || image.error().is_some())
    }

    /// Waits for the decoder. Only for one whose turn has come.
    #[cfg(test)]
    pub(crate) fn wait(&self) -> Result<(), String> {
        let image = self.0.image.get().expect("its turn has come");
        image.wait().map(drop).map_err(ToString::to_string)
    }

    #[cfg(test)]
    pub(crate) fn has_begun(&self) -> bool {
        self.0.image.get().is_some()
    }
}

/// Decodes them on the threads of the toolkit, off this one, and one at a time: eight JPEGs at
/// once took about 500 MB.
pub(crate) struct Pictures {
    cache: ImageCache,
    /// Those that somebody may still hold.
    held: RefCell<Vec<Weak<Slot>>>,
    /// Those whose turn has not come, in the order in which they were asked for.
    waiting: RefCell<VecDeque<Weak<Slot>>>,
    /// The one that is being decoded. Held until it is done, whoever else lets go of it.
    now: RefCell<Option<Picture>>,
}

impl Pictures {
    pub(crate) fn new(waker: Waker) -> Self {
        Self {
            cache: ImageCache::new(waker),
            held: RefCell::default(),
            waiting: RefCell::default(),
            now: RefCell::default(),
        }
    }

    /// `None` for what is no image, or too large for one. A file that breaks further on never
    /// gets a picture.
    pub(crate) fn of(&self, bytes: &Arc<[u8]>) -> Option<Picture> {
        let found = {
            let mut held = self.held.borrow_mut();
            held.retain(|slot| slot.strong_count() > 0);
            let mut live = held.iter().filter_map(Weak::upgrade);
            live.find(|slot| Arc::ptr_eq(&slot.bytes, bytes) || slot.bytes == *bytes)
        };
        if let Some(slot) = found {
            return Some(Picture(slot));
        }
        let limits = ImageLimits::new()
            .with_max_source_side(MOST_SIDE)
            .with_max_source_pixels(MOST_PIXELS)
            .with_first_frame_only(true)
            .with_mips(false);
        // This reads the header only.
        let (_, format) = probe_raster_with_format(bytes, limits).ok()?;
        let most = match format {
            RasterFormat::Jpeg => MOST_DECODE_JPEG,
            _ => MOST_DECODE,
        };
        let slot = Rc::new(Slot {
            bytes: Arc::clone(bytes),
            // Not for the look at the header above, which would count four bytes for each pixel.
            limits: limits.with_max_source_alloc(most),
            image: OnceCell::new(),
        });
        self.held.borrow_mut().push(Rc::downgrade(&slot));
        self.waiting.borrow_mut().push_back(Rc::downgrade(&slot));
        self.advance();
        Some(Picture(slot))
    }

    /// Call it with every turn of the window: the next one begins when the one before is done.
    /// Returns whether a picture has come.
    pub(crate) fn advance(&self) -> bool {
        let mut now = self.now.borrow_mut();
        let mut came = false;
        if now.as_ref().is_some_and(Picture::is_done) {
            *now = None;
            came = true;
        }
        while now.is_none() {
            let Some(next) = self.waiting.borrow_mut().pop_front() else {
                break;
            };
            // One that nobody holds any more is never begun.
            let Some(slot) = next.upgrade() else {
                continue;
            };
            let side = theme::THUMBNAIL;
            let image = self.cache.load_resized_with_limits(
                Arc::clone(&slot.bytes),
                [side, side],
                2.0,
                SurfaceFit::Fill,
                slot.limits,
            );
            drop(slot.image.set(image));
            *now = Some(Picture(slot));
        }
        came
    }
}

/// The small picture, or nothing where there is none (yet).
pub(crate) fn thumbnail(picture: &Picture) -> Option<rune::El> {
    let image = picture.0.image.get()?;
    (image.is_ready() && image.error().is_none()).then(|| {
        el().size(theme::THUMBNAIL, theme::THUMBNAIL)
            .radius(theme::THUMBNAIL_ROUND)
            .pixels_fit(image.pixels(), SurfaceFit::Fill)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture that takes the decoder a while.
    fn large(shade: u8) -> Arc<[u8]> {
        let side = 3000;
        let pixels: Vec<u8> = (0..side * side * 4)
            .map(|at| (at % 251) as u8 ^ shade)
            .collect();
        rune::encode_png_rgba8(side, side, &pixels).unwrap().into()
    }

    #[test]
    fn cp10_gui_two_pictures_are_decoded_at_once_or_one_that_nobody_wants() {
        let pictures = Pictures::new(Arc::new(|| {}));
        let [one, two, three] = [1, 2, 3].map(large);
        let first = pictures.of(&one).unwrap();
        assert!(first.has_begun());
        // Taken off and added again while it is decoded: it is the same one.
        drop(first);
        let first = pictures.of(&one).unwrap();
        assert!(first.has_begun());
        let second = pictures.of(&two).unwrap();
        assert!(!second.has_begun(), "two at once");
        // One that nobody holds any more is never begun.
        drop(second);
        let third = pictures.of(&three).unwrap();
        assert!(!third.has_begun(), "two at once");
        first.wait().unwrap();
        assert!(pictures.advance());
        assert!(third.has_begun(), "the one that was dropped took its turn");
        third.wait().unwrap();
        // The same bytes are decoded once as long as a picture of them is held.
        assert!(pictures.of(&Arc::from(&three[..])).unwrap().has_begun());
    }
}
