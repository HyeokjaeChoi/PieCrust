//! What a failed request of the model means to the user.

/// What to do about it, where the problem has the form that pi gives it: the HTTP status, a
/// space, and the body. PieCrust's own proxy answers in that form too, and its words say what
/// happened. **What came is to be shown beside it, as what came.**
pub fn refused(problem: &str) -> Option<&'static str> {
    let status = problem.split_once(' ')?.0;
    Some(match status {
        _ if problem.contains("PieCrust ") => return None,
        "429" => "모델 제공자의 요청 한도에 걸렸습니다. 잠시 뒤에 다시 시도하세요.",
        "503" | "529" => "모델 제공자가 지금 바쁩니다. 잠시 뒤에 다시 시도하세요.",
        "401" => "API key를 모델 제공자가 받지 않았습니다.",
        _ => return None,
    })
}
