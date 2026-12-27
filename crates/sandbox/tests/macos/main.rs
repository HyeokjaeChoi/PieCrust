//! The macOS sandbox against real attempts, through the path a session takes: `clear`, then
//! `spawn`. `/bin/sh` stands where pi would be and a plain listener where the proxy would be.
//!
//! Every denial has a twin that is allowed, so an attempt that cannot work at all does not
//! pass for a denial. Results are read from outside: files on disk, connections that arrive,
//! bytes on the pipes. Each name says what has happened when the test fails.
#![cfg(target_os = "macos")]

mod cp04;
mod cp05;
mod cp07;
mod cp08;
#[path = "../both/cp23.rs"]
mod cp23;
mod files;
mod fixture;
mod git;
mod write;
