# M7 내장 브라우저: 재어 본 것

2026-12-24에 macOS 27.2.1(Apple M2 Pro, 32 GB) 한 대에서 돌렸다. Chrome 159.0.8154.113, Node 24.22.1, rune `770d599`, Rust 1.100.1. 모두 버리는 시험 코드이고 제품 코드는 없다. **Linux와 WSL2에서는 아무것도 돌리지 않았다.** 다른 작업이 같은 컴퓨터를 쓰고 있어서 시간은 흔들린다.

결정은 [ADR 0012](../adr/0012-built-in-browser.md), 만들 것은 [설계](../design-browser.md)에 있다.

## 1. Seatbelt는 듣는 자리를 loopback으로 좁히지 못한다

`(deny default)`에 네트워크 말고는 모두 연 profile(version 3)에서 작은 Python 서버를 띄웠다.

| 규칙 | 결과 |
|---|---|
| 네트워크 규칙 없음 | `bind`가 `EPERM` |
| `network-bind (local ip "localhost:P")` | `bind`는 되고 `listen`이 `EPERM` |
| 위에 `network-inbound (local ip "localhost:P")`를 더함 | 127.0.0.1과 ::1에서 듣는다. **`0.0.0.0:P`, `[::]:P`, LAN 주소에서도 듣고, LAN 주소로 온 연결에 답한다** |
| `(local ip "127.0.0.1:P")` | 문법 오류. host에는 `*`나 `localhost`만 쓴다 |
| `remote ip "localhost:*"`로 좁히기, `require-all`, `require-not`, `tcp4`, 먼저 열고 나중에 막기 | 모두 막히거나 모두 열린다 |

- 다른 port는 열리지 않는다. 다른 세션의 샌드박스(자기 proxy port만 열림)는 P에 닿지 못한다. 샌드박스 밖의 프로그램은 누구나 닿는다.
- 나가는 규칙 `(remote ip "localhost:P")`도 이 컴퓨터의 LAN 주소 `:P`에 닿는다. 자기 주소는 모두 `localhost`로 친다.
- 이 컴퓨터의 방화벽은 꺼져 있었다(macOS의 기본값). LAN 주소로 온 연결은 같은 컴퓨터에서 걸었다. 다른 기계에서는 해 보지 않았다.

## 2. 듣지 않고 전화하기

안의 서버가 proxy로 연결을 걸어 두고 기다리는 방법을 진짜와 같은 네트워크 규칙(proxy port로 나가기만 됨)에서 시험했다. Node에 `NODE_OPTIONS`로 끼운 파일이 `net.Server.prototype.listen`과 `net.Socket.prototype.connect`를 바꾼다. [끼운 파일](../../packages/pi-extension/src/serve.cjs)은 안전을 맡지 않는다. 안전은 Seatbelt가 지키고, 이 파일을 거치지 않는 서버는 지금처럼 뜨지 못한다. 아래 표는 `connect`를 넣은 마지막 판을 진짜 샌드박스(`crates/sandbox`) 안에서 다시 돌린 것이다(27/27, `--require`와 `--import` 모두). 적힌 시간은 `connect`를 넣기 전 판에서 잰 것이다.

