# M7 built-in browser: what was measured

Run on 2026-12-24 on one machine with macOS 27.2.1 (Apple M2 Pro, 32 GB). Chrome 159.0.8154.113, Node 24.22.1, rune `770d599`, Rust 1.100.1. It is all throwaway test code, with no product code. **Nothing was run on Linux or WSL2.** Other work was using the same computer, so the times vary.

The decision is in [ADR 0012](../adr/0012-built-in-browser.md), what to build is in the [design](../design-browser.md).

## 1. Seatbelt cannot narrow a listening address to loopback

A small Python server was started in a profile (version 3) with `(deny default)` and everything except the network open.

| Rule | Result |
|---|---|
| No network rule | `bind` gives `EPERM` |
| `network-bind (local ip "localhost:P")` | `bind` works and `listen` gives `EPERM` |
| `network-inbound (local ip "localhost:P")` added to the above | It listens on 127.0.0.1 and ::1. **It also listens on `0.0.0.0:P`, `[::]:P` and the LAN address, and answers a connection that came to the LAN address** |
| `(local ip "127.0.0.1:P")` | Syntax error. Only `*` or `localhost` can be used as the host |
| Narrowing with `remote ip "localhost:*"`, `require-all`, `require-not`, `tcp4`, opening first and blocking later | All are blocked or all are open |

- No other port is opened. The sandbox of another session (only its own proxy port is open) cannot reach P. Any program outside a sandbox can.
- The outgoing rule `(remote ip "localhost:P")` also reaches `:P` on this computer's LAN address. All of its own addresses count as `localhost`.
- This computer's firewall was off (the macOS default). The connections to the LAN address were made from the same computer. It was not tried from another machine.

## 2. Dialing out instead of listening

The method in which the server inside places a connection to the proxy and waits was tested under the same network rules as the real ones (only going out to the proxy port works). A file inserted into Node with `NODE_OPTIONS` replaces `net.Server.prototype.listen` and `net.Socket.prototype.connect`. The [inserted file](../../packages/pi-extension/src/serve.cjs) is not responsible for safety. Seatbelt keeps things safe, and a server that does not go through this file still fails to start, as now. The table below is the last version, with `connect` added, run again inside the real sandbox (`crates/sandbox`) (27/27, with both `--require` and `--import`). The times written were measured with the version before `connect` was added.

| Case | Result |
|---|---|
| http, keep-alive, server-sent events (SSE), WebSocket, https, http2, `cluster`, `worker_threads` | All pass. First SSE event 3 ms, WebSocket round trip 0.17 ms |
| 200 concurrent, 50 MB up and down | Passes. The bytes are identical |
| A second process on the same port | `EADDRINUSE`. The imitation of moving on to the next port also passes |
| `kill -9` | The port is free at once |
| After the server dies, a real server outside listens on the same port | The browser side gets 502. Connections that came to the real server: 0 |
| 11 names such as `evil.example`, `127.1`, `localhost.`, `lvh.me` | All 403 |
| Missing or wrong token, an `Origin` present, a port below 1024 | 401, 403, 403 |
| More than 32 ports or 8 waiting connections | Refused, and the server gets `ENOBUFS`. Only up to 8 `cluster` workers work |
| The address handed to the user's browser, `http://p-<16 hex>.localhost:<port>/` | http, SSE and WebSocket work. 9 other `Host` values get 403. macOS `getaddrinfo`, `curl` and Node all resolve this name to loopback |
| `esbuild --serve`, `wrangler dev` | **Fails.** Go and workerd listen by themselves |
| Without the inserted file | `listen EPERM` |

| | Loopback without a sandbox | Dialing out |
|---|---|---|
| One request | 0.15 ms | 0.27 ms |
| 200 concurrent | 14 ms | 32 ms |
| 50 MB download | 32 ms | 55 ms |

