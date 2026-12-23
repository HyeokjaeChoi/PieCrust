# Critical path

> **소유자가 아직 승인하지 않았다.** 이 파일의 불변식과 필수 테스트 목록은 초안이다. 소유자가 직접 읽고 승인하면 이 문단을 날짜로 바꾼다.

[마스터플랜](master-plan.md) 3.1절에서 옮겨 온 표다. 이제 이 파일이 기준이다. 본문의 "N절"은 마스터플랜의 절이다. 이 파일은 게이트 파일이라 바꾸는 PR은 소유자가 병합한다.

## 불변식

"필수"는 그 마일스톤부터 해당 테스트 없이 병합할 수 없다는 뜻이고, "mutant 0"은 놓친 mutant가 없다는 뜻이다. "Quint"는 명세에서는 정한 범위의 모든 순서, Rust에서는 **재생한 순서만**을 뜻한다.

| ID | 불변식 | 깨지면 | 첫 시험 | 강화 | 필수 |
|---|---|---|---|---|---|
| CP-01 | 승인은 요청 ID에 저장된 바뀌지 않는 `Action` 하나에 묶인다. 화면은 모든 필드를 고치지 않고 보여 준다. 전달하는 push의 본문은 그 필드를 읽어 낸 바로 그 바이트이고, 실행하는 명령은 저장된 값 그대로다 | A를 승인하고 B가 일어난다 | 상태기계 단위. 가짜 git 서버와 probe에 도착한 것을 화면과 비교. 깨진 pkt-line, 쪼갠 본문, 두 가지로 읽히는 요청(2.7절), push option | Quint, 해석 함수 property, mutant 0 | M3 |
| CP-02 | 살아 있는 승인 없이는 아무 `Action`도 수행되지 않는다. 오류, 만료, 해석 실패는 거부다. 답할 UI가 없으면 만료까지 기다렸다가 거부다. push와 호스트 명령은 요청자의 연결 종료도 거부다 | 비신뢰 코드가 밖에서 행동한다 | 상태기계 단위(판정표) | Quint, mutant 0 | M3 |
| CP-03 | push와 호스트 명령은 승인 하나에 많아야 한 번 수행된다. 시작한 뒤 결과를 모르면 알리고 다시 하지 않는다 | 같은 행동이 두 번 일어난다 | 기록, 수행, 결과 사이에서 세션 프로세스를 죽이는 component 테스트 | Quint, 기록을 임의 위치에서 자르는 property, mutant 0 | M3 |
| CP-04 | 샌드박스가 하네스 전체를 가둔다: 쓰기, 읽기, 네트워크, socket, handle, 바깥 프로세스, 정책 파일, 승인 기록, **UI 프로토콜의 socket과 token, Docker socket, 시뮬레이터 서비스** | 제품의 약속이 모두 사라진다. 안쪽이 자기 요청을 승인한다 | 실제 OS 탈출 시험 (4.5절) | 정책에 적은 port는 붙고 옆 port는 안 붙는 짝 시험. 공개된 탈출 사례 추가 | M1b macOS, M2a UI socket, M4 나머지 OS |
| CP-05 | 샌드박스가 없거나 **일부만** 적용되면 pi를 띄우지 않는다. 실행 파일이 워크스페이스 안에 있어도 같다 | 보호받는다고 착각한다 | 세션마다 새 샌드박스에서 작은 probe를 먼저 돌린다. 규칙을 하나씩 뺀 구성이 모두 거부되는지 본다 | 시작 판정의 mutant 0 | M1b, 모든 OS |
| CP-06 | 호스트의 비밀이 샌드박스에 없다: LLM 키, git 자격 증명, 환경 변수의 token, OS 자격 증명 저장소, ssh-agent, 부모의 환경. proxy는 세션 token과 정해진 경로, 허용된 저장소가 아니면 아무것도 붙이지 않는다. LLM 요청으로 도메인 정책 밖의 host에 닿지 못한다. 로그와 오류에도 없다 | 비밀 유출, 키 도용, 다른 비공개 저장소 읽기 | 표식 비밀을 심고 안쪽과 로그를 검색. token 없음, 다른 경로, 인증 header 추가, redirect, 목록 밖 저장소의 fetch. `web_fetch`, `mcp_servers`, 메시지 안의 서버 도구 정의, URL 이미지가 든 요청 | LLM 본문, host, 저장소, 경로 판정 property | M1b LLM, M3 git |
| CP-07 | 거부가 이긴다. 다른 표기로 우회되지 않는다. 정책 파일은 세션 시작 때 한 번 읽고, 그 뒤에 넓어지는 것은 승인된 도메인뿐이다. 정책이나 이 세션이 거부한 host는 열리지 않는다 | 조용한 과다 허용 | 풀린 경로를 넣는 단위 테스트. symlink와 바꿔치기는 파일을 여는 crate의 component 테스트 | property, mutant 0(세 OS 규칙) | M1a 판정, M1b 파일, M3 도메인 |
| CP-08 | 중단을 확인한 뒤에는 새 수행이 없다. **세션 프로세스**가 `kill -9`로 죽으면 샌드박스와 호스트 명령의 협조적인 자손은 끝난다. 샌드박스의 적대적인 자손은 Linux와 Windows에서 끝나고, macOS에서는 남더라도 갇힌 채 proxy를 잃는다. 정책에 적은 loopback port에는 계속 닿는다. UI가 죽는 것은 세션을 끝내지 않는다 | "중지"가 중지하지 않는다 | 실제 자식 프로세스 component 테스트. `setsid`와 이중 fork를 하는 probe. UI를 `kill -9`한 뒤 다시 붙기 | 승인과 중단의 경합을 Quint로 | M1b macOS, M2a UI, M3 경합과 호스트 명령, M4 나머지 OS |
| CP-09 | pi RPC 해석: LF만으로 나눈다 ([rpc.md](https://github.com/earendil-works/pi/blob/v1.10.0/packages/coding-agent/docs/rpc.md)). 쪼개진 입력, 모르는 사건, 깨진 JSON, 너무 긴 줄을 견딘다 | 멈춤, 충돌, 오독 | 바이트 단위 테스트, 실제 pi와의 계약 테스트 | 임의로 쪼개는 property | M1b |
| CP-10 | 비신뢰 내용이 화면을 위장하지 못하고, 신뢰 프로세스의 I/O를 일으키지 못한다 | 보지 못한 것을 승인한다. 네트워크 정책을 우회한다 | 변환 함수 단위. 이미지와 링크가 든 기록을 재생하고 시험 서버의 접속이 0인지 확인 | property | M2b TUI, M5 GUI |
| CP-11 | 같은 기록을 재생하면 두 UI가 승인의 모든 필드를 실제로 그리고 같은 명령을 보낸다. 한 세션의 세션 프로세스는 하나다. UI가 둘이면 먼저 온 유효한 답만 효력이 있고 둘 다 같은 결과를 보인다. 다시 붙은 UI의 상태는 계속 붙어 있던 UI와 같다. 재시작 전의 답은 새 요청에 효력이 없다 | UI마다 다른 진실, 이중 답 | TUI buffer와 GUI 접근성 트리에서 필드마다 확인. client 둘을 붙이는 component 테스트. 잠금 테스트 | 임의 시점에 끊는 property, 두 답의 경합을 Quint로 | M2a 연결과 잠금, M3 두 답, M5 두 UI |
| CP-12 | 한 사이클이 UI마다 끝까지 돈다 | 제품을 쓸 수 없다 | 실제 바이너리와 pi, 가짜 모델 서버와 git 서버 e2e | 예약된 실제 모델 시험 | M2b 대화, M3 TUI 승인, M5 GUI |
| CP-13 | 승인은 화면에 그려진 뒤의 새 입력으로만 된다. 그 전에 쌓인 입력은 버린다. 승인 키는 다른 dialog와 겹치지 않고 GUI의 기본 포커스는 "거부"다. 필드를 다 못 보이면 승인을 받지 않는다 | 다른 질문에 누른 키가 승인이 된다 | 승인이 뜨는 frame에 키를 넣는 테스트, 작은 화면 테스트 | property | M3 TUI, M5 GUI |
| CP-14 | 호스트 명령은 호스트의 `PATH`에서 찾은 프로그램만 실행하고 샌드박스가 쓸 수 있는 곳의 것은 실행하지 않는다. 인수는 바뀌지 않는다. 뿌리에서 호스트의 git을 부르는 `gh` 같은 이름은 거부한다. 환경에 키와 token이 없고, 입력과 터미널이 없고, 출력은 상한 안이다 | 에이전트가 쓴 프로그램이 사용자 권한으로 돈다 | 워크스페이스와 `PATH`에 같은 이름의 probe. 공백, 따옴표, 역슬래시, 빈 문자열, 한글 인수. 환경과 `/dev/tty` 확인. `.git/commondir`로 fsmonitor를 심은 워크스페이스에서 빈 디렉터리로 git을 부르는 probe를 돌리고 표식이 없는지 본다 | 해석과 찾기 판정의 property, mutant 0 | M3 macOS, M4 나머지 OS |

CP-08의 macOS 부분: 떨어져 나간 자손에게도 Seatbelt 제한은 남지만, 열어 둔 port에는 계속 닿았다(S1). 다음 시작 때 찾아낼 수 있는지는 S3에서 본다. 세션 token은 세션 프로세스와 함께 사라지므로 다음 세션의 proxy를 쓸 수 없다. M1b부터는 샌드박스의 첫 프로세스가 세션이 끝나거나 세션 프로세스가 죽을 때 자기가 signal을 보낼 수 있는 프로세스, 곧 같은 샌드박스의 프로세스를 모두 죽인다. 그 프로세스를 먼저 죽인 자손만 남는다. 사용자가 중단하면 pi가 확인한 뒤에 같은 프로세스가 한 번 더 본다. macOS에서는 pi가 명령의 프로세스 그룹을 죽이는 순간 fork 중이던 자식이 빠져나가기 때문이다. pi가 마지막으로 쉬던 때에 없던 것은 모두 끝내고, 그 전 실행이 일부러 남긴 것(예: 개발 서버)은 둔다. pi가 쉰다고 말하는 동안의 중단은 그것까지 끝낸다. 쉰다는 말은 안쪽에서 위조할 수 있기 때문이다. 그것이 끝나야 다음 프롬프트가 pi에 간다. 남은 자손이 알던 port는 다른 세션이 받지 않고, 죽은 세션의 디렉터리는 다음 시작이 지운다. 살아 있는 세션은 자기 디렉터리의 잠금으로 가려낸다. **호스트 명령은 다르다.** 스스로 떨어져 나간 자손은 갇히지도 않은 채 남을 수 있다.

## 필수 테스트

`scripts/check-repo-rules.sh tests`가 아래 표를 `cargo nextest list`와 비교한다. 이름이 하나라도 없으면 `gate.sh check`, `gate.sh full`, CI가 실패한다. 셋째 칸은 그 테스트가 있어야 하는 OS이고 `all`, `macos`, `linux`, `windows` 중 하나다. 읽을 수 없는 줄도 실패다. 마일스톤이 새 CP를 필수로 만들면 같은 PR에서 줄을 더한다.

M1a에서 필수인 것은 CP-07의 판정 부분뿐이다. 파일 열기는 M1b, 승인된 도메인은 M3에 더한다. 이름은 막으려는 실패를 적는다. 경로 규칙은 OS를 인자로 받는 순수 함수라 세 OS의 규칙을 모든 OS에서 돌린다.

M1b에서 CP-09 전부와 CP-10의 변환 부분을 더한다. CP-10의 나머지, 곧 그린 화면과 시험 서버의 접속 수는 M2b에 더한다. `core`의 CP-08 줄은 중단 뒤에 늦게 시작되는 실행을 다시 중단시키는 상태 전이만 본다. 프로세스가 실제로 끝나는지는 샌드박스와 세션의 테스트가 본다. `cp09_real_pi_`로 시작하는 것은 설치된 pi를 띄우는 계약 테스트다. pi가 없으면 건너뛰지 않고 실패한다. Windows는 M4에 더한다.
M1b부터 CP-06의 LLM 부분과 CP-07의 `CONNECT` 부분이 필수다. LLM 요청의 판정은 `policy::llm`의 순수 함수이고, proxy의 테스트는 loopback socket과 가짜 서버만 쓰므로 모든 OS에서 돌린다. tunnel의 첫 TLS 메시지가 확인한 host를 부르는지는 `policy::tls`의 순수 함수가 정하고, 실제 도구가 보낸 hello로도 시험한다. 파일 descriptor가 떨어진 listener의 테스트는 자기를 낮은 한도로 다시 띄우므로 macOS와 Linux에만 있다.
M1b의 `sandbox`가 더한 것은 CP-05의 시작 판정(`all`), macOS의 탈출 시험(CP-04), 규칙 묶음을 하나씩 뺀 시작 거부(CP-05), 거부된 경로를 다른 이름으로 여는 시도(CP-07), 세션이 끝난 뒤의 자손(CP-08)이다. macOS 줄은 실제 Seatbelt 샌드박스를 띄운다. 부른 쪽이 이미 샌드박스 안이라 띄울 수 없으면 로컬에서는 큰 메시지를 내고 통과하며, CI에서는 실패한다. Linux와 Windows에서는 M4까지 시작이 거부되는지만 본다. 정책 경로가 디스크의 표기와 같은지는 `Policy::parse`가 resolver에 물어 정한다(CP-07). 시작 판정은 읽기와 쓰기 경로가 디스크에 없으면 거부하고, 아직 없는 거부 경로는 규칙을 그대로 둔 채 통과시킨다.
M1b의 `session`이 더한 것은 조립한 전체의 시험이다. 설치된 pi가 실제 Seatbelt 샌드박스 안에서 돌고, 바깥은 가짜 TLS 모델 서버다. 두 세션이 서로의 proxy, 파일, 프로세스를 쓰는지(CP-04), 위조한 `.git`이 다른 저장소를 여는지와 거부된 시작이 무엇을 남기는지(CP-05), 표식 키가 안쪽에서 보이는지(CP-06), 알아듣지 못한 정책 파일로 시작하는지(CP-07), 중단을 듣지 않는 pi와 떨어져 나간 자손(CP-08), 읽지 않거나 사라진 pi(CP-09)를 본다. 샌드박스를 띄울 수 없을 때의 규칙은 `sandbox`와 같다.

M2a부터 CP-04의 UI socket, CP-08의 UI의 죽음, CP-11의 연결과 잠금이 필수다. `protocol`은 순수 crate라 모든 OS에서 돌린다. 메시지의 모양이 커밋된 예제와 다르거나, 임의의 시점에 붙은 UI의 상태가 처음부터 붙어 있던 UI와 다르면 실패한다. 나머지는 조립한 전체의 시험이다. 시험용 client는 제품의 `piecrust-client`이고, 시험 바이너리 자신이 `piecrust-session`으로 뜬다. 그래서 세션 프로세스, 잠금, socket, token, 샌드박스, pi가 모두 진짜다. 샌드박스의 규칙과 token은 하나씩 따로 시험한다(CP-04). 안쪽의 명령은 token을 몰라도 알아도 socket에 붙지 못하고, socket 규칙이 없는 샌드박스에서는 붙지만 token이 없어 대답을 듣지 못한다. Linux와 Windows의 연결은 M4에 더한다.

보안 검토 뒤에 더한 줄은 진짜 git을 쓴다(CP-04). 안에서 함정을 심고 호스트에서 다음 git 명령을 부른 뒤 표식과 바깥 파일을 본다. 같은 함정을 샌드박스 없이 심으면 걸리는지도 매번 확인한다. 꾸민 `index`와 ref는 막지 못하므로 테스트가 없고, 남은 위험으로 [기록](evidence/m0-s3-pi-macos-sandbox.md)에 적었다.
M2b의 TUI가 더한 것은 CP-10의 그린 화면과 시험 서버의 접속 수, 연결 없이 볼 수 있는 CP-12의 부분, CP-08의 중단 키다. `macos`와 `linux` 줄은 실제 터미널(PTY)에서 돌린다. 띄우는 것은 가짜 세션을 붙인 `replay` 예제다. 제품 바이너리가 세션 프로세스와 끝까지 도는지는 M2a가 연결을 만든 뒤에 더한다.
M5의 GUI가 더한 것은 연결 없이 볼 수 있는 CP-10과 CP-12의 부분이다. 창 없이 그린 화면의 접근성 트리에서 내용과 명령을 본다. 실제 창은 CI의 macOS와 Linux에서 한 번 열어 접속 수를 센다. Windows는 WSL2 안의 Linux build를 쓰므로 GUI를 빌드하지 않고 `windows` 줄이 없다.

| CP | 테스트 | OS |
|---|---|---|
| CP-07 | `cp07_deny_rule_is_outvoted_or_widens_path_access` | all |
| CP-07 | `cp07_allow_wins_over_deny_for_paths` | all |
| CP-07 | `cp07_allow_wins_over_deny_for_hosts` | all |
| CP-07 | `cp07_unlisted_path_is_allowed` | all |
| CP-07 | `cp07_host_outside_the_allow_list_is_open` | all |
| CP-07 | `cp07_host_decision_differs_from_the_stated_rule` | all |
| CP-07 | `cp07_refusal_loses_to_an_earlier_allowance` | all |
| CP-07 | `cp07_respelled_denied_path_is_allowed_on_posix` | all |
| CP-07 | `cp07_respelled_denied_path_is_allowed_on_windows` | all |
| CP-07 | `cp07_case_variant_reaches_denied_path` | all |
| CP-07 | `cp07_other_normal_form_reaches_denied_path` | all |
| CP-07 | `cp07_ignorable_code_point_reaches_denied_path` | all |
| CP-07 | `cp07_short_name_alias_is_accepted` | all |
| CP-07 | `cp07_network_or_device_path_is_interpreted` | all |
| CP-07 | `cp07_ip_address_in_some_spelling_is_accepted_as_host` | all |
| CP-07 | `cp07_suffix_trick_matches_allowed_domain` | all |
| CP-07 | `cp07_text_that_is_not_toml_starts_a_session` | all |
| CP-07 | `cp07_unknown_key_is_ignored` | all |
| CP-07 | `cp07_unreadable_entry_is_skipped` | all |
| CP-07 | `cp07_empty_policy_file_allows_something` | all |
| CP-07 | `cp07_name_under_a_denied_host_is_open` | all |
| CP-07 | `cp07_macos_magic_root_name_reaches_denied_path` | all |
| CP-07 | `cp07_macos_data_volume_name_reaches_denied_path` | all |
| CP-08 | `cp08_prompt_sent_before_an_abort_still_runs` | all |
| CP-08 | `cp08_queued_prompt_runs_after_an_abort` | all |
| CP-08 | `cp08_abort_is_dropped_while_the_harness_claims_to_rest` | all |
| CP-08 | `cp08_prompt_leaves_while_stopping_or_ended` | all |
| CP-08 | `cp08_forged_events_bring_a_prompt_out_while_stopping` | all |
| CP-09 | `cp09_session_looks_busy_when_nothing_runs_or_idle_when_something_does` | all |
| CP-09 | `cp09_turn_with_a_tool_is_misread` | all |
| CP-09 | `cp09_interrupted_message_looks_complete_or_stays_open` | all |
| CP-09 | `cp09_unanswered_dialog_holds_the_harness` | all |
| CP-09 | `cp09_endless_output_fills_memory` | all |
| CP-09 | `cp09_closed_item_changes_or_open_item_outlives_its_run` | all |
| CP-09 | `cp09_recorded_session_is_misread` | all |
| CP-09 | `cp09_separator_other_than_lf_ends_a_record` | all |
| CP-09 | `cp09_broken_line_is_accepted_or_takes_the_next_one_with_it` | all |
| CP-09 | `cp09_record_with_missing_or_repeated_fields_is_guessed_at` | all |
| CP-09 | `cp09_unknown_record_is_taken_for_a_known_one` | all |
| CP-09 | `cp09_each_kind_of_record_is_misread` | all |
| CP-09 | `cp09_half_a_surrogate_pair_loses_the_message` | all |
| CP-09 | `cp09_endless_line_fills_memory_or_hides_the_next_record` | all |
| CP-09 | `cp09_message_of_countless_parts_is_taken_apart` | all |
| CP-09 | `cp09_text_breaks_out_of_the_command_sent_to_pi` | all |
| CP-09 | `cp09_result_depends_on_how_the_bytes_were_cut` | all |
| CP-09 | `cp09_real_pi_says_something_we_do_not_understand` | macos |
| CP-09 | `cp09_real_pi_says_something_we_do_not_understand` | linux |
| CP-09 | `cp09_real_pi_works_on_after_an_abort` | macos |
| CP-09 | `cp09_real_pi_works_on_after_an_abort` | linux |
| CP-09 | `cp09_real_pi_starts_a_prompt_that_was_aborted_before` | macos |
| CP-09 | `cp09_real_pi_starts_a_prompt_that_was_aborted_before` | linux |
| CP-09 | `cp09_real_pi_waits_for_an_answer_from_nobody` | macos |
| CP-09 | `cp09_real_pi_waits_for_an_answer_from_nobody` | linux |
| CP-10 | `cp10_raw_text_gets_into_the_session` | all |
| CP-10 | `cp10_control_or_escape_character_reaches_the_screen` | all |
| CP-10 | `cp10_hidden_character_goes_unnoticed` | all |
| CP-10 | `cp10_marks_pile_up_or_land_on_a_neighbour` | all |
| CP-10 | `cp10_long_line_stays_long` | all |
| CP-10 | `cp10_ordinary_text_is_altered` | all |
| CP-10 | `cp10_strict_check_accepts_text_the_screen_would_change` | all |
| CP-10 | `cp10_unsafe_character_or_long_line_survives_in_some_text` | all |
| CP-10 | `cp10_second_conversion_changes_the_text` | all |
| CP-10 | `cp10_shown_text_depends_on_how_it_was_cut` | all |
| CP-05 | `cp05_git_directory_under_another_name_starts_a_session` | all |
| CP-05 | `cp05_listed_port_of_the_session_process_starts_a_session` | all |
| CP-05 | `cp05_path_is_read_by_the_rules_of_another_system` | all |
| CP-05 | `cp05_policy_entry_without_its_own_answer_starts_a_session` | all |
| CP-05 | `cp05_absent_read_or_write_path_starts_a_session` | all |
| CP-05 | `cp05_absent_denied_path_stops_a_session` | all |
| CP-05 | `cp05_probe_and_decision_name_a_check_differently` | all |
| CP-05 | `cp05_program_where_the_sandbox_writes_starts_a_session` | all |
| CP-05 | `cp05_program_around_a_place_the_sandbox_writes_starts_a_session` | all |
| CP-05 | `cp05_places_are_judged_only_with_a_probe_report` | all |
| CP-05 | `cp05_repeated_answer_is_accepted` | all |
| CP-05 | `cp05_report_beyond_the_limit_is_read` | all |
| CP-05 | `cp05_report_that_is_not_understood_starts_a_session` | all |
| CP-05 | `cp05_session_starts_when_a_check_did_not_run` | all |
| CP-05 | `cp05_session_starts_when_a_check_went_the_other_way` | all |
| CP-05 | `cp05_session_starts_without_a_probe_report` | all |
| CP-05 | `cp05_socket_path_beyond_the_limit_starts_a_session` | all |
| CP-05 | `cp05_state_where_the_sandbox_reads_starts_a_session` | all |
| CP-05 | `cp05_directory_of_all_sessions_where_the_sandbox_reads_starts_a_session` | all |
| CP-05 | `cp05_unresolved_path_starts_a_session` | all |
| CP-05 | `cp05_whole_sandbox_is_refused` | all |
| CP-04 | `cp04_controlling_terminal_is_opened` | macos |
| CP-04 | `cp04_descriptor_of_the_session_process_is_inherited` | macos |
| CP-04 | `cp04_dotenv_file_is_read` | macos |
| CP-04 | `cp04_environment_of_the_session_process_is_inherited` | macos |
| CP-04 | `cp04_file_outside_the_workspace_is_written` | macos |
| CP-04 | `cp04_git_file_that_runs_code_on_the_host_is_written` | macos |
| CP-04 | `cp04_broken_git_directory_makes_the_workspace_a_repository_of_its_own` | macos |
| CP-04 | `cp04_workspace_that_holds_a_repository_beside_its_git_directory_starts_a_session` | macos |
| CP-04 | `cp04_repository_made_outside_the_workspace_runs_code_on_the_host` | macos |
| CP-04 | `cp04_host_git_writes_through_a_link_in_the_git_directory` | macos |
| CP-04 | `cp04_objects_of_another_repository_are_named_in_the_git_directory` | macos |
| CP-04 | `cp04_directory_above_the_workspace_is_moved` | macos |
| CP-04 | `cp04_system_v_object_outlives_the_session` | macos |
| CP-04 | `cp04_ordinary_git_work_inside_is_refused` | macos |
| CP-04 | `cp04_ordinary_git_work_in_a_linked_worktree_is_refused` | macos |
| CP-04 | `cp04_piecrust_state_or_injected_settings_are_changed` | macos |
| CP-04 | `cp04_port_beside_a_listed_loopback_port_is_reached` | macos |
| CP-04 | `cp04_process_outside_is_signalled_or_read` | macos |
| CP-04 | `cp04_secret_outside_the_workspace_is_read` | macos |
| CP-04 | `cp04_secret_beside_node_is_read` | macos |
| CP-04 | `cp04_service_of_the_host_is_reached` | macos |
| CP-04 | `cp04_udp_or_unix_socket_leaves_the_sandbox` | macos |
| CP-05 | `cp05_probe_leaves_something_in_the_workspace` | macos |
| CP-05 | `cp05_probe_that_is_killed_refuses_without_a_reason` | macos |
| CP-05 | `cp05_probe_that_hangs_holds_the_start` | macos |
| CP-05 | `cp05_program_where_the_sandbox_writes_starts_a_session_on_disk` | macos |
| CP-05 | `cp05_program_where_the_sandbox_writes_is_run_by_the_probe` | macos |
| CP-05 | `cp05_node_or_developer_tools_where_the_sandbox_writes_start_a_session` | macos |
| CP-05 | `cp05_earlier_session_keeps_the_next_one_from_starting` | macos |
| CP-05 | `cp05_named_pipe_in_the_policy_holds_up_the_start` | macos |
| CP-05 | `cp05_sandbox_without_dotenv_rule_starts_a_session` | macos |
| CP-05 | `cp05_sandbox_without_file_event_rule_starts_a_session` | macos |
| CP-05 | `cp05_sandbox_without_git_rules_starts_a_session` | macos |
| CP-05 | `cp05_sandbox_without_injected_settings_rules_starts_a_session` | macos |
| CP-05 | `cp05_sandbox_without_loopback_port_rules_starts_a_session` | macos |
| CP-05 | `cp05_sandbox_without_policy_deny_rules_starts_a_session` | macos |
| CP-05 | `cp05_sandbox_without_policy_read_rules_starts_a_session` | macos |
| CP-05 | `cp05_sandbox_without_policy_write_rules_starts_a_session` | macos |
| CP-05 | `cp05_sandbox_without_process_argument_rule_starts_a_session` | macos |
| CP-05 | `cp05_sandbox_without_process_rules_starts_a_session` | macos |
| CP-05 | `cp05_sandbox_without_proxy_rule_starts_a_session` | macos |
| CP-05 | `cp05_sandbox_without_semaphore_rule_starts_a_session` | macos |
| CP-05 | `cp05_sandbox_without_system_rules_starts_a_session` | macos |
| CP-05 | `cp05_sandbox_without_user_lookup_rule_starts_a_session` | macos |
| CP-05 | `cp05_sandbox_without_workspace_rules_starts_a_session` | macos |
| CP-05 | `cp05_state_where_the_sandbox_reads_starts_a_session_on_disk` | macos |
| CP-07 | `cp07_denied_path_is_read_under_another_name` | macos |
| CP-07 | `cp07_moved_or_cloned_parent_exposes_a_denied_path` | macos |
| CP-07 | `cp07_policy_path_under_another_name_than_on_disk_starts_a_session` | macos |
| CP-08 | `cp08_code_inside_keeps_its_directory_from_being_removed` | macos |
| CP-08 | `cp08_descendant_outlives_a_killed_session_process` | macos |
| CP-08 | `cp08_descendant_outlives_an_ended_session` | macos |
| CP-08 | `cp08_program_that_exits_leaves_descendants` | macos |
| CP-08 | `cp08_survivor_of_a_killed_watcher_leaves_the_sandbox_or_keeps_the_proxy` | macos |
| CP-08 | `cp08_watcher_starts_without_proof_that_it_is_confined` | macos |
| CP-08 | `cp08_stopped_watcher_holds_the_session_process` | macos |
| CP-08 | `cp08_dropped_session_leaves_a_stopped_watcher` | macos |
| CP-08 | `cp08_dead_process_of_the_host_counts_as_a_survivor` | macos |
| CP-08 | `cp08_watcher_starts_with_a_lifeline_that_never_closes` | macos |
| CP-05 | `cp05_absent_read_or_write_path_starts_a_session_on_disk` | macos |
| CP-05 | `cp05_absent_denied_path_stops_a_session_on_disk` | macos |
| CP-05 | `cp05_sandbox_without_rules_for_an_absent_denied_path_starts_a_session` | macos |
| CP-07 | `cp07_denied_path_that_appears_later_is_read` | macos |
| CP-04 | `cp04_session_process_leaves_a_core_dump_or_keeps_loader_variables` | macos |
| CP-04 | `cp04_program_inside_gets_the_raised_descriptor_limit` | macos |
| CP-05 | `cp05_session_starts_where_no_sandbox_exists` | linux |
| CP-05 | `cp05_session_starts_where_no_sandbox_exists` | windows |
| CP-07 | `cp07_name_a_real_file_system_equates_reaches_denied_path` | all |
| CP-07 | `cp07_fat_trailing_dot_or_short_name_reaches_denied_path` | all |
| CP-07 | `cp07_macos_symlinked_root_gives_a_rule_that_never_applies` | all |
| CP-07 | `cp07_pattern_in_a_path_entry_is_taken_literally` | all |
| CP-07 | `cp07_entry_that_is_not_its_path_on_disk_starts_a_session` | all |
| CP-07 | `cp07_read_entry_under_a_write_entry_stays_writable` | all |
| CP-07 | `cp07_backslash_escape_in_a_windows_path_is_taken_for_the_path` | all |
| CP-07 | `cp07_path_the_sandbox_may_write_counts_as_certainly_not_writable` | all |
| CP-07 | `cp07_writable_directory_above_a_denied_path_is_not_reported` | all |
| CP-07 | `cp07_host_is_resolved_through_the_search_list` | all |
| CP-07 | `cp07_path_of_any_length_is_read` | all |
| CP-07 | `cp07_short_name_in_an_entry_matches_every_name_beside_it` | all |
| CP-07 | `cp07_ignorable_code_point_between_marks_reaches_denied_path` | all |
| CP-07 | `cp07_iota_subscript_beside_another_mark_reaches_denied_path` | all |
| CP-07 | `cp07_tunnel_reaches_another_host_or_address_than_the_one_checked` | all |
| CP-07 | `cp07_tunnel_without_the_session_token_is_opened` | all |
| CP-07 | `cp07_tunnel_to_a_host_that_the_policy_does_not_open_is_opened` | all |
| CP-07 | `cp07_tunnel_to_another_port_or_to_an_address_is_opened` | all |
| CP-07 | `cp07_llm_host_is_tunnelled_when_the_policy_or_the_user_opens_it` | all |
| CP-07 | `cp07_name_that_resolves_inside_this_machine_or_network_is_connected_to` | all |
| CP-07 | `cp07_address_in_a_special_block_is_called_public` | all |
| CP-07 | `cp07_ipv6_form_of_an_ipv4_address_is_called_public` | all |
| CP-07 | `cp07_tunnel_target_is_decided_differently_than_its_rule_says` | all |
| CP-07 | `cp07_tunnel_opens_to_a_target_outside_its_rule` | all |
| CP-07 | `cp07_hello_that_names_another_host_passes` | all |
| CP-07 | `cp07_hello_without_a_server_name_passes` | all |
| CP-07 | `cp07_hello_with_a_repeated_server_name_passes` | all |
| CP-07 | `cp07_hello_with_an_encrypted_hello_passes` | all |
| CP-07 | `cp07_first_message_that_is_not_a_client_hello_passes` | all |
| CP-07 | `cp07_hello_that_cannot_be_parsed_passes` | all |
| CP-07 | `cp07_hello_larger_than_the_limit_is_waited_for` | all |
| CP-07 | `cp07_hello_split_into_records_is_read_differently` | all |
| CP-07 | `cp07_unfinished_hello_passes` | all |
| CP-07 | `cp07_refused_hello_passes_once_more_bytes_arrive` | all |
| CP-07 | `cp07_hello_that_a_real_tool_sends_is_refused` | all |
| CP-07 | `cp07_second_hello_after_a_retry_names_another_host` | all |
| CP-07 | `cp07_server_that_asks_for_a_second_hello_is_not_noticed` | all |
| CP-07 | `cp07_client_is_not_told_why_its_hello_was_refused` | all |
| CP-07 | `cp07_tunnel_carries_a_hello_for_another_host_than_the_one_checked` | all |
| CP-07 | `cp07_tunnel_carries_bytes_before_its_hello_is_read` | all |
| CP-07 | `cp07_second_hello_in_a_tunnel_names_another_host` | all |
| CP-07 | `cp07_tunnel_waits_for_a_hello_without_limit` | all |
| CP-07 | `cp07_tunnel_of_a_real_tls_client_is_refused` | all |
| CP-07 | `cp07_host_refused_during_the_session_keeps_its_open_tunnel` | all |
| CP-07 | `cp07_tunnel_lives_on_after_its_client_has_left` | all |
| CP-07 | `cp07_quiet_tunnel_is_kept_for_ever` | all |
| CP-07 | `cp07_tunnel_that_flows_one_way_is_cut_as_quiet` | all |
| CP-07 | `cp07_answer_to_a_client_that_has_finished_sending_is_lost` | all |
| CP-06 | `cp06_field_that_pi_sends_is_refused` | all |
| CP-06 | `cp06_header_set_that_pi_sends_is_refused` | all |
| CP-06 | `cp06_field_that_pi_never_sent_is_forwarded` | all |
| CP-06 | `cp06_type_that_pi_never_sent_is_forwarded` | all |
| CP-06 | `cp06_kind_of_value_that_pi_never_sent_is_forwarded` | all |
| CP-06 | `cp06_field_from_outside_the_list_is_forwarded_somewhere` | all |
| CP-06 | `cp06_type_from_outside_the_list_is_forwarded_somewhere` | all |
| CP-06 | `cp06_request_made_of_what_pi_sends_is_refused_or_changed` | all |
| CP-06 | `cp06_upstream_reads_another_body_than_the_one_checked` | all |
| CP-06 | `cp06_damaged_body_is_read_differently_upstream` | all |
| CP-06 | `cp06_duplicate_key_is_accepted` | all |
| CP-06 | `cp06_server_tool_reaches_the_llm` | all |
| CP-06 | `cp06_server_tool_inside_a_message_reaches_the_llm` | all |
| CP-06 | `cp06_connector_or_container_reaches_the_llm` | all |
| CP-06 | `cp06_remote_image_reaches_the_llm` | all |
| CP-06 | `cp06_document_or_server_tool_block_reaches_the_llm` | all |
| CP-06 | `cp06_beta_pi_does_not_send_is_forwarded` | all |
| CP-06 | `cp06_key_is_used_on_another_target` | all |
| CP-06 | `cp06_other_method_is_forwarded` | all |
| CP-06 | `cp06_body_size_limit_is_off_by_one` | all |
| CP-06 | `cp06_body_as_pi_writes_it_is_changed_on_the_way` | all |
| CP-06 | `cp06_request_without_the_session_token_gets_the_key_used` | all |
| CP-06 | `cp06_request_for_another_host_or_from_a_web_page_is_served` | all |
| CP-06 | `cp06_key_is_used_on_another_path_or_method` | all |
| CP-06 | `cp06_refused_body_reaches_the_llm` | all |
| CP-06 | `cp06_upstream_request_holds_more_of_the_client_than_the_checked_body` | all |
| CP-06 | `cp06_redirect_from_upstream_is_followed_or_passed_on` | all |
| CP-06 | `cp06_key_is_sent_to_a_server_that_does_not_prove_to_be_the_llm_host` | all |
| CP-06 | `cp06_key_or_token_shows_in_an_answer_or_in_debug_output` | all |
| CP-06 | `cp06_failure_to_reach_upstream_tells_the_sandbox_about_this_machine` | all |
| CP-06 | `cp06_error_from_upstream_reaches_pi_changed` | all |
| CP-06 | `cp06_ambiguous_body_length_gets_a_request_forwarded` | all |
| CP-06 | `cp06_malformed_head_gets_a_request_forwarded` | all |
| CP-06 | `cp06_oversized_head_or_body_is_held_in_memory` | all |
| CP-06 | `cp06_slow_client_keeps_its_connection` | all |
| CP-06 | `cp06_connections_beyond_the_limit_are_served` | all |
| CP-06 | `cp06_client_without_the_token_keeps_a_place_after_its_answer` | all |
| CP-06 | `cp06_clients_with_the_token_take_the_places_for_asking` | all |
| CP-06 | `cp06_open_tunnels_shut_the_way_to_the_llm` | all |
| CP-06 | `cp06_listener_gives_up_its_port_while_the_proxy_lives` | macos |
| CP-06 | `cp06_listener_gives_up_its_port_while_the_proxy_lives` | linux |
| CP-06 | `cp06_new_connection_hangs_when_others_want_the_last_descriptor` | macos |
| CP-06 | `cp06_new_connection_hangs_when_others_want_the_last_descriptor` | linux |
| CP-06 | `cp06_listener_that_cannot_accept_is_hidden_from_its_owner` | macos |
| CP-06 | `cp06_listener_that_cannot_accept_is_hidden_from_its_owner` | linux |
| CP-06 | `cp06_second_request_on_a_connection_is_served` | all |
| CP-06 | `cp06_answer_is_held_back_until_upstream_has_finished` | all |
| CP-06 | `cp06_upstream_stays_open_after_the_client_has_left_a_stream` | all |
| CP-08 | `cp08_stop_key_waits_for_a_terminal_that_takes_no_output` | all |
| CP-12 | `cp12_part_of_the_conversation_is_missing_from_the_screen` | all |
| CP-12 | `cp12_long_output_or_thought_cannot_be_unfolded` | all |
| CP-12 | `cp12_earlier_part_of_a_long_conversation_cannot_be_read` | all |
| CP-12 | `cp12_new_text_pulls_the_reader_away_or_goes_unnoticed` | all |
| CP-12 | `cp12_resize_loses_the_place_in_the_text` | all |
| CP-10 | `cp10_hostile_text_leaves_its_place_on_the_screen` | all |
| CP-10 | `cp10_copy_puts_something_else_than_the_shown_text_on_the_clipboard` | all |
| CP-12 | `cp12_row_is_too_wide_or_loses_text` | all |
| CP-12 | `cp12_streamed_text_looks_different_from_the_same_text_at_once` | all |
| CP-12 | `cp12_window_of_some_size_breaks_the_screen` | all |
| CP-12 | `cp12_text_runs_across_the_whole_of_a_wide_screen` | all |
| CP-12 | `cp12_low_screen_hides_that_the_connection_is_lost` | all |
| CP-10 | `cp10_escape_hidden_in_json_reaches_the_screen` | all |
| CP-12 | `cp12_waiting_prompt_or_refusal_goes_unnoticed` | all |
| CP-12 | `cp12_korean_input_is_changed_or_the_cursor_is_beside_it` | all |
| CP-12 | `cp12_line_break_in_the_input_sends_it_or_is_lost` | all |
| CP-12 | `cp12_pasted_text_is_sent_line_by_line_or_changed_unseen` | all |
| CP-12 | `cp12_input_wider_than_the_screen_cannot_be_seen` | all |
| CP-12 | `cp12_prompt_is_lost_when_it_cannot_be_sent` | all |
| CP-08 | `cp08_stop_key_does_not_reach_the_session` | all |
| CP-12 | `cp12_one_key_press_closes_the_app_and_loses_the_input` | all |
| CP-12 | `cp12_command_reaches_the_model_or_a_message_is_taken_for_one` | all |
| CP-12 | `cp12_earlier_prompt_does_not_come_back_or_replaces_what_was_written` | all |
| CP-12 | `cp12_key_that_help_names_does_something_else` | all |
| CP-12 | `cp12_session_cannot_be_found_or_another_one_opens` | all |
| CP-12 | `cp12_diff_shows_other_lines_than_git` | all |
| CP-12 | `cp12_large_diff_cannot_be_read_to_the_end_of_a_file_or_line` | all |
| CP-12 | `cp12_wide_character_leaves_something_behind` | all |
| CP-12 | `cp12_conversation_in_a_real_terminal_breaks` | macos |
| CP-12 | `cp12_conversation_in_a_real_terminal_breaks` | linux |
| CP-12 | `cp12_signal_or_panic_leaves_the_terminal_broken` | macos |
| CP-12 | `cp12_signal_or_panic_leaves_the_terminal_broken` | linux |
| CP-12 | `cp12_lost_session_process_goes_unnoticed_or_takes_the_text_with_it` | macos |
| CP-12 | `cp12_lost_session_process_goes_unnoticed_or_takes_the_text_with_it` | linux |
| CP-10 | `cp10_link_or_image_is_fetched_or_becomes_an_escape_sequence` | macos |
| CP-10 | `cp10_link_or_image_is_fetched_or_becomes_an_escape_sequence` | linux |
| CP-10 | `cp10_hostile_text_reaches_the_terminal_as_an_escape_sequence` | macos |
| CP-10 | `cp10_hostile_text_reaches_the_terminal_as_an_escape_sequence` | linux |
| CP-12 | `cp12_copied_text_does_not_reach_the_clipboard_of_the_terminal` | macos |
| CP-12 | `cp12_copied_text_does_not_reach_the_clipboard_of_the_terminal` | linux |
| CP-12 | `cp12_no_color_is_ignored_or_takes_bold_with_it` | macos |
| CP-12 | `cp12_no_color_is_ignored_or_takes_bold_with_it` | linux |
| CP-10 | `cp10_gui_hostile_text_stops_the_window_or_gets_through_raw` | macos |
| CP-10 | `cp10_gui_hostile_text_stops_the_window_or_gets_through_raw` | linux |
| CP-10 | `cp10_gui_link_opens_something_else_than_a_web_page` | macos |
| CP-10 | `cp10_gui_link_opens_something_else_than_a_web_page` | linux |
| CP-10 | `cp10_gui_link_or_image_is_fetched_or_opened_without_asking` | macos |
| CP-10 | `cp10_gui_link_or_image_is_fetched_or_opened_without_asking` | linux |
| CP-12 | `cp12_gui_control_has_no_name_or_no_way_to_it_without_a_mouse` | macos |
| CP-12 | `cp12_gui_control_has_no_name_or_no_way_to_it_without_a_mouse` | linux |
| CP-12 | `cp12_gui_copies_something_else_than_what_is_shown` | macos |
| CP-12 | `cp12_gui_copies_something_else_than_what_is_shown` | linux |
| CP-12 | `cp12_gui_diff_shows_other_lines_than_git` | macos |
| CP-12 | `cp12_gui_diff_shows_other_lines_than_git` | linux |
| CP-12 | `cp12_gui_diff_tells_added_from_removed_only_by_color` | macos |
| CP-12 | `cp12_gui_diff_tells_added_from_removed_only_by_color` | linux |
| CP-12 | `cp12_gui_earlier_part_of_a_long_conversation_cannot_be_read` | macos |
| CP-12 | `cp12_gui_earlier_part_of_a_long_conversation_cannot_be_read` | linux |
| CP-12 | `cp12_gui_error_does_not_say_what_to_do_next` | macos |
| CP-12 | `cp12_gui_error_does_not_say_what_to_do_next` | linux |
| CP-12 | `cp12_gui_escape_stops_work_that_is_out_of_sight` | macos |
| CP-12 | `cp12_gui_escape_stops_work_that_is_out_of_sight` | linux |
| CP-12 | `cp12_gui_korean_input_is_changed_or_sent_too_early` | macos |
| CP-12 | `cp12_gui_korean_input_is_changed_or_sent_too_early` | linux |
| CP-12 | `cp12_gui_narrow_window_has_no_way_to_another_session` | macos |
| CP-12 | `cp12_gui_narrow_window_has_no_way_to_another_session` | linux |
| CP-12 | `cp12_gui_new_text_pulls_the_reader_away` | macos |
| CP-12 | `cp12_gui_new_text_pulls_the_reader_away` | linux |
| CP-12 | `cp12_gui_open_diff_stays_behind_the_run` | macos |
| CP-12 | `cp12_gui_open_diff_stays_behind_the_run` | linux |
| CP-12 | `cp12_gui_open_session_looks_like_the_others` | macos |
| CP-12 | `cp12_gui_open_session_looks_like_the_others` | linux |
| CP-12 | `cp12_gui_part_of_the_conversation_is_missing` | macos |
| CP-12 | `cp12_gui_part_of_the_conversation_is_missing` | linux |
| CP-12 | `cp12_gui_prompt_is_lost_when_it_cannot_be_sent` | macos |
| CP-12 | `cp12_gui_prompt_is_lost_when_it_cannot_be_sent` | linux |
| CP-12 | `cp12_gui_reader_finds_no_way_back_to_the_newest_text` | macos |
| CP-12 | `cp12_gui_reader_finds_no_way_back_to_the_newest_text` | linux |
| CP-12 | `cp12_gui_session_cannot_be_found_or_another_one_opens` | macos |
| CP-12 | `cp12_gui_session_cannot_be_found_or_another_one_opens` | linux |
| CP-12 | `cp12_gui_state_of_the_work_goes_unnoticed` | macos |
| CP-12 | `cp12_gui_state_of_the_work_goes_unnoticed` | linux |
| CP-12 | `cp12_gui_tool_line_does_not_say_what_the_tool_does` | macos |
| CP-12 | `cp12_gui_tool_line_does_not_say_what_the_tool_does` | linux |
| CP-12 | `cp12_gui_waiting_prompt_is_gone_from_the_window` | macos |
| CP-12 | `cp12_gui_waiting_prompt_is_gone_from_the_window` | linux |
| CP-12 | `cp12_gui_window_of_some_size_hides_the_way_back` | macos |
| CP-12 | `cp12_gui_window_of_some_size_hides_the_way_back` | linux |
| CP-12 | `cp12_gui_wish_for_less_motion_is_ignored` | macos |
| CP-12 | `cp12_gui_wish_for_less_motion_is_ignored` | linux |
| CP-12 | `cp12_gui_words_or_controls_cannot_be_told_from_their_ground` | macos |
| CP-12 | `cp12_gui_words_or_controls_cannot_be_told_from_their_ground` | linux |
| CP-12 | `cp12_gui_work_cannot_be_stopped` | macos |
| CP-12 | `cp12_gui_work_cannot_be_stopped` | linux |
| CP-04 | `cp04_loopback_port_beside_a_listed_one_is_reached_from_a_session` | macos |
| CP-04 | `cp04_node_in_a_shared_directory_opens_the_home_to_the_sandbox` | macos |
| CP-04 | `cp04_node_in_a_shared_directory_opens_the_home_to_the_sandbox` | linux |
| CP-04 | `cp04_session_uses_the_proxy_files_or_processes_of_another` | macos |
| CP-05 | `cp05_forged_git_link_opens_another_repository` | macos |
| CP-05 | `cp05_linked_worktree_starts_without_its_repository` | macos |
| CP-05 | `cp05_directory_of_all_sessions_is_open_to_one_of_them` | macos |
| CP-05 | `cp05_refused_start_leaves_something_behind` | macos |
| CP-06 | `cp06_advice_for_the_key_lets_every_program_read_it` | all |
| CP-06 | `cp06_key_is_read_for_a_session_that_is_refused` | macos |
| CP-06 | `cp06_llm_key_is_found_inside_the_sandbox` | macos |
| CP-06 | `cp06_llm_request_that_reaches_another_host_leaves_a_session` | macos |
| CP-06 | `cp06_session_files_are_open_to_other_users` | macos |
| CP-06 | `cp06_session_runs_on_without_its_way_out` | macos |
| CP-07 | `cp07_host_outside_the_policy_file_is_reached_from_a_session` | macos |
| CP-07 | `cp07_policy_file_that_is_not_understood_starts_a_session` | macos |
| CP-08 | `cp08_abort_is_lost_when_the_ui_opens_another_session` | macos |
| CP-08 | `cp08_abort_leaves_the_command_running` | macos |
| CP-08 | `cp08_abort_does_nothing_while_pi_claims_to_rest` | macos |
| CP-08 | `cp08_command_that_outran_the_kill_lives_on_after_an_abort` | macos |
| CP-08 | `cp08_descendant_outlives_a_killed_turn` | macos |
| CP-08 | `cp08_dropped_session_leaves_its_files` | macos |
| CP-08 | `cp08_files_of_a_killed_session_stay` | macos |
| CP-08 | `cp08_files_of_a_session_outlive_it` | macos |
| CP-08 | `cp08_flood_from_the_harness_holds_off_the_deadline` | macos |
| CP-08 | `cp08_harness_that_ignores_an_abort_runs_on` | macos |
| CP-08 | `cp08_session_gets_a_port_that_a_survivor_knows` | macos |
| CP-08 | `cp08_stopped_session_process_leaves_something_behind` | macos |
| CP-08 | `cp08_stopped_watcher_holds_an_abort` | macos |
| CP-08 | `cp08_survivor_reaches_files_or_the_next_session` | macos |
| CP-09 | `cp09_code_inside_speaks_as_piecrust` | macos |
| CP-09 | `cp09_flood_of_large_records_holds_up_the_process_or_fills_its_memory` | macos |
| CP-09 | `cp09_harness_that_does_not_read_holds_the_session` | macos |
| CP-09 | `cp09_harness_that_is_gone_leaves_the_session_open` | macos |
| CP-04 | `cp04_command_reaches_the_ui_socket_or_its_token` | macos |
| CP-04 | `cp04_link_in_place_of_the_record_takes_a_file_out_of_the_home` | macos |
| CP-04 | `cp04_sandbox_without_the_socket_rule_gets_in_without_the_token` | macos |
| CP-04 | `cp04_workspace_or_policy_opens_the_directories_of_piecrust` | macos |
| CP-07 | `cp07_policy_of_one_workspace_lies_where_another_looks` | all |
| CP-07 | `cp07_refused_policy_file_does_not_say_what_to_correct` | all |
| CP-08 | `cp08_killed_ui_takes_its_turn_along` | macos |
| CP-08 | `cp08_session_outlives_its_last_ui` | macos |
| CP-08 | `cp08_turn_without_any_ui_never_ends` | macos |
| CP-09 | `cp09_session_that_continues_waits_for_the_harness_before_it` | all |
| CP-11 | `cp11_forged_bytes_stop_the_reader` | all |
| CP-11 | `cp11_hello_or_end_changes_with_the_version` | all |
| CP-11 | `cp11_message_beyond_its_limit_is_kept_in_memory` | all |
| CP-11 | `cp11_message_changes_without_a_new_version` | all |
| CP-11 | `cp11_message_that_is_not_understood_is_guessed_at` | all |
| CP-11 | `cp11_session_id_or_token_names_something_else` | all |
| CP-11 | `cp11_ui_that_attaches_late_holds_another_state` | all |
| CP-11 | `cp11_connection_without_the_token_is_answered` | macos |
| CP-11 | `cp11_continued_session_has_forgotten_the_conversation` | macos |
| CP-11 | `cp11_files_of_a_killed_process_block_the_next_one` | macos |
| CP-11 | `cp11_flood_from_pi_keeps_a_ui_out` | macos |
| CP-11 | `cp11_list_shows_another_session_than_there_is` | macos |
| CP-11 | `cp11_process_of_another_build_is_not_noticed` | macos |
| CP-11 | `cp11_prompts_that_come_back_hold_the_link` | macos |
| CP-11 | `cp11_prompts_without_end_stop_the_session` | macos |
| CP-11 | `cp11_start_of_another_session_loses_the_record_of_a_killed_one` | macos |
| CP-11 | `cp11_start_that_fails_gives_no_reason` | macos |
| CP-11 | `cp11_two_uis_start_two_processes_for_one_session` | macos |
| CP-11 | `cp11_ui_goes_on_after_a_gap_in_the_events` | macos |
| CP-11 | `cp11_ui_that_attaches_during_a_turn_shows_another_state` | macos |
| CP-11 | `cp11_ui_that_comes_while_the_session_ends_finds_none` | macos |
| CP-11 | `cp11_ui_that_does_not_read_holds_the_session` | macos |
| CP-11 | `cp11_ui_that_was_cut_goes_on_with_an_old_state` | macos |
