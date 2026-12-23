# M2b와 M5에서 두 화면이 진짜 세션과 도는 것

2026-12-23에 macOS(arm64) 한 대에서 돌렸다. pi 1.10.0. Linux와 WSL2는 5절에 있다. 세션 프로세스, Seatbelt 샌드박스, pi는 진짜이고 홈과 키와 모델 서버는 가짜다. **실제 키, 실제 Keychain, 실제 API는 쓰지 않았다.** 그래서 제품 `piecrust-session`이 키를 읽어 첫 대답을 받는 길은 아직 아무도 돌려 보지 않았다.

TUI는 제품 바이너리 `piecrust`를 실제 터미널(PTY)에서 띄웠다. 바이너리는 자기 옆의 `piecrust-session`을 띄우므로, 그 자리에 가짜 바깥을 아는 시험용 세션 프로그램을 두었다. 제품에는 시험을 위한 스위치가 없다. GUI는 `piecrust-gui`와 같은 코드를 디스플레이 없이 돌렸다. 진짜 창으로는 세션을 열어 보지 않았다.

## 1. 처음부터 끝까지 도는 것

| 무엇 | TUI (`apps/tui/tests/real.rs`) | GUI (`apps/gui/src/tests/real.rs`) |
|---|---|---|
| 시작, 도구를 쓰는 turn, 중단, 다시 열어 잇기, 세션 종료 | `cp12_user_cannot_work_with_the_agent_in_the_terminal` | `cp12_gui_user_cannot_work_with_the_agent_in_the_window` |
| 도는 중에 화면이 사라져도 작업은 끝까지 간다 | `cp12_killed_ui_takes_the_run_with_it_or_cannot_be_reopened` (`kill -9`) | `cp12_gui_closed_window_takes_the_run_with_it` (창을 닫음) |
| 세션 프로세스가 죽은 뒤 다시 연결 | `cp12_crash_of_the_session_process_loses_the_conversation` | `cp12_gui_crash_of_the_session_process_loses_the_conversation` |
| 다른 빌드의 세션을 묻고 다시 시작 | `cp11_new_build_cannot_open_the_session_of_the_old_one` | 가짜 연결로만: `cp11_gui_session_of_another_build_is_restarted_without_a_yes` |
| 시작하지 못한 까닭 | `cp12_reason_why_no_session_starts_is_not_said` | 가짜 연결로만: `cp12_gui_reason_of_a_failure_is_cut_or_hides_the_conversation` |
| 새 파일이 바뀐 내용에 나온다 | 첫 줄과 같은 시험 | 첫 줄과 같은 시험 |
| push와 호스트 명령의 승인과 거부, 도는 호스트 명령 멈추기 | `cp13_push_or_host_command_does_not_wait_for_the_answer_in_the_terminal` | `cp13_gui_push_or_host_command_does_not_wait_for_the_answer` |
| 한 세션을 두 화면이 함께 보고, 한쪽이 끝내면 다른 쪽도 안다 | `cp12_two_uis_of_one_session_differ_or_one_cannot_end_it` | 같은 시험 |

GUI와 `client`의 안전장치 아홉 개를 손으로 하나씩 빼서 해당 테스트가 실패하는 것을 보았다: 쉬는 동안 중단을 보냄, 중단을 두 번 보냄, 위험한 답에 키보드를 둠, 돌아온 글이 쓰던 글을 덮음, 새 소식에 창을 깨우지 않음, 열린 세션을 표시하지 않음, 에이전트의 말에 PieCrust의 표시를 붙임, 지난 diff를 남김, 끝난 세션을 계속 물음.

## 2. 정한 것