- `curl`, Node's `fetch` and Python's `urllib` inside reach a server inside if `http_proxy` is set. Without it they get `EPERM`, as now. **With only `http_proxy`, http calls to the proxy itself (`127.0.0.1:<proxy port>`) also go through the proxy**: Node sends `CONNECT 127.0.0.1:<port>`, and `curl`, git and Python send an absolute address. pi's LLM requests and git take that path. With `no_proxy=127.0.0.1` set as well, all four go directly and `localhost:5173` still goes through the proxy.
- A [file](m7-browser/sitecustomize.py) (104 lines) that does the same for Python was also made, and `http.server` and `asyncio` were seen to run. Its handshake is that of the first version (`101` after `100`), so it cannot be used as it is. A server after a fork, one started with `-I`, Django and uvicorn were not looked at.

The handshake is as follows. The inside sends `GET /serve/<port>` with `Upgrade: piecrust-serve`. If accepted, `101` comes back at once and it waits. When a visitor comes, the proxy sends the single byte `0x01`, and after that it is a raw connection. The results above are from this version. Only `esbuild`, `wrangler` and the Python file were seen with the first version, whose handshake is slightly different. The proxy is a test one written in Node; it has not yet been built with hyper.

### Real tools

Only versions released at least 8 days earlier were taken from the npm registry with `--ignore-scripts`, put in a throwaway folder, and run only inside the real sandbox. The visitor is `node:http` outside and a hand-written WebSocket.

| Tool | Result |
|---|---|
| vite 8.4.4: development, build, preview | Works. HMR, moving to the next port. Starts in 0.3-0.6 seconds |
| next 16.5.2 `--webpack`: development, build, start | Works. PostCSS and Tailwind too (development) |
| next 16.5.2 Turbopack, no PostCSS config | Works. HMR, route handler, middleware, build |
| **next 16.5.2 Turbopack, with a PostCSS config (Tailwind)** | **Does not work.** The page is 500 and `next build` ends with 1: `creating new process - binding to a port - Operation not permitted (os error 1)`. Rust listens by itself to talk with the process that will run PostCSS. Two separate runs gave the same |
| `experimental.turbopackPluginRuntimeStrategy: 'forceWorkerThreads'` on top of the above | Development works. Next warns that it may die from a Node defect. build was not tried |
| supertest 7.3.2(express 5.3.0) | Replacing only `listen` gives `connect EPERM 127.0.0.1:<port>`. Replacing `connect` too gives 6/6 |
| fastify 5.12.10, vitest 5.1.2, astro 7.5.2, webpack-dev-server 6.4.0, `ws` | Works |
| `node --watch` | 0.3 seconds to start again. When busy, it places the call again on 409, within 1 second |

### The product and a real Chrome

