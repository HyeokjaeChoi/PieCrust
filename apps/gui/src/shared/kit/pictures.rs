//! Small pictures of the images that the user attached, and the picture that the browser of the
//! session process takes of a page. Nothing else is ever decoded: not what the model, a tool or a
//! page names.

use std::sync::Arc;

use rune::{
    ImageCache, ImageLimits, RasterFormat, SurfaceFit, Waker, el, probe_raster_with_format,
    raster_rgba_contain,
};

use super::theme;

pub(crate) use rune::Image as Picture;

/// A file that claims more is not decoded.
const MOST_SIDE: u32 = 16 << 10;
const MOST_PIXELS: u64 = 40_000_000;
/// What decoding one file may take on the way. Eight are decoded at once, and without this eight
/// interlaced files of 155 KB take 1.9 GB. One that needs more has no picture.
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

/// Decodes them on the threads of the toolkit, off this one.
pub(crate) struct Pictures(ImageCache);

impl Pictures {
    pub(crate) fn new(waker: Waker) -> Self {
        Self(ImageCache::new(waker))
    }

    /// `None` for what is no image, or too large for one. A file that breaks further on shows in
    /// [`Picture::error`].
    pub(crate) fn of(&self, bytes: &Arc<[u8]>) -> Option<Picture> {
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
        let side = theme::THUMBNAIL;
        let picture = self.0.load_resized_with_limits(
            bytes.clone(),
            [side, side],
            2.0,
            SurfaceFit::Fill,
            // Not for the look at the header above, which would count four bytes for each pixel.
            limits.with_max_source_alloc(most),
        );
        Some(picture)
    }
}

/// The small picture, or nothing where the file could not be read.
pub(crate) fn thumbnail(picture: &Picture) -> Option<rune::El> {
    picture.error().is_none().then(|| {
        el().size(theme::THUMBNAIL, theme::THUMBNAIL)
            .radius(theme::THUMBNAIL_ROUND)
            .pixels_fit(picture.pixels(), SurfaceFit::Fill)
    })
}
