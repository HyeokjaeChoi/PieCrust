# M2b와 M5에서 두 화면이 진짜 세션과 도는 것

2026-12-23에 macOS(arm64) 한 대에서 돌렸다. pi 1.10.0. 세션 프로세스, Seatbelt 샌드박스, pi는 진짜이고 홈과 키와 모델 서버는 가짜다. **실제 키, 실제 Keychain, 실제 API는 쓰지 않았다.** 그래서 제품 `piecrust-session`이 키를 읽어 첫 대답을 받는 길은 아직 아무도 돌려 보지 않았다.

TUI는 제품 바이너리 `piecrust`를 실제 터미널(PTY)에서 띄웠다. 바이너리는 자기 옆의 `piecrust-session`을 띄우므로, 그 자리에 가짜 바깥을 아는 시험용 세션 프로그램을 두었다. 제품에는 시험을 위한 스위치가 없다. GUI는 `piecrust-gui`와 같은 코드를 디스플레이 없이 돌렸다. 진짜 창으로는 세션을 열어 보지 않았다.

## 1. 처음부터 끝까지 도는 것

| 무엇 | TUI (`apps/tui/tests/real.rs`) | GUI (`apps/gui/src/tests/real.rs`) |
|---|---|---|
| 시작, 도구를 쓰는 turn, 중단, 다시 열어 잇기, 세션 종료 | `cp12_user_cannot_work_with_the_agent_in_the_terminal` | `cp12_gui_user_cannot_work_with_the_agent_in_the_window` |
| 도는 중에 화면이 사라져도 작업은 끝까지 간다 | `cp12_killed_ui_takes_the_run_with_it_or_cannot_be_reopened` (`kill -9`) | `cp12_gui_closed_window_takes_the_run_with_it` (창을 닫음) |
| 세션 프로세스가 죽은 뒤 다시 연결 | `cp12_crash_of_the_session_process_loses_the_conversation` | `cp12_gui_crash_of_the_session_process_loses_the_conversation` |
| 다른 빌드의 세션을 묻고 다시 시작 | `cp11_new_build_cannot_open_the_session_of_the_old_one` | 가짜 연결로만: `cp11_gui_session_of_another_build_is_restarted_without_a_yes` |
| 시작하지 못한 까닭 | `cp12_reason_why_no_session_starts_is_not_said` | 가짜 연결로만: `cp12_gui_reason_of_a_failure_is_cut_or_hides_the_conversation` |
| 한 세션을 두 화면이 함께 보고, 한쪽이 끝내면 다른 쪽도 안다 | `cp12_two_uis_of_one_session_differ_or_one_cannot_end_it` | 같은 시험 |

GUI와 `client`의 안전장치 아홉 개를 손으로 하나씩 빼서 해당 테스트가 실패하는 것을 보았다: 쉬는 동안 중단을 보냄, 중단을 두 번 보냄, 위험한 답에 키보드를 둠, 돌아온 글이 쓰던 글을 덮음, 새 소식에 창을 깨우지 않음, 열린 세션을 표시하지 않음, 에이전트의 말에 PieCrust의 표시를 붙임, 지난 diff를 남김, 끝난 세션을 계속 물음.

## 2. 정한 것

- **두 화면은 `piecrust-client`의 타입을 그대로 쓴다.** 무엇을 언제 보내도 되는지는 `client`의 `Desk` 하나가 안다. 녹화한 세션과 가짜 연결은 `testkit`에 하나만 있다.
- **쉬는 동안 Esc는 아무것도 보내지 않는다.** 중단은 앞의 작업이 띄워 둔 서버까지 끝내기 때문이다. 화면은 멈출 작업이 없다고 말하고 세션 종료를 가리킨다.
- **세션을 끝내거나 다른 빌드를 다시 시작하기 전에 묻는다.** 처음 골라져 있는 답은 아무것도 바꾸지 않는 쪽이다.
- **PieCrust 자신의 말에는 에이전트의 글이 닿지 못하는 자리에 표시가 있다.** TUI는 첫 칸, GUI는 왼쪽 여백이다. pi의 stderr에는 "샌드박스 안 pi의 오류 출력"이라고 적는다.
- **바뀐 내용 화면은 아직 볼 수 없다고 말한다.** 프로토콜에 메시지가 없다. 나중에 올 자리는 두 앱의 `changes_arrived` 하나씩이다.
- **`Command`의 전달은 닫을 때 1초까지 기다린다.** 창을 닫기 직전에 보낸 프롬프트와 중단이 사라지지 않는다.

## 3. 측정

release build, 500 turn의 대화(`replay long`). 수치 예산은 계획대로 배포 때 정한다. 여기 값은 기계 한 대의 값이다.

| | TUI, 80x24 | GUI, 1120x760 (2배 밀도, 디스플레이 없이) |
|---|---|---|
| 프로세스 시작에서 대화가 든 첫 화면까지 | 15 ms | 재지 않음. 첫 픽셀까지 37 ms, 그중 첫 frame이 22 ms |
| 메모리(footprint) | 7.2 MB, 짧은 대화 1.7 MB | 108 MB, 짧은 대화 104 MB |
| 멈춘 화면 | 10초 동안 0바이트 | frame을 그리지 않음 (`budget_gui_idle_window_draws_frames`) |
| 바이너리 | 1.8 MB | 45 MB |

GUI의 메모리에는 화면을 PNG로 읽어 내는 버퍼 13.6 MB가 들어 있다. 80x24와 더 작은 터미널은 `cp12_state_of_the_connection_breaks_a_small_screen`, 가장 작은 창(480x520)은 `apps/gui/src/tests/connection.rs`의 시험들이 본다.

## 4. 확인하지 못했거나 남는 것

| 무엇 | 지금 |
|---|---|
| 진짜 모델, Keychain이 묻는 창 | 소유자가 해 본다 |
| 진짜 창에서의 한글 입력, 창 닫기, Finder에서 띄우기 | 소유자가 해 본다. Finder는 `PATH`에 node가 없을 수 있고, 그러면 창이 그렇게 말한다 |
| 작업이 막 끝나는 순간의 중단 | 화면이 끝을 보기 전에 보낸 중단은 쉬는 세션에 닿아 서버를 끝낼 수 있다 |
| 세션 안의 다른 문구 | `boundary`의 키 안내처럼 영어인 것이 남아 있다 |
| 바뀐 내용, 승인, 모델 고르기, 세션 지우기 | 없다 |
