//! No session is served where there is no sandbox yet.

use std::io;

use piecrust_core::{Event, Session, Turn};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::Instant;

/// Never made on this system.
pub(crate) enum Served {}

impl Served {
    pub(crate) async fn change(&mut self, _session: &watch::Sender<Session>) {
        match *self {}
    }

    pub(crate) fn watched(&self) -> bool {
        match *self {}
    }

    pub(crate) fn alone_until(&self, _turn: Turn) -> Option<Instant> {
        match *self {}
    }

    pub(crate) fn send(&mut self, _events: Vec<Event>, _change: impl FnOnce(Vec<Event>)) {
        match *self {}
    }

    pub(crate) fn keep(&mut self, _session: &Session, _chosen: Option<&str>) {
        match *self {}
    }

    pub(crate) fn choose(&mut self, _model: &str) -> io::Result<()> {
        match *self {}
    }

    pub(crate) fn images(&self) -> Vec<(String, usize)> {
        match *self {}
    }

    pub(crate) fn keep_images(&self, _images: &[(String, usize)]) {
        match *self {}
    }

    pub(crate) fn close(&mut self) {
        match *self {}
    }

    pub(crate) async fn finish(self, _session: Session, _recorded: JoinHandle<()>) {
        match self {}
    }
}