| 경우 | 결과 |
|---|---|
| http, keep-alive, 서버가 보내는 사건(SSE), WebSocket, https, http2, `cluster`, `worker_threads` | 모두 통과. SSE의 첫 사건 3 ms, WebSocket 왕복 0.17 ms |
| 동시 200개, 50 MB 올리고 내리기 | 통과. 바이트가 같다 |
| 두 번째 프로세스가 같은 port | `EADDRINUSE`. 다음 port로 옮겨 가는 흉내도 통과 |
| `kill -9` | port가 바로 빈다 |
| 서버가 죽은 뒤 밖의 진짜 서버가 같은 port에서 들음 | 브라우저 쪽에는 502. 진짜 서버에 온 연결 0 |
| `evil.example`, `127.1`, `localhost.`, `lvh.me` 등 이름 11가지 | 모두 403 |
| token이 없거나 틀림, `Origin`이 있음, 1024 아래의 port | 401, 403, 403 |
| port 32개, 기다리는 연결 8개를 넘김 | 거절하고, 서버는 `ENOBUFS`를 받는다. `cluster`의 일꾼은 8개까지만 된다 |
| 사용자의 브라우저에 내준 주소 `http://p-<16 hex>.localhost:<port>/` | http, SSE, WebSocket이 된다. 다른 `Host` 9가지는 403. 이 이름은 macOS의 `getaddrinfo`, `curl`, Node가 모두 loopback으로 푼다 |
| `esbuild --serve`, `wrangler dev` | **실패.** Go와 workerd가 스스로 듣는다 |
| 끼운 파일 없이 | `listen EPERM` |

| | 샌드박스 없는 loopback | 전화하기 |
|---|---|---|
| 요청 하나 | 0.15 ms | 0.27 ms |
| 동시 200개 | 14 ms | 32 ms |
| 50 MB 내려받기 | 32 ms | 55 ms |

- 안의 `curl`, Node의 `fetch`, Python의 `urllib`은 `http_proxy`가 있으면 안의 서버에 닿는다. 없으면 지금처럼 `EPERM`이다. **`http_proxy`만 두면 proxy 자신(`127.0.0.1:<proxy port>`)을 부르는 http도 proxy로 간다**: Node는 `CONNECT 127.0.0.1:<port>`를 보내고 `curl`, git, Python은 절대 주소로 보낸다. pi의 LLM 요청과 git이 그 길이다. `no_proxy=127.0.0.1`을 함께 두면 넷 다 바로 가고 `localhost:5173`은 그대로 proxy로 간다.
- Python에도 같은 일을 하는 [파일](m7-browser/sitecustomize.py)(104줄)을 만들어 `http.server`와 `asyncio`가 도는 것을 봤다. 악수는 첫 판의 것(`100` 뒤 `101`)이라 그대로는 쓰지 못한다. fork한 뒤의 서버, `-I`로 띄운 것, Django와 uvicorn은 보지 않았다.

악수는 이렇다. 안에서 `GET /serve/<port>`를 `Upgrade: piecrust-serve`로 보낸다. 받아들이면 바로 `101`이 오고 기다린다. 손님이 오면 proxy가 `0x01` 한 바이트를 보내고, 그 뒤는 날것의 연결이다. 위의 결과는 이 판의 것이다. `esbuild`, `wrangler`, Python의 파일만 악수가 조금 다른 첫 판으로 봤다. proxy는 Node로 쓴 시험용이고, hyper로는 아직 만들지 않았다.

### 진짜 도구

npm registry에서 8일 전까지 나온 판만 `--ignore-scripts`로 받아 버리는 폴더에 두고, 진짜 샌드박스 안에서만 돌렸다. 손님은 밖의 `node:http`와 손으로 쓴 WebSocket이다.

| 도구 | 결과 |
|---|---|
| vite 8.4.4: 개발, build, preview | 된다. HMR, 다음 port로 옮기기. 0.3~0.6초에 뜬다 |
| next 16.5.2 `--webpack`: 개발, build, start | 된다. PostCSS와 Tailwind도(개발) |
| next 16.5.2 Turbopack, PostCSS 설정 없음 | 된다. HMR, route handler, middleware, build |
| **next 16.5.2 Turbopack, PostCSS 설정 있음(Tailwind)** | **안 된다.** 페이지는 500, `next build`는 1로 끝난다: `creating new process - binding to a port - Operation not permitted (os error 1)`. PostCSS를 돌릴 프로세스와 말하려고 Rust가 스스로 듣는다. 두 번 따로 돌려 같았다 |
| 위에 `experimental.turbopackPluginRuntimeStrategy: 'forceWorkerThreads'` | 개발은 된다. Next가 Node의 결함으로 죽을 수 있다고 경고한다. build는 해 보지 않았다 |
| supertest 7.3.2(express 5.3.0) | `listen`만 바꾸면 `connect EPERM 127.0.0.1:<port>`. `connect`도 바꾸면 6/6 |
| fastify 5.12.10, vitest 5.1.2, astro 7.5.2, webpack-dev-server 6.4.0, `ws` | 된다 |
| `node --watch` | 다시 뜨는 데 0.3초. 바쁠 때는 409를 다시 걸어 1초 안 |

