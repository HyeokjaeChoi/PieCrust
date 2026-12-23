//! Markdown from the model.

use rune::{El, Tx};
use rune_kit::{Kit, Markdown, MissingImage};

/// Draws `source` so that it reaches nothing by itself: a picture is only its alternative text,
/// HTML is text, and a link only calls `link`.
pub(crate) fn prose<S: 'static>(
    k: &Kit,
    key: &str,
    source: &str,
    grows: bool,
    link: impl Fn(&mut S, &str, &mut Tx) + 'static,
) -> El {
    Markdown::new(source)
        .key(key)
        .streaming(grows)
        // The text itself is the news. Nothing else moves while it arrives.
        .streaming_motion(false)
        .windowed(true)
        .selectable(true)
        .html_as_text(true)
        .wrap_code(true)
        .wrap_anywhere(true)
        .missing_image(MissingImage::AltText)
        // Its menu would open the address without asking.
        .link_menu(false)
        .on_link_tx(link)
        .on_link_key(())
        .build(k)
        // A part of the whole conversation, so that a selection goes on into the next message.
        .selection_group(false)
        .w_full()
}
