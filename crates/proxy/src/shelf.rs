//! A place for sign-ins that is all inside the test. Every session that has a clone shares it.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use piecrust_policy::mcp::Address;
use secrecy::{ExposeSecret, SecretString};

use crate::SignIns;

/// How long a test waits for another session.
const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Clone, Default)]
pub struct Shelf(Arc<Inner>);

#[derive(Default)]
struct Inner {
    entries: Mutex<BTreeMap<String, String>>,
    version: AtomicU64,
    /// While it holds, nothing can be written.
    full: AtomicBool,
    /// While it holds, nothing can be deleted.
    stuck: AtomicBool,
    /// While it holds, there is no store at all.
    absent: AtomicBool,
    locked: Mutex<bool>,
    free: Condvar,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shelf {
    /// What is kept for the server at this address.
    pub fn at(&self, address: &str) -> Option<String> {
        lock(&self.0.entries).get(address).cloned()
    }

    /// Puts an entry there as another session does.
    pub fn put(&self, address: &str, entry: &str) {
        lock(&self.0.entries).insert(address.to_owned(), entry.to_owned());
        self.0.version.fetch_add(1, Ordering::SeqCst);
    }

    pub fn is_full(&self, yes: bool) {
        self.0.full.store(yes, Ordering::SeqCst);
    }

    pub fn is_stuck(&self, yes: bool) {
        self.0.stuck.store(yes, Ordering::SeqCst);
    }

    pub fn is_absent(&self, yes: bool) {
        self.0.absent.store(yes, Ordering::SeqCst);
    }
}

struct Locked(Shelf);

impl Drop for Locked {
    fn drop(&mut self) {
        *lock(&self.0.0.locked) = false;
        self.0.0.free.notify_one();
    }
}

impl SignIns for Shelf {
    fn lasts(&self) -> bool {
        !self.0.absent.load(Ordering::SeqCst)
    }

    fn version(&self) -> u64 {
        self.0.version.load(Ordering::SeqCst)
    }

    fn lock(&self) -> Result<Box<dyn Send>, String> {
        let locked = lock(&self.0.locked);
        let waited = self
            .0
            .free
            .wait_timeout_while(locked, PATIENCE, |locked| *locked);
        let (mut locked, waited) = waited.unwrap_or_else(PoisonError::into_inner);
        if waited.timed_out() {
            return Err("somebody else has the lock".to_owned());
        }
        *locked = true;
        Ok(Box::new(Locked(self.clone())))
    }

    fn read(&self, address: &Address) -> Result<Option<SecretString>, String> {
        if !self.lasts() {
            return Ok(None);
        }
        Ok(self.at(&address.to_string()).map(Into::into))
    }

    fn write(&self, address: &Address, entry: &SecretString) -> Result<(), String> {
        if self.0.full.load(Ordering::SeqCst) || !self.lasts() {
            return Err("nothing can be written".to_owned());
        }
        self.put(&address.to_string(), entry.expose_secret());
        Ok(())
    }

    fn forget(&self, address: &Address) -> Result<(), String> {
        if self.0.stuck.load(Ordering::SeqCst) {
            return Err("nothing can be deleted".to_owned());
        }
        lock(&self.0.entries).remove(&address.to_string());
        self.0.version.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}
