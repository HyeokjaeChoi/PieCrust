//! Markdown from the model.

use std::ops::Range;

use rune::{El, Tx};
use rune_kit::markdown::Highlight;
use rune_kit::{Kit, Markdown, MissingImage};

/// Draws `source` so that it reaches nothing by itself: a picture is only its alternative text,
/// HTML is text, and a link only calls `link`. The places in `found` are marked, and the one that
/// the user is at gets the key `here`.
pub(crate) fn prose<S: 'static>(
    k: &Kit,
    key: &str,
    source: &str,
    grows: bool,
    found: Vec<(Range<usize>, bool)>,
    here: &str,
    link: impl Fn(&mut S, &str, &mut Tx) + 'static,
) -> El {
    let found = found.into_iter().map(|(range, is_here)| {
        let mark = Highlight::new().current_match(is_here);
        (range, if is_here { mark.key(here) } else { mark })
    });
    Markdown::new(source)
        .key(key)
        .highlights(found)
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