With what was built (December 25, this PR's last `serve.cjs`), a real session was opened, tools were started inside, and the address that `Ask::Offer` gave was opened in a real Chrome 159. macOS.

| Tool | What was seen |
|---|---|
| vite development (two servers), `vite build` and `preview` | Page, HMR, no console errors |
| next `--webpack` development | Page, click, Tailwind, route handler, middleware redirect, HMR |
| next `--webpack` build and start | The same (without HMR) |
| next Turbopack, no PostCSS: development, build and start | The same |
| next Turbopack, with PostCSS | Development is 500, build ends with 1. If that output appears in the tool's answer, in both cases a line telling to add `--webpack` appears in the list. The development server writes the reason only inside the address for reporting, with `%20` |
| `forceWorkerThreads` on top of the above: development | Works. HMR 0.1 seconds |
| astro development | Page, HMR 0.1 seconds |
| **webpack-dev-server** | The page works. **HMR does not**: its client calls the server's own port (8080), not the page's port. With `client.webSocketURL: 'auto://0.0.0.0:0/ws'` added it takes 0.1 seconds (once in eight times it was 3.4 seconds, and the reason is unknown) |
| express, fastify, `ws`, `node --watch` | Works. 0.3 seconds to start again |
| supertest (6 tests), vitest | All pass inside |
| SSE, WebSocket 100 times, receiving and sending 50 MB, 100 concurrent requests, other `Host`, `cluster`, `worker_threads` | Works. Another `Host` gets 403 |
| From inside to inside: https, http2, `curl localhost`, `fetch`, Python's `urllib` | Works |
| `curl 127.0.0.1` inside; servers in Python, Ruby, Deno, Bun; Node with `NODE_OPTIONS` changed | Does not work. Written in the README |

- The webpack variant of next, when a new page is opened for the first time, reloads a tab that was already open. If a file changes before that tab has loaded the document and opened the HMR socket again (0.7 seconds, more when the machine is busy), the tab stays showing the old text. Changing at once, this happened 5 out of 5 times; changing after 1 or 4 seconds, 0 out of 10 times. When the machine was busy, it happened once even after 1 second. At the moment next announces the change, that tab has no socket and the other tabs receive it. It arrives with the next change or a refresh. Nothing was lost by our connection. It was not compared with a next running outside (code from npm was run only inside the sandbox). Learning of file changes is the same inside and outside: 150 writes twice each to `fs.watch`, 0 lost, median 20 ms.
- Chrome blocks opening a loopback WebSocket from `about:blank` (`ERR_BLOCKED_BY_LOCAL_NETWORK_ACCESS_CHECKS`). From a page at a handed-out address, even other handed-out addresses open.

- `next` does not connect to its own port or to another inside server (`listen` and `connect` were watched).
- **`NODE_OPTIONS=--require` cannot be used.** In a folder with no `package.json` anywhere above it, everything dies, even `node -e`: `Cannot read package config /private/package.json: operation not permitted`. `--import=file://…` is fine.
- Independently of this work, `node main.js` already fails with the same message in such a folder today. In a workspace without `.git`, `next dev` stops while looking at a `.git` in a folder above. That is because the sandbox answers `EPERM` for folders above. It was seen only in a temporary folder.
- The `Network:` address that a development server prints is an address that does not exist.

## 3. Starting Chrome headless and receiving pictures

`--remote-debugging-pipe` and `Page.startScreencast`. The tab is 760×900, scale 2 (picture 1520×1800), JPEG 80.

| | Value |
|---|---|
| Pictures per second | 59 with motion, 56 while scrolling |
| One picture | 444-511 KB. PNG is 760-871 KB |
| From input until the picture arrives | click 17 ms (p95 23), key 23 ms (p95 46) |
| The same after building, from the session process and socket until the UI receives it | click 5.9 ms (p95 6.1), key 5.8 ms (p95 6.0). 40 each, twice, machine load 5.6-8.5. Decoding and drawing time not included |
| A page standing still | 0 pictures. With a blinking cursor, 2 per second |
| Memory (footprint) | no tab 110 MB, one tab 225-310 MB, second tab +25 MB |
| Start | 1 second |

- A scale-2 picture comes only if `--force-device-scale-factor=2` is given at start. With only the CDP scale it is 1x.
- When started with `/bin/sh -c 'exec "$@" 3<&0 4>&1 </dev/null >/dev/null'`, the parent only needs to give stdin and stdout. The pid is Chrome itself. **When the parent dies by `kill -9`, all 12 Chrome processes end within 0.2 seconds** (8 times; tabs of the default context). With the `disposeOnDetach` below, they do not end.
- Korean: `한글` goes in with `Input.imeSetComposition` and `Input.insertText`. The page sees the same events as with a real input method.
- The scale can be set differently per tab. Started with the switch above and with `deviceScaleFactor: 1` given to a tab, `Page.captureScreenshot` is 1x (1280×800) and screencast is 2x (2560×1600). The position of `clip` is counted from the document, not from the visible area.
- With several tabs, only the front one is `visible` and the rest are `hidden`, so `requestAnimationFrame` runs 0-1 times per second. A tab given `Emulation.setFocusEmulationEnabled` was `visible` even in the back and ran 51 times per second. screencast and `captureScreenshot` also work on a tab in the back.
- Even while the server does not answer, `Page.stopLoading`, `Page.reload`, a `Page.navigate` elsewhere, `Page.getNavigationHistory`, `Page.startScreencast` and `Input.dispatchMouseEvent` are answered soon. `Emulation.setDeviceMetricsOverride` is answered after the server answers.
- In a text box, arrows, combinations with Shift, Backspace, Delete and Enter work with keys alone. On macOS, combinations with ⌘ and ⌥⇧ arrows need `commands`. Mouse dragging (`draggable`, links) works all the way inside the page even headless.

- **What is left behind differs by how it is ended.** While running, Chrome keeps one `com.google.Chrome.*` folder in the user's temporary folder (not `TMPDIR` but the place the system gave). It was ended seven times.

| How it is ended | Until all processes are gone | That folder |
|---|---|---|
| Closing both pipes (2 times), closing only the writing side (1 time) | 97, 163, 221 ms | gone |
| `SIGTERM` (2 times) | 38, 39 ms | **left behind** |
| `SIGKILL` (2 times) | 38, 44 ms | **left behind** |

- **If `disposeOnDetach: true` is given to `Target.createBrowserContext` and a tab is opened in it, Chrome does not end even when the pipe closes.** It was still running after 8 seconds, and sending `Browser.close` before closing made no difference. Without it, it ends in 0.08-0.29 seconds even with a context and a tab. The table above and the first eight times were measured without a context.
- All seven processes stay in the process group they started in (12 out of 12 times). Before deleting the folder, end the whole group and wait. The only one outside is `chrome_crashpad_handler`, and it disappeared with Chrome (30 out of 30 times).
- **On macOS the deleted profile folder reappears after Chrome ends.** Three out of a hundred times, and five out of thirteen when waiting 1.5 seconds longer. While ending, Chrome launches `--type=code-sign-clone-cleanup` outside its group, and that process, which comes up 0.1-1 seconds later, creates `Library/Application Support/Google/Chrome` in `HOME`. Turning off the feature `MacAppCodeSignClone` keeps it from launching. With it off, the folder reappeared 0 out of ninety-seven times. With it off, there is also no copy of the app that used to remain next to the temporary folder (`X/com.google.Chrome.code_sign_clone`) after `SIGKILL`.
- **On a busy machine Chrome does not always end when its pipes close.** With 36 busy processes on 12 cores its main process took 11 seconds in 12 of 15 runs, and in 9 of them the network service stayed for as long as we looked (25 to 60 seconds). Without load it was 0.2 seconds. Reading the last messages, having had no tab and leaving out `--disable-renderer-backgrounding` did not prevent it. So the group is killed.
- How long ending takes depends on how busy the machine is. At load around 30 it was 0.14-1.97 seconds, and it has also exceeded 3 seconds and been killed.
- **Chrome without a window takes its pages for hidden ones, and macOS runs them last.** Three of four page processes had priority 4 (`ps -o pri`), one had 47, and the page that the user looked at was among the three. With 36 busy processes on 12 cores such a page left an order without an answer for 10 seconds in each of 7 runs, once a script that only set a timer. Running one Chrome at a time changed nothing. With `--disable-renderer-backgrounding` all four have 47, and the slowest of 588 orders took 0.76 seconds with three Chromes at once under the same load. A page in a tab that is not shown takes no more than before: at most 0.01 seconds of processor time in 20 seconds, with and without the switch, also with an endless animation and a timer of 10 ms.
- A stuck page (a script that never ends) does not answer `Page.navigate` either. No other address can be opened in that tab.
- While the server has not answered yet, a tab that came from another site does not answer `Page.navigate` and `Runtime.evaluate` (seen with a server that takes 14 seconds). Once the server answers, they are all answered at once. While moving within the same site, it answers.
- When a page dies, macOS reports it after 0.5-0.6 seconds (3 times). On the Ubuntu runner it was not reported within 10 seconds (1 time), and the reason is unknown. Either way we wait only up to 10 seconds, then end the browser. A `.dmp` holding the page's memory is then created under `HOME` and is deleted with it when the session ends. `--disable-crash-reporter` and `--disable-crashpad-for-testing` changed nothing.
- `Page.frameStartedLoading` says where a tab is going. When it is over, `frameStoppedLoading` always comes (seen with an attachment, 204, `stop()`, replacement by another navigation, and going back). `Fetch.requestPaused` does not tell: a link with `download` is also `Document` and its `frameId` is the tab's, but nothing follows.
- `Page.resetNavigationHistory` keeps the current page. So the next page can go to it with `history.back()`.
- To see whether IPv6 works, Chrome connects a UDP socket to `[2001:4860:4860::8888]:443`. Nothing is sent (`UDP_BYTES_SENT` in `--log-net-log` is 0).
- **Chrome 159 puts something that looks like Encrypted ClientHello into the first message of every TLS.** The session's listener reads the first message to check the host name, so it refuses such a connection. It cannot be turned off with a switch; it is turned off with `{"ssl":{"ech_enabled":false}}` in `Local State`. The page's listener does not read the first message, so it does not need to be turned off.

## 4. rune panel

Window 1120×760, picture 640×672pt. The picture is decoded with `rune-jpeg` on another thread and put into `rune::Pixels`.

- The pixels shown on screen are the same as the decoded JPEG. 12px Hangul is also sharp. There is a faint bleed around blue links (seen at 3x).
- From input to screen, click 43 ms (p95 49), key 44 ms (p95 51). These values did not go through the session process and socket.
- At 60 pictures per second, rune takes 59-73% of a core and Chrome 61-81%. Decoding a JPEG takes 8 ms per picture. Standing still, 0.
- A modal shaped like an approval card appears over the picture, and while it is up, clicks and keys do not go to the page.
- The only new crate is `rune-jpeg` of the same rune, and the binary grows by 83 KB.
- **No person typed into it directly.** The position of a real input method's candidate window, the cursor shape, right click and a scale-1 screen were not looked at either.

## 5. WKWebView

It is placed under the card with rune's `native_view_under`. While the card is up, neither clicks nor keys go through. 60 pictures, snapshot 2.4 ms. It is lighter and faster than pictures. Why it was dropped:

- Even with a proxy given to `WKWebsiteDataStore.proxyConfigurations`, pages, `fetch` and WebSocket going to `localhost`, `127.0.0.1` and `[::1]` **all bypass the proxy and go directly.** Another name (`controlhost`) went to the proxy, so the setting did take effect. A page opened through the proxy also reached `localhost` directly.
- 13 places of `unsafe`. It needs `rune/desktop-shell` and the binary grows by 7.45 MB.
- After the page had the keys, pressing rune's input box for the first time made the keys disappear. It works from the second click.

## 6. What a page can reach

Two BrowserContexts were each given their own proxy (`proxyBypassList: "<-loopback>"`) and a trap was set on port 5173.

- `http://localhost`, `127.0.0.1`, `[::1]`, `ws://localhost` and `https://…` all came only to their own context's proxy. What came to the trap is 0. WebSocket comes as `CONNECT localhost:5173`.
- Cookies, localStorage and service workers are separate in the two contexts.
- **The commonly used `--force-webrtc-ip-handling-policy` does nothing in this version.** STUN bypassed the proxy and went straight out. With `--webrtc-ip-handling-policy=disable_non_proxied_udp` it is 0.
- WebRTC server names leak out through the system DNS. With `--host-resolver-rules="MAP * ~NOTFOUND, EXCLUDE 127.0.0.1"` added it is 0. Without `EXCLUDE` the proxy cannot be found either.
- The proxy password can be answered for both contexts with a single `Fetch.enable {handleAuthRequests, patterns: Document}` on the browser session. iframes and new windows are caught too (15/15). If turned on only in the page session, new windows slip out (15/15).
- There are navigations that we cannot halt: restoring on back, and navigations answered by a service worker. So **what can be reached must be decided by the listener.**
- The `Aborted` of `Fetch.failRequest` leaves the page being viewed as it is, and `BlockedByClient` changes it to an error screen.
- Chrome itself sends a `CONNECT` to `www.google.com:443`. It remains even with `--disable-background-networking`.

| What the page does | In headless Chrome |
|---|---|
| Reading location, notifications, camera, clipboard | Denied without asking |
| Download | With `Browser.setDownloadBehavior deny` no file is created |
| File picking | Nothing happens. If intercepted, an event arrives |
| A link to `file:` or `chrome:` | Chrome blocks it. **A `Page.navigate` that we call opens `file:///etc/hosts`.** We must filter it |
| Self-signed certificate | The warning screen can be clicked past. With `ssl.error_override_allowed=false` in the profile it cannot |
| Unknown scheme | The page stays as it is and an event arrives |
| `mailto:`, after a click | **The user's mail program opens** (CI's macOS). Without a click, `webcal:` is blocked with "a user gesture is required" |
| `alert`, `confirm` | An event arrives and it waits until we answer |
| `window.open` | Works only after a press. If the new tab is closed while halted, requests are 0. The order is `Target.closeTarget` and then at once `Runtime.runIfWaitingForDebugger` |
| A script that never ends | Other tabs answer. `Runtime.terminateExecution` stops it in 2 ms |
| `<select>`, date and color pickers | **Do not appear in the picture.** `<select>` appears and can be pressed if `appearance: base-select` is added. It works under a strict CSP too |

