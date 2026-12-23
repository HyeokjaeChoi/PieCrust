//! What both UIs say about the sessions that are kept.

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
        "{lost}대화, 세션의 git 폴더, 승인 기록이 지워지고 되돌릴 수 없습니다. 작업 폴더와 사용자 \
         저장소는 그대로입니다."
    )
}