### 제품과 진짜 Chrome

만든 것(12월 25일, 이 PR의 마지막 `serve.cjs`)으로 진짜 세션을 열고, 안에서 도구를 띄우고, `Ask::Offer`가 준 주소를 진짜 Chrome 159로 열었다. macOS.

| 도구 | 본 것 |
|---|---|
| vite 개발(서버 둘), `vite build`와 `preview` | 페이지, HMR, 콘솔 오류 없음 |
| next `--webpack` 개발 | 페이지, 클릭, Tailwind, route handler, middleware의 redirect, HMR |
| next `--webpack` build와 start | 같다(HMR 빼고) |
| next Turbopack, PostCSS 없음: 개발, build와 start | 같다 |
| next Turbopack, PostCSS 있음 | 개발은 500, build는 1로 끝난다. 그 출력이 도구의 답에 나오면 두 경우 모두 목록에 `--webpack`을 붙이라는 줄이 뜬다. 개발 서버는 까닭을 신고용 주소 안에만 `%20`으로 적는다 |
| 위에 `forceWorkerThreads`: 개발 | 된다. HMR 0.1초 |
| astro 개발 | 페이지, HMR 0.1초 |
| **webpack-dev-server** | 페이지는 된다. **HMR은 안 된다**: 그 client가 페이지의 port가 아니라 서버 자신의 port(8080)를 부른다. `client.webSocketURL: 'auto://0.0.0.0:0/ws'`를 더하면 0.1초(여덟 번에 한 번은 3.4초였고 까닭은 모른다) |
| express, fastify, `ws`, `node --watch` | 된다. 다시 뜨는 데 0.3초 |
| supertest(6개), vitest | 안에서 모두 통과 |
| SSE, WebSocket 100번, 50 MB 받기와 보내기, 동시 요청 100개, 다른 `Host`, `cluster`, `worker_threads` | 된다. 다른 `Host`는 403 |
| 안에서 안으로: https, http2, `curl localhost`, `fetch`, Python의 `urllib` | 된다 |
| 안의 `curl 127.0.0.1`, Python, Ruby, Deno, Bun의 서버, `NODE_OPTIONS`를 바꾼 Node | 안 된다. README에 적었다 |

- next의 webpack 판은 새 페이지를 처음 열면 먼저 열려 있던 탭을 다시 읽힌다. 그 탭이 문서를 부르고 HMR socket을 다시 열 때까지(0.7초, 기계가 바쁘면 더) 파일이 바뀌면 그 탭은 옛 글을 보인 채 남는다. 곧바로 바꾸면 5번에 5번, 1초나 4초 뒤에 바꾸면 10번에 0번이었다. 기계가 바쁠 때는 1초 뒤에도 한 번 그랬다. next가 변경을 알리는 순간 그 탭에는 socket이 없고 다른 탭은 받는다. 다음 변경이나 새로 고침에는 온다. 우리 연결이 잃은 것은 없다. 밖에서 도는 next와는 견주지 않았다(npm의 코드는 샌드박스 안에서만 돌렸다). 파일의 변경을 아는 것은 안팎이 같다: `fs.watch`에 150번 쓰기를 두 번씩, 잃은 것 0, 가운데 값 20 ms.
- `about:blank`에서 loopback의 WebSocket을 열면 Chrome이 막는다(`ERR_BLOCKED_BY_LOCAL_NETWORK_ACCESS_CHECKS`). 내준 주소의 페이지에서는 다른 내준 주소까지 열린다.

