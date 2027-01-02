//! The conversation: what was said and done, what is going on, and the input.

mod aim;
mod call;
mod find;
mod harness;
mod model;
mod ui;

pub(crate) use model::Chat;
pub(crate) use ui::{
    Around, branch, focus, focus_on_way, has_no_input, headed, scroll, scroll_to_end, view,
};
