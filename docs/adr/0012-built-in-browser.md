# The built-in browser runs the installed Chrome without a window and shows it as pictures, and the inside server does not listen but calls out

The GUI gets a browser panel, and the agent is given the same browser as tools. Four things were measured on macOS before deciding ([record](../evidence/m7-browser.md)). The rest that is needed when building is in the [design](../design-browser.md).

- **The engine** is a Chrome or Chromium-family browser that the user installed. The session process launches it without a window (headless) and steers it only through a pipe. There is no listening port. The panel draws the pictures that Chrome sends with rune and sends input back. It is only a picture, so the approval card is always above it. A browser is neither bundled in the app nor downloaded.
- **The profile** is made new for each session and deleted when the session ends. The user's browser, cookies and Keychain are not used.
- **There are two kinds of tabs**, and their cookies, storage and network differ.
  - `프로젝트` ("project"): inside servers and pages that the agent opened. **It has the same rights as inside the sandbox.** It reaches only the sandbox policy and the domains approved in this session. It is a place shared with the agent, so the user's keys do not go to an outside page shown here. Log in in a web tab or in the user's browser.
  - `웹` (web): an outside page that the user opened. It reaches port 443 of public addresses and does not reach the servers inside the sandbox. The sandbox policy's domain rules are not applied here. **The agent does not even know this tab exists.** When a project page tries to go outside the policy, the whole address is shown, and it opens in a web tab only when the user presses.
- **The network** goes out only through proxy listeners, one per kind. What is reached is decided by the listener, not by Chrome's settings. The paths that go around the listener (going straight to loopback, WebRTC's UDP) are checked by setting traps every time Chrome is launched, and if even one leaks, that Chrome is not used. There is no new approval. When the agent tries to open a new domain, the existing domain approval is used, and a page cannot raise an approval.
- **The inside server does not listen.** The server side places a connection on the already open session proxy and waits, and the proxy joins the browser's `localhost:<port>` request to that connection. On macOS a small file inserted into Node calls out, and on Linux `piecrust-inside` does. **[ADR 0006](0006-default-sandbox-policy.md)'s "nobody inside can listen" and the Seatbelt profile stay as they are.** That ADR's "tests that start a server on loopback fail" is now true only for programs that listen by themselves. The same file also routes a Node client's `127.0.0.1:<port>` to the proxy, so tests that start a server and connect right away (`supertest`) work.
- **A name in the table does not lead to the real loopback. There is one exception.** When a port in the policy's `loopback_ports` is called as `localhost` from inside, the proxy joins it to the real port. The sandbox already reaches it directly, and without this, `http_proxy` would cut off containers such as `http://localhost:9200`. The browser-side listeners do not have this exception.
- **Opening in the user's browser** is done only when the user presses. Only then does a loopback listener appear outside. It is a boundary crossing added to [ADR 0004](0004-boundary-crossings.md). While it is open, code inside can reach outside through that page without approval, so the user is told so before pressing.

## Considered Options

- **Putting the system web view (WKWebView) in the window**: it is the lightest (no pictures are moved) and text and input are the native ones. It was checked as far as sitting inside a rune window, below the approval card. However, **connections to `localhost` and `127.0.0.1` go around the proxy setting.** An untrusted page reaches the user's local services directly, and it cannot be joined through our `localhost` table either. It works only on macOS, and more than 13 places of `unsafe` appear in the process that draws the screen. Linux's WebKitGTK cannot be put into rune's Wayland window.
- **`wry`**: on macOS it is the same WKWebView, and on Linux it requires a GTK window. The problems above remain.
- **Bundling Chromium in the app**: what has to be downloaded grows by hundreds of MB, and we would have to ship the security updates.
- **Attaching to a Chrome that the user has running**: the cookies and logins all become the agent's. Chrome also blocks remote control of the default profile.
- **Opening a few ports in Seatbelt**: the profile's `localhost:<port>` **does not mean loopback only.** With the same rule it was also possible to listen on `0.0.0.0` and LAN addresses. It is a new way out without approval.
- **Listening on a Unix socket in the session folder**: the profile would need a new rule, and a path created inside may be a link pointing to another socket.
- **Approving every page and every click**: a project tab's rights are already the same as those inside. It only builds a habit of pressing without protecting anything.

## Consequences

