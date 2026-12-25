# 세션마다 별도의 세션 프로세스를 두고 두 UI가 붙는다

UI와 하네스(pi)는 처음부터 다른 프로세스다. 여기서 정하는 것은 경계 관리자의 자리다. 처음에는 UI 바이너리 안의 crate로 두기로 했으나([#7](https://github.com/HyeokjaeChoi/PieCrust/issues/7)), 세션마다 하나인 별도 프로세스로 바꾼다. 세션 프로세스가 경계 관리자, 프록시, 승인 기록, 세션 상태를 가지고 샌드박스 안의 하네스를 띄운다. TUI와 GUI는 사용자만 접근할 수 있는 Unix socket이나 named pipe로 붙는 클라이언트다. 여러 세션이 함께 쓰는 데몬은 두지 않는다.

이유는 셋이다. API 키와 git 자격 증명이 화면을 그리는 프로세스에 없다. GUI가 죽어도 세션이 이어진다. 두 UI가 한 세션에 붙을 수 있다.

## Consequences

- 버전이 있는 UI 프로토콜, 연결의 인증, 세션 프로세스의 시작과 종료를 직접 만들고 세 OS에서 시험해야 한다.
- UI는 여전히 샌드박스 밖에서 사용자 권한으로 돈다. 장악된 UI는 사용자의 파일에 닿고 승인도 대신 누를 수 있다. 이 분리는 그것을 막지 않는다.
- 샌드박스 안의 코드도 같은 사용자로 돌기 때문에 사용자 ID만으로는 UI와 구별되지 않는다. 샌드박스가 socket을 막고, 연결할 때 token도 확인한다.

## 검사

- 세션마다 세션 프로세스가 하나다: `cp11_two_uis_start_two_processes_for_one_session`
- UI가 죽거나 떠나도 세션이 이어진다: `cp08_killed_ui_takes_its_turn_along`, `cp08_session_outlives_its_last_ui`
- TUI와 GUI가 한 세션에 붙는다: `cp12_two_uis_of_one_session_differ_or_one_cannot_end_it`
- socket은 사용자만 열 수 있고, token을 확인하고, 샌드박스 안에서는 닿지 않는다: `cp06_session_files_are_open_to_other_users`, `cp11_connection_without_the_token_is_answered`, `cp04_command_reaches_the_ui_socket_or_its_token`
- UI 프로토콜에 버전이 있다: `cp11_message_changes_without_a_new_version`
- 검사 없음: API 키와 git 자격 증명이 UI 프로세스에 없는 것. UI 프로세스의 메모리를 보는 시험이 없다.
- 검사 없음: 데몬을 두지 않는 것. 없는 것을 지키는 시험은 없다.
- 검사 없음: named pipe와 세 OS. 네이티브 Windows에는 세션이 없다(ADR 0009).
