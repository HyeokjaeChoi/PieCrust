//! What every page may use.

pub(crate) mod kit;
pub(crate) mod link;

use kit::Tx;
use link::Command;

/// How a page reaches its part of the app's state, and the app around it. A page cannot name the
/// app, which is a layer above it.
pub(crate) struct Port<S: 'static, P: 'static> {
    pub(crate) get: fn(&S) -> &P,
    pub(crate) get_mut: fn(&mut S) -> &mut P,
    pub(crate) ask: fn(&mut S, Request, &mut Tx),
}

impl<S, P> Clone for Port<S, P> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S, P> Copy for Port<S, P> {}

/// What a page wants from the app.
pub(crate) enum Request {
    Send(Command),
    /// Show the address, and open it only if the user says so.
    OpenLink(String),
    /// Back to the conversation.
    Leave,
}
