# M2a에서 화면이 붙고 떨어지는 것

2026-12-23에 macOS(arm64) 한 대에서 돌렸다. pi 1.10.0, node 24.22.1. 시험용 client는 제품의 `piecrust-client`이고, 세션 프로세스는 시험 바이너리가 자기를 다시 띄운 것이다. 잠금, socket, token, Seatbelt 샌드박스, pi는 진짜이고 모델 서버만 이 기계의 가짜다. **실제 키, 실제 Keychain, 실제 API는 쓰지 않았다.** 제품 바이너리 `piecrust-session`은 키가 필요 없는 길만 돌렸다: `--list`, 없는 세션, 잘못된 ID.

## 1. 종료 조건 (마스터플랜 8.4절)

테스트는 `crates/session/tests/assembly/macos`와 `crates/protocol/tests`에 있다.

| 종료 조건 | 결과 | 테스트 |
|---|---|---|
| 스트리밍 중에 client를 `kill -9` | 세션을 띄운 client를 프로세스 그룹째 죽여도 turn이 끝까지 돈다. 도는 중에 다시 붙은 client와 끝난 뒤에 붙은 client가 계속 붙어 있던 client와 같다 | `cp08_killed_ui_takes_its_turn_along` |
| 임의 시점에 끊어도 같다 | 임의의 사건 열과 임의의 자리(property), 그리고 수천 사건이 흐르는 진짜 turn에 둘이 들락거리는 시험 | `cp11_ui_that_attaches_late_holds_another_state`, `cp11_ui_that_attaches_during_a_turn_shows_another_state` |
| 마지막 client가 떠난 뒤 | 쉬는 세션은 바로, 도는 세션은 turn이 끝난 뒤 스스로 끝난다. 안에서 뒤로 돌린 프로세스까지 0개이고 세션 디렉터리, socket, token이 없다 | `cp08_session_outlives_its_last_ui` |
| 안쪽의 probe | socket의 진짜 경로, symlink, hard link로 붙지 못한다. token을 같은 세 길로 읽지 못하고 지우지도 못한다. 같은 스크립트가 밖에서는 모두 된다(짝) | `cp04_command_reaches_the_ui_socket_or_its_token` |
| socket 규칙이 없는 구성 | 붙기는 하지만 token이 없어 대답이 없다. 같은 연결이 token을 내면 대답한다(짝) | `cp04_sandbox_without_the_socket_rule_gets_in_without_the_token` |
| 둘이 같은 세션을 동시에 연다 | 세션 디렉터리가 하나이고, 한쪽의 말이 다른 쪽에 보인다 | `cp11_two_uis_start_two_processes_for_one_session` |
| 끝나는 중에 온다 | 새 세션 프로세스에 붙고 대화가 이어진다 | `cp11_ui_that_comes_while_the_session_ends_finds_none` |
| 세션 프로세스를 `kill -9` | 남은 socket, token, 디렉터리가 다음 시작을 막지 않고 치워진다. 붙어 있던 UI는 까닭을 듣는다 | `cp11_files_of_a_killed_process_block_the_next_one` |
| 죽은 세션을 다시 열기 전에 다른 세션을 시작 | 죽은 세션의 디렉터리는 사라지고 pi의 기록은 남는다. 다시 열면 pi가 앞의 대화를 안다 | `cp11_start_of_another_session_loses_the_record_of_a_killed_one` |
| 도는 세션 프로세스에 INT, TERM, HUP | 붙어 있던 UI는 끝을 보고, 안쪽의 프로세스, 디렉터리, socket, token이 남지 않는다. 대화는 이어진다. commit이 나오고, 붙어 있던 UI나 다음 UI가 그 말을 본다 | `cp08_stopped_session_process_leaves_something_behind`, `cp04_signal_or_a_ui_that_left_loses_commits_or_the_word_about_them` |
| 긴 홈 경로 | 까닭을 보이고 끝난다 | `cp11_start_that_fails_gives_no_reason` |
| 다른 프로토콜 번호, 다른 빌드 | 알아차리고, 끝내고, 같은 대화를 새 프로세스에서 잇는다 | `cp11_process_of_another_build_is_not_noticed` |
| 읽지 않는 client | 잘린다. 다른 client와 세션은 멈추지 않는다. 다시 읽으면 전체를 새로 받아 같은 상태가 된다 | `cp11_ui_that_does_not_read_holds_the_session`, `cp11_ui_that_was_cut_goes_on_with_an_old_state` |
| 멈춘 client(^Z) | 1분에서 2분 사이에 잘리고, 지켜보는 화면으로 세지 않는다. 여덟이 멈춰 있어도 그 뒤에는 새 client가 붙는다. 다시 돌면 스스로 붙고, 그새 세션이 끝났으면 끝났다고 말한다 | `cp08_stopped_ui_keeps_its_turn_running_or_starts_the_session_again`, `cp11_silent_uis_keep_the_user_out`, `cp11_session_is_started_again_unasked` |

