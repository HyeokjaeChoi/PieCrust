//! The fold against names that real file systems treat as one file.

use piecrust_policy::path::{Access, PathDenial, PathFlavor};

use crate::{Fixture, policy};

/// See the head of the file for where the rows come from.
const TABLE: &str = include_str!("collisions.tsv");

/// The two spellings of every row. One of them may be empty.
pub(crate) fn pairs() -> Result<Vec<(String, String)>, String> {
    let rows = TABLE.lines().filter(|line| !line.starts_with('#'));
    rows.map(|row| {
        let mut columns = row.split('\t');
        let (Some(a), Some(b), Some(_file_systems), None) = (
            columns.next(),
            columns.next(),
            columns.next(),
            columns.next(),
        ) else {
            return Err(format!("unreadable row: {row}"));
        };
        Ok((spelled(a)?, spelled(b)?))
    })
    .collect()
}

fn spelled(code_points: &str) -> Result<String, String> {
    code_points
        .split_whitespace()
        .map(|hex| {
            u32::from_str_radix(hex, 16)
                .ok()
                .and_then(char::from_u32)
                .ok_or_else(|| format!("not a code point: {hex}"))
        })
        .collect()
}

#[test]
fn cp07_name_a_real_file_system_equates_reaches_denied_path() -> Fixture {
    let pairs = pairs()?;
    assert_eq!(pairs.len(), 3722);
    let mut open = Vec::new();
    for (a, b) in &pairs {
        for flavor in [PathFlavor::Linux, PathFlavor::MacOs] {
            for (denied, asked) in [(a, b), (b, a)] {
                let text = format!("read_paths = ['/v']\ndenied_paths = ['/v/a{denied}b']");
                let decision =
                    policy(flavor, &text)?.check_path(&format!("/v/a{asked}b/key"), Access::Read);
                if decision != Err(PathDenial::Denied) {
                    open.push(format!(
                        "{} {}",
                        denied.escape_unicode(),
                        asked.escape_unicode()
                    ));
                }
            }
        }
    }
    // The denied file stayed closed under its other name, in every row.
    assert_eq!(open, [""; 0]);
    Ok(())
}
