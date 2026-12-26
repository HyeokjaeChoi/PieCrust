# 사용자의 터미널은 둘째 샌드박스에서 돌고, 화면은 밖에서 읽은 격자만 받는다

세션마다 터미널이 하나 있다. 셸은 pi와 같은 규칙의 **샌드박스 하나를 더** 띄워 그 안에서 돈다. pi의 샌드박스에 넣지 않는 까닭은, 한 샌드박스 안의 프로세스가 서로 신호를 보내고 끝낼 수 있어서다. 에이전트는 이 터미널을 열지도 읽지도 끝내지도 못하고, 에이전트의 실행을 중단해도 터미널은 남는다.

- **장치는 밖에서 연다.** 세션 프로세스가 터미널을 열고, 셸에는 열린 descriptor 하나만 준다. macOS 프로필에 더하는 규칙은 `(allow file-ioctl (literal (param "TTY")))` 한 줄이고, **이름으로 여는 권한은 주지 않는다.** 장치의 이름은 닫힌 뒤 사용자의 다른 터미널이 물려받는다. 여는 권한을 주었더니 셸이 죽은 뒤 살아남은 프로세스가 새 터미널에 쓰고, 거기에 친 글을 읽었다. Linux에서는 샌드박스마다 `/dev/pts`가 따로 있고, `TIOCSTI`와 `TIOCLINUX`는 seccomp이 막는다.
- **escape는 밖에서 끝난다.** `boundary::terminal`이 셸이 쓴 바이트를 `vt100`으로 읽어 격자를 만든다. UI가 받는 것은 칸에 놓인 글자와 테마의 16색뿐이다. 제목, 클립보드, 링크, 종, 이미지는 버리고, 프로그램의 물음(DA, DSR)에는 답하지 않는다. 답은 입력이 되기 때문이다. 해석기는 한 번에 32바이트만 읽고 사이마다 자리를 내준다. `vt100`은 몇 바이트로 글자 수만 개를 쓰라는 명령을 그대로 따르므로, 크게 읽으면 그동안 화면도 키도 기다린다.
- **한 칸에 글자 하나.** 합쳐지지 않는 결합 문자는 버린다. 쌓인 결합 문자는 윗줄 위에 그려진다. 줄바꿈으로 읽힐 수 있는 글자는 빈칸이 된다. 복사해 다른 셸에 붙여 넣으면 Enter가 된다.
- **셸은 설정을 읽지 않는다.** macOS는 `zsh -d -i`, Linux는 `bash --noprofile --norc -i`이고 기록 파일도 없다. 안의 `HOME`은 에이전트도 쓰는 곳이라, 거기 심은 설정이 사용자가 치는 글을 받아 적을 수 있다. `zsh`는 `Home`, `End`, `Delete`를 혼자서는 모른다. 그래서 `ZDOTDIR`가 세션의 `ro/`를 가리키고, 거기에 밖에서 쓴 세 줄짜리 `.zshrc`만 읽는다. 안에서는 쓸 수 없는 곳이다. `less`, `python3`, `node`가 `HOME`에 남기는 기록도 끈다.
- **키는 번호를 달고 간다.** `Type`은 셸의 번호와 지금까지 들어간 바이트 수를 함께 보내고, 둘이 맞을 때만 쓴다. 두 번 치거나 순서가 바뀌지 않고, 끝난 셸에 치던 것이 다음 셸로 가지 않는다. `끝내기`에는 번호가 없다. 보던 셸이 아니라 지금 도는 셸을 끝내라는 뜻이다.
- **손에서 화면이 바뀌면 이어지는 키는 갈 곳이 없다.** 승인은 에이전트가 고른 때에 셸 위로 뜬다. 거기에 치던 키, 특히 누르고 있던 키가 답이 되지 않게, 승인이 1초 보인 **뒤에** 키가 0.5초 쉬어야 듣기 시작하고, 답하는 키는 저마다 그만큼 쉬고 눌러야 한다. 같은 키는 2.5초다. 반복이 가장 느린 설정에서 2초 만에 다시 오고, 터미널 화면은 누르고 있는 키를 새로 누른 것과 구별하지 못한다. 버린 키는 그렇다고 말한다. GUI의 시트가 자리가 없어 스스로 닫힐 때도 같다. 키보드를 입력란에 넘기지 않으므로 셸에 치던 것이 모델에게 가지 않는다. 포인터로 누르는 것은 언제나 뜻한 것으로 본다.
- **셸의 프로그램은 신호를 보통대로 받는다.** 세션을 script가 `&`로 띄우면 `Ctrl+C`를 무시하는 것이 물려 내려온다. 감시자는 자기 신호를 막고, 시작하는 프로그램의 것은 되돌린다. pi에도 같다.
- **터미널은 세션보다 오래 살지 않는다.** 세션이 끝날 때 pi 다음으로 끝내고, 그 뒤에 폴더를 지운다. 닫을 때는 여기서 한 commit을 꺼낸다. 꺼내는 동안 새 셸을 열 수 있고, 세션의 끝은 꺼내기를 기다린다.
- **파일을 되돌릴 때는 터미널이 없다.** 되돌리기([ADR 0013](0013-undo-opens-a-new-session.md))는 앞 세션이 터미널과 함께 끝난 뒤, 새 세션이 시작하면서 한다. 새 세션의 터미널은 그 뒤에 열린다. 앞 터미널의 프로그램이 목록을 본 뒤에 되돌릴 파일에 썼으면 아무것도 되돌리지 않고 그렇게 말한다. 목록을 만드는 동안 쓰고 있던 파일은 까닭과 함께 되돌리지 않는 것으로 나온다. 변경 패널의 버리기는 터미널이 도는 동안에도 한다. 그때 지키는 것은 에이전트가 쓰는 파일에서와 같고, 파일을 연 채로 두고 쓰는 프로그램의 틈(ADR 0013)도 같다.

