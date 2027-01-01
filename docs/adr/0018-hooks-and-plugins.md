# 훅과 플러그인은 사용자가 보고 켠 사본만, 샌드박스 안에서만 돈다

훅은 에이전트가 일하는 정해진 때에 도는 사용자의 명령이고, 플러그인은 스킬, 명령, 훅, MCP 서버를 묶은 폴더다. 둘 다 **샌드박스 안에서만** 돈다. 밖에서 도는 훅은 없다. 다른 도구들은 대개 훅을 사용자의 모든 권한으로 돌린다([Claude Code](https://code.claude.com/docs/en/plugins/security)). Copilot CLI는 샌드박스를 켜면 사용자, 저장소, 플러그인의 훅을 [그 안에서](https://docs.github.com/en/copilot/reference/hooks-reference) 돌린다. 밖의 훅은 한 번 허락하면 계속 묻지 않는 호스트 명령이고, [ADR 0004](0004-boundary-crossings.md)가 거부한 것이다. 훅이 push나 새 도메인, 호스트 명령을 원하면 안의 다른 코드처럼 그때마다 승인 화면이 뜬다.

- **훅은 편의이고 안전장치가 아니다.** 훅을 부르는 것은 안의 확장이라 안의 코드가 건너뛰거나 결과를 꾸밀 수 있다. 지켜야 하는 것은 정책과 승인에 둔다. 화면이 그렇게 말한다.
- **Own agents and explorers** ([ADR 0024](0024-own-agents-and-advice.md)). `PreToolUse` and `PostToolUse` also run for the tools of an own agent; the other three do not. No hook runs for the tools of an explorer, which loads no extension and only has tools that read, so a hook that blocks reading a file does not hold there.
- **훅은 막거나 덧붙일 수만 있다.** 도구 호출과 사용자의 메시지를 막고, 모델에게 줄 글을 더하고, 끝내려는 에이전트를 몇 번 더 일하게 한다. 승인에 답하기, 도구의 인수나 결과를 바꾸기는 받지 않는다. 화면에 보인 것과 실제로 돈 것이 달라지기 때문이다.
- **사용자의 것만 돈다.** 사용자가 PieCrust의 폴더에 둔 `hooks/`와 사용자가 설치한 플러그인이다. 저장소에 든 훅은 있다고만 알리고 돌리지 않는다. [ADR 0011](0011-mcp-servers.md)의 MCP 설정과 같다. 쓰고 싶으면 그 폴더를 플러그인으로 설치한다.
- **설치는 폴더를 복사하는 것이고, 아무것도 실행하지 않는다.** 사본은 샌드박스가 쓰지 못하는 곳에 있다. 사용자는 읽어 둔 이름, 온 곳, 모든 명령을 보고 켜고, 사본은 보인 그대로 쓴다. 켠 것은 그 내용의 해시에 묶이고, 원래 폴더가 바뀌어도 사본은 그대로다. 갱신은 폴더를 다시 골라 달라진 것을 보고 켜는 일이다. 켜기 전까지 새 내용은 쓰지 않는다.
- **플러그인의 MCP 서버는 로컬 서버만, 그 플러그인의 내용을 읽고 켠 뒤에만 뜬다.** pi와 같은 샌드박스 안이다. `env`를 쓰는 서버는 쓰지 않고, 원격 서버는 주소만 보이고 `mcp.toml`에 적게 한다. 이름이 겹치면 `mcp.toml`이 이긴다. 소유자가 2026-12-27에 승인했고 [ADR 0011](0011-mcp-servers.md)에도 적었다.
- **형식은 Claude Code의 것을 읽는다.** 새 형식을 만들지 않는다. 때는 다섯이다: `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `Stop`. 여러 회사가 함께 만드는 [Agent Plugins 1.1.0](https://github.com/agentplugins/agent-plugins-spec/blob/main/spec/1.1.0.md)도 같은 다섯을 골랐다.
- **훅의 말은 사용자의 말과 섞이지 않는다.** `SessionStart`의 글은 시스템 프롬프트에, `UserPromptSubmit`의 글은 메시지의 따로 된 조각에 `hook` 칸과 함께 간다. 사용자의 말을 돌려주는 모든 자리에는 사용자가 쓴 것만 온다. 훅이 막거나 중단으로 보내지 못한 메시지는 입력칸으로 돌아온다.

## Considered Options

- **밖에서 도는 훅을 이름마다 승인받고 쓰기**: 한 번의 승인이 다음 모든 실행을 덮는다. 훅의 입력(도구의 인수, 파일 이름)은 안에서 고르므로 공격자가 고른 인수로 호스트 명령을 돌리는 것과 같다. 데스크톱 알림처럼 밖이 필요한 흔한 일은 PieCrust가 스스로 한다.
- **저장소의 훅을 스킬처럼 내용을 확인받고 쓰기**: 스킬은 폴더 전체를 해시로 묶을 수 있다. 훅의 명령은 저장소의 다른 스크립트를 부르고 에이전트가 그것을 고칠 수 있어서, 확인한 것과 도는 것이 달라진다. 저장소의 설정이 확인 전에 명령을 돌린 일도 있었다([CVE-2025-59536](https://github.com/advisories/GHSA-4fgq-fpq9-mr3g)).
- **훅의 `allow`로 승인을 건너뛰기**: 안에서 온 말로 경계를 여는 것이다. Copilot도 샌드박스를 벗어나는 일에는 훅의 `allow`를 인정하지 않는다.
- **훅이 인수를 고치게 하기(`updatedInput`)**: 대화에는 모델이 쓴 인수가 남고 실제로는 다른 것이 돈다. 막고 이유를 주면 모델이 고쳐서 다시 부른다.
- **마켓플레이스와 자동 갱신**: 사용자가 읽은 것과 다음 날 도는 것이 달라진다. `git clone`한 폴더를 설치하면 된다.
- **pi의 패키지**: pi의 확장은 하네스 안에서 도는 TypeScript이고 다른 도구에서는 쓰지 못한다.
- **Agent Plugins의 훅 형식부터 읽기**: 2026년 12월 16일에 나와 쓰는 플러그인이 아직 드물다. 때와 결과의 뜻이 같아 나중에 읽는 부분만 더하면 된다.

## Consequences

- 데스크톱 앱을 조종하거나 키체인을 읽는 훅은 여기서 되지 않는다. 다른 도구에서 되던 훅이 도메인이나 파일을 거부당할 수 있다.
- 플러그인의 코드는 에이전트가 할 수 있는 일을 다 할 수 있다. 워크스페이스를 고치고, 읽은 것을 허용된 도메인으로 보내고, LLM에 돈을 쓰고, 모델을 조종한다. 설치 화면이 이것을 말한다. 막는 것은 샌드박스, 승인, [비용 한도](0015-cost-limit.md)다.
- 플러그인이 쓰는 데이터 폴더는 세션과 함께 사라진다. 남겨 두면 한 세션의 코드가 심은 것이 다른 워크스페이스의 세션에서 돈다. Agent Plugins 1.1.0은 남기라고 하므로 이 점은 규격과 다르다. 받아 둔 의존성을 다시 받아야 하는 플러그인은 느리다.
- 훅이 실패하면 일은 계속된다. 훅에 기대어 무엇을 막으려는 사람은 이것을 알아야 한다. 막는 쪽으로 실패하게 하려면 `"onFailure": "block"`을 적는다.
- 훅이 막은 메시지는 열려 있는 UI의 입력칸으로 돌아온다. 훅이 도는 몇 초 사이에 UI를 모두 닫으면 그 글은 남지 않는다. 막혔다는 훅의 말만 대화에 남는다.
- 세션 여럿이 열려 있을 때 한 곳에서 훅을 끄면, 다른 세션은 그 목록을 열 때 따른다. 화면이 켜짐이라고 하면 켜져 있고 꺼짐이라고 하면 꺼져 있다. 끈 것을 저장하지 못해도 그 세션에서는 꺼져 있고, 화면이 이 세션에서만이라고 적는다. 켠 것을 저장하지 못하면 켜지 않는다.
- 저장소가 정한 훅을 팀이 함께 쓰는 길은 없다. 사람마다 설치한다.

## 검사

- 저장소의 훅은 돌지 않는다: `cp29_hook_of_the_repository_runs`
- 훅은 샌드박스 안에서 돌고 승인에 답하지 못한다: `cp29_hook_runs_outside_the_sandbox`, `cp29_hook_answers_an_approval`
- 에이전트는 훅을 심지 못하고, 끈 훅은 돌지 않는다: `cp29_agent_writes_a_hook_for_later`, `cp29_turned_off_hook_runs_again`, `cp29_panel_shows_another_state_than_the_hooks_have`, `cp29_look_at_the_hooks_turns_them_on_again`, `cp29_hooks_run_although_turning_them_on_was_not_saved`, `cp29_hooks_turned_off_run_again_because_that_was_not_saved`
- 보이는 명령이 도는 명령이고, 쓰지 않는 것은 이름이 나온다: `cp29_shown_command_is_not_the_one_that_runs`, `cp29_field_of_a_hook_is_lost_on_its_way`, `cp29_unused_part_of_a_hook_is_not_named`
- 훅의 말과 사용자의 말은 섞이지 않고, 보내지 않은 말은 돌아온다: `cp12_words_of_a_hook_look_like_words_of_the_user`, `cp12_words_that_a_hook_refused_or_a_stop_held_are_lost`
- 중단은 훅도 끝낸다: `cp08_hook_outlives_a_stopped_run`
- 켜고 끈 기록이 깨져 훅이 돌지 않으면 세션을 시작할 때 말한다: `cp29_panel_shows_another_state_than_the_hooks_have`, `cp29_headless_run_does_not_say_that_no_hook_runs`
- 플러그인은 보인 그대로 복사되고, 설치하는 동안 아무것도 돌지 않는다: `cp29_plugin_is_run_while_it_is_installed`, `cp29_yes_to_one_content_turns_on_another`, `cp29_plugin_reads_through_a_link_or_out_of_its_folder`
- 바뀐 사본이나 깨진 기록으로는 돌지 않고, 에이전트가 고치지 못한다: `cp29_changed_plugin_is_loaded_without_a_yes`, `cp29_plugin_is_used_although_the_record_is_damaged`, `cp29_agent_changes_a_plugin`
- 사용자의 것이 이긴다: `cp29_plugin_takes_the_place_of_what_the_user_has`
- 플러그인의 부분은 적힌 대로 읽히고, 쓰지 않는 것은 이름이 나온다: `cp29_part_of_a_plugin_is_lost_or_found_elsewhere`, `cp29_place_that_a_manifest_names_is_read_otherwise_than_meant`, `cp29_path_of_a_plugin_leads_out_of_its_folder`, `cp29_unused_part_of_a_plugin_is_not_named`
- 플러그인의 MCP 서버는 켠 것만 샌드박스 안에서 돈다: `cp18_server_of_a_plugin_runs_outside_the_sandbox`, `cp29_server_of_a_plugin_is_used_otherwise_than_shown`