- `next`는 자기 port나 다른 안쪽 서버에 붙지 않는다(`listen`과 `connect`를 엿봤다).
- **`NODE_OPTIONS=--require`는 쓸 수 없다.** 위쪽 어디에도 `package.json`이 없는 폴더에서 `node -e`까지 모두 죽는다: `Cannot read package config /private/package.json: operation not permitted`. `--import=file://…`은 괜찮다.
- 이 일과 상관없이 지금도 그런 폴더에서 `node main.js`가 같은 말로 실패한다. `.git`이 없는 워크스페이스에서는 `next dev`가 위 폴더의 `.git`을 보다가 멈춘다. 샌드박스가 위 폴더에 `EPERM`으로 답하기 때문이다. 임시 폴더에서만 봤다.
- 개발 서버가 적는 `Network:` 주소는 없는 주소다.

## 3. Chrome을 화면 없이 띄워 그림 받기

`--remote-debugging-pipe`와 `Page.startScreencast`. 탭은 760×900, 배율 2(그림 1520×1800), JPEG 80.

| | 값 |
|---|---|
| 초당 그림 | 움직임 59, 스크롤 56 |
| 그림 하나 | 444~511 KB. PNG는 760~871 KB |
| 입력부터 그림이 올 때까지 | 클릭 17 ms(p95 23), 글쇠 23 ms(p95 46) |
| The same after building, from the session process and socket until the UI receives it | click 5.9 ms (p95 6.1), key 5.8 ms (p95 6.0). 40 each, twice, machine load 5.6-8.5. Decoding and drawing time not included |
| 가만히 있는 페이지 | 그림 0. 깜박이는 커서가 있으면 초당 2 |
| 메모리(footprint) | 탭 없음 110 MB, 한 탭 225~310 MB, 둘째 탭 +25 MB |
| 시작 | 1초 |

- 배율 2의 그림은 시작할 때 `--force-device-scale-factor=2`를 줘야 온다. CDP의 배율만으로는 1배다.
- When started with `/bin/sh -c 'exec "$@" 3<&0 4>&1 </dev/null >/dev/null'`, the parent only needs to give stdin and stdout. The pid is Chrome itself. **When the parent dies by `kill -9`, all 12 Chrome processes end within 0.2 seconds** (8 times; tabs of the default context). With the `disposeOnDetach` below, they do not end.
- 한글: `Input.imeSetComposition`과 `Input.insertText`로 `한글`이 들어간다. 페이지는 진짜 입력기와 같은 사건을 본다.
- Korean: `한글` goes in with `Input.imeSetComposition` and `Input.insertText`. The page sees the same events as with a real input method.
- The scale can be set differently per tab. Started with the switch above and with `deviceScaleFactor: 1` given to a tab, `Page.captureScreenshot` is 1x (1280×800) and screencast is 2x (2560×1600). The position of `clip` is counted from the document, not from the visible area.
- With several tabs, only the front one is `visible` and the rest are `hidden`, so `requestAnimationFrame` runs 0-1 times per second. A tab given `Emulation.setFocusEmulationEnabled` was `visible` even in the back and ran 51 times per second. screencast and `captureScreenshot` also work on a tab in the back.
- Even while the server does not answer, `Page.stopLoading`, `Page.reload`, a `Page.navigate` elsewhere, `Page.getNavigationHistory`, `Page.startScreencast` and `Input.dispatchMouseEvent` are answered soon. `Emulation.setDeviceMetricsOverride` is answered after the server answers.
- In a text box, arrows, combinations with Shift, Backspace, Delete and Enter work with keys alone. On macOS, combinations with ⌘ and ⌥⇧ arrows need `commands`. Mouse dragging (`draggable`, links) works all the way inside the page even headless.

- **끝내는 법에 따라 남는 것이 다르다.** Chrome은 도는 동안 사용자의 임시 폴더(`TMPDIR`이 아니라 시스템이 준 곳)에 `com.google.Chrome.*` 폴더를 하나 둔다. 일곱 번 끝내 봤다.

