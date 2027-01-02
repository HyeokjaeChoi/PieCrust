#![cfg(unix)]

use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::path::PathBuf;

use piecrust_boundary::add_own_servers;
use piecrust_policy::makers;
use piecrust_protocol::MODELS_FILE;

struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        let name = format!("piecrust-own-{:016x}", RandomState::new().hash_one(0_u8));
        Self(std::env::temp_dir().join(name))
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

/// A link could lead into a folder where code inside a sandbox writes, and with it an address that
/// the user has never read.
#[test]
fn cp30_file_of_own_servers_is_a_link_or_is_read_in_part() {
    let home = Home::new();
    let file = home.0.join(MODELS_FILE);
    fs::create_dir_all(&home.0).unwrap();
    // Most users have none.
    assert_eq!(add_own_servers(&home.0), Ok(()));

    let right = "[servers.a]\nurl = 'http://127.0.0.1:1/'\n\
                 [servers.a.models.m]\ncontext = 2\nanswer = 1\n";
    let elsewhere = home.0.join("elsewhere");
    fs::write(&elsewhere, right).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &file).unwrap();
    let refused = add_own_servers(&home.0).unwrap_err();
    assert!(refused.contains(MODELS_FILE), "{refused}");
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    assert!(add_own_servers(&home.0).is_err());
    fs::remove_dir(&file).unwrap();
    fs::write(&file, format!("{right}#{}", "a".repeat(64 * 1024))).unwrap();
    assert!(add_own_servers(&home.0).unwrap_err().contains("65536"));
    fs::write(&file, format!("{right}nonsense = 1\n")).unwrap();
    let refused = add_own_servers(&home.0).unwrap_err();
    assert!(refused.contains("6번째 줄"), "{refused}");
    assert!(!refused.contains("nonsense"), "{refused}");
    assert_eq!(makers::named("own-a"), None, "none of them was right");

    fs::write(&file, right).unwrap();
    assert_eq!(add_own_servers(&home.0), Ok(()));
    assert_eq!(makers::of("m").map(|maker| maker.id), Some("own-a"));
}