- Without a Chrome-family browser, the panel shows only the server addresses, and the agent's browser tools answer with the reason.
- If a project page calls for fonts or images from a CDN, they are blocked under the default policy. That is because the policy's `domains` is empty. The panel shows the blocked places, and approval can be asked for there. Approving opens it to the whole sandbox.
- A page can also send data out to an approved domain. It is the same as `curl` inside the sandbox.
- A page's text and pictures are untrusted input, and fooling the model cannot be stopped. The defense is that what a fooled model can do does not grow.
- Isolation from a malicious page is left to Chrome's own sandbox. With one more layer of Seatbelt outside, Chrome does not come up; it comes up only with `--no-sandbox`. That is not used. Chrome becomes a trusted program that runs with the user's rights.
- On macOS, **only dev servers that run on Node** are visible. Programs that listen by themselves, such as esbuild and workerd, and Python, Go and Ruby fail as they do now. Python is added later by the same method. On Linux and WSL2 all are visible.
- On macOS, **Next's Turbopack does not come up when there is a PostCSS config (Tailwind).** That is because Turbopack itself listens on loopback. This is the case for `npm run dev` of a newly created Tailwind app. Adding `--webpack` works. When that failure happens inside, the place the user sees and the sentence given to the model say this. Opening a listening port is not done, because it would open to the LAN too.
- Name lookup is blocked by a single Chrome switch, and there is no way to check it at start. If a version appears where it does not work, a page can send data out through name lookup. It is checked only with CI's Chrome.
- OAuth login of your own app does not work in the panel. Do it in the user's browser.
- While viewing a moving page, rune and Chrome each use 60-80% of one core. A page that stays still uses none. Memory is about 230 to 310 MB.
- A page opened in the user's browser has none of these limits. It reaches the internet and the user's local services.
- A web tab's login disappears when the session ends. It also does when Chrome shuts down 1 minute after the last tab is closed. Do MCP logins in the user's browser, not here.

## Tests

- Inside servers are visible from outside only through the table, and names in the table do not lead to the real loopback: `cp25_name_in_the_table_reaches_the_real_loopback`, `cp25_server_in_a_session_is_not_found_or_outlives_it`
- The exception is the policy's `loopback_ports`: `cp25_policy_port_is_reached_by_another_listener_or_name`, `cp25_port_of_the_policy_is_closed_by_its_name_or_opens_another`
- Opening in the user's browser requires the user's confirmation: `cp25_server_is_offered_without_the_users_word`, `cp25_gui_server_is_offered_without_the_users_word`
- A page goes out only through its own listener, and there reaches only what the policy opens: `cp24_chrome_goes_around_the_listener`, `cp24_page_reaches_loopback_or_the_lan`, `cp24_project_page_reaches_a_host_outside_the_policy`
- A Chrome that does not follow the limits is not used: `cp24_chrome_that_ignores_a_switch_is_used`
- The profile and Chrome go away with the session: `cp24_chrome_outlives_its_session`, `cp24_browser_outlives_a_killed_session_process`
- A new host opens only when the user allows it, and a tool's request is obeyed only with the session's token: `cp24_host_is_opened_without_the_users_word`, `cp24_request_for_the_browser_is_obeyed_without_the_token`
- The user's keys do not go to an outside page, and the agent does not know the user's tabs: `cp24_user_types_a_login_into_an_outside_page_of_a_project_tab`, `cp24_agent_hears_of_a_tab_of_the_user`
- While an approval card is up, the page is not visible and cannot be clicked: `cp10_gui_page_draws_beside_an_open_approval`, `cp13_gui_key_or_click_reaches_the_page_under_an_approval`
- Things from the page enter the draft only when the user picks them, inside a fence that cannot be ended: `cp24_element_that_the_user_picks_is_another_or_the_page_hears_of_it`, `cp24_words_of_a_page_get_out_of_their_fence_in_a_draft`
- A web tab does not share cookies and storage with project tabs, reaches only public addresses and does not reach inside the sandbox: `cp24_tabs_of_two_kinds_share_a_cookie`, `cp24_page_of_the_web_reaches_this_computer_or_the_sandbox`, `cp24_chrome_goes_around_the_listener`
- The yes to a page's question counts only after the question has been in sight for a while, as every other yes does: `cp24_gui_question_of_a_page_is_answered_yes_before_it_was_seen`
