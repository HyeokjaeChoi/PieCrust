# 원격 MCP 서버의 로그인은 밖에서 하고, 받은 token은 세션 프로세스가 저장소에 쓴다

로그인(OAuth)이 필요한 MCP 서버는 사용자가 MCP 패널에서 `로그인`을 누를 때만 로그인한다. 주소를 알아내고, 답을 기다리고, token을 받고 갱신하는 일은 모두 세션 프로세스가 한다. 로그인 화면은 **사용자의 브라우저**에 뜬다. 샌드박스 안의 pi는 로그인이 있다는 것도 모르고, 지금처럼 proxy가 꾸민 서버와만 말한다([ADR 0011](0011-mcp-servers.md)).

[ADR 0007](0007-credentials.md)에서 자격 증명은 사용자가 넣고 세션 프로세스는 읽기만 했다. OAuth의 token은 프로그램이 받고, 갱신할 때마다 바뀌므로 **세션 프로세스가 쓴다.** 쓰는 것은 이 항목(`mcp-oauth <주소>`)뿐이다.

- 로그인할 때 알아낸 token endpoint를 함께 저장하고 갱신은 거기에만 보낸다. 서버가 나중에 다른 로그인 서버를 가리켜도 refresh token은 따라가지 않는다.
- access token은 그 주소의 서버에만 간다.
- 로그아웃하면 다른 세션도 다음 요청 전에 안다. 로그인을 쓰거나 지운 세션은 비밀이 없는 파일 `oauth.lock`에 한 글자를 더하고, 다른 세션은 그 길이가 바뀌었으면 저장소를 다시 읽는다.
- 갱신은 이 컴퓨터에서 한 번에 하나만 한다. 로그인 서버는 갱신할 때 refresh token을 바꾸고, 옛것이 다시 오면 훔친 것으로 보고 모두 끊을 수 있다.

## 명세와 다른 것

- **다른 host를 가리키는 `resource_metadata`는 읽지 않고, 서버의 정해진 자리(`/.well-known/oauth-protected-resource`)를 읽는다.** 명세는 `WWW-Authenticate`에 있으면 그것을 쓰라고 한다. 이 요청은 샌드박스 밖에서 나가고 정책의 host 목록이 막지 않는다. 그 주소까지 서버가 고르게 하면 서버가 아무 host에나 요청을 보내게 할 수 있다. 문서를 다른 host에만 두는 서버에는 로그인하지 못하고, 패널은 서버가 로그인하는 곳을 알리지 않는다고 말한다.
- **`client_id`에는 `issuer`가 함께 있어야 한다.** 명세에는 없는 우리 설정의 규칙이다. 서버가 나중에 다른 로그인 서버를 가리켜도 사용자가 한 곳에 등록한 id를 그곳에 보이지 않는다.

