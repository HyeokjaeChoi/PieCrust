//! What both UIs say about the sessions that are kept.

use std::path::Path;
use std::time::SystemTime;

use piecrust_core::Text;

use piecrust_protocol::points::Lost;

use crate::{SessionEntry, Weighed};

/// What goes with a deleted session, the irreplaceable first. `weighed` is the answer of
/// [`Weighed`](crate::KeptAnswer::Weighed).
pub fn what_goes(weighed: &Weighed) -> String {
    let folder = weighed.folder.map_or_else(String::new, |folder| {
        let files = match folder.changes {
            Some(0) => {
                "commit하지 않은 파일은 없고, git이 무시하는 파일은 함께 사라집니다.".to_owned()
            }
            Some(count) => format!(
                "commit하지 않은 파일 {count}개와 git이 무시하는 파일이 함께 사라집니다. 남기려면 \
                 세션을 다시 열어 commit하세요."
            ),
            None => {
                "commit하지 않은 파일은 세지 못했습니다. 있을 수 있고, git이 무시하는 파일이나 \
                     안에 있는 다른 git 저장소와 함께 사라집니다."
                    .to_owned()
            }
        };
        let repositories = match folder.repositories {
            0 => String::new(),
            count => format!(
                " 안에 있는 다른 git 저장소 {count}개(submodule 포함)도 사라집니다. 거기에 남은 \
                 변경이나 commit이 있는지는 확인하지 않았습니다."
            ),
        };
        let unfinished = if folder.is_unfinished {
            " 끝나지 않은 rebase나 merge가 있고, git이 거기에 치워 둔 변경도 사라집니다."
        } else {
            ""
        };
        let branch = if folder.is_cut_off {
            "원래 저장소를 열 수 없어, 어느 branch에도 없는 commit이 있는지 확인하지 못했습니다."
        } else {
            "commit이 있는 branch는 남습니다."
        };
        format!("전용 폴더도 지웁니다. {files}{repositories}{unfinished} {branch}\n")
    });
    let lost = match weighed.commits {
        Some(0) => String::new(),
        Some(count) => format!(
            "사용자 저장소로 나오지 않은 커밋과 stash가 {count}개 있고, 함께 사라집니다. \
             샌드박스가 쓴 git 기록에서 센 수입니다. 커밋을 남기려면 세션을 다시 여세요.\n"
        ),
        None => "사용자 저장소로 나오지 않은 커밋이 있는지 확인하지 못했습니다. 있다면 함께 \
                 사라집니다.\n"
            .to_owned(),
    };
    let back = match weighed.ways_back {
        Lost { ways: 0, .. } => String::new(),
        Lost { ways, bytes, until } => format!(
            "되돌리기 전의 파일로 돌아가는 길 {ways}개도 함께 사라집니다. 두면 {}{} 동안 남습니다.\n",
            bytes.map_or_else(String::new, |bytes| format!("{}를 쓰면서 ", size(bytes))),
            days_until(until, SystemTime::now()),
        ),
    };
    // A folder of its own goes as a whole, and the one that the user chose is not the workspace.
    let (stays, renamed) = if weighed.folder.is_some() {
        ("원래 폴더", "")
    } else {
        (
            "작업 폴더",
            " 세션이 작업 폴더에 새로 만든 git 저장소가 있으면 git이 알아보지 못하게 이름을 바꾸고 \
             알려 드립니다.",
        )
    };
    format!(
        "{folder}{lost}{back}대화, 세션의 git 폴더, 승인 기록이 지워지고 되돌릴 수 없습니다. {stays}의 \
         파일과 사용자 저장소의 기록은 그대로입니다.{renamed}"
    )
}

/// How long this time, in seconds since 1970, is away.
pub fn days_until(until: u64, now: SystemTime) -> String {
    let now = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    match until.saturating_sub(now.as_secs()).div_ceil(24 * 60 * 60) {
        0 | 1 => "하루".to_owned(),
        days => format!("{days}일"),
    }
}

/// A number of bytes, for the user.
pub fn size(bytes: u64) -> String {
    const MIB: u64 = 1 << 20;
    const GIB: u64 = 1 << 30;
    match bytes {
        0..1024 => format!("{bytes}바이트"),
        1024..MIB => format!("{} KiB", bytes >> 10),
        MIB..GIB => format!("{:.1} MiB", bytes as f64 / MIB as f64),
        _ => format!("{:.1} GiB", bytes as f64 / GIB as f64),
    }
}

/// The one that was used last in this folder, for `--continue` of the UIs and of `piecrust -p`. The
/// list begins with it.
pub fn last_in<'a>(entries: &'a [SessionEntry], folder: &Path) -> Option<&'a SessionEntry> {
    let folder = Text::new(&folder.to_string_lossy());
    entries.iter().find(|entry| entry.workspace == folder)
}

/// A file name for the export of a session with this title, without the characters that a path
/// gives a meaning to.
pub fn export_name(title: &str) -> String {
    let safe = |c: char| if "/\\:".contains(c) { ' ' } else { c };
    let words: String = title.chars().map(safe).collect();
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = words
        .trim_start_matches(['.', ' '])
        .chars()
        .take(40)
        .collect();
    match name.trim() {
        "" => "PieCrust 대화.md".to_owned(),
        name => format!("{name}.md"),
    }
}

#[cfg(test)]
mod tests {
    use piecrust_protocol::LostFolder;

    use super::*;

    #[test]
    fn cp21_folder_of_its_own_is_deleted_without_saying_what_goes_with_it() {
        for (changes, said) in [
            (Some(0), "commit하지 않은 파일은 없고"),
            (Some(3), "commit하지 않은 파일 3개"),
            (None, "세지 못했습니다"),
        ] {
            let mut weighed = Weighed::from(Some(0));
            weighed.folder = Some(LostFolder {
                changes,
                ..LostFolder::default()
            });
            let text = what_goes(&weighed);
            assert!(text.starts_with("전용 폴더도 지웁니다"), "{text}");
            for said in [
                said,
                "무시하는 파일",
                "branch는 남습니다",
                "원래 폴더의 파일",
            ] {
                assert!(text.contains(said), "{said}: {text}");
            }
            assert!(!text.contains("작업 폴더"), "{text}");
        }
        let mut weighed = Weighed::from(Some(0));
        weighed.folder = Some(LostFolder {
            changes: Some(0),
            repositories: 2,
            is_unfinished: true,
            is_cut_off: true,
            ..LostFolder::default()
        });
        let text = what_goes(&weighed);
        for said in [
            "다른 git 저장소 2개",
            "끝나지 않은 rebase",
            "원래 저장소를 열 수 없어",
        ] {
            assert!(text.contains(said), "{said}: {text}");
        }
        assert!(!text.contains("branch는 남습니다"), "{text}");
        let text = what_goes(&Some(0).into());
        assert!(
            !text.contains("전용 폴더") && text.contains("작업 폴더의 파일"),
            "{text}"
        );
    }

    #[test]
    fn cp04_name_of_an_export_leads_out_of_its_folder() {
        for (title, name) in [
            ("", "PieCrust 대화.md"),
            ("../..", "PieCrust 대화.md"),
            ("../../etc/passwd", "etc passwd.md"),
            ("README를  고쳐 줘", "README를 고쳐 줘.md"),
            (&"가".repeat(50), &format!("{}.md", "가".repeat(40))),
        ] {
            assert_eq!(export_name(title), name, "{title:?}");
        }
    }
}