- **GUI에서는 아래에서 올라오는 시트다.** 셸의 출력은 80칸이 넘는 줄이 많고, 기본 크기의 창에서 오른쪽 패널로 두면 대화 옆에 80칸이 들어가지 않는다. 시트는 대화의 세 줄과 입력란, 승인의 줄이 남기는 높이만 쓴다. 머리와 셸의 세 줄도 들어가지 않으면 열지 않거나 닫고, 까닭을 입력란 아래에 말한다. 시트를 닫아도 셸은 돌고, `끝내기`는 보이지 않는 백그라운드 작업도 끝내므로 언제나 먼저 묻는다.

## Considered Options

- **`!명령`만 두기**: 화면을 쓰는 프로그램(`vi`, `less`)과 이어지는 셸이 없다. 그것만으로 충분하다고 보고 v1 뒤로 미루기를 권했지만, 소유자가 v1에 넣기로 했다.
- **pi의 샌드박스 안에서 띄우기**: 규칙이 늘지 않는다. 대신 에이전트가 사용자의 셸을 끝내거나 그 자리에 다른 것을 띄울 수 있다.
- **바이트를 UI까지 보내기**: TUI라면 해석기가 필요 없다. 대신 안의 프로그램이 사용자의 진짜 터미널에 escape를 쓴다.
- **사용자의 셸 설정 읽기**: 안에는 그 파일이 없고, 읽게 열면 그 안의 token도 에이전트에게 열린다.

## Consequences

- `vt100`이 시험에서만 쓰이다가 `boundary`의 의존성이 된다. 이것은 **밖에서 안의 바이트를 읽는 자리**다. `vt100`에는 `unsafe`가 없고, 그 아래 `vte` 0.15.0에는 UTF-8을 다루는 다섯 군데가 있다(`src/lib.rs` 577, 584, 627, 681, 693줄). 해석기의 panic은 터미널만 끝낸다.
- `vt100`은 `std` 없이 쓴다. 그 feature를 켜면 `vte`가 끝나지 않는 문자열(OSC)을 한도 없이 메모리에 모은다. 끄면 1,024바이트까지만 갖는다.
- 사용자가 에이전트가 고친 프로그램을 여기서 돌리면 그 프로그램은 입력을 읽는다. 고친 것이 프로그램일 필요도 없다. 여기서 치는 `git`, `vim`, `npm`, `python3`는 에이전트가 쓸 수 있는 안의 `HOME`과 워크스페이스에서 설정을 읽고(`core.pager`, `.vimrc`, `.npmrc`), 어떤 프로그램은 친 글을 에이전트가 읽는 `HOME`에 남긴다(`~/.viminfo`). 막을 수 없어서 `샌드박스 안의 출력입니다. 비밀번호나 키를 적지 마세요.`가 늘 보인다.
- macOS에서는 `/dev/tty`를 여는 프로그램과 `tty`, `top`, `script`가 돌지 않는다. 개발 서버도 뜨지 않는다. Linux의 샌드박스에는 이 제한이 없다.
- macOS에서는 터미널에 쓴 프로세스가 누군가 그것을 읽을 때까지 죽지 않는다. 그래서 끝내는 동안에도 계속 읽는다.
- GUI는 격자를 줄마다 글의 조각으로 그린다. 200×60칸이 초에 20번 모두 바뀔 때 한 프레임이 p95로 3~10 ms였다(보통 글, 배포 빌드, M 시리즈 Mac). 드는 시간은 화면에 있는 서로 다른 글자의 수가 정한다. 한글 2,350자가 모두 다르면 17 ms까지 든다. 프레임 사이는 50 ms다.
- **승인은 터미널에서 물은 것인지 에이전트가 물은 것인지 말하지 않는다.** 두 샌드박스가 같은 proxy에 같은 token을 써서 경계도 모르고, 모르는 것을 짐작해 적지 않는다. 방금 push를 쳤어도 뜬 승인이 에이전트의 것일 수 있으니 적힌 저장소, 브랜치, 호스트를 읽는다. 같은 까닭으로 계획 모드에서는 여기서 한 push도 에이전트에게 하는 말로 거절된다.
- UI 둘이 같은 순간에 치면 한쪽의 키가 들어가지 않을 수 있다. 두 번 들어가지는 않는다.
- `Ctrl+C`와 그다음 키가 셸에 한꺼번에 닿으면 bash 5.3은 멈춘 줄을 버리지 않고, 첫 글자만 빼고 다음 줄에 이어 실행한다. bash의 버그고 어느 터미널에서나 같다.
- 여러 개, 탭, 마우스, 찾기, 256색, 터미널의 글을 모델에게 주는 버튼은 만들지 않았다.

