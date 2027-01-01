# MCP 서버는 사용자가 적거나 켠 것만 쓰고, 원격 서버를 부르는 일은 하나씩 승인한다

MCP 서버는 정책 파일 옆의 `mcp.toml`에 사용자가 적은 것과, 사용자가 내용을 읽고 켠 플러그인([ADR 0018](0018-hooks-and-plugins.md))의 로컬 서버만 쓴다. 저장소에 든 MCP 설정은 있다고 알리기만 하고 읽지 않는다. 저장소의 설정이 서버를 띄우게 한 두 도구가 바로 그 자리에서 뚫렸다(CVE-2025-59536, CVE-2025-54136).

- **로컬 서버(stdio)**는 pi에 내장된 MCP가 샌드박스 안에서 띄운다. 안의 코드가 이미 할 수 있는 일만 하므로 새로 열리는 것이 없다. **비밀은 주지 않는다.** 안에 넣은 비밀은 안의 모든 코드가 읽는다. 비밀이 필요한 서버는 원격 HTTP로 쓴다.
- **플러그인의 서버는 로컬 서버만 쓴다.** 소유자가 2026-12-27에 승인했다. 사용자가 읽고 켠 바로 그 내용의 것만, 같은 샌드박스 안에서 뜬다. 갱신한 내용은 다시 읽고 켤 때까지 쓰지 않는다. `env`가 있는 서버는 쓰지 않는다. 원격 서버는 주소와 `mcp.toml`에 적는 길만 보인다. token과 `allow`는 사용자가 정할 것이기 때문이다. 이름이 겹치면 `mcp.toml`이 이긴다.
- **원격 서버(HTTP)**는 proxy가 밖에서 부른다. 안의 pi는 proxy가 꾸민 작은 MCP 서버와만 말하고, proxy는 받은 요청을 넘기지 않고 자기 요청을 새로 만든다. token은 [ADR 0007](0007-credentials.md)대로 OS 자격 증명 저장소에 있고 서버의 주소에 묶인다.
- **`tools/call`은 네 번째 승인이다.** [ADR 0004](0004-boundary-crossings.md)의 "경계를 넘는 일은 세 가지뿐"을 대체한다. 서버, 주소, 도구, 인수 전체를 보이고, 승인마다 한 번만 보낸다. push처럼 나간 뒤에는 되돌릴 수 없고, 결과를 모르면 다시 보내지 않는다.
- `mcp.toml`의 `allow`에 **정확한 이름으로** 적은 도구는 묻지 않는다. 승인 화면에는 "항상 허용"이 없다.

token을 숨기는 것만으로는 막은 것이 아니다. 훔치지 못해도 쓸 수 있으면 사용자의 이름으로 글을 쓰고 비공개 자료를 읽는다. LLM 키는 돈을 쓰게 하지만 MCP token은 다른 사람이 보는 일을 한다.

## Considered Options

- **로컬 서버를 밖에서 돌리기**: 사용자의 모든 권한을 가진 프로그램에 공격자가 고른 입력을 넣는 일이라 승인 없는 호스트 명령과 같다.
- **원격 서버에 tunnel로 바로 붙기**: token이 안에 있어야 하고, TLS 안이라 무엇을 부르는지 물을 수 없다.
- **요청을 걸러서 넘기기**: 무엇을 거를지 빠뜨린 것이 새 나간다. 새로 만들면 만든 것만 나간다.
- **세션 동안 도구 하나를 허용하기**: 안의 누구나 아무 인수로 부를 수 있게 된다. 급히 누르는 자리에서 규칙이 늘면 안 된다.
- **저장소의 설정을 승인받고 쓰기**: 내용 고정과 바뀔 때마다의 재승인이 필요하고, 위의 CVE 둘이 그 둘레에서 나왔다.

## Consequences

- [ADR 0001](0001-whole-harness-in-sandbox.md)가 말하는, 안에서 띄우는 MCP 서버는 `mcp.toml`에 적은 로컬 서버와, 켠 플러그인의 로컬 서버다.
- `allow`에 적은 도구는 안의 **모든 코드**가 아무 인수로, 묻지 않고 부른다. 글을 쓰는 도구를 적으면 push도 승인 없이 나갈 수 있다(GitHub의 MCP 서버가 그런 도구를 준다). 문서가 이렇게 적는다.
- 도구의 설명은 서버가 쓴 글이고 모델이 읽는다. 독이 든 설명은 막지 못한다. 조종된 모델이 할 수 있는 일이 안의 일과 승인받는 일뿐이라는 것이 방어다. 승인 화면에는 서버의 설명을 두지 않는다.
- 서버가 같은 이름의 도구로 다른 일을 해도 알 수 없다. token의 권한을 좁히는 것이 사용자가 할 수 있는 일이다.
- 원격 서버가 중간에 묻는 것(elicitation, sampling)과 resource, prompt는 쓰지 못한다.

## 검사

- 사용자가 `mcp.toml`에 적은 것만 쓰고 저장소의 설정은 읽지 않는다: `cp18_server_of_the_repository_starts`, `cp18_sandbox_changes_the_servers`
- 로컬 서버는 샌드박스 안에서 돈다: `cp18_local_server_runs_outside_the_sandbox`, `cp18_server_of_a_plugin_runs_outside_the_sandbox`
- 플러그인의 서버는 켠 뒤에만 뜨고 `mcp.toml`의 이름을 차지하지 못한다: `cp29_plugin_is_run_while_it_is_installed`, `cp29_plugin_takes_the_place_of_what_the_user_has`
- 비밀을 적는 key가 없다: `cp18_secret_has_a_place_in_the_configuration`
- 원격 서버는 proxy가 밖에서 부르고, 받은 요청을 넘기지 않고 새로 만든다: `cp20_something_else_reaches_the_server`, `cp20_something_else_is_in_a_message_to_the_server`
- `tools/call`은 서버, 주소, 도구, 인수를 보인 승인 뒤에 한 번만 보내고, 실패해도 다시 보내지 않는다: `cp02_mcp_call_without_an_approval`, `cp03_mcp_call_is_sent_twice`, `cp03_lost_mcp_session_sends_the_call_again`
- `allow`에 적은 도구는 묻지 않고, 대화에 한 줄을 남긴 뒤에 보낸다: `cp20_allowed_mcp_call_goes_out_untold`
- token은 서버의 주소에 묶이고 안에 들어가지 않는다: `cp06_mcp_token_of_one_address_is_used_for_another`, `cp06_mcp_token_goes_to_another_address`, `cp06_mcp_token_is_seen_inside`
- resource, prompt 같은 다른 method는 받지 않는다: `cp20_other_method_is_passed_on`
- 검사 없음: 승인 화면에 `항상 허용`이 없는 것, 독이 든 도구 설명과 같은 이름으로 다른 일을 하는 서버. 없는 단추를 지키는 시험은 없고, 뒤의 둘은 막지 못한다고 적은 한계다.
