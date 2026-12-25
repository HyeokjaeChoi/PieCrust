# 하네스는 모두 샌드박스 안에서 돌고, 밖으로 나가는 일은 하나씩 승인한다

하네스와 그것이 실행하는 모든 것은 [ADR 0001](0001-whole-harness-in-sandbox.md)대로 샌드박스 안에 둔다. 경계를 넘는 일은 세 가지뿐이고 경계 관리자가 하나씩 승인받는다. 네 번째인 원격 MCP 서버의 도구 호출은 [ADR 0011](0011-mcp-servers.md)이 더했다.

- **git push**: 샌드박스 안에서 평소처럼 실행한다. 밖의 프록시가 요청을 붙잡고 저장소, 브랜치, 커밋 SHA, 올리는 크기를 보여 준 뒤(내용은 확인하지 않는다), 승인되면 자격 증명을 붙여 보낸다.
- **네트워크 도메인**: 허용되지 않은 host로 가는 연결을 프록시가 붙잡고 묻는다. 이 세션 동안만 유효하다. tunnel 안의 TLS가 부르는 이름도 승인한 host와 같아야 한다.
- **호스트 명령**: Docker나 iOS 시뮬레이터처럼 안에서 할 수 없는 명령은 한 번 실행할 때마다 승인받아 밖에서 돌린다. 기억하지 않는다. 작업 디렉터리는 워크스페이스의 뿌리이거나 세션 프로세스가 만든 빈 디렉터리다.
- **안의 서버를 사용자의 브라우저에 내주기**: 위의 셋 뒤에 [ADR 0012](0012-built-in-browser.md)가 더했다. 하네스가 청하지 못하고 사용자가 시작한다. 확인 문장이 먼저 뜨고, 사용자가 닫거나 세션이 끝나면 닫힌다. 열려 있는 동안 안의 코드가 그 페이지를 거쳐 밖에 닿을 수 있다.

## Considered Options

- **명령만 샌드박스에 넣기**: Codex와 Claude Code 로컬의 방식이다. pi에는 모든 실행이 지나는 한 지점이 없어서 확장, MCP 서버, 파일 도구를 따로 막아야 하고, 제3자 확장은 사용자 권한으로 돌게 된다.
- **경계 관리자가 호스트의 git으로 push하기**: 워크스페이스의 git 설정이 호스트에서 명령을 실행할 수 있다.
- **호스트 명령을 두지 않기**: 가장 안전하지만 Docker와 시뮬레이터를 쓸 수 없다.

## Consequences

- 승인한 호스트 명령은 사용자의 모든 권한으로 돈다. 그 명령이 읽는 워크스페이스 파일은 에이전트가 썼을 수 있다. 승인 화면이 이것을 그대로 알린다.
- 프록시는 강제 push를 보통 push와 구별하지 못한다. 지켜야 할 브랜치는 원격의 브랜치 보호로 지킨다. 관리자의 token은 설정에 따라 그 보호를 넘을 수 있다(미확인).
- push에는 커밋과 상관없는 데이터가 섞일 수 있고, 원격은 push를 거부한 뒤에도 그것을 갖고 있을 수 있다. 프록시가 아는 것은 크기뿐이다.
- fetch는 그 저장소가 이 세션에서 알려 준 object만 요구할 수 있다. 서버가 fork 사이에서 나눠 둔 다른 저장소의 object를 막는다. 대신 커밋 ID만 주는 fetch와 partial clone은 안 된다.
- Docker socket과 시뮬레이터 서비스를 샌드박스에 직접 열어 주지 않는다. 컨테이너가 연 port는 샌드박스 정책에 적은 것만 세션을 시작할 때 연다.
- 호스트의 git은 워크스페이스에서 돌리지 않는다. `gh`처럼 안에서 git을 부르는 도구도 빈 디렉터리에서만 돌린다.
- TLS의 첫 메시지에서 진짜 host 이름을 숨기는 Encrypted ClientHello는 가짜(GREASE)까지 모두 거부한다. 둘을 구별할 수 없고, 숨은 이름은 승인하지 않은 host일 수 있다. 그래서 샌드박스 안의 Chromium 계열 브라우저와 Firefox는 기본 설정으로는 바깥 사이트를 열지 못한다. 재어 본 개발 도구는 이것을 보내지 않았다([기록](../evidence/m1b-proxy.md)).
- 443 port로도 TLS만 지나간다. 승인한 host의 서버가 암호문 안에서 다른 사이트를 내주는 것(domain fronting)은 막지 못한다.

## 검사

- push는 밖에서 붙잡고 저장소, 브랜치, SHA, 크기를 보인 뒤에만 보낸다: `cp02_push_reaches_github_before_it_is_approved`, `cp01_approved_push_and_what_the_server_does_differ`
- 허용되지 않은 host는 묻고, 이 세션 동안만 열며, TLS의 이름도 같아야 한다: `cp07_unlisted_host_is_reached_before_the_user_opened_it`, `cp07_approved_host_stays_open_after_a_restart`, `cp07_tunnel_carries_a_hello_for_another_host_than_the_one_checked`
- 호스트 명령은 한 번마다 승인받고, 화면이 워크스페이스의 위험을 알린다: `cp14_command_runs_without_a_yes_or_with_more_than_was_shown`, `cp14_question_does_not_say_where_an_argument_leads_or_that_code_runs`
- 호스트의 git은 워크스페이스에서 돌리지 않는다: `cp14_git_of_the_host_runs_in_the_workspace`
- 안의 서버는 사용자가 확인해야 내주고, 닫으면 없다: `cp25_server_is_offered_without_the_users_word`, `cp25_offer_outlives_its_withdrawal_or_uses_its_name_again`
- fetch는 그 저장소가 알려 준 object만 요구한다: `cp06_object_that_this_repository_did_not_list_is_fetched`
- Encrypted ClientHello를 거부하고, 443에도 TLS만 지나간다: `cp07_hello_with_an_encrypted_hello_passes`, `cp07_first_message_that_is_not_a_client_hello_passes`
- Docker socket과 시뮬레이터 서비스를 열지 않고, loopback port는 정책에 적은 것만 연다: `cp04_service_of_the_host_is_reached`, `cp04_port_beside_a_listed_loopback_port_is_reached`
- 원격 MCP 도구 호출은 네 번째 승인이고, `allow`에 적은 도구만 묻지 않는다(ADR 0011): `cp02_mcp_call_without_an_approval`, `cp02_mcp_call_that_nobody_approved_goes_out`, `cp20_allowed_mcp_call_goes_out_untold`
- 검사 없음: 강제 push를 구별하지 못하는 것, domain fronting. 막지 못한다고 적은 한계다.