## 검사

- 셸의 규칙은 pi의 것보다 한 줄만 많다(macOS): `cp23_terminal_opens_more_than_its_own_device`, `cp23_terminal_has_more_rights_than_the_agent`
- 다른 터미널에 닿지 못하고, 이름을 물려받은 다음 터미널에도 닿지 못한다: `cp23_terminal_reaches_another_terminal`, `cp23_survivor_opens_the_next_terminal_of_the_same_name`
- 에이전트는 이 터미널을 읽지도 끝내지도 못하고, 셸은 심어 둔 설정을 읽지 않는다: `cp04_agent_reads_the_terminal_of_the_user`
- escape는 밖에서 끝나고, 격자는 자기 칸 안에만 그린다: `cp23_terminal_draws_outside_its_place`, `cp23_sign_in_a_cell_ends_the_line`, `cp23_any_output_draws_outside_its_place`, `cp23_terminal_shows_a_colour_of_an_approval`
- 프로그램의 물음에 답하지 않는다: `cp23_terminal_answers_what_nobody_asked`
- 키는 순서대로 한 번만 들어가고, 붙여 넣은 글은 키를 누르지 못한다: `cp23_key_is_typed_twice_or_out_of_order_or_at_another_shell`, `cp23_key_is_lost_or_sent_twice_by_the_ui`, `cp23_key_is_lost_while_older_lines_are_looked_at`, `cp23_paste_presses_a_key_or_is_cut`
- 셸에 친 키와 누르고 있는 키는 승인의 답이 되지 않고, 시트는 승인을 가리지 않는다: `cp13_key_for_the_terminal_answers_an_approval`, `cp13_held_key_for_the_terminal_approves`, `cp13_held_key_is_taken_for_a_new_one`, `cp13_gui_sheet_of_the_terminal_covers_an_approval`
- 셸은 묻지 않고 뜨거나 끝나지 않는다: `cp12_gui_terminal_opens_a_shell_unasked`, `cp12_gui_terminal_ends_a_shell_unasked`
- 낮은 창에서도 대화가 세 줄은 보이고, 시트가 스스로 닫히면 셸에 치던 것이 모델에게 가지 않는다: `cp12_gui_terminal_leaves_nothing_of_the_conversation`
- 조합하는 한글은 한 번만 들어간다: `cp12_gui_composed_hangul_is_typed_twice_or_lost`
- 크기, 단일 키, job control이 되고 신호가 감시자를 끝내지 않는다: `cp23_shell_of_a_terminal_cannot_use_it`, `cp23_key_ends_the_watcher`, `cp23_key_does_nothing_because_a_script_started_the_session`
- 세션과 함께 끝나고, 닫을 때 commit을 꺼내며, push는 묻는다: `cp08_terminal_outlives_its_session`, `cp04_commit_of_the_terminal_is_lost_when_it_closes`, `cp04_next_shell_waits_for_commits_or_the_end_of_the_session_does_not`, `cp01_push_from_the_terminal_is_sent_without_a_yes`
- 쏟아붓는 출력이 세션과 답을 막지 않고, 끝나지 않는 문자열이 메모리를 채우지 않는다: `budget_terminal_flood_holds_up_the_session`, `cp23_answer_waits_for_all_that_a_program_repeats`, `cp23_string_without_an_end_fills_the_memory`
- 끝나는 셸은 자기만 끝낸다: `cp23_broken_shell_takes_the_next_one_along`
- 터미널의 프로그램이 쓰는 중에 파일을 되돌려도 말없이 잃는 것이 없다: `cp21_terminal_writes_while_files_are_put_back`, `cp04_writer_in_a_loop_loses_a_version`
- 검사 없음: `vte`의 `unsafe` 다섯 곳. property 시험이 아무 바이트나 넣지만 메모리 오류를 찾는 도구로 돌리지는 않는다. 검토에서 읽는다.
- 검사 없음: UI 둘이 같은 순간에 칠 때 한쪽의 키가 빠지는 것. 적은 대로 막지 않는다.