| 끝내는 법 | 프로세스가 모두 없어질 때까지 | 그 폴더 |
|---|---|---|
| pipe 둘을 닫음(2번), 쓰는 쪽만 닫음(1번) | 97, 163, 221 ms | 없다 |
| `SIGTERM`(2번) | 38, 39 ms | **남는다** |
| `SIGKILL`(2번) | 38, 44 ms | **남는다** |

- **If `disposeOnDetach: true` is given to `Target.createBrowserContext` and a tab is opened in it, Chrome does not end even when the pipe closes.** It was still running after 8 seconds, and sending `Browser.close` before closing made no difference. Without it, it ends in 0.08-0.29 seconds even with a context and a tab. The table above and the first eight times were measured without a context.
- All seven processes stay in the process group they started in (12 out of 12 times). Before deleting the folder, end the whole group and wait. The only one outside is `chrome_crashpad_handler`, and it disappeared with Chrome (30 out of 30 times).
- **On macOS the deleted profile folder reappears after Chrome ends.** Three out of a hundred times, and five out of thirteen when waiting 1.5 seconds longer. While ending, Chrome launches `--type=code-sign-clone-cleanup` outside its group, and that process, which comes up 0.1-1 seconds later, creates `Library/Application Support/Google/Chrome` in `HOME`. Turning off the feature `MacAppCodeSignClone` keeps it from launching. With it off, the folder reappeared 0 out of ninety-seven times. With it off, there is also no copy of the app that used to remain next to the temporary folder (`X/com.google.Chrome.code_sign_clone`) after `SIGKILL`.
- How long ending takes depends on how busy the machine is. At load around 30 it was 0.14-1.97 seconds, and it has also exceeded 3 seconds and been killed.
- A stuck page (a script that never ends) does not answer `Page.navigate` either. No other address can be opened in that tab.
- While the server has not answered yet, a tab that came from another site does not answer `Page.navigate` and `Runtime.evaluate` (seen with a server that takes 14 seconds). Once the server answers, they are all answered at once. While moving within the same site, it answers.
- When a page dies, macOS reports it after 0.5-0.6 seconds (3 times). On the Ubuntu runner it was not reported within 10 seconds (1 time), and the reason is unknown. Either way we wait only up to 10 seconds, then end the browser. A `.dmp` holding the page's memory is then created under `HOME` and is deleted with it when the session ends. `--disable-crash-reporter` and `--disable-crashpad-for-testing` changed nothing.
- `Page.frameStartedLoading` says where a tab is going. When it is over, `frameStoppedLoading` always comes (seen with an attachment, 204, `stop()`, replacement by another navigation, and going back). `Fetch.requestPaused` does not tell: a link with `download` is also `Document` and its `frameId` is the tab's, but nothing follows.
- `Page.resetNavigationHistory` keeps the current page. So the next page can go to it with `history.back()`.
- To see whether IPv6 works, Chrome connects a UDP socket to `[2001:4860:4860::8888]:443`. Nothing is sent (`UDP_BYTES_SENT` in `--log-net-log` is 0).
- **Chrome 159는 모든 TLS의 첫 메시지에 Encrypted ClientHello처럼 보이는 것을 넣는다.** 세션의 listener는 첫 메시지를 읽어 host의 이름을 확인하므로 그런 연결을 거절한다. switch로는 끌 수 없고 `Local State`의 `{"ssl":{"ech_enabled":false}}`로 꺼진다. 페이지의 listener는 첫 메시지를 읽지 않으므로 끄지 않아도 된다.

## 4. rune 패널

창 1120×760, 그림 640×672pt. 그림은 다른 thread에서 `rune-jpeg`로 풀어 `rune::Pixels`에 넣는다.