- The way to block addresses of other programs. Seen with the harmless `webcal`, `geo`, `magnet`, `tel`, `shortcuts`, `vscode`, `web+x`. The profile's `custom_handlers` and `registerProtocolHandler` are not used. The profile's `policy.url_blocklist` and `url_allowlist` work even in a Chrome not managed by an organization: blocked in tabs, frames and new windows alike, and `file:///etc/hosts` and `view-source:` in a `Page.navigate` that we call are also `net::ERR_BLOCKED_BY_ADMINISTRATOR`. `about:blank`, `srcdoc`, `blob:`, `data:` frames, workers and `javascript:` keep working. `chrome://version` opens.
- A navigation blocked that way changes the page into an error screen. If `navigation.addEventListener('navigate', …)` in an isolated world calls `preventDefault()`, the page stays whether it goes by address, link, form, new window, frame or timer.
- Inside `sandbox-exec`, even with a profile that allows everything, Chrome ends with "sandbox initialization failed". It starts only with `--no-sandbox`.
- The text made from the accessibility tree (`Accessibility.getFullAXTree`) is 27 lines, 674 bytes for a small form page. A password field comes as dots. Pressing by number, the page sees it as a real click (`isTrusted`).
- Picking an element with `Overlay.setInspectMode` shows an outline in the picture, and the page does not know of the click.

## 7. What was not checked

- playwright's server, `vitest --ui`, an https development server, monorepo.
- Chrome on Linux and WSL2, its memory and sandbox (Ubuntu's user namespace restriction).
- Whether a page can **write** to the user's clipboard. This was not done for fear of overwriting the user's clipboard.
- Whether the Keychain is really not touched when `--use-mock-keychain` is present. The switch's description was trusted and it was not measured separately.
- Whether mDNS packets go out. No packets were captured.
- A computer where the organization policy `RemoteDebuggingAllowed` is off. According to [Chromium's description](https://chromium.googlesource.com/chromium/src/+/main/components/policy/resources/templates/policy_definitions/Miscellaneous/RemoteDebuggingAllowed.yaml), the pipe is blocked too.

Three times during the tests it was started without a proxy for comparison, and then Chrome, on starting, by itself looked up a few Google hosts. It was a new profile and no page was opened.
