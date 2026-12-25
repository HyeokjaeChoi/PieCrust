//! How a window is laid out, for the next one. What the text means is the UI's own affair: a UI
//! opens no files.

use std::fs::{self, File};
use std::io::Read;
use std::path::PathBuf;

use piecrust_protocol::Places;

use crate::Config;

/// More than this is nothing that a window wrote.
const MOST: u64 = 4096;

/// Nothing depends on this file. If it cannot be read or written, the next window looks like the
/// first one.
#[derive(Debug)]
pub struct LayoutFile(PathBuf);

impl LayoutFile {
    pub fn new(config: &Config) -> Self {
        Self(Places::new(&config.home).kept().join("window"))
    }

    pub fn read(&self) -> Option<String> {
        let mut text = String::new();
        let file = File::open(&self.0).ok()?;
        file.take(MOST).read_to_string(&mut text).ok()?;
        Some(text)
    }

    /// Makes no folder. The session process does, for its owner alone.
    pub fn write(&self, text: &str) {
        let _forgotten = fs::write(&self.0, text);
    }
}

#[cfg(test)]
mod tests {
    use std::hash::{BuildHasher, RandomState};

    use super::*;

    #[test]
    fn cp12_layout_of_the_window_makes_a_folder_or_reads_without_end() {
        let name = format!("piecrust-layout-{:016x}", RandomState::new().hash_one(0_u8));
        let home = std::env::temp_dir().join(name);
        let config = Config {
            program: PathBuf::new(),
            home: home.clone(),
        };
        let file = LayoutFile::new(&config);
        file.write("sessions open");
        assert!(!home.exists() && file.read().is_none());
        fs::create_dir_all(Places::new(&home).kept()).unwrap();
        file.write("sessions open");
        assert_eq!(file.read().unwrap(), "sessions open");
        file.write(&"x".repeat(9000));
        assert_eq!(file.read().unwrap().len(), 4096);
        fs::remove_dir_all(home).unwrap();
    }
}