그 밖에: pi가 쉬지 않고 쏟아 내는 동안에도 1초 안에 붙는다(`cp11_flood_from_pi_keeps_a_ui_out`). token 없이 온 연결은 아무 대답도 듣지 못하고, 말없이 자리만 차지하지도 못한다(`cp11_connection_without_the_token_is_answered`). 프롬프트를 끝없이 보내도 세션이 끝나지 않고 넘친 것은 돌려받는다(`cp11_prompts_without_end_stop_the_session`). 세션 프로세스가 멈춰 있거나 죽어도 보낸 프롬프트는 모두 돌아온다(`cp11_prompts_that_come_back_hold_the_link`). 중단하고 곧바로 다른 세션을 열어도 중단은 닿는다(`cp08_abort_is_lost_when_the_ui_opens_another_session`).

안전장치 스물두 개를 손으로 하나씩 빼서 해당 테스트가 실패하는 것을 보았다. token을 비교하지 않음, 인사 뒤에 붙은 말을 받음, 인사에 시간 제한 없음, 남은 socket을 지우지 않음, 끝날 때 token을 지우지 않음, socket과 세션 loop가 한 thread, 사건 번호가 하나 어긋남, 빈 번호를 넘어감, 느린 UI를 자르지 않음, 잘린 UI를 기다리지 않음, UI 없는 시간에 제한 없음, UI가 떠나면 도는 turn도 끝냄, 다른 빌드를 같은 빌드로 봄, 죽은 프로세스의 디렉터리를 치우지 않음, 프롬프트로 줄을 채움, pi의 기록을 넘기지 않음, 화면을 남기지 않음, PieCrust의 디렉터리가 열리는 것을 허용, socket 경로의 길이를 보지 않음, 잠금 없이 남은 파일을 믿음, 세션을 바꾸기 전에 남은 말을 쓰지 않음, 읽지 않는 세션 프로세스에 줄 것을 끝없이 쌓음. 바꾼 코드가 실제로 돌기 때문에 `session`과 `client`에서만 했다. `boundary`의 새 코드는 짝 시험만 있다. M1b의 청소와 합친 뒤에 둘을 더 뺐다. 기록이 갈 자리를 적지 않음, signal을 받지 않음. 둘 다 해당 테스트가 실패했다.

## 2. 정한 것