`resource`는 명세([RFC 9728, 3.3](https://www.rfc-editor.org/rfc/rfc9728#section-3.3))대로 사용자가 적은 주소와 글자가 같아야 한다. 예외는 하나, 뿌리의 문서가 origin만 적은 것이다. 이때 token은 그 host 전체에서 통하고, 브라우저를 열기 전에 그렇게 말한다.

## Considered Options

- **pi의 OAuth 쓰기**: token이 안에 생긴다.
- **내장 브라우저에서 로그인하기**: 그 브라우저는 에이전트도 본다. 사용자의 비밀번호가 지나갈 자리가 아니다. 주소 표시줄과 비밀번호 관리자도 사용자의 브라우저에 있다.
- **세션 동안만 기억하기**: 저장도 갱신 다툼도 없어 가장 작다. 대신 세션을 열 때마다 서버마다 로그인해야 한다.
- **미리 만든 token만 받기**: 이미 된다(`token = true`). 그것을 주지 않는 서버가 있어서 이 결정이 필요하다.

## Consequences

- 악의적인 서버가 남의 로그인 서버를 가리켜 다른 서비스의 token을 얻으려 할 수 있다. 명세의 `resource`를 보지 않는 로그인 서버에서는 통한다. 그래서 브라우저를 열기 전에 로그인할 곳과 token을 받을 곳을 나란히 보인다.
- 로그인 서버가 자기 authorization endpoint만 남의 것으로 적을 수도 있다. 사용자는 아는 곳에서 로그인하는데 code는 그 서버로 간다. 남의 서버가 `iss`를 보내지 않으면 명세의 확인으로는 모른다. 그래서 두 host가 다르면 결과를 받는 곳도 보인다.
- **저장소가 없는 Linux(Secret Service가 답하지 않는 곳)에서는 그 세션에서만 로그인된다.** PieCrust는 token을 평문 파일에 쓰지 않는다. 로그인하기 전에 그렇게 말한다.
- 세션을 연 뒤에 로그인하면 도구는 다음 세션부터 나온다. pi가 목록을 세션을 열 때 한 번 묻기 때문이고, 패널이 그렇게 말한다.
- 로그아웃하면 그 세션은 언제나 잊는다. 저장소가 답하지 않으면 거기에는 남고, 그렇게 말한다. 서버 쪽에서도 끊겼는지는 서버가 답할 때만 안다.
- 세션이 로그인을 처음 읽을 때 저장소가 답하지 않으면 그 세션에서는 로그인하지 않은 것으로 보인다. 저장소가 없는 것과 구별되지 않는다. 다른 세션이 로그인을 바꾸거나 사용자가 다시 로그인하면 풀린다.
- 브라우저를 여는 프로그램(`open`, `xdg-open`)의 인수에 `state`와 PKCE의 challenge가 있고, 이 컴퓨터의 다른 프로그램이 그것을 볼 수 있다. 그런 프로그램은 **자기 계정**으로 로그인을 끝내서 사용자를 그 계정에 로그인시킬 수 있다. PKCE는 이것을 막지 못한다. 사용자의 code나 token은 얻지 못한다.
- PieCrust는 자기 client 문서(Client ID Metadata Document)를 웹에 두지 않는다. [명세](https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization)는 동적 등록을 낡은 것으로 보고 이 문서를 권한다. 동적 등록이 없는 서버에는 사용자가 `client_id`를 적어야 한다.

## 검사

- 로그인은 사용자가 누를 때만 시작하고, 안의 코드는 시작하지 못한다: `cp22_sandbox_has_a_sign_in_started`
- 브라우저는 로그인하는 곳, token을 받는 곳, 결과를 받는 곳을 보인 뒤 한 번 더 누를 때만 열린다: `cp22_sign_in_opens_without_the_users_word`, `cp22_gui_sign_in_opens_without_the_users_word`, `cp22_card_leaves_out_where_something_goes`, `cp22_code_goes_to_a_host_that_nobody_was_shown`
- 그 로그인에 온 답만 받고, 그 로그인 서버의 문서만 쓴다: `cp22_answer_of_somebody_else_is_taken`, `cp22_answer_of_another_login_server_is_taken`, `cp22_metadata_of_another_is_used`
- 다른 host의 `resource_metadata`는 읽지 않고 `resource`는 글자가 같아야 한다: `cp22_document_is_looked_for_at_another_host`, `cp22_metadata_of_another_resource_is_used`, `cp22_token_for_a_whole_host_is_not_said_to_be_one`
- `client_id`는 함께 적은 `issuer`에만 보인다: `cp22_client_id_is_used_at_any_login_server`, `cp22_client_id_is_shown_to_another_login_server`
- 아무 비밀도 화면, 오류, 인수, 샌드박스에 없다: `cp06_oauth_secret_is_shown_or_seen_inside`, `cp06_oauth_secret_is_in_an_error`, `cp06_sign_in_is_an_argument_or_a_file_of_its_own`
- 안의 코드는 갱신하는 빠르기를 정하지 못한다: `cp22_sandbox_sets_the_pace_of_refreshes`, `cp22_login_server_out_of_order_is_asked_at_the_same_pace`, `cp22_token_that_has_worked_counts_as_one_in_vain`
- 새로 한 로그인을 저장하지 못해도 옛 로그인으로 돌아가지 않고, 저장소가 답하지 않는 것을 비었다고 하지 않는다: `cp22_old_account_comes_back_after_a_new_sign_in`, `cp22_silent_store_is_taken_for_an_empty_one`
- 갱신은 한 번에 한 세션이 하고, refresh token은 그것을 준 곳에만 간다: `cp22_two_sessions_refresh_at_once`, `cp22_two_sessions_have_the_lock_at_once`, `cp22_refresh_token_goes_to_another_place`
- 로그아웃하면 남는 것이 없고 다른 세션도 안다: `cp22_sign_out_leaves_something_behind`, `cp22_session_does_not_hear_of_a_change_by_another`
- 검사 없음: 진짜 로그인 서버, 진짜 Keychain과 Secret Service. 시험은 loopback의 가짜 서버와 메모리의 가짜 저장소를 쓴다.