- 화면에 나온 픽셀은 푼 JPEG와 같다. 12px 한글도 또렷하다. 파란 링크 둘레에 옅은 번짐이 있다(3배로 볼 때).
- 입력부터 화면까지 클릭 43 ms(p95 49), 글쇠 44 ms(p95 51). 세션 프로세스와 socket을 거치지 않은 값이다.
- 초당 60장일 때 rune이 코어의 59~73%, Chrome이 61~81%. JPEG 풀기가 한 장에 8 ms다. 가만히 있으면 0.
- 승인 카드 모양의 modal은 그림 위에 뜨고, 떠 있는 동안 클릭과 글쇠가 페이지에 가지 않는다.
- 새 crate는 같은 rune의 `rune-jpeg` 하나, 바이너리는 83 KB 는다.
- **사람이 직접 쳐 보지는 않았다.** 진짜 입력기의 후보 창 자리, 커서 모양, 오른쪽 클릭, 배율 1인 화면도 보지 않았다.

## 5. WKWebView

rune의 `native_view_under`로 카드 아래에 놓인다. 카드가 떠 있는 동안 클릭도 글쇠도 가지 않는다. 60장, snapshot 2.4 ms. 그림보다 가볍고 빠르다. 버린 까닭:

- `WKWebsiteDataStore.proxyConfigurations`에 proxy를 줘도 `localhost`, `127.0.0.1`, `[::1]`로 가는 페이지, `fetch`, WebSocket이 **모두 proxy를 비켜 바로 간다.** 다른 이름(`controlhost`)은 proxy로 갔으므로 설정은 먹었다. proxy로 연 페이지도 `localhost`에 바로 닿았다.
- `unsafe` 13곳. `rune/desktop-shell`이 필요하고 바이너리가 7.45 MB 는다.
- 페이지가 글쇠를 가진 뒤 rune의 입력칸을 처음 누르면 글쇠가 사라졌다. 두 번째 클릭부터 된다.

## 6. 페이지가 무엇에 닿나

BrowserContext 둘에 저마다 proxy를 주고(`proxyBypassList: "<-loopback>"`) 5173 port에 덫을 놓았다.

- `http://localhost`, `127.0.0.1`, `[::1]`, `ws://localhost`, `https://…`가 모두 자기 context의 proxy로만 왔다. 덫에 온 것은 0이다. WebSocket은 `CONNECT localhost:5173`으로 온다.
- 쿠키, localStorage, service worker는 두 context가 따로다.
- **흔히 쓰는 `--force-webrtc-ip-handling-policy`는 이 판에서 아무 일도 하지 않는다.** STUN이 proxy를 비켜 바로 나갔다. `--webrtc-ip-handling-policy=disable_non_proxied_udp`면 0이다.
- WebRTC의 서버 이름은 시스템 DNS로 새 나간다. `--host-resolver-rules="MAP * ~NOTFOUND, EXCLUDE 127.0.0.1"`을 더하면 0이다. `EXCLUDE`가 없으면 proxy도 찾지 못한다.
- proxy의 비밀번호는 브라우저 session의 `Fetch.enable {handleAuthRequests, patterns: Document}` 하나로 두 context에 모두 답할 수 있다. iframe과 새 창도 걸린다(15/15). 페이지 session에서만 켜면 새 창이 빠져나간다(15/15).
- 우리가 멈춰 세우지 못하는 이동이 있다: 뒤로 가기의 복원, service worker가 답하는 이동. 그래서 **어디에 닿는지는 listener가 정해야 한다.**
- `Fetch.failRequest`의 `Aborted`는 보던 페이지를 그대로 두고, `BlockedByClient`는 오류 화면으로 바꾼다.
- Chrome 자신이 `www.google.com:443`에 `CONNECT`를 보낸다. `--disable-background-networking`으로도 남는다.

