# LLM 키와 git token은 OS 자격 증명 저장소에서 세션 프로세스만 읽는다

LLM 키와 git token을 macOS Keychain, Windows Credential Manager, Linux Secret Service에 두고 세션 프로세스만 읽는다. LLM 키는 세션이 시작할 때, git token은 첫 fetch나 push 때 읽는다. 샌드박스에서는 이 저장소들에 닿을 수 없고, macOS에서는 실제로 막히는 것을 확인했다([기록](../evidence/m0-s3-pi-macos-sandbox.md)). 하네스에는 세션마다 새로 만든 token만 주고, 진짜 자격 증명은 프록시가 밖으로 보내는 요청에만 붙인다.

## Considered Options

- **환경 변수**: 같은 사용자의 다른 프로세스가 읽을 수 있다. macOS에서는 샌드박스 규칙 두 개가 함께 있어야만 막혔다.
- **설정 파일**: 평문으로 남고 백업과 동기화에 딸려 간다. Secret Service가 답하지 않는 Linux에서만 쓴다.
- **`gh auth token`**: 편하지만 보통 모든 저장소와 workflow를 바꿀 수 있는 넓은 권한이다. 기본으로 쓰지 않는다.

## Consequences

- 사용자는 저장소를 좁히고 Workflows 권한을 뺀 fine-grained token을 따로 만들어야 한다. 그런 push를 GitHub가 거부하는지는 문서로만 확인했다.
- Linux에서는 `secret-tool`에 먼저 묻고 30초까지 기다린다. "없다"도 답이다. `secret-tool`이 없거나, 오류를 내거나, 시간 안에 끝나지 않을 때만 파일을 읽는다. 지운 키가 옛 파일에서 되살아나지 않게 하려는 것이다.
- 그 파일은 `~/.local/share/piecrust/`에 자격 증명의 이름으로 있다. LLM 키는 `anthropic-api-key`, git token은 `github-token`이다. 정책 파일과 같은 PieCrust의 디렉터리라서 샌드박스에 열리지 않고, 워크스페이스나 정책이 그곳을 열면 시작을 거부한다. PieCrust는 이 파일을 만들지 않는다. 사용자가 만들고, 안내문이 키가 평문으로 남는다고 알린다.
- 파일은 사용자의 것이고 mode가 0600이어야 하며, 디렉터리도 사용자의 것이고 0700이어야 한다. 둘 중 하나라도 symlink이거나 조건에 맞지 않으면 시작을 거부한다. 연 파일로 판단하므로 확인한 뒤에 바뀌지 않는다.
- git token도 Linux에서는 같은 함수로 같은 순서를 따른다. 없으면 그렇다고 답하고 세션은 계속된다. 있는데 쓸 수 없거나 `secret-tool`이 시간 안에 끝나지 않으면 첫 fetch나 push가 그 까닭을 대며 실패한다. 잠긴 저장소와 빈 저장소를 같은 것으로 보면 사용자가 고칠 것을 알 수 없다. `secret-tool lookup`은 항목이 없을 때도, 사용자가 잠금을 풀지 않았을 때도 말없이 끝난다. 그래서 잠금을 풀지 않는 `secret-tool search`로 한 번 더 묻는다. 2026-12-24에 Ubuntu 26.04의 GNOME Keyring으로 확인했다. 비었을 때와 잠겼을 때 `lookup`은 똑같이 코드 1과 빈 출력으로 끝나고, `search`는 잠긴 항목의 이름을 보여 준다.
- MCP 서버의 token도 같은 곳에 있다. 서버의 이름이 아니라 주소에 묶는다([ADR 0011](0011-mcp-servers.md)).
- 로그인(OAuth)으로 받은 token은 세션 프로세스가 쓰기도 한다([ADR 0014](0014-mcp-sign-in.md)).

## 검사

- LLM 키는 샌드박스에 없고 하네스는 세션 token만 받는다: `cp06_llm_key_is_found_inside_the_sandbox`
- 진짜 자격 증명은 확인한 요청에만 붙는다: `cp06_key_is_used_on_another_target`, `cp06_llm_request_that_reaches_another_host_leaves_a_session`
- git token은 git 요청이 올 때 읽고, 화면과 파일에 남지 않는다: `cp06_git_token_is_read_too_early_or_again`, `cp06_git_token_is_in_a_question_or_a_file_or_reaches_git`
- Linux에서는 `secret-tool`이 답하지 않을 때만 파일을 읽고, 파일은 사용자만 읽을 수 있어야 한다: `cp06_key_file_counts_although_the_secret_service_answers`, `cp06_key_file_that_others_can_get_at_is_used`, `cp06_secret_that_nobody_could_read_counts_as_none`
- 검사 없음: macOS Keychain에서 실제로 읽는 것. 시험은 Keychain을 쓰지 않는다.
- MCP token은 서버의 주소에 묶이고 샌드박스에 없다: `cp06_mcp_token_of_one_address_is_used_for_another`, `cp06_mcp_token_goes_to_another_address`, `cp06_mcp_token_is_seen_inside`
- 검사 없음: OAuth token. 아직 구현이 없다.
- 검사 없음: 사용자가 fine-grained token을 만드는 것. 사람의 절차다.
