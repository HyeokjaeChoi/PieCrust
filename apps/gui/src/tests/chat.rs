use piecrust_testkit::fixtures;

use super::*;

#[test]
fn cp12_gui_misses_what_was_said() {
    let ui = Ui::after(USUAL, fixtures::short_session());
    let tree = ui.tree();
    println!("{tree}");
    for text in [
        "파서 테스트가 실패해. 원인을 찾아서 고쳐 줘.",
        "생각",
        "cargo test -p parser",
        "실패",
        "완료",
        "이제 테스트 셋이 모두 통과합니다.",
    ] {
        assert!(tree.contains(text), "{text}");
    }
}