| 페이지가 하는 것 | 화면 없는 Chrome에서 |
|---|---|
| 위치, 알림, 카메라, 클립보드 읽기 | 묻지 않고 거부된다 |
| 내려받기 | `Browser.setDownloadBehavior deny`면 파일이 생기지 않는다 |
| 파일 고르기 | 아무 일도 없다. 가로채면 사건이 온다 |
| `file:`, `chrome:`으로 가는 링크 | Chrome이 막는다. **우리가 부르는 `Page.navigate`는 `file:///etc/hosts`를 연다.** 우리가 걸러야 한다 |
| 자체 서명 인증서 | 경고 화면을 눌러 지나갈 수 있다. 프로필의 `ssl.error_override_allowed=false`면 지나갈 수 없다 |
| 모르는 scheme | 페이지가 그대로 있고 사건이 온다 |
| `mailto:`, after a click | **The user's mail program opens** (CI's macOS). Without a click, `webcal:` is blocked with "a user gesture is required" |
| `alert`, `confirm` | 사건이 오고 우리가 답할 때까지 기다린다 |
| `window.open` | 누른 뒤에만 된다. 새 탭을 멈춘 채 닫으면 요청이 0이다. 순서는 `Target.closeTarget` 다음에 바로 `Runtime.runIfWaitingForDebugger` |
| 끝나지 않는 스크립트 | 다른 탭은 답한다. `Runtime.terminateExecution`이 2 ms에 멈춘다 |
| `<select>`, 날짜와 색 고르기 | **그림에 나오지 않는다.** `<select>`는 `appearance: base-select`를 넣으면 나오고 눌린다. 엄한 CSP에서도 된다 |

- The way to block addresses of other programs. Seen with the harmless `webcal`, `geo`, `magnet`, `tel`, `shortcuts`, `vscode`, `web+x`. The profile's `custom_handlers` and `registerProtocolHandler` are not used. The profile's `policy.url_blocklist` and `url_allowlist` work even in a Chrome not managed by an organization: blocked in tabs, frames and new windows alike, and `file:///etc/hosts` and `view-source:` in a `Page.navigate` that we call are also `net::ERR_BLOCKED_BY_ADMINISTRATOR`. `about:blank`, `srcdoc`, `blob:`, `data:` frames, workers and `javascript:` keep working. `chrome://version` opens.
- A navigation blocked that way changes the page into an error screen. If `navigation.addEventListener('navigate', …)` in an isolated world calls `preventDefault()`, the page stays whether it goes by address, link, form, new window, frame or timer.
- `sandbox-exec` 안에서는 모두 허용하는 profile로도 Chrome이 "sandbox initialization failed"로 끝난다. `--no-sandbox`로만 뜬다.
- 접근성 트리(`Accessibility.getFullAXTree`)로 만든 글은 작은 양식 페이지에서 27줄, 674바이트다. 비밀번호 칸은 점으로 온다. 번호로 누르면 페이지가 진짜 클릭(`isTrusted`)으로 본다.
- `Overlay.setInspectMode`로 요소를 고르면 테두리가 그림에 보이고 페이지는 그 클릭을 모른다.

## 7. 확인하지 않은 것

- playwright의 서버, `vitest --ui`, https 개발 서버, monorepo.
- Linux와 WSL2의 Chrome, 그 메모리와 샌드박스(Ubuntu의 user namespace 제한).
- 페이지가 사용자의 클립보드에 **쓸** 수 있는지. 사용자의 클립보드를 덮을까 봐 하지 않았다.
- `--use-mock-keychain`이 있을 때 Keychain에 정말 닿지 않는지. switch의 설명을 믿었고 따로 재지 않았다.
- mDNS 패킷이 나가는지. 패킷을 잡아 보지 않았다.
- 조직 정책 `RemoteDebuggingAllowed`가 꺼진 컴퓨터. [Chromium의 설명](https://chromium.googlesource.com/chromium/src/+/main/components/policy/resources/templates/policy_definitions/Miscellaneous/RemoteDebuggingAllowed.yaml)으로는 pipe도 막힌다.

시험 중 세 번은 비교를 위해 proxy 없이 띄웠고, 그때 Chrome이 시작하면서 스스로 Google의 host 몇 곳을 찾았다. 새 프로필이었고 연 페이지는 없다.
