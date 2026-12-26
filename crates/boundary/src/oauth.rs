//! Where sign-ins at MCP servers are kept for all sessions of the user (ADR 0014): in the system's
//! credential store, and nowhere else. Beside it lies one file without a secret, whose lock lets
//! one session at a time change something, and whose length tells the others that it did.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use piecrust_policy::mcp::Address;
use piecrust_proxy::SignIns;
use secrecy::SecretString;

use crate::start::{O_NOFOLLOW, own_directory};

/// In [`Places::kept`](piecrust_protocol::Places::kept).
const LOCK: &str = "oauth.lock";
/// How often another session is waited for, and how long each time. A refresh takes ten seconds at
/// the most, but the system may be asking the user something there.
const TRIES: u32 = 300;
const TRY_AGAIN: Duration = Duration::from_millis(100);

/// The credential store of a system. No error has a part of a secret in it.
pub(crate) trait Vault: Send + Sync {
    /// Whether there is one at all.
    fn lasts(&self) -> bool;
    fn read(&self, account: &str) -> Result<Option<SecretString>, String>;
    fn write(&self, account: &str, secret: &SecretString) -> Result<(), String>;
    /// Without an entry there is nothing to do.
    fn forget(&self, account: &str) -> Result<(), String>;
}

struct Kept<V> {
    vault: V,
    directory: PathBuf,
}

/// The user's sign-ins, in the credential store. `kept` is the directory that all sessions of the
/// user share. Only the proxy of a session gets this.
#[cfg(target_os = "macos")]
pub fn sign_ins(kept: &Path) -> Arc<dyn SignIns> {
    of(crate::start::Keychain, kept)
}

/// The user's sign-ins, in the Secret Service. `kept` is the directory that all sessions of the
/// user share. Only the proxy of a session gets this.
#[cfg(target_os = "linux")]
pub fn sign_ins(kept: &Path) -> Arc<dyn SignIns> {
    of(crate::secret::SecretService::new(), kept)
}

fn of(vault: impl Vault + 'static, kept: &Path) -> Arc<dyn SignIns> {
    let directory = kept.to_owned();
    Arc::new(Kept { vault, directory })
}

/// The whole address is in the name, so nothing goes elsewhere after the user has changed it.
fn account(address: &Address) -> String {
    format!("mcp-oauth {address}")
}

impl<V: Vault> Kept<V> {
    fn file(&self) -> Result<File, String> {
        own_directory(&self.directory).map_err(|refusal| refusal.to_string())?;
        let file = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .custom_flags(O_NOFOLLOW)
            .open(self.directory.join(LOCK));
        file.map_err(|error| error.to_string())
    }

    /// Does what changes the store, and lets the other sessions know. Before it too: if this
    /// process dies in between, they look once too often.
    fn change(&self, change: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        let mut file = self.file()?;
        let mut tell = || file.write_all(b".").map_err(|error| error.to_string());
        tell()?;
        let changed = change();
        tell()?;
        changed
    }
}

impl<V: Vault> SignIns for Kept<V> {
    fn lasts(&self) -> bool {
        self.vault.lasts()
    }

    fn version(&self) -> u64 {
        let file = std::fs::symlink_metadata(self.directory.join(LOCK));
        file.map_or(0, |file| file.len())
    }

    fn lock(&self) -> Result<Box<dyn Send>, String> {
        let file = self.file()?;
        let (_nobody, waits) = mpsc::sync_channel::<()>(0);
        for _ in 0..TRIES {
            match file.try_lock() {
                Ok(()) => return Ok(Box::new(file)),
                Err(TryLockError::WouldBlock) => drop(waits.recv_timeout(TRY_AGAIN)),
                Err(TryLockError::Error(error)) => return Err(error.to_string()),
            }
        }
        Err("another session has the lock".to_owned())
    }

    fn read(&self, address: &Address) -> Result<Option<SecretString>, String> {
        self.vault.read(&account(address))
    }

    fn write(&self, address: &Address, entry: &SecretString) -> Result<(), String> {
        self.change(|| self.vault.write(&account(address), entry))
    }

