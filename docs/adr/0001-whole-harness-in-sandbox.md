# 하네스 전체를 샌드박스 안에서 실행한다

Codex와 Claude Code는 에이전트 프로세스를 호스트에 두고 명령 단위로 샌드박스를 씌운다. PieCrust는 하네스 프로세스 전체를 세션당 하나의 샌드박스 안에서 실행하고, 샌드박스를 띄우고 샌드박스 정책을 강제하고 승인을 판정하는 일은 샌드박스 밖의 PieCrust 프로세스가 맡는다. 하네스(pi)에는 모든 호스트 실행이 지나는 단일 지점이 없어서 확장 코드, MCP 서버, 설정의 `!command`, 패키지 설치가 도구 단위 가로채기를 빠져나가기 때문이다.

## Consequences

- 하네스는 LLM API 키와 git 자격 증명을 갖지 못한다. 키를 붙이는 일과 경계 밖 실행은 밖의 프로세스가 대신한다.
- 강제하는 쪽은 샌드박스 안의 모든 것(하네스 본체, PieCrust 전용 확장 포함)을 신뢰하지 않는다. 승인 화면은 하네스의 설명이 아니라 밖에서 실제로 실행하거나 허용할 내용을 보여 준다.
- 제3자 확장은 싣지 않는다. pi를 `--no-extensions`로 띄워 pi가 스스로 찾는 확장과 내장 확장을 끄고 PieCrust의 확장 하나만 싣는다. MCP 서버는 그 확장이 pi의 MCP로 띄우며, 규칙은 [ADR 0011](0011-mcp-servers.md)이 정한다.
- 명령용 안쪽 샌드박스는 두지 않는다. 하네스가 실행한 명령은 하네스의 세션 파일을 읽고 쓸 수 있다.

## 검사

- 하네스 전체가 한 샌드박스 안에서 돈다: `cp04_session_uses_the_proxy_files_or_processes_of_another`, `cp04_command_reaches_the_ui_socket_or_its_token`
- LLM API 키와 git 자격 증명이 하네스에 없고, 밖의 프로세스가 붙인다: `cp06_llm_key_is_found_inside_the_sandbox`, `cp06_git_token_is_in_a_question_or_a_file_or_reaches_git`
- 안을 신뢰하지 않는다. 승인 화면은 밖에서 실행할 내용을 보이고, 안의 글은 PieCrust의 말이 되지 못한다: `cp14_command_runs_without_a_yes_or_with_more_than_was_shown`, `cp09_code_inside_speaks_as_piecrust`
- MCP 서버는 샌드박스 안에서 돈다: `cp18_local_server_runs_outside_the_sandbox`
- 검사 없음: 제3자 확장을 싣지 않는 것. 그것을 보는 시험이 없다.
- 검사 없음: 명령용 안쪽 샌드박스를 두지 않는 것. 없는 것을 지키는 시험은 없다.
