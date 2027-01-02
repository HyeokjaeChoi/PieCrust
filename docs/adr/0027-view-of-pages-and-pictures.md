# A page or picture of the workspace opens in the built-in browser with one button

When the agent has made an HTML file, an SVG or a picture, the user presses one button in the files panel of the GUI, and it opens as a tab of the built-in browser ([ADR 0012](0012-built-in-browser.md)). There is no panel for artifacts, no second web view and no picture viewer. The owner approved on 2027-01-01 that a page in the built-in browser reads files of the workspace.

**The browser and the files panel do almost all of it.** What they gave before this:

| Needed | Already there |
|---|---|
| Draw a page that may be hostile | Chrome in its own sandbox. The GUI only gets a JPEG that Chrome made |
| Limits on the network | The project tab: servers in the sandbox, and hosts that the policy or an approval opens. A page never causes an approval |
| No login of the user, no file, no other program | The project tab, and the profile that is deleted with the session |
| An open approval covers it | The panel |
| Say "change this" | `화면을 대화에 넣기` (put the screen into the conversation) and `요소 고르기` (pick an element) |
| Find the file and read it safely | The files panel and its reader: a program in its own sandbox, without what the policy closes, that follows no link |
| A page with its own server | Already complete: the agent starts the server, and the panel lists it |

**What was missing is one thing: a file without a server has no address.** The browser refuses `file:`, and that stays. So the listener of the project tabs gets one more name.

## The name

- `http://files.localhost/<path in the workspace>` is answered by the **project listener itself**, with what the reader of the files panel gives. The web tab, the proxy of the sandbox and the user's browser do not know the name. No port is opened, and no server runs inside.
- **Only for a page of the same name, or for the press of the user**: `Sec-Fetch-Site` must be `same-origin`, or `none` together with a secret word. Anything else, also a missing header, is 403. Without this, a page of an approved outside host in a project tab could load scripts and pictures of the workspace. Chrome writes this header and a page cannot change it.
- **Why `none` needs the word.** Chrome says `none` of a tab that we send somewhere, and keeps it when a server or a service worker there sends the tab on. The navigation gate therefore adds a header with a random word of the listener to one request only: the address that the user opened in this tab. So a reload and the way back work too. A page can put the address of any file into the address field by going there, and gets the 403. So Enter there opens only a file that the user has opened by its button, and otherwise loads the page again as it came.
- A service worker of a page of the workspace is refused. It would answer in the place of the listener from then on, without `nosniff` and the newest state.
- A new window (`target="_blank"`) to a file is refused with a line. A link in the same tab works.
- Only `GET` and `HEAD`, no list of a folder, no `Range`. The kind comes from a fixed table of endings (pages, styles, scripts, JSON, fonts, PNG, JPEG, GIF, WebP, SVG, text), with `nosniff` and `no-store`. Any other ending is a download, which the browser refuses with a line.
- One file has at most **10 MiB**, as attachments do. Eight are read at once, the others wait, each for at most 10 seconds. Too large, closed or not there gives a short page that says so, always with 404.
- Relative styles, scripts and pictures work, because they have the same name. Each is read again at each load, so `⟳` shows the newest state.

**The page gets no new network.** It reaches what every project page reaches. It can read the other files of the workspace and send them to an approved host; code in the sandbox can do that without a page. A page that loads from a CDN stays incomplete under the default policy. The panel shows what was blocked and can ask the user, as today. The tool descriptions tell the model to write pages that need nothing from outside.

## The button

- In the head of an open file in the files panel, for `.html`, `.htm`, `.svg`, `.png`, `.jpg`, `.jpeg`, `.gif` and `.webp`: `브라우저로 보기` (view in the browser). It opens a project tab of the user, in the kit's icon button. For a picture the text beside it is what stands there today, kind and size. HTML and SVG keep showing their source.
- The state line of the tab says `프로젝트 · 워크스페이스의 파일` (project · file of the workspace). The mark that the content comes from the sandbox stays.
- It opens only by a press. The agent can neither open it nor learn that it is open. Without Chrome the button says why it does nothing, as the panel does.
- The line of a made image ([ADR 0026](0026-making-images.md)) leads to the file in the files panel, so it is the same button.

**A picture is not decoded by the GUI.** The limits for attachments (16,384 points a side, 40 million pixels, 64 MiB while decoding, 120 MiB for a JPEG) are for files that the user picked for a thumbnail. `pictures.rs` decodes nothing that the model or a tool names, and that stays. Chrome decodes the file in its own sandbox, and the GUI reads the picture of the page with the limits that it has. A broken or huge picture can end that tab, not the window.

**The TUI draws nothing.** Its files panel shows path, kind and size as today, for pictures too, and the source of HTML. The user opens the file with a program of their own. PieCrust does not offer that for HTML: outside its browser such a page has no limits.

## Considered Options

