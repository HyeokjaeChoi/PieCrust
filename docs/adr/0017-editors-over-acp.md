# 편집기는 ACP로 세션을 쓰고, 승인은 PieCrust의 화면에서만 한다

`piecrust acp`는 편집기가 stdio로 띄우는 프로그램이다. [Agent Client Protocol](https://agentclientprotocol.com/protocol/v1/overview) 1판의 agent로서 편집기의 말을 세션 프로세스에 전하고, 세션의 사건을 편집기에 전한다. 세션 프로세스에게는 TUI나 GUI와 같은 화면 하나다([ADR 0003](0003-session-process.md)). 그래서 같은 세션을 PieCrust의 화면에서도 함께 열 수 있다.

**편집기에서는 아무것도 승인할 수 없다.** 승인이 필요하면 편집기에는 무엇이 기다리는지 종류만(git push, 새 도메인, 호스트 명령, MCP 호출) 적고, 그 세션을 PieCrust에서 여는 명령(`piecrust --resume <ID>`)을 알려 준다. 질문은 PieCrust의 화면이 그리고 거기서 답한다. 아무도 열지 않으면 다른 질문처럼 30분 뒤에 거절된다. 기다린다는 줄은 대화에 한 번, 도는 도구 호출의 상태에 기다리는 내내 있고, 30분이 지나 거절되면 그 말이 대화에 나온다. 편집기에서 멈추면(`session/cancel`) 기다리던 승인도 함께 거절된다. 승인을 보내는 코드가 이 프로그램에 없으므로 편집기가 무엇을 보내도 승인이 되지 않는다.

**편집기가 내주는 파일 읽기와 쓰기, 터미널은 쓰지 않는다.** 편집기는 사용자의 권한으로 샌드박스 밖에서 그것을 한다. 읽기는 샌드박스가 막는 `.env*`와 `denied_paths`와 워크스페이스 밖의 파일을 안으로 들이고, 터미널은 승인 없는 호스트 명령이다. 명세는 편집기에게 경로를 확인하라고 권하기만 하고(SHOULD), 2판은 두 기능을 없앴다. 에이전트는 지금처럼 샌드박스 안에서 디스크의 파일을 읽는다.

**편집기가 주는 MCP 서버도 쓰지 않는다.** 서버는 사용자가 `mcp.toml`에 적은 것만 쓴다([ADR 0011](0011-mcp-servers.md)). 편집기의 목록은 저장소의 설정에서 왔을 수 있다. 몇 개를 쓰지 않았는지 대화에 적는다. 이름과 환경 변수는 적지 않는다.

**프롬프트에 붙인 내용은 첨부 파일의 규칙을 따른다.** 편집기가 bytes를 보내므로 경로를 열어 읽지 않는다. 그림과 붙인 글(`image`, `resource`)은 다른 화면에서 붙인 파일처럼 내용으로 종류를 가리고, 개수와 크기를 재고, 읽기 전용 사본으로 두며, 이름은 자료로만 모델에게 간다. 이름이나 내용이 비밀로 보이거나 경로가 `.env*`나 `denied_paths`이면 그 프롬프트를 보내지 않고 어느 파일 때문인지 답한다. 편집기마다 주소를 쓰는 법이 달라서, `file:`이 아닌 주소는 그 안에서 경로일 수 있는 것을 모두 본다. 알 수 없는 경로나 제때 열리지 않는 곳이면 보내지 않는다. 다른 화면은 이때 한 번 더 묻지만 여기에는 물을 자리가 없다. 링크(`resource_link`)는 경로만 전하고 샌드박스가 안에서 읽는다. 소리는 받지 않는다.

**모드, 모델, 추론 강도는 편집기에서 고른다.** 1판의 session config options로 내주고, 세션이 내놓은 이름만 받아 다른 화면과 같은 명령으로 보낸다. 한도와 알림이 그대로다. 비용 한도는 PieCrust의 화면에서만 바꾼다.

**편집기에 닿는 글은 온 곳이 보인다.** PieCrust의 줄은 언제나 `◈ PieCrust: `로 시작한다. 다른 글에 있는 `◈`는 모두 `◇`로 바꾸므로 모델도 도구의 출력도 그 표시를 달지 못한다. 안에서 온 알림과 오류는 그 표시 뒤에 온 곳과 함께 따옴표 안에 한 줄로 든다. 모델의 답은 답으로, 도구의 출력은 도구 호출 안에 간다. stdout에는 프로토콜만 나간다. 한 줄은 16MiB, 연 세션은 16개, 기다리는 요청은 종류마다 정한 수까지다.

## Considered Options

- **언제나 거절하기**(`piecrust -p`처럼): 가장 작다. 그런데 `-p`에는 사람이 없고 편집기 앞에는 있다. push와 새 도메인을 쓰는 일이 편집기에서는 되지 않는다.
- **PieCrust의 화면이 붙어 있지 않으면 바로 거절하기**: 편집기만 연 사람이 보통이다. 첫 승인은 늘 거절되고, 화면을 연 뒤에 일을 다시 시켜야 한다. 붙은 화면이 있는지 알리는 메시지도 새로 필요하다. 기다리면 둘 다 없다.
- **ACP의 `session/request_permission`으로 묻기**: 편집기 안에서 끝나 가장 편하다. 우리가 지킬 수 있는 것은 답 하나를 질문 하나에 묶는 것뿐이다. 나머지는 지킬 수 없다.
  - 사람이 답했는지 모른다. 명세가 설정에 따라 스스로 허락하는 것을 허용한다(MAY).
  - 무엇을 보였는지 모른다. 모든 필드와 경고를 보이거나, 줄이지 않거나, 방향을 바꾸는 문자를 드러내는 것은 의무가 아니다. 그린 뒤 잠깐 누르지 못하게 하는 `hold`도 없다.
  - 도구를 허락하는 흔한 물음과 같은 자리에 같은 모양으로 뜬다. push와 호스트 명령이 거기에 섞인다.
  - 에이전트는 워크스페이스에 있는 편집기의 설정 파일을 쓸 수 있다. 스스로 허락하게 하는 설정이 거기에 있는 편집기가 있는지는 확인하지 않았다.
- **거절만 있는 `request_permission`**: 편집기가 주의를 끌어 주고 거기서 거절할 수 있다. 허락하는 선택지가 없는 물음을 편집기들이 어떻게 다루는지 몰라 뒤로 미룬다.
- **세션 프로세스가 "승인 못 하는 화면"을 구별하기**: 그 표시는 붙는 쪽이 스스로 단다. 막는 것은 우리 실수뿐이고, 승인을 보내는 코드가 없으면 그 실수도 없다.
- **공식 Rust crate 쓰기**: 지금 쓸 수 있는 판(5.9.0)이 async 도구 여럿과 derive를 함께 들인다. 쓰는 메시지가 열 가지 남짓이라 `serde_json`으로 직접 읽고 쓴다.

## Consequences

- 이 결정은 정직한 편집기가 잘못 보이거나 대신 답하는 것을 막는다. **악의적인 편집기는 막지 못한다.** 편집기는 사용자의 권한으로 돌아서 세션의 token을 읽고 화면인 척할 수 있다. ADR 0003이 화면에 대해 적은 것과 같다.
- 승인을 기다리는 동안 편집기의 turn은 도는 것으로 보인다. 사람이 없는 ACP client는 질문마다 30분까지 기다린다. 그런 일에는 `piecrust -p`를 쓴다.
- 편집기에서는 PieCrust의 말과 모델의 말이 같은 자리에 뜬다. 표시(`◈`)를 모르는 사용자에게는 모델이 "승인하려면 이 명령을 실행하라"고 꾸밀 수 있다. 그 말을 따라도 PieCrust에서 승인되는 것은 화면에 그려진 질문뿐이다.
- 저장하지 않은 편집 내용은 프롬프트에 붙인 것만 에이전트가 안다.
- 모델이 사용자에게 하는 질문(`ask_user`)은 편집기에 물을 자리가 없으므로, 답에 적고 turn을 끝내라고 모델에게 돌려준다. 사용자는 다음 프롬프트로 답한다.
- 편집기가 죽거나 닫혀도 도는 일은 끝까지 돈다. 화면을 닫을 때와 같다. `session/close`는 편집기가 시킨 일만 멈춘다.
- 다른 화면이 시킨 일이 도는 동안 온 프롬프트는 줄을 세우지 않고 오류로 답한다.
- 명세는 모든 agent가 stdio MCP 서버를 받아야 한다고 한다(MUST). 여기서는 따르지 않는다.
- 1판만 말한다. 2판만 아는 편집기는 연결을 끝낸다.

## 검사

- 편집기에서는 승인할 수 없고, 기다린다는 말이 도구 호출에 남는다: `cp28_editor_approves_something`, `cp28_call_that_waits_for_an_approval_looks_like_one_that_runs`
- 거절된 까닭을 편집기가 듣는다: `cp28_editor_does_not_hear_that_nobody_answered`
- 편집기가 준 MCP 서버를 쓰지 않는다고 적고, 대화가 빠짐없이 간다: `cp28_editor_does_not_get_the_conversation_it_has_opened`
- 붙인 내용은 첨부의 규칙을 따른다: `cp28_content_from_the_editor_goes_around_the_rules_for_attached_files`, `cp28_file_that_the_sandbox_may_not_read_comes_in_through_its_name`, `cp28_denied_file_comes_in_under_another_scheme`
- 모델, 추론 강도, 모드, 붙인 것이 모델에 닿는다: `cp28_choice_or_file_of_the_editor_does_not_reach_the_model`
- 온 곳이 보인다: `cp28_words_from_inside_stand_as_a_line_of_piecrust`, `cp28_text_from_inside_has_the_sign_of_piecrust`
- 한도와 오류: `cp28_broken_or_hostile_editor_gets_more_than_an_error`, `cp28_line_without_an_end_fills_the_memory_or_hides_the_next_one`, `cp28_editor_opens_or_asks_without_a_limit`, `cp28_place_that_does_not_answer_holds_the_editor`
- 편집기가 죽어도 일이 끝까지 돌고, 남의 일은 멈추지 않는다: `cp28_work_stops_or_is_lost_with_the_editor`, `cp28_two_editors_in_one_session_show_different_conversations`
- 검사 없음: 편집기의 파일과 터미널 기능을 쓰지 않는다. 그것을 부르는 코드가 없다는 결정이고, 시험의 편집기는 `session/update` 말고 어떤 요청이 와도 실패한다.