- **화면 없이 도는 시간은 2시간까지다.** 넘으면 중단하고 까닭을 대화에 남긴다(`cp08_turn_without_any_ui_never_ends`). 살아남아야 하는 가장 긴 것은 한 시간쯤 걸리는 turn에 승인 대기 30분이 한 번 든 경우다. 30분은 S4에서 요청을 붙잡아 본 가장 긴 시간이다. 제한이 없으면 맴도는 모델이 밤새 돈을 쓴다. 컴퓨터가 자는 동안에는 시계도 멈춘다.
- **쉬는 세션은 기다리지 않고 끝난다.** 대화는 디스크에 있고 다시 열면 이어지므로, 떠 있는 프로세스가 주는 것이 없다. 예외가 둘이다. 갓 띄운 세션, 그리고 느린 UI를 한 번이라도 자른 세션은 30초까지 기다린다. 다시 온 UI가 잘린 그 UI인지는 알 수 없기 때문이다.
- **멈춘 UI는 화면이 아니다(protocol 4, 2026-12-24).** 전에는 ^Z로 멈춘 UI도 연결이 남아서, 2시간 한도가 걸리지 않았고 쉬는 세션도 끝나지 않았다. 이제 세션 프로세스가 UI마다 1분에 한 번 묻고(`Ping`), 1분 안에 답이 없으면 끊는다. 첫 화면 전체를 쓰는 시간도 이 한도에 든다. 답은 사용자가 아니라 client의 thread가 한다. 다른 빌드의 UI는 이 말을 모르므로, 종료를 말하지 않은 연결을 1분 뒤에 닫는다. 살아 있으면 UI에 알리지 않고 다시 붙는다.
- **끝난 세션은 스스로 돌아오지 않는다.** 잘린 UI는 세션 프로세스가 아직 돌 때만 스스로 붙는다. 멈춘 UI만 있던 쉬는 세션은 끝나고, 다른 UI가 끝냈을 수도 있다. 그러면 UI는 끝을 본 UI와 같은 상태가 되고, 사용자가 다시 시작할 때만 새 프로세스를 띄운다. 묻지 않은 Keychain 창이 뜨지 않게 하려는 것이다. `kill -9`나 버그로 죽은 세션은 전처럼 프로세스가 끝났다고 말한다. 둘은 token으로 가른다. 차례대로 끝난 프로세스만 자기 token을 지운다. 다른 빌드의 세션은 어느 쪽이든 프로세스가 끝났다고 말한다.
- **마지막 UI가 떠난 뒤 줄에 선 프롬프트도 돈다.** 계획은 "새 turn은 시작하지 않는다"인데, pi의 `followUp`은 도는 run의 일부이고 사용자가 이미 보낸 것이다. 버리면 말없이 사라진다. 2시간 안에서만 돈다.
- **대화를 잇는 데 쓰는 것은 둘이다.** 화면은 `view.json`에서, pi는 자기 기록에서 잇는다. 기록은 안쪽의 코드가 쓰므로 바깥의 누구도 내용을 읽지 않는다. 보통 파일이고, 이름이 하나이고, 어디에도 링크가 없고, 256 MiB를 넘지 않을 때만 세션 디렉터리에서 꺼내고, 다음 샌드박스 안으로만 다시 들어간다(`cp04_link_in_place_of_the_record_takes_a_file_out_of_the_home`, `cp11_continued_session_has_forgotten_the_conversation`).
- **기록이 갈 자리는 세션 디렉터리에 적어 둔다.** 이제 모든 시작이 죽은 세션의 디렉터리를 치우므로, 치우는 프로세스는 그 세션을 모를 수 있다. 그래서 pi를 띄우기 직전에 안쪽이 쓸 수 없는 `ro`에 자리를 적고, 치우는 함수 하나가 그것을 읽어 기록을 먼저 꺼낸다. 남은 기록이 적은 때보다 새것이면 건드리지 않아서, 디렉터리가 지워지지 않고 남아도 옛 기록이 새 기록을 덮지 않는다. 다시 여는 세션은 다른 프로세스가 치우고 있으면 30초까지 기다린다. **commit도 같은 함수가 꺼낸다.** 하나가 실패해도 다른 하나는 나오고, 둘 다 나와야 디렉터리를 지운다. 기록을 남기지 못하면 그 세션은 시작하지 않고 까닭을 말한다. 끝이 빠진 채 이어 가면 한 대화의 끝이 둘이 된다(`cp04_killed_session_process_takes_the_commits_or_the_record_along`, `cp04_commits_that_stay_lose_the_record_or_bring_an_old_one_back`).
- **PieCrust의 디렉터리가 열리는 세션은 시작하지 않는다.** 워크스페이스, `.git`, 프로그램, 정책의 경로가 `~/.piecrust`나 `~/Library/Application Support/PieCrust`와 겹치면 거부한다. 앞의 것과 정책의 디렉터리는 `policy`가 이름으로 판단하고, 기록까지 든 뒤의 것 전체는 `boundary`가 파일을 비교해 판단한다(`cp04_workspace_or_policy_opens_the_directories_of_piecrust`).
- **정책 파일의 자리가 바뀌었다.** 워크스페이스의 경로 전체가 이름 하나다: `workspaces/%2FUsers%2Fme%2Fwork/policy.toml`. 전에는 안쪽 워크스페이스의 자리가 바깥 워크스페이스의 자리 안에 있었다(`cp07_policy_of_one_workspace_lies_where_another_looks`). 이름은 255바이트까지라 그보다 긴 경로에서는 세션이 시작하지 않고 까닭을 말한다.
- **빌드 ID는 실행 파일의 hash 하나다.** 계획의 커밋과 수정 여부는 넣지 않았다. 같은 파일이면 같은 빌드이고, 다르면 커밋이 같아도 다른 빌드다.
- **쉬는 동안의 중단은 뒤에 남긴 서버까지 끝낸다.** M1b가 정한 대로다. 다시 붙은 뒤에 되풀이한 중단도 그럴 수 있다. 쉰다는 말은 pi만 하므로 중단을 잃는 것보다 낫다.
- **프로토콜은 아직 1이다.** PieCrust 자신의 말과 pi의 stderr가 사건으로 더해졌지만, 1을 쓰는 빌드가 나간 적이 없어 예시 메시지를 고쳤다. 나간 뒤에는 번호를 올린다.
- **diff와 승인의 자리.** 둘 다 번호가 붙은 사건이 아니라 UI 하나에 보내는 메시지로 넣는다. 자리는 `piecrust_protocol`의 문서에 적었고 메시지는 아직 없다. 목록의 `approvals`는 M3 전까지 0이다.

