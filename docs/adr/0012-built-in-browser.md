# 내장 브라우저는 설치된 Chrome을 화면 없이 띄워 그림으로 보이고, 안의 서버는 듣지 않고 밖으로 전화한다

GUI에 브라우저 패널을 두고, 에이전트에게도 같은 브라우저를 도구로 준다. macOS에서 네 가지를 재고 정했다([기록](../evidence/m7-browser.md)). 만들 때 필요한 나머지는 [설계](../design-browser.md)에 있다.

- **엔진**은 사용자가 설치한 Chrome이나 Chromium 계열이다. 세션 프로세스가 화면 없이(headless) 띄우고 pipe로만 조종한다. 듣는 port는 없다. 패널은 Chrome이 보낸 그림을 rune으로 그리고 입력을 돌려보낸다. 그림일 뿐이므로 승인 카드는 언제나 그 위에 있다. 브라우저를 앱에 담지도, 내려받지도 않는다.
- **프로필**은 세션마다 새로 만들고 세션이 끝나면 지운다. 사용자의 브라우저, 쿠키, Keychain은 쓰지 않는다.
- **탭은 두 종류**이고 쿠키, 저장소, 네트워크가 서로 다르다.
  - `프로젝트`: 안의 서버와 에이전트가 연 페이지. **샌드박스 안과 같은 권한**이다. 샌드박스 정책과 이 세션에서 승인한 도메인에만 닿는다. 에이전트와 함께 쓰는 자리라서, 여기에 뜬 바깥 페이지에는 사용자의 글쇠가 가지 않는다. 로그인은 웹 탭이나 사용자의 브라우저에서 한다.
  - `웹` (web): an outside page that the user opened. It reaches port 443 of public addresses and does not reach the servers inside the sandbox. The sandbox policy's domain rules are not applied here. **The agent does not even know this tab exists.** When a project page tries to go outside the policy, the whole address is shown, and it opens in a web tab only when the user presses.
- **네트워크**는 종류마다 하나인 proxy listener로만 나간다. 어디에 닿는지는 Chrome의 설정이 아니라 listener가 정한다. listener를 비켜 가는 길(loopback으로 바로 가기, WebRTC의 UDP)은 Chrome을 띄울 때마다 덫을 놓아 확인하고, 하나라도 새면 그 Chrome을 쓰지 않는다. 새 승인은 없다. 에이전트가 새 도메인을 열려 하면 이미 있는 도메인 승인을 쓰고, 페이지는 승인을 일으키지 못한다.
- **안의 서버는 듣지 않는다.** 서버 쪽이 이미 열려 있는 세션 proxy로 연결을 걸어 두고 기다리면, proxy가 브라우저의 `localhost:<port>` 요청을 그 연결에 잇는다. macOS에서는 Node에 끼운 작은 파일이, Linux에서는 `piecrust-inside`가 전화한다. **[ADR 0006](0006-default-sandbox-policy.md)의 "안에서는 아무도 듣지 못한다"와 Seatbelt profile은 그대로다.** 그 ADR의 "loopback에 서버를 띄우는 테스트가 실패한다"는 이제 스스로 듣는 프로그램에만 맞다. 같은 파일이 Node client의 `127.0.0.1:<port>`도 proxy로 돌리므로, 서버를 띄우고 바로 붙는 테스트(`supertest`)가 된다.
- **표의 이름은 진짜 loopback으로 이어지지 않는다. 예외는 하나다.** 정책의 `loopback_ports`에 있는 port를 안에서 `localhost`로 부르면 proxy가 진짜 port에 잇는다. 샌드박스가 이미 바로 닿는 곳이고, 이것이 없으면 `http_proxy` 때문에 `http://localhost:9200` 같은 컨테이너가 끊긴다. 브라우저 쪽 listener에는 이 예외가 없다.
- **사용자의 브라우저로 여는 것**은 사용자가 누를 때만 한다. 그때만 밖에 loopback listener가 생긴다. [ADR 0004](0004-boundary-crossings.md)에 더하는 경계 넘기다. 열려 있는 동안 안의 코드가 그 페이지를 거쳐 승인 없이 밖에 닿을 수 있어서, 누르기 전에 그렇게 알린다.

## Considered Options

- **시스템 web view(WKWebView)를 창 안에 두기**: 가장 가볍고(그림을 옮기지 않는다) 글자와 입력이 원래 것이다. rune 창 안에서, 승인 카드 아래에 놓이는 것까지 확인했다. 그런데 **`localhost`와 `127.0.0.1`로 가는 연결이 proxy 설정을 비켜 간다.** 신뢰하지 않는 페이지가 사용자의 로컬 서비스에 바로 닿고, 우리의 `localhost` 표로 이을 수도 없다. macOS에서만 되고, 화면을 그리는 프로세스에 `unsafe`가 13곳 넘게 생긴다. Linux의 WebKitGTK는 rune의 Wayland 창에 넣을 수 없다.
- **`wry`**: macOS에서는 같은 WKWebView이고, Linux에서는 GTK 창을 요구한다. 위의 문제가 그대로 남는다.
- **Chromium을 앱에 담기**: 받을 것이 수백 MB 늘고, 보안 갱신을 우리가 내보내야 한다.
- **사용자가 켜 둔 Chrome에 붙기**: 쿠키와 로그인이 모두 에이전트의 것이 된다. Chrome도 기본 프로필의 원격 조종을 막는다.
- **Seatbelt에 port 몇 개를 열어 주기**: profile의 `localhost:<port>`는 **loopback만 뜻하지 않는다.** 같은 규칙으로 `0.0.0.0`과 LAN 주소에서도 들을 수 있었다. 승인 없이 밖으로 나가는 새 길이다.
- **세션 폴더의 Unix socket으로 듣기**: profile에 새 규칙이 필요하고, 안에서 만든 경로는 다른 socket을 가리키는 링크일 수 있다.
- **페이지마다, 클릭마다 승인하기**: 프로젝트 탭의 권한은 이미 안에 있는 것과 같다. 지켜 주는 것 없이 누르는 버릇만 든다.

