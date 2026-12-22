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

CP-08의 macOS 부분: 떨어져 나간 자손에게도 Seatbelt 제한은 남지만, 열어 둔 port에는 계속 닿았다(S1). 다음 시작 때 찾아낼 수 있는지는 S3에서 본다. 세션 token은 세션 프로세스와 함께 사라지므로 다음 세션의 proxy를 쓸 수 없다. M1b부터는 샌드박스의 첫 프로세스가 세션이 끝나거나 세션 프로세스가 죽을 때 자기가 signal을 보낼 수 있는 프로세스, 곧 같은 샌드박스의 프로세스를 모두 죽인다. 그 프로세스를 먼저 죽인 자손만 남는다. **호스트 명령은 다르다.** 스스로 떨어져 나간 자손은 갇히지도 않은 채 남을 수 있다.

## 필수 테스트

`scripts/check-repo-rules.sh tests`가 아래 표를 `cargo nextest list`와 비교한다. 이름이 하나라도 없으면 `gate.sh check`, `gate.sh full`, CI가 실패한다. 셋째 칸은 그 테스트가 있어야 하는 OS이고 `all`, `macos`, `linux`, `windows` 중 하나다. 읽을 수 없는 줄도 실패다. 마일스톤이 새 CP를 필수로 만들면 같은 PR에서 줄을 더한다.

M1a에서 필수인 것은 CP-07의 판정 부분뿐이다. 파일 열기는 M1b, 승인된 도메인은 M3에 더한다. 이름은 막으려는 실패를 적는다. 경로 규칙은 OS를 인자로 받는 순수 함수라 세 OS의 규칙을 모든 OS에서 돌린다.

M1b의 `sandbox`가 더한 것은 CP-05의 시작 판정(`all`), macOS의 탈출 시험(CP-04), 규칙 묶음을 하나씩 뺀 시작 거부(CP-05), 거부된 경로를 다른 이름으로 여는 시도(CP-07), 세션이 끝난 뒤의 자손(CP-08)이다. macOS 줄은 실제 Seatbelt 샌드박스를 띄운다. 부른 쪽이 이미 샌드박스 안이라 띄울 수 없으면 로컬에서는 큰 메시지를 내고 통과하며, CI에서는 실패한다. Linux와 Windows에서는 M4까지 시작이 거부되는지만 본다. 정책 경로가 디스크의 표기와 같은지는 `Policy::parse`가 resolver에 물어 정한다(CP-07). 시작 판정은 읽기와 쓰기 경로가 디스크에 없으면 거부하고, 아직 없는 거부 경로는 규칙을 그대로 둔 채 통과시킨다.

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
| CP-05 | `cp05_git_directory_under_another_name_starts_a_session` | all |
| CP-05 | `cp05_listed_port_of_the_session_process_starts_a_session` | all |
| CP-05 | `cp05_path_is_read_by_the_rules_of_another_system` | all |
| CP-05 | `cp05_policy_entry_without_its_own_answer_starts_a_session` | all |
| CP-05 | `cp05_absent_read_or_write_path_starts_a_session` | all |
| CP-05 | `cp05_absent_denied_path_stops_a_session` | all |
| CP-05 | `cp05_probe_and_decision_name_a_check_differently` | all |
| CP-05 | `cp05_program_where_the_sandbox_writes_starts_a_session` | all |
| CP-05 | `cp05_repeated_answer_is_accepted` | all |
| CP-05 | `cp05_report_beyond_the_limit_is_read` | all |
| CP-05 | `cp05_report_that_is_not_understood_starts_a_session` | all |
| CP-05 | `cp05_session_starts_when_a_check_did_not_run` | all |
| CP-05 | `cp05_session_starts_when_a_check_went_the_other_way` | all |
| CP-05 | `cp05_session_starts_without_a_probe_report` | all |
| CP-05 | `cp05_socket_path_beyond_the_limit_starts_a_session` | all |
| CP-05 | `cp05_state_where_the_sandbox_reads_starts_a_session` | all |
| CP-05 | `cp05_unresolved_path_starts_a_session` | all |
| CP-05 | `cp05_whole_sandbox_is_refused` | all |
| CP-04 | `cp04_controlling_terminal_is_opened` | macos |
| CP-04 | `cp04_descriptor_of_the_session_process_is_inherited` | macos |
| CP-04 | `cp04_dotenv_file_is_read` | macos |
| CP-04 | `cp04_environment_of_the_session_process_is_inherited` | macos |
| CP-04 | `cp04_file_outside_the_workspace_is_written` | macos |
| CP-04 | `cp04_git_file_that_runs_code_on_the_host_is_written` | macos |
| CP-04 | `cp04_piecrust_state_or_injected_settings_are_changed` | macos |
| CP-04 | `cp04_port_beside_a_listed_loopback_port_is_reached` | macos |
| CP-04 | `cp04_process_outside_is_signalled_or_read` | macos |
| CP-04 | `cp04_secret_outside_the_workspace_is_read` | macos |
| CP-04 | `cp04_service_of_the_host_is_reached` | macos |
| CP-04 | `cp04_udp_or_unix_socket_leaves_the_sandbox` | macos |
| CP-05 | `cp05_probe_leaves_something_in_the_workspace` | macos |
| CP-05 | `cp05_program_where_the_sandbox_writes_starts_a_session_on_disk` | macos |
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
| CP-08 | `cp08_descendant_outlives_a_killed_session_process` | macos |
| CP-08 | `cp08_descendant_outlives_an_ended_session` | macos |
| CP-08 | `cp08_program_that_exits_leaves_descendants` | macos |
| CP-08 | `cp08_survivor_of_a_killed_watcher_leaves_the_sandbox_or_keeps_the_proxy` | macos |
| CP-08 | `cp08_watcher_starts_without_proof_that_it_is_confined` | macos |
| CP-05 | `cp05_absent_read_or_write_path_starts_a_session_on_disk` | macos |
| CP-05 | `cp05_absent_denied_path_stops_a_session_on_disk` | macos |
| CP-05 | `cp05_sandbox_without_rules_for_an_absent_denied_path_starts_a_session` | macos |
| CP-07 | `cp07_denied_path_that_appears_later_is_read` | macos |
| CP-04 | `cp04_session_process_leaves_a_core_dump_or_keeps_loader_variables` | macos |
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