## 3. 만들다가 드러난 것

- **느려서 잘린 UI가 유일한 UI이면 세션이 끝났다.** 쉬는 세션에 "아무도 없다"가 되기 때문이다. UI는 돌아오는 중에 세션을 잃었다. 처음에는 잘린 뒤에 아무 UI나 오면 기다리기를 그만뒀는데, 다른 UI가 왔다 가면 같은 일이 생겼다. macOS runner에서 드러났고, 이제 시험이 그 순서를 만든다.
- **중단이 사라질 수 있었다.** 출력이 쏟아질 때가 중단이 필요한 때이고, UI가 잘리는 때이기도 하다. client는 돌아온 답이 없는 중단과 종료를 다시 붙은 뒤 한 번 더 보낸다. 확인되지 않은 프롬프트는 다시 보내지 않고 입력란으로 돌려준다.
- **보낸 말이 길에서 사라질 수 있었다.** 연결이 끝날 때 아직 읽지 않은 프롬프트, 그리고 세션을 바꾸기 직전의 중단이 그랬다. 이제 프롬프트는 돌아오고 중단은 먼저 쓴다.
- **거부된 시작을 두 길로 알리고 있었다.** socket으로 보내는 길을 빼도 모든 테스트가 통과했고, stderr 하나로 충분해서 지웠다.

## 4. 확인하지 못했거나 남는 것

| 무엇 | 지금 |
|---|---|
| 제품 바이너리로 여는 세션 | Keychain을 읽으므로 돌리지 않았다 |
| 다른 사용자 ID의 연결 | 확인하는 코드는 있고 시험은 없다. 다른 사용자 계정이 필요하다 |
| 첫 UI를 기다리는 30초, 인사의 5초 말고 다른 시간 제한 | 지나는 것을 시험하지 않았다 |
| 시작하는 도중의 signal, 치우는 프로세스를 기다리는 30초 | 시험하지 않았다 |
| 양쪽이 서로 상대가 읽기를 기다리는 멈춤 | client는 읽으면서 쓴다. 이것을 빼도 실패하는 시험은 만들지 못했다 |
| 끝내면서 commit을 꺼내는 데 30초 넘게 걸리는 세션 | 그동안 다시 여는 UI는 "응답하지 않습니다"를 본다. 1 GB가 15초였다 |
| Finder에서 띄운 GUI | `PATH`에 node가 없을 수 있다. GUI를 붙일 때 본다 |
| 프롬프트 없이 끝난 세션 | 목록에서 숨기지만 디스크에 수백 바이트가 남는다 |
| 세션을 지우는 길 | 없다. 목록은 늘기만 한다 |
| 모델의 선택 | 여전히 상수다. 고르는 화면이 아직 없다 |
| `boundary`와 `session`의 다른 문구 | 정책 파일의 오류와 연결의 문구만 한국어다 |

## 5. 소유자가 정할 것

- **2시간.** 위의 까닭에 동의하지 않으면 `piecrust_session::UNATTENDED` 하나를 바꾼다.
- **256 MiB보다 큰 pi 기록은 남기지 않는다.** 화면의 대화는 남는다. 에이전트는 그 전에 남긴 기록까지만 안다. 남긴 것이 하나도 없을 때만 그 사실을 화면에 알린다.