- **Only a server that the agent starts**: needs no code and works today. But it depends on the model, ends with the job, and a file from yesterday has no button.
- **`file:` in the browser**: a page could name every file that the user can read, also those that the policy closes.
- **Hand the HTML to Chrome as text** (`data:`, `setDocumentContent`): a little less code. Styles, scripts and pictures beside the page would be missing without a word.
- **Show pictures in the files panel**: quicker, and works without Chrome. But it needs a new message, whole files on the way to the UI, and a decoder outside every sandbox for files that the agent made. If Chrome turns out to be missing for many users, this is the next step, with the limits above.
- **A panel for artifacts with versions**: the files are in the workspace, and undo and git know their versions.
- **Draw pictures in the terminal** (kitty, iTerm2): another decoder outside, three protocols, and nothing in many terminals.

## Consequences

- A picture takes as long as Chrome needs to start, and Chrome's memory. After that it is at once.
- A built app with hundreds of files loads slowly, because each file is read by a program of its own. That is what a development server is for.
- All files of the workspace share one origin, so two pages share their storage until the session ends.
- PDF, video and sound are not shown.

## Questions, with the answer taken

| Question | Answer |
|---|---|
| Does the new name widen what a page reaches? | Not beyond the sandbox: the same files, the same hosts. But it adds a row to the table of who gets in by what, and lets the session process answer a page with workspace files. The owner approved it on 2027-01-01 |
| May the agent open `files.localhost` with `browser_open`? | No, not now. It can start a server. If it does that often only to look at one file, allow it: its tab has the same rights |
| Open the newest page by itself after a run? | No. The user presses |
| `내 브라우저에서 열기` (open in my browser) for a file? | No. It would need a listener outside, and the page would have no limits |

## Critical path

No new one. CP-24 gets: "A file of the workspace is shown only after a press of the user, only what the files panel may read, and only to a page of the workspace itself." That change is not yet approved by the owner.

## Order of work

Built in one PR on the browser stack, with the commits of the two parts kept apart.

| PR | Files | Tests (all new) | Planted faults | Beside others |
|---|---|---|---|---|
| **1. The name** (M) | `sandbox/src/{lib,reader}.rs` (a whole file of at most 10 MiB), `boundary/src/files.rs`, `policy/src/browser.rs` (the name, the endings), `proxy/src/browser.rs`, `boundary/src/browser/{mod,chrome}.rs`, `docs/design-browser.md` (the row of the table) | `cp24_outside_page_loads_a_file_of_the_workspace`, `cp24_page_gets_a_file_that_the_policy_closes_or_a_link_leads_to`, `cp24_web_tab_or_the_sandbox_reaches_the_files_by_name`, `cp24_file_is_sent_as_another_kind_or_without_end`, and with the real Chrome `cp24_page_of_the_workspace_lacks_its_styles_or_reaches_more_than_a_project_page` | Do not look at `Sec-Fetch-Site`. Take a missing one as fine. Answer on the web listener. Read past the reader. Leave out `nosniff` | First |
| **2. The button** (S) | `protocol/src/browser.rs` (`ToBrowser::View`), `client/src/tree.rs`, GUI `pages/files/ui.rs`, `pages/browser/chrome.rs`, `app/mod.rs`; the sentence in `packages/pi-extension/src/features/browser/index.ts` | `cp24_file_opens_without_a_press_of_the_user`, `cp24_gui_button_is_missing_or_on_a_file_that_no_page_shows`, `cp24_gui_file_looks_like_a_page_of_a_server` | Open at the end of a run. Show the button for every ending. Leave out the words of the state line | After 1 |

Tried with the real Chrome before the rest: the name goes to the listener, a tab that we send there has `Sec-Fetch-Site: none`, and its styles have `same-origin`. The same trial showed why `none` needs the word. No new dependency.

## Tests

- The listener: `cp24_outside_page_loads_a_file_of_the_workspace`, `cp24_web_tab_or_the_sandbox_reaches_the_files_by_name`, `cp24_file_is_sent_as_another_kind_or_without_end`.
- The address: `cp24_address_of_a_file_leads_to_another`, a property.
- The reader, in the real sandbox on both systems: `cp24_page_gets_a_file_that_the_policy_closes_or_a_link_leads_to`.
- The real Chrome, with a server and a service worker that send the tab to a file: `cp24_page_of_the_workspace_lacks_its_styles_or_reaches_more_than_a_project_page`.
- Listener, reader and Chrome together in a real session: `cp24_page_of_a_server_inside_does_not_come_into_the_panel`.
- The button and the line: `cp24_file_opens_without_a_press_of_the_user`, `cp24_gui_button_is_missing_or_on_a_file_that_no_page_shows`, `cp24_gui_file_looks_like_a_page_of_a_server`.
- No test: the real Chrome on WSL2, as in ADR 0012.
- No test: that Chrome's own sandbox holds against a picture or page that attacks it, as in ADR 0012.
