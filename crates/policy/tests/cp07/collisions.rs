//! The fold against names that real file systems treat as one file.

use piecrust_policy::path::{Access, PathDenial, PathFlavor};

use crate::{Fixture, policy};

/// See the head of the file for where the rows come from.
const TABLE: &str = include_str!("collisions.tsv");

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
    let mut rows = 0;
    let mut open = Vec::new();
    for row in TABLE.lines().filter(|line| !line.starts_with('#')) {
        let mut columns = row.split('\t');
        let (Some(a), Some(b), Some(_file_systems), None) = (
            columns.next(),
            columns.next(),
            columns.next(),
            columns.next(),
        ) else {
            return Err(format!("unreadable row: {row}"));
        };
        let (a, b) = (spelled(a)?, spelled(b)?);
        for flavor in [PathFlavor::Linux, PathFlavor::MacOs] {
            for (denied, asked) in [(&a, &b), (&b, &a)] {
                let text = format!("read_paths = ['/v']\ndenied_paths = ['/v/a{denied}b']");
                let decision =
                    policy(flavor, &text)?.check_path(&format!("/v/a{asked}b/key"), Access::Read);
                if decision != Err(PathDenial::Denied) {
                    open.push(row);
                }
            }
        }
        rows += 1;
    }
    // Every row was read, and the denied file stayed closed under its other name.
    assert_eq!(rows, 3722);
    assert_eq!(open, [""; 0]);
    Ok(())
}
