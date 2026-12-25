//! What both UIs say about the sessions that are kept.

use std::path::Path;

use piecrust_core::Text;

use crate::SessionEntry;

/// What goes with a deleted session, the irreplaceable first. `weighed` is the answer of
/// [`Weighed`](crate::KeptAnswer::Weighed).
pub fn what_goes(weighed: Option<u32>) -> String {
    let lost = match weighed {
        Some(0) => String::new(),
        Some(count) => format!(
            "사용자 저장소로 나오지 않은 commit과 stash가 {count}개 있고, 함께 사라집니다. \
             샌드박스가 쓴 git 기록에서 센 수입니다. commit을 남기려면 세션을 다시 여세요.\n"
        ),
        None => "사용자 저장소로 나오지 않은 commit이 있는지 확인하지 못했습니다. 있다면 함께 \
                 사라집니다.\n"
            .to_owned(),
    };
    format!(
        "{lost}대화, 세션의 git 폴더, 승인 기록이 지워지고 되돌릴 수 없습니다. 작업 폴더의 파일과 \
         사용자 저장소의 기록은 그대로입니다. 세션이 작업 폴더에 새로 만든 git 저장소가 있으면 git이 \
         알아보지 못하게 이름을 바꾸고 알려 드립니다."
    )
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
    use super::*;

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