    fn forget(&self, address: &Address) -> Result<(), String> {
        self.change(|| self.vault.forget(&account(address)))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;
    use std::hash::{BuildHasher, RandomState};
    use std::os::unix::fs::{MetadataExt, symlink};
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::thread;

    use piecrust_policy::makers::MAKERS;
    use piecrust_policy::mcp::Address;
    use secrecy::{ExposeSecret, SecretString};

    use super::{LOCK, Vault, account, of};
    use crate::GIT_ACCOUNT;
    use crate::mcp::mcp_account;

    type Tried<T = ()> = Result<T, Box<dyn std::error::Error>>;

    /// Stands for the credential store: no test asks the real one.
    #[derive(Clone, Default)]
    struct Memory(Arc<Mutex<BTreeMap<String, String>>>);

    impl Vault for Memory {
        fn lasts(&self) -> bool {
            true
        }

        fn read(&self, account: &str) -> Result<Option<SecretString>, String> {
            let found = self.0.lock().unwrap().get(account).cloned();
            Ok(found.map(Into::into))
        }

        fn write(&self, account: &str, secret: &SecretString) -> Result<(), String> {
            let secret = secret.expose_secret().to_owned();
            self.0.lock().unwrap().insert(account.to_owned(), secret);
            Ok(())
        }

        fn forget(&self, account: &str) -> Result<(), String> {
            self.0.lock().unwrap().remove(account);
            Ok(())
        }
    }

    /// A home of nobody.
    struct Home(PathBuf);

    impl Home {
        fn new() -> Self {
            let name = format!("pc-{:016x}", RandomState::new().hash_one(0_u8));
            Self(std::env::temp_dir().join(name))
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            drop(fs::remove_dir_all(&self.0));
        }
    }

    /// Each session has a store of its own, over the same vault and directory.
    #[test]
    fn cp22_session_does_not_hear_of_a_change_by_another() -> Tried {
        let (home, vault) = (Home::new(), Memory::default());
        let (one, two) = (of(vault.clone(), &home.0), of(vault.clone(), &home.0));
        let address = Address::parse("https://a.example/mcp").ok_or("address")?;
        assert_eq!(two.version(), 0);
        assert!(two.read(&address)?.is_none());

        let mut before = two.version();
        let mut has_changed = || {
            let now = two.version();
            std::mem::replace(&mut before, now) != now
        };
        assert!(!has_changed());
        one.write(&address, &"REFRESH-MARKER".into())?;
        assert!(has_changed());
        let read = two.read(&address)?.ok_or("it is not there")?;
        assert_eq!(read.expose_secret(), "REFRESH-MARKER");
        assert!(!has_changed());
        one.forget(&address)?;
        assert!(has_changed());
        assert!(two.read(&address)?.is_none());

        // The name of the entry, and a file that says nothing.
        one.write(&address, &"REFRESH-MARKER".into())?;
        let names: Vec<_> = vault.0.lock().unwrap().keys().cloned().collect();
        assert_eq!(names, ["mcp-oauth https://a.example/mcp"]);
        let file = home.0.join(LOCK);
        assert_eq!(fs::read_to_string(&file)?.trim_matches('.'), "");
        assert_eq!(fs::metadata(&file)?.mode() & 0o777, 0o600);
        assert_eq!(fs::read_dir(&home.0)?.count(), 1);
        Ok(())
    }

    /// The store has one place for all secrets of the user, and only the name keeps them apart.
    #[test]
    fn cp06_two_secrets_have_one_name_in_the_store() -> Tried {
        let (home, vault) = (Home::new(), Memory::default());
        let mut names: Vec<String> = MAKERS.iter().map(|maker| maker.account()).collect();
        names.push(GIT_ACCOUNT.to_owned());
        assert!(names.iter().all(|name| !name.contains(' ')), "{names:?}");
        // Servers of the user that look most like them.
        let mut addresses = vec!["https://a.example/mcp".to_owned()];
        for maker in MAKERS {
            addresses.push(format!("https://{}/{}", maker.host, maker.account()));
        }
        let parsed = addresses.iter().map(|address| Address::parse(address));
        let addresses: Vec<_> = parsed.collect::<Option<_>>().ok_or("address")?;
        for address in &addresses {
            assert_eq!(account(address), format!("mcp-oauth {address}"));
            assert_eq!(mcp_account(address), format!("mcp {address}"));
            names.push(mcp_account(address));
        }
        for name in &names {
            vault.write(name, &format!("MARKER of {name}").into())?;
        }
        assert_eq!(vault.0.lock().unwrap().len(), names.len());

        // A sign-in finds, changes and deletes nothing but its own.
        let sign_ins = of(vault.clone(), &home.0);
        for address in &addresses {
            assert!(sign_ins.read(address)?.is_none());
            sign_ins.write(address, &"REFRESH-MARKER".into())?;
            sign_ins.forget(address)?;
        }
        for name in &names {
            let kept = vault.read(name)?.ok_or("it is gone")?;
            assert_eq!(kept.expose_secret(), format!("MARKER of {name}"));
        }
        assert_eq!(vault.0.lock().unwrap().len(), names.len());
        Ok(())
    }

    /// What happens under the lock happens in one session at a time.
    #[test]
    fn cp22_two_sessions_have_the_lock_at_once() -> Tried {
        let (home, vault) = (Home::new(), Memory::default());
        let address = Address::parse("https://a.example/mcp").ok_or("address")?;
        of(vault.clone(), &home.0).write(&address, &"0".into())?;
        let sessions: Vec<_> = (0..4)
            .map(|_| {
                let (own, address) = (of(vault.clone(), &home.0), address.clone());
                thread::spawn(move || -> Result<(), String> {
                    for _ in 0..5 {
                        let _locked = own.lock()?;
                        let count = own.read(&address)?.ok_or("nothing")?;
                        let count: u32 = count.expose_secret().parse().unwrap();
                        thread::yield_now();
                        own.write(&address, &(count + 1).to_string().into())?;
                    }
                    Ok(())
                })
            })
            .collect();
        for session in sessions {
            session.join().map_err(|_| "a session has stopped")??;
        }
        let count = of(vault, &home.0).read(&address)?.ok_or("nothing")?;
        assert_eq!(count.expose_secret(), "20");

        // A link in its place is not followed.
        let (home, target) = (Home::new(), Home::new());
        fs::create_dir(&target.0)?;
        drop(of(Memory::default(), &home.0).lock()?);
        fs::remove_file(home.0.join(LOCK))?;
        symlink(target.0.join("x"), home.0.join(LOCK))?;
        assert!(of(Memory::default(), &home.0).lock().is_err());
        assert_eq!(fs::read_dir(&target.0)?.count(), 0);
        Ok(())
    }
}
