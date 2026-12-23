//! A push that is written down and read back, to be shown again.

use piecrust_policy::push::Push;

use crate::{Fixture, NEW, OLD, ZERO, pushed};

const REPOSITORY: &str = "github.com/owner/name";

#[test]
fn cp03_recorded_push_is_shown_as_another_one() -> Fixture {
    for (old, name) in [(OLD, "main"), (ZERO, "\u{ae30}\u{b2a5}/a-1")] {
        let line = format!("{old} {NEW} refs/heads/{name}\0report-status");
        let (_, upload) = pushed(&line)?;
        let fields = upload.push().fields();
        assert_eq!(fields, [REPOSITORY, name, old, NEW, "32"]);
        let restored = Push::from_fields(fields.each_ref().map(String::as_str));
        assert_eq!(restored.as_ref(), Some(upload.push()));
    }
    Ok(())
}

/// The journal lies on the disk. A line that no push could have written is shown as nothing.
#[test]
fn cp03_damaged_record_is_shown_as_a_push() {
    let is_push = |fields: [&str; 5]| Push::from_fields(fields).is_some();
    let good = [REPOSITORY, "main", OLD, NEW, "32"];
    assert!(is_push(good));
    let upper = NEW.to_uppercase();
    let long = "a".repeat(245);
    for (place, values) in [
        (
            0,
            vec![
                "",
                "owner/name",
                "github.com/Owner/name",
                "GitHub.com/owner/name",
                "github.com/owner/name.git",
                "gitlab.com/owner/name",
                "github.com/owner/name/x",
            ],
        ),
        (
            1,
            vec![
                "",
                "refs/heads/main",
                "HEAD",
                "-f",
                "a b",
                "a..b",
                "a\nb",
                "m\u{430}in",
                "a$(id)",
                "/a",
                "a.lock",
                NEW,
                &long,
            ],
        ),
        (2, vec!["", NEW, &upper, "0", "none"]),
        (3, vec!["", OLD, ZERO, &upper, "0"]),
        (
            4,
            vec![
                "",
                "0",
                "31",
                "+32",
                "032",
                " 32",
                "32 ",
                "-32",
                "0x20",
                "2147483649",
                "18446744073709551616",
            ],
        ),
    ] {
        for value in values {
            let mut fields = good;
            fields
                .iter_mut()
                .skip(place)
                .take(1)
                .for_each(|field| *field = value);
            assert!(!is_push(fields), "{fields:?}");
        }
    }
    // The other side of each limit.
    assert!(is_push([REPOSITORY, long.split_at(244).0, OLD, NEW, "33"]));
    assert!(is_push([REPOSITORY, "main", ZERO, NEW, "2147483648"]));
}
