# 편집기는 ACP로 세션을 쓰고, 승인은 PieCrust의 화면에서만 한다

`piecrust acp`는 편집기가 stdio로 띄우는 프로그램이다. [Agent Client Protocol](https://agentclientprotocol.com/protocol/v1/overview) 1판의 agent로서 편집기의 말을 세션 프로세스에 전하고, 세션의 사건을 편집기에 전한다. 세션 프로세스에게는 TUI나 GUI와 같은 화면 하나다([ADR 0003](0003-session-process.md)). 그래서 같은 세션을 PieCrust의 화면에서도 함께 열 수 있다.

**편집기에서는 아무것도 승인할 수 없다.** 승인이 필요하면 편집기에는 무엇이 기다리는지 종류만(git push, 새 도메인, 호스트 명령, MCP 호출) 적고, 그 세션을 PieCrust에서 여는 명령(`piecrust --resume <ID>`)을 알려 준다. 질문은 PieCrust의 화면이 그리고 거기서 답한다. 아무도 열지 않으면 다른 질문처럼 30분 뒤에 거절된다. 기다린다는 줄은 대화에 한 번, 도는 도구 호출의 상태에 기다리는 내내 있고, 30분이 지나 거절되면 그 말이 대화에 나온다. 편집기에서 멈추면(`session/cancel`) 기다리던 승인도 함께 거절된다. 승인을 보내는 코드가 이 프로그램에 없으므로 편집기가 무엇을 보내도 승인이 되지 않는다.

**편집기가 내주는 파일 읽기와 쓰기, 터미널은 쓰지 않는다.** 편집기는 사용자의 권한으로 샌드박스 밖에서 그것을 한다. 읽기는 샌드박스가 막는 `.env*`와 `denied_paths`와 워크스페이스 밖의 파일을 안으로 들이고, 터미널은 승인 없는 호스트 명령이다. 명세는 편집기에게 경로를 확인하라고 권하기만 하고(SHOULD), 2판은 두 기능을 없앴다. 에이전트는 지금처럼 샌드박스 안에서 디스크의 파일을 읽는다.

**편집기가 주는 MCP 서버도 쓰지 않는다.** 서버는 사용자가 `mcp.toml`에 적은 것만 쓴다([ADR 0011](0011-mcp-servers.md)). 편집기의 목록은 저장소의 설정에서 왔을 수 있다. 몇 개를 쓰지 않았는지 대화에 적는다. 이름과 환경 변수는 적지 않는다.

**프롬프트에 붙인 내용은 첨부 파일의 규칙을 따른다.** 편집기가 bytes를 보내므로 경로를 열어 읽지 않는다. 그림과 붙인 글(`image`, `resource`)은 다른 화면에서 붙인 파일처럼 내용으로 종류를 가리고, 개수와 크기를 재고, 읽기 전용 사본으로 두며, 이름은 자료로만 모델에게 간다. 이름이나 내용이 비밀로 보이거나 경로가 `.env*`나 `denied_paths`이면 그 프롬프트를 보내지 않고 어느 파일 때문인지 답한다. `file:` 주소는 어느 파일인지 알 수 없어도 보내지 않는다. 다른 화면은 이때 한 번 더 묻지만 여기에는 물을 자리가 없다. 링크(`resource_link`)는 경로만 전하고 샌드박스가 안에서 읽는다. 소리는 받지 않는다.

`file:`이 아닌 주소에서 경로를 찾는 것은 **실수를 막는 도움이고 경계가 아니다.** 편집기는 사용자의 권한으로 돌고, 같은 글을 주소 없이 보낼 수도 있다. 편집기마다 제 주소가 있고 대부분은 파일이 아니므로(대화, 진단, diff) 모르는 것은 보낸다. 웹 주소는 보지 않는다. 나머지는 경로와 query의 값마다 `%XX`와 `+`를 두 번까지 풀어 보고, 닫힌 경로나 비밀의 이름이 나오면 보내지 않는다.

**모드, 모델, 추론 강도는 편집기에서 고른다.** 1판의 session config options로 내주고, 세션이 내놓은 이름만 받아 다른 화면과 같은 명령으로 보낸다. 한도와 알림이 그대로다. 다른 제공사의 모델을 고르면 PieCrust의 화면에서 고를 때처럼 그 제공사가 열린다([ADR 0019](0019-model-makers.md)). 비용 한도는 PieCrust의 화면에서만 바꾼다.

**편집기에 닿는 글은 온 곳이 보인다.** PieCrust의 줄은 언제나 `◈ PieCrust: `로 시작하고, 다른 글에 있는 `◈`는 `◇`로 바꾼다. 줄을 가려 보는 도움일 뿐 증명이 아니다. 닮은 글자는 많다. **승인은 PieCrust의 화면에서 한 것만 승인이다.** 안에서 온 알림과 오류는 그 표시 뒤에 온 곳과 함께 따옴표와 코드 안에 한 줄로 든다. 모델의 답은 답으로, 도구의 출력은 도구 호출 안에 간다.

**안에서 온 글이 스스로 무엇을 불러오지 못하게 한다.** ACP의 글은 Markdown이다. 편집기가 `![…](https://…)`를 그리면서 그 주소를 가져가면 도메인 승인을 거치지 않고 데이터가 나간다. 무엇이 코드인지는 Markdown을 읽는 프로그램마다 다르게 본다. 그래서 보내기 직전의 마지막 단계는 코드인지 묻지 않고 글자만 보고, 불러올 수 있는 것에 `\`를 넣는다.

- 그림: 빈 줄(공백과 탭뿐인 줄) 없이 앞에 `![`가 있던 `](`는 `]\(`가 된다. `] (`도 같다. `![[`는 `![\[`가 된다.
- 주소의 정의: 모든 `]:`는 `]\:`가 된다.
- 태그: `<img`는 `<\img`가 된다. 태그는 시작하는 자리에서 브라우저처럼 끝까지(1,024바이트까지) 읽고, 다음 다섯 가운데 하나면 넣는다.
  - 불러오거나 실행하는 태그: `img`, `picture`, `source`, `video`, `audio`, `track`, `iframe`, `frame`, `object`, `embed`, `applet`, `link`, `style`, `script`, `svg`, `image`, `input`, `meta`, `base`, `math`.
  - 값이 있는 속성 `src`, `srcset`, `srcdoc`, `dynsrc`, `href`, `poster`, `data`, `style`, `background`, `manifest`나 `on`으로 시작하는 것이 든 태그.
  - 앞부분만 태그로 넘어갈 수 있는 자리에서, 그 줄에서 끝나지 않거나 따옴표 안에 `>`가 든 태그. 나머지가 글이 되면 `\=`와 `&#61;`가 `=`로 바뀌어 그 태그의 속성이 된다. 그런 자리는 앞에 글자가 없는 `<`부터 빈 줄까지, 그리고 `<!`나 `<?`의 뒤다. 줄이 `<!`, `<?`, `<pre`, `<textarea`로 시작했으면 글의 끝까지다.
  - `<pre`, `<code`, `<kbd`의 뒤에서 따옴표(`"`, `'`)나 `[`가 들었거나 `=`, `>` 앞에 `\`가 있는 태그. 그 뒤의 글을 거의 그대로, `\`만 빼고 넘기는 프로그램(marked)이 있다.
  - 1,024바이트 안이나 메시지 끝까지 `>`로 끝나지 않는 태그. 그래서 줄 가운데의 `i<n`, `Vec<T>`, `cat <<EOF`도 그 뒤에 `>`가 없으면 `i<\n`처럼 바뀐다.
- 태그 밖에서 `<<EOF`가 이 다섯에 걸리면 `\` 대신 빈칸을 넣는다. 셸에서 `<<EOF`와 `<< EOF`는 같고 `<<\EOF`는 다르다. 태그 안이나 앞선 글을 못 본 뒤에는 `\`를 넣는다. 빈칸이 앞의 이름이나 값을 끊을 수 있기 때문이다.
- 같은 줄에서 `{`가 앞에 있는 속성: `{style=`은 `{style\\=`이 된다. 제목 뒤의 `{…}`를 속성으로 읽는 프로그램이 있다.

`\`를 태그와 그림의 앞에 두면 되지 않는다. HTML 안에서는 `\<img`도 그림이고, 웹 주소 뒤의 `\`는 주소가 가져가며, 링크의 글 안에서 `\[`를 다시 `[`로 바꾸는 프로그램이 있다. 메시지, 도구 호출의 제목과 출력, 할 일, 선택지, 명령, `rawInput`, 세션 제목, 오류가 모두 이 단계를 지난다. diff만 지나지 않는다. 파일에 든 그대로 보여야 하고 Markdown이 아니다.

글을 바꾸는 단계는 둘이다. 앞 단계는 코드 밖의 `<`, `![`, `&`를 문자 참조로 바꾸거나 `\`로 막는다. 무엇이 코드인지를 스스로 정하므로 다르게 읽는 프로그램 앞에서는 믿을 것이 못 된다. 위의 목록은 마지막 단계의 것이고, 앞 단계가 놓친 것도 막는다. 그래서 마지막 단계만 따로 재었다(2026-12-27, 게이트 밖). 어려운 글을 조금씩 바꾼 2백만 개를 pulldown-cmark(옵션 11벌)와 marked(3벌)가 HTML로 만들고 그 HTML과 글 자체를 HTML의 규칙으로 읽었다. 불러오는 것을 찾지 못했다. 같은 방법으로 이 단계가 없는 글은 marked에서 2만 개 가운데 5,788개가 불러왔다. 증명이 아니라 그 글들과 그 두 프로그램에 대한 결과다. 다른 프로그램은 재지 않았다. 게이트의 시험은 글자만 본다.

값은 코드에서도 `\`가 보인다는 것이다. 이 저장소와 dependency의 Markdown 337개에 든 코드 32,267조각 가운데 146조각이 달라졌고, 그중 87조각은 이 단계 때문이다. 파일을 줄로 세면 이렇다: 이 저장소의 Rust 172,031줄 가운데 192줄, TypeScript 32,542줄 가운데 55줄, JavaScript 70,926줄 가운데 33줄, C 238,235줄 가운데 26줄, Python 5,953줄 가운데 54줄, HTML 2,061줄 가운데 197줄. JSX는 잴 파일이 없었다. HTML과 JSX를 많이 쓰는 프로젝트에서 가장 많이 보인다. TypeScript의 `[key: string]:`와 Python의 `a[0]:`도 걸린다. 편집기에서 복사한 HTML은 `\`를 지워야 할 수 있다. 파일은 바뀌지 않는다. 글에서는 각주와, `![`가 든 문단의 링크가 글자로 보인다.

그 앞 단계는 보기 좋게 할 뿐이다. 코드 밖의 그림과 태그와 `&#9672;` 같은 문자 참조를 쓴 그대로 보이게 한다. 누구나 코드로 볼 때만 코드로 치므로 어떤 코드에는 `\`나 `&#91;`이 더 보인다: 인용 안의 코드, `|`가 든 코드, 같은 문단에서 `*`, `_`, `~`, `[` 뒤에 그 짝이 든 코드, `{`를 닫지 않은 코드와 그 문단의 나머지 코드, 목록 안의 글에 바로 붙은 코드 블록. 도구의 출력과 도구 호출의 제목은 통째로 코드 안에 둔다. 제목을 Markdown으로 그리지 않는 편집기에서는 그 backtick이 보인다. 글이 조각으로 와도 판단은 이어지고, 표시의 중간에서 끊긴 조각은 다음 조각이나 끝까지 붙들어 둔다.

stdout에는 프로토콜만 나간다. 한 줄은 16MiB, 연 세션은 16개, 기다리는 요청은 종류마다 정한 수까지다.

## Considered Options

- **언제나 거절하기**(`piecrust -p`처럼): 가장 작다. 그런데 `-p`에는 사람이 없고 편집기 앞에는 있다. push와 새 도메인을 쓰는 일이 편집기에서는 되지 않는다.
- **PieCrust의 화면이 붙어 있지 않으면 바로 거절하기**: 편집기만 연 사람이 보통이다. 첫 승인은 늘 거절되고, 화면을 연 뒤에 일을 다시 시켜야 한다. 붙은 화면이 있는지 알리는 메시지도 새로 필요하다. 기다리면 둘 다 없다.
- **ACP의 `session/request_permission`으로 묻기**: 편집기 안에서 끝나 가장 편하다. 우리가 지킬 수 있는 것은 답 하나를 질문 하나에 묶는 것뿐이다. 나머지는 지킬 수 없다.
  - 사람이 답했는지 모른다. 명세가 설정에 따라 스스로 허락하는 것을 허용한다(MAY).
  - 무엇을 보였는지 모른다. 모든 필드와 경고를 보이거나, 줄이지 않거나, 방향을 바꾸는 문자를 드러내는 것은 의무가 아니다. 그린 뒤 잠깐 누르지 못하게 하는 `hold`도 없다.
  - 도구를 허락하는 흔한 물음과 같은 자리에 같은 모양으로 뜬다. push와 호스트 명령이 거기에 섞인다.
  - 에이전트는 워크스페이스에 있는 편집기의 설정 파일을 쓸 수 있다. 스스로 허락하게 하는 설정이 거기에 있는 편집기가 있는지는 확인하지 않았다.
- **거절만 있는 `request_permission`**: 편집기가 주의를 끌어 주고 거기서 거절할 수 있다. 허락하는 선택지가 없는 물음을 편집기들이 어떻게 다루는지 몰라 뒤로 미룬다.
- **세션 프로세스가 "승인 못 하는 화면"을 구별하기**: 그 표시는 붙는 쪽이 스스로 단다. 막는 것은 우리 실수뿐이고, 승인을 보내는 코드가 없으면 그 실수도 없다.
- **공식 Rust crate 쓰기**: 지금 쓸 수 있는 판(5.9.0)이 async 도구 여럿과 derive를 함께 들인다. 쓰는 메시지가 열 가지 남짓이라 `serde_json`으로 직접 읽고 쓴다.

## Consequences

- 이 결정은 정직한 편집기가 잘못 보이거나 대신 답하는 것을 막는다. **악의적인 편집기는 막지 못한다.** 편집기는 사용자의 권한으로 돌아서 세션의 token을 읽고 화면인 척할 수 있다. ADR 0003이 화면에 대해 적은 것과 같다.
- 승인을 기다리는 동안 편집기의 turn은 도는 것으로 보인다. 사람이 없는 ACP client는 질문마다 30분까지 기다린다. 그런 일에는 `piecrust -p`를 쓴다.
- 편집기에서는 PieCrust의 말과 모델의 말이 같은 자리에 뜬다. 표시(`◈`)를 모르는 사용자에게는 모델이 "승인하려면 이 명령을 실행하라"고 꾸밀 수 있다. 그 말을 따라도 PieCrust에서 승인되는 것은 화면에 그려진 질문뿐이다.
- 저장하지 않은 편집 내용은 프롬프트에 붙인 것만 에이전트가 안다.
- 모델이 사용자에게 하는 질문(`ask_user`)은 편집기에 물을 자리가 없으므로, 답에 적고 turn을 끝내라고 모델에게 돌려준다. 사용자는 다음 프롬프트로 답한다.
- 편집기가 죽거나 닫혀도 도는 일은 끝까지 돈다. 화면을 닫을 때와 같다. `session/close`는 편집기가 시킨 일만 멈춘다.
- 다른 화면이 시킨 일이 도는 동안 온 프롬프트는 줄을 세우지 않고 오류로 답한다.
- 명세는 모든 agent가 stdio MCP 서버를 받아야 한다고 한다(MUST). 여기서는 따르지 않는다.
- 코드를 그림으로 그리는 편집기(mermaid, 수식 따위)가 그 안의 주소를 가져가는지는 편집기에 달렸다. Markdown에 없는 제 문법으로 그림을 넣는 편집기도 같다.
- 여러 줄에 걸친 중괄호 속성 목록(pandoc이나 djot 같은 확장 문법의 `{…}`)은 두 단계를 모두 그대로 지난다. 그런 문법을 읽는 편집기나 프로그램은 재지 않았다.
- 잘게 채운 16MiB짜리 한 줄은 읽는 동안 메모리를 2GiB 가까이 쓴다. 줄을 통째로 JSON 값으로 만들기 때문이다. 고장 난 편집기만 그런 줄을 보내므로 그대로 둔다.
- 1판만 말한다. 2판만 아는 편집기는 연결을 끝낸다.

## 검사

- 편집기에서는 승인할 수 없고, 기다린다는 말이 도구 호출에 남는다: `cp28_editor_approves_something`, `cp28_call_that_waits_for_an_approval_looks_like_one_that_runs`
- 거절된 까닭과 끝난 까닭을 편집기가 듣는다: `cp28_editor_does_not_hear_that_nobody_answered`, `cp28_prompt_ends_in_another_way_than_its_run`, `cp28_run_that_failed_without_a_connection_looks_whole`
- 모델의 질문은 모델에게 돌아가고, 다른 화면의 질문은 그 화면이 답한다: `cp28_question_of_the_model_waits_or_is_answered_for_another_screen`
- 편집기가 준 MCP 서버를 쓰지 않는다고 적고, 대화가 빠짐없이 간다: `cp28_editor_does_not_get_the_conversation_it_has_opened`
- 붙인 내용은 첨부의 규칙을 따른다: `cp28_content_from_the_editor_goes_around_the_rules_for_attached_files`, `cp28_file_that_the_sandbox_may_not_read_comes_in_through_its_name`, `cp28_denied_file_comes_in_under_another_scheme`, `cp28_harmless_address_is_refused_as_a_closed_file`
- 모델, 추론 강도, 모드, 붙인 것이 모델에 닿는다: `cp28_choice_or_file_of_the_editor_does_not_reach_the_model`
- 온 곳이 보인다: `cp28_words_from_inside_stand_as_a_line_of_piecrust`, `cp28_text_from_inside_has_the_sign_of_piecrust`
- 안에서 온 글이 스스로 무언가를 불러오지 않는다: `cp28_image_or_tag_loads_from_some_place_in_a_text`, `cp28_changed_text_loads_something`
- 안에서 온 글이 그림이나 태그가 되지 않는다: `cp28_text_from_inside_is_drawn_as_an_image_or_a_tag`, `cp28_editor_draws_an_image_a_tag_or_a_character_from_inside`, `cp28_message_stands_in_the_code_of_the_one_before`, `cp28_fence_that_was_left_open_turns_the_next_message_round`, `cp28_words_from_inside_leave_the_code_that_they_stand_in`, `cp28_code_from_inside_gets_marks_that_nobody_wrote`
- 모델이 부른 경로가 워크스페이스 밖이면 편집기에 이름을 주지 않는다: `cp28_model_names_a_file_outside_the_workspace_to_the_editor`, `cp28_link_of_the_workspace_leads_the_editor_out`
- 한도와 오류: `cp28_broken_or_hostile_editor_gets_more_than_an_error`, `cp28_line_without_an_end_fills_the_memory_or_hides_the_next_one`, `cp28_editor_opens_or_asks_without_a_limit`, `cp28_place_that_does_not_answer_holds_the_editor`, `cp28_folder_that_does_not_answer_holds_the_editor`
- 편집기가 죽어도 일이 끝까지 돌고, 남의 일은 멈추지 않는다: `cp28_work_stops_or_is_lost_with_the_editor`, `cp28_two_editors_in_one_session_show_different_conversations`, `cp28_work_of_a_session_that_the_editor_has_closed_goes_on`
- 검사 없음: 편집기의 파일과 터미널 기능을 쓰지 않는다. 그것을 부르는 코드가 없다는 결정이고, 시험의 편집기는 `session/update` 말고 어떤 요청이 와도 실패한다.