## Consequences

- Chrome 계열이 없으면 패널은 서버 주소만 보이고, 에이전트의 브라우저 도구는 까닭을 답한다.
- 프로젝트 페이지가 CDN의 글꼴이나 그림을 부르면 기본 정책에서는 막힌다. 정책의 `domains`가 비어 있기 때문이다. 패널이 막은 곳을 보이고 거기서 승인을 물을 수 있다. 승인하면 샌드박스 전체에 열린다.
- 승인한 도메인으로는 페이지도 데이터를 내보낼 수 있다. 샌드박스 안의 `curl`과 같다.
- 페이지의 글과 그림은 신뢰하지 않는 입력이고, 모델이 속는 것은 막지 못한다. 속은 모델이 할 수 있는 일이 늘지 않는 것이 방어다.
- 악성 페이지에 대한 격리는 Chrome 자신의 샌드박스에 맡긴다. 바깥에 Seatbelt를 한 겹 더 두면 Chrome이 뜨지 않고, `--no-sandbox`로만 뜬다. 그것은 쓰지 않는다. Chrome은 사용자의 권한으로 도는 신뢰하는 프로그램이 된다.
- macOS에서는 **Node로 도는 개발 서버만** 보인다. esbuild와 workerd처럼 스스로 듣는 프로그램, Python, Go, Ruby는 지금처럼 실패한다. Python은 같은 방법으로 뒤에 더한다. Linux와 WSL2에서는 모두 보인다.
- macOS에서 **Next의 Turbopack은 PostCSS 설정(Tailwind)이 있으면 뜨지 않는다.** Turbopack이 스스로 loopback에서 듣기 때문이다. 새로 만든 Tailwind 앱의 `npm run dev`가 그렇다. `--webpack`을 붙이면 된다. 안에서 그 실패가 나면 사용자가 보는 자리와 모델에게 주는 문장이 이것을 말한다. 듣는 port를 열어 주는 것은 LAN에도 열리므로 하지 않는다.
- 이름 조회를 막는 것은 Chrome의 switch 하나이고 시작할 때 확인할 방법이 없다. 그것이 듣지 않는 판이 나오면 페이지가 이름 조회로 데이터를 내보낼 수 있다. CI의 Chrome으로만 본다.
- 자기 앱의 OAuth 로그인은 패널에서 되지 않는다. 사용자의 브라우저에서 한다.
- 움직이는 페이지를 보는 동안 rune과 Chrome이 저마다 코어 하나의 60~80%를 쓴다. 가만히 있는 페이지는 쓰지 않는다. 메모리는 230~310 MB쯤이다.
- A page opened in the user's browser has none of these limits. It reaches the internet and the user's local services.
- A web tab's login disappears when the session ends. It also does when Chrome shuts down 1 minute after the last tab is closed. Do MCP logins in the user's browser, not here.

## 검사

- 안의 서버는 표로만 밖에서 보이고, 표의 이름은 진짜 loopback으로 이어지지 않는다: `cp25_name_in_the_table_reaches_the_real_loopback`, `cp25_server_in_a_session_is_not_found_or_outlives_it`
- 예외는 정책의 `loopback_ports`다: `cp25_policy_port_is_reached_by_another_listener_or_name`, `cp25_port_of_the_policy_is_closed_by_its_name_or_opens_another`
- 사용자의 브라우저로는 사용자가 확인해야 연다: `cp25_server_is_offered_without_the_users_word`, `cp25_gui_server_is_offered_without_the_users_word`
- A page goes out only through its own listener, and there reaches only what the policy opens: `cp24_chrome_goes_around_the_listener`, `cp24_page_reaches_loopback_or_the_lan`, `cp24_project_page_reaches_a_host_outside_the_policy`
- A Chrome that does not follow the limits is not used: `cp24_chrome_that_ignores_a_switch_is_used`
- The profile and Chrome go away with the session: `cp24_chrome_outlives_its_session`, `cp24_browser_outlives_a_killed_session_process`
- A new host opens only when the user allows it, and a tool's request is obeyed only with the session's token: `cp24_host_is_opened_without_the_users_word`, `cp24_request_for_the_browser_is_obeyed_without_the_token`
- The user's keys do not go to an outside page, and the agent does not know the user's tabs: `cp24_user_types_a_login_into_an_outside_page_of_a_project_tab`, `cp24_agent_hears_of_a_tab_of_the_user`
- While an approval card is up, the page is not visible and cannot be clicked: `cp10_gui_page_draws_beside_an_open_approval`, `cp13_gui_key_or_click_reaches_the_page_under_an_approval`
- Things from the page enter the draft only when the user picks them, inside a fence that cannot be ended: `cp24_element_that_the_user_picks_is_another_or_the_page_hears_of_it`, `cp24_words_of_a_page_get_out_of_their_fence_in_a_draft`
- A web tab does not share cookies and storage with project tabs, reaches only public addresses and does not reach inside the sandbox: `cp24_tabs_of_two_kinds_share_a_cookie`, `cp24_page_of_the_web_reaches_this_computer_or_the_sandbox`, `cp24_chrome_goes_around_the_listener`
- The yes to a page's question counts only after the question has been in sight for a while, as every other yes does: `cp24_gui_question_of_a_page_is_answered_yes_before_it_was_seen`