- **두 화면은 `piecrust-client`의 타입을 그대로 쓴다.** 무엇을 언제 보내도 되는지는 `client`의 `Desk` 하나가 안다. 녹화한 세션과 가짜 연결은 `testkit`에 하나만 있다.
- **쉬는 동안 Esc는 아무것도 보내지 않는다.** 중단은 앞의 작업이 띄워 둔 서버까지 끝내기 때문이다. 화면은 멈출 작업이 없다고 말하고 세션 종료를 가리킨다.
- **세션을 끝내거나 다른 빌드를 다시 시작하기 전에 묻는다.** 처음 골라져 있는 답은 아무것도 바꾸지 않는 쪽이다.
- **PieCrust 자신의 말에는 에이전트의 글이 닿지 못하는 자리에 표시가 있다.** TUI는 첫 칸, GUI는 왼쪽 여백이다. pi의 stderr에는 "샌드박스 안 pi의 오류 출력"이라고 적는다.
- **바뀐 내용은 세션을 연 때의 commit과 지금 폴더의 차이다.** 세션을 다시 열면 그때의 commit이 기준이다. commit하지 않은 것과 새 파일도 나온다. 세션 프로세스가 물어 온 화면에만 답한다. 화면은 열 때와, 열려 있는 동안 작업이 끝날 때마다 묻는다. GUI는 닫혀 있어도 작업이 끝날 때마다 묻는다. 아이콘에 바뀐 파일의 수를 적기 때문이다.
- **폴더의 파일은 자기 샌드박스 안의 git만 읽는다.** 그 git은 아무것도 쓰지 못하고 네트워크가 없다. git 디렉터리는 볼 때마다 PieCrust가 새로 만들므로 사용자와 에이전트의 filter, textconv, 외부 diff가 없고, 속성은 비교하는 commit의 것을 쓴다. 바깥의 git은 새 파일의 이름만 index에 넣는다.
- **`.env`, 정책이 닫은 파일, git이 무시하는 파일, submodule 안의 변경은 나오지 않고 화면이 그렇게 말한다.** 옛 commit에 든 `.env`의 내용도 나오지 않는다. `.env.example`, `.env.sample`, `.env.template`은 샌드박스가 열어 두므로 나온다. 에이전트가 `.gitignore`를 고쳐 새 파일을 숨길 수 있지만, 그 고침은 보인다. 자기 자신까지 무시하는 새 `.gitignore`는 사용자의 `git status`처럼 보이지 않는다.
- **1 MiB나 10초를 넘으면 자르고 화면이 그 까닭을 말한다.** 그동안 commit을 꺼내는 일은 기다린다.
- **승인의 규칙은 `piecrust-client`의 `Asking` 하나에 있다.** 질문이 실제로 화면에 나온 때부터 1초(호스트 명령은 2초)가 지나고 끝까지 보여야 승인이 된다. 그 전의 승인 키는 버린다. 거부는 나오는 즉시 된다. 질문이 바뀌거나, 내렸다 다시 열거나, GUI 창을 떠났다 돌아오면 처음부터 다시 센다. GUI는 디스플레이가 frame을 내보냈다고 알린 때부터 센다.
- **다른 세션을 여는 동안에는 질문이 없는 것과 같다.** 그때의 키와 누름은 새 세션을 뜻한 것이다. 열지 못해 원래 세션에 남으면 질문이 다시 나오고 시간도 처음부터 센다.
- **글을 쓰는 중이면 질문이 화면을 덮지 않고 한 줄로만 알린다.** 프롬프트를 보내려던 Enter가 GUI의 "거부"에 떨어지지 않게 하려는 것이다. TUI는 Tab, GUI는 버튼으로 연다. 답은 Ctrl+Y, Ctrl+N, Ctrl+X이고, GUI에는 승인 단축키가 없다.
- **중단은 멈출 작업의 번호를 댄다.** 번호는 `core`의 `Session::run()`이 센다. 세션과 화면이 같은 사건에서 같은 수를 얻어야 하므로 다른 자리가 없다. 작업이 막 끝나는 순간에 보낸 중단은 쉬는 세션에서 아무것도 하지 않는다 (`cp08_abort_that_comes_after_its_run_ends_a_server`).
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
| 승인의 까닭 | pi에게 가는 거절의 까닭은 영어다. 화면은 자기 말로 적는다 |
| 모델 고르기, 세션 지우기 | 없다 |

## 5. Linux와 WSL2

2026-12-24에 GitHub의 runner에서 돌렸다. Ubuntu 26.04 하나와, Windows Server 2025의 WSL2 안의 Ubuntu 26.04 하나다. **1절의 표에 있는 시험 11개가 두 곳에서 그대로 통과한다.** Ubuntu에서는 다섯 번 되풀이해도 같았다. 홈과 키와 모델 서버가 가짜인 것도 같다. 네이티브 Windows에는 세션이 없고, 화면이 WSL2를 가리킨다.

| 무엇 | Linux에서 |
|---|---|
| 폴더의 파일을 읽는 git | `bwrap` 안에서 돈다. 워크스페이스는 읽기 전용이다. `.env`, 정책이 닫은 파일, socket, 사용자의 `.git`, 워크스페이스 안의 다른 저장소의 `.git`을 덮는다 |
| 그 시험이 보는 것 | 보호 다섯 가지(읽기 전용, 비밀, 정책, `.git`, 다른 저장소)를 하나씩 빼면 `cp04_git_that_compares_the_workspace_reads_a_closed_file_or_writes`가 실패한다 |
| git | 2.41보다 오래된 git으로는 바뀐 내용을 볼 수 없고 화면이 그렇게 말한다. 워크스페이스의 `.gitattributes`를 무시하게 하는 `--attr-source`가 거기서 생겼다. Ubuntu 22.04의 2.34가 그렇다. commit을 꺼내는 일은 2.34에서도 된다 |
| commit의 작성자 | 사용자의 git이 이 폴더에서 말하는 `user.name`과 `user.email`. 두 운영체제가 같다. 없으면 `PieCrust <piecrust@localhost>`. 아무것도 주지 않으면 이 시험의 첫 commit이 Linux에서 "Please tell me who you are"로 실패하고, macOS의 git은 계정과 컴퓨터의 이름으로 짓는다 |
| 창에 필요한 것 | WSL2의 Ubuntu에는 이미 다 있다. 진짜 창이 WSLg의 Wayland로 열렸다. X11로 열려면 `libxkbcommon-x11-0`이 더 필요하다 |

확인하지 못한 것: 사람이 쓰는 Windows와 데스크탑 Linux, 한글 입력, 클립보드, 배율이 다른 화면, 화면을 다시 그리는 속도, Secret Service가 묻는 창.
