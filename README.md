# PieCrust

A project that puts a terminal UI and a GUI on a coding agent that runs inside a sandbox. What is being built and why is in the [master plan](docs/master-plan.md).

**It is still being built.** On macOS and Linux, and on Windows inside WSL2, you can talk with the agent in the terminal UI and the GUI. A push, a domain outside the policy and a host command happen only after the screen has asked for approval.

## Build

**If you only want to use PieCrust, skip this section and see [Run](#run).** What follows is for those who change it. Needed: [rustup](https://rustup.rs), Node 24 or later, Bash (Git Bash on Windows), [cargo-nextest](https://nexte.st), [cargo-deny](https://github.com/EmbarkStudios/cargo-deny). cargo-deny must be the same version as in CI; if it is missing or different, `gate.sh full` tells you the install command.

```sh
rustup toolchain install 1.100.1                # the version in rust-toolchain.toml
cargo install --locked cargo-nextest@0.9.154
corepack enable; pnpm install --frozen-lockfile --filter @piecrust/pi-extension   # pi and TypeScript
git config core.hooksPath .githooks            # runs the gate before commit and push
scripts/gate.sh full
```

A UI starts the `piecrust-session` next to it. `cargo run -p <UI>` does not build that, so build everything first with `cargo build --workspace`. If it is missing, the UI tells you this command.

If Homebrew's cargo comes first in `PATH`, `rust-toolchain.toml` is silently ignored. `gate.sh` finds and uses the pinned version itself, and stops if it differs.

| Command | What it does |
|---|---|
| `scripts/gate.sh fast` | Repo rules and formatting. Runs before a commit |
| `scripts/gate.sh check` | If code changed, also lint and the tests of the pure crates. Runs when an agent stops |
| `scripts/gate.sh full` | Everything: in addition to the above, all tests, the type check of the extension (`tsc`), and the licences and sources of dependencies (`cargo deny`). Runs before a push and in CI. CI looks at types and dependencies in separate jobs |

## Run

You need [rustup](https://rustup.rs), Node 24 or later and git. From Node 25 on, `corepack` is not included, so run `npm install -g corepack` first. macOS also needs the Xcode Command Line Tools (`xcode-select --install`). What else each system needs and how to put in the API key are below. After that it is the same everywhere: clone the repository, build inside it, and call a UI from your project folder.

```sh
rustup toolchain install 1.100.1                           # the version in rust-toolchain.toml
corepack enable; pnpm install --frozen-lockfile --prod   # pi
cargo build --workspace --release
scripts/build-voice.sh target/release    # dictation (macOS 26 or later, Swift compiler)
cd <project folder>
<this repository>/target/release/piecrust        # terminal
<this repository>/target/release/piecrust-gui    # window
```

If it does not start or behaves oddly, call `<this repository>/target/release/piecrust doctor` in that folder. It tells you the reason and how to fix it. When reporting a problem, include the output of `piecrust --version` (the commit built, the protocol number, the versions of pi and rune).

Called plainly in a folder, or given a path, it starts a new session there. `--resume` opens the session list, `--resume <ID>` that session. `--continue` (`-c`) continues the session last used in this folder. A conversation is saved to a Markdown file with `/내보내기` ("export"), and imported from a session file of Claude Code or Codex with `/가져오기` ("import"). When moving a binary, move `piecrust-session` and `piecrust-inside` next to it too. `node` is looked for in the `PATH` of the shell that started the UI.

To dictate, use the microphone button or ⇧⌘R (Ctrl+Shift+R on Linux) in the window, `/받아쓰기` ("dictate") in the terminal UI. The text only goes into the input box; it is not sent. Linux and WSL2 need whisper.cpp ([design](docs/design-voice.md)).

In the cost panel (⇧⌘E, Ctrl+Shift+E on Linux, `/비용` ("cost") in the terminal UI) you set a cost limit for the session, and turn on fast mode at twice the price and a model that answers instead on a refusal. All are off at first. The cost is an **estimate** counted outside the sandbox, and a request that could exceed the limit is not sent. Limits for a whole account are in each maker's console ([ADR 0015](docs/adr/0015-cost-limit.md)).

Models are chosen per maker with `/모델` ("model") in the terminal UI. Choosing a maker that has no API key shows who receives what, and takes the key: the window has a field, the terminal UI shows the command. A conversation goes only to the maker of the model chosen in the session ([ADR 0019](docs/adr/0019-model-makers.md)). A model that runs on this computer, or another server, appears in the list once it is written into `models.toml` ([how](docs/adr/0019-model-makers.md#addresses-written-by-the-user)).

Work that is running goes on to the end even if you close the UI. An idle session ends when the last UI closes, and servers the agent started end then too. The conversation remains and continues when reopened.

### Recommended API key

Make a separate Anthropic API key that only PieCrust uses and set a spend limit in the [Claude Console](https://console.anthropic.com). If there is a problem, delete just that key. The key does not go into the sandbox; only the session process reads it. However, code inside the sandbox **can send** model requests with that key, and the cost is billed to you.

### macOS

Put the Anthropic API key in the Keychain: in the window with `API key 넣기` ("put in an API key"), or with this command, which asks for the key. The Keychain may ask for access when a session starts ([ADR 0028](docs/adr/0028-key-field.md)).

```sh
security add-generic-password -s PieCrust -a anthropic-api-key -T "" -w
security delete-generic-password -s PieCrust -a anthropic-api-key         # takes it out again
```

### Linux

Tested on Ubuntu 26.04. On other distributions, install the same things under their names. git works from 2.34, and seeing what changed needs 2.41 or later. Install Node in a way that keeps its own folder, such as nvm or fnm.

```sh
sudo apt install bubblewrap git build-essential curl                   # sandbox and build
sudo apt install libfontconfig1 libxkbcommon-x11-0 libwayland-client0 \
  libvulkan1 mesa-vulkan-drivers                                       # window. Desktop and WSL Ubuntu have almost all of it
sudo apt install libsecret-tools gnome-keyring                         # a place to keep the key
secret-tool store --label=PieCrust service PieCrust account anthropic-api-key   # or in the window
secret-tool clear service PieCrust account anthropic-api-key                    # takes it out again
```

If `bwrap` is blocked or there can be no Secret Service, the session does not start, and the UI tells you with a command what to do. Fonts are included in PieCrust.

### Windows

On Windows, **use all of PieCrust inside WSL2 with the Linux build.** The repository, the project, git and Node are all inside that distribution. A native build does not start a session.

1. Call `wsl --install -d Ubuntu-26.04` in PowerShell, and set a user name and password when asked. Do not start as root.
2. Open Ubuntu from the Start menu and follow the Linux section above there. Keep the repository and project under `~`. It refuses to start in a folder under `/mnt/c`.
3. Call the terminal UI in that Ubuntu window. Call the window there too, and WSLg opens it as a Windows window. WSLg is included in WSL on Windows 11 and recent Windows 10.

CI tests that both UIs run a session from start to end inside WSL2. It has not yet been used on a Windows machine that a person uses. **Whether Korean input and the clipboard work, and whether the window's text is sharp, is not known.**

## Run without a screen

```sh
piecrust -p "테스트를 돌리고 실패를 고쳐 줘"           # prints only the answer ("run the tests and fix the failures")
git log -3 | piecrust -p                              # reads the text from standard input
piecrust -p "이어서 해" --continue --timeout 10m --max-cost 1       # "carry on"
piecrust -p "…" --json                                # one event per line
piecrust -p "어제 바뀐 것을 요약해" --at 09:00         # prints a schedule file and says how to turn it on and off ("summarize what changed yesterday")
```

It makes a new session in the present folder, and when done ends the session and everything started in it. The conversation stays in the list. **Since there is nobody to approve, everything that needs approval is refused**, and what was refused is written to stderr. There is no option that approves or turns off the sandbox. `--web-search` turns on web search for this run only. Queries the agent chooses go out to Anthropic or OpenAI (the maker of the model in the conversation comes first) without asking, and each costs more than $0.01. `--images <company>` turns on image making for this run only. Descriptions the agent wrote go out to that company without asking, and each picture costs about $0.04. What the policy already allows works. Continuing a session in plan mode keeps plan mode, and the answer is a plan. Turning it off is done in a UI. **In pipes and files the answer is exactly what the model wrote.** Control characters remain too, so when connecting it to a terminal with `| cat` or `| tee`, or opening a log as it is, read it knowing it is the model's text. PieCrust's lines are on stderr. The exit code is 0 done, 1 failed, 2 wrong arguments, 3 something was refused, 4 time or cost limit (also when no answer came because another running request was holding the remaining amount), 130/143 Ctrl+C or TERM. `--max-cost 1` sets the session's cost limit to what has been spent so far plus $1. A request whose estimated cost could exceed the limit is not sent and it stops, and the limit stays on the session after the run ends. `--model`, `--effort`, `--resume <ID>` and all options are in `piecrust --help`. If killed with `kill -9`, the session process stays and runs on like a session with no UI.

Lines of `--json` are told apart by `type`. Control characters in text are always removed. While `format` in the first line is 1, the fields below do not disappear or change meaning, and new `type`s and fields may be added.

| `type` | Fields |
|---|---|
| `start` | `format`, `session`, `workspace` |
| `text` | `text` (one chunk of the model's answer) |
| `tool`, `tool_end` | `id`, `name`, `input` / `id`, `failed`, `output` |
| `refused` | `kind` (`push`, `host`, `command`), `what` |
| `notice`, `problem` | `text` (PieCrust's words / what went wrong. Names and text from inside are put in quotes on one line) |
| `inside` | `from` (`stderr`, `error`), `text` (error output and errors of pi inside the sandbox, as they are) |
| `end` | `status` (`done`, `failed`, `refused`, `limit`, `interrupted`), `reason`, `answer`, `refused`, `cost_usd` (estimate), `session` |

Long text of `text`, `tool`, `tool_end`, `inside` and `end` is cut at 1 MiB, and then that line's `dropped` has the number of bytes left out. The difference from the earlier version: pi's error output and errors come as `inside`, not `problem`. It was changed before release, so `format` is 1.

Schedules are `--at 09:00` (daily) or `--every 2h`. It prints a launchd plist on macOS and a systemd user timer on Linux, and installs nothing. Without `--timeout` it writes 1 hour. It writes the present shell's `PATH` with it so that node is found. It does not write the schedule file to the working folder, PieCrust's folder or a folder that the policy lets the sandbox write to, because a file changed inside would run outside the sandbox once turned on. Put it directly with `--out ~/Library/LaunchAgents` (`~/.config/systemd/user` on Linux) or choose another folder. **Do not put it in a folder that you open as a working folder at another time.** PieCrust knows only the present folder, and a session opened in that folder can change the schedule file there. The answers of launchd and PieCrust's lines accumulate separately in `<name>.log` and `<name>.err.log` in `~/Library/Logs`. The text is visible as it is in that file and in the process arguments.

## Use from an editor (ACP)

In an editor that speaks version 1 of the [Agent Client Protocol](https://agentclientprotocol.com), register `piecrust acp` as an agent. Where this is set differs per editor. The command is the absolute path of `piecrust`, and the one argument is `acp`.

In the editor you open new sessions, continue from the list, see answers, tool calls and to-dos, stop, and choose the mode (default, plan), model and reasoning effort. Images and text can be attached, and a prompt with a closed file such as `.env` attached is not sent. The same session can be open in PieCrust's UIs too.

**Approval cannot be given in the editor.** When needed, the conversation and the tool call show "승인을 기다립니다" ("waiting for approval") and the command that opens it (`piecrust --resume <ID>`). Answer in PieCrust's UI; with no answer for 30 minutes it is refused. Lines that PieCrust wrote start with `◈ PieCrust:`, but the agent can dress up something similar. **Only an approval given in PieCrust's UI is an approval.** Images and HTML in the agent's text are not drawn and show as characters. So HTML and JSX copied from the editor may contain extra `\`; the files themselves do not change because of this. Whether an editor that draws code as pictures, such as mermaid, fetches the addresses in it is up to the editor. The file functions, terminal and MCP servers the editor offers are not used. The reasons are in [ADR 0017](docs/adr/0017-editors-over-acp.md).

## Use as an app (macOS)

```sh
scripts/bundle-macos.sh          # target/bundle/PieCrust.app
open target/bundle/PieCrust.app
```

The app contains the window, the session process, `piecrust-inside`, pi and PieCrust's extension, the dictation helper, fonts and licence notices, and points to nothing in this repository, so it can be moved. node, git and other tools are the computer's. Launched from Finder, it asks the login shell's `PATH` once and uses it. The signature is ad hoc and it is not notarized, so it is for use on the computer that built it. Each time it is rebuilt, the Keychain may ask again whether it may read the key.

## Sessions and git

The agent works in a git directory made separately for each session. It cannot change the user's `.git`.

- **Commits appear when a turn ends.** If the user's branch is an ancestor of the commit, it is moved forward. Working files and what is staged are not touched. If PieCrust was force-quit, they come out when the next session starts, and that screen says so.
- **If it cannot be moved, it is kept and you are told.** This is when the user committed in the meantime, went to another branch, or what is staged collides. See everything to be brought with `git diff --merge-base HEAD refs/piecrust/<session>/…` and merge it yourself. `git log -p` does not show files that a merge commit brought in. If you merge while the session is running, PieCrust deletes that ref. What the agent `git stash`ed is also here after the session ends. These refs show in `git log --all` and go along with `git push --mirror`. Delete those of ended sessions with `git update-ref -d <ref>`.
- **The branch panel gathers this.** Ctrl+R or `/브랜치` ("branch") in the TUI, ⇧⌘B in the GUI. It shows where this session's commits are and why they were kept, what was pushed, and the commands to inspect and bring kept commits. The result of a push is read only from the approval record, and the network is not used. Messages, times and file names were written inside, so they are put behind a vertical bar.
- **A commit discarded with `git reset` does not come back.** If the agent's commit is taken off the branch, later commits are kept without moving the branch, because they are stacked on the discarded one and would bring it along. It moves again if you merge that ref by fast-forward or return to the original place.
- **A commit that touched a file closed to the session is also only kept.** These are `.env` and `.env.*` (except `.example`, `.sample`, `.template`) and the policy's `denied_paths`. Once on the branch, the next `git commit -a` would give the file's content to the session, or `git checkout .` would overwrite it. The same if a merge received from outside changes such a file. A commit that put a file where a folder still is on disk is also only kept, because `git checkout .` deletes that folder along with the `.env` inside. The notice names the files. **Merging or `git stash apply` turns that file into the agent's, so look at the content first.**
- **The agent reads content that has ever been in git.** A committed `.env`, what was staged or stashed and files of other branches all are. This is because git inside has to read the user's objects. Treat such a secret as already leaked and change it.
- **The user's hooks and signing are not used for the agent's commits.** If needed, run them or sign yourself before pushing.
- **The author of commits the agent makes is the user.** When PieCrust opens a session it reads `user.name` and `user.email` from the user's git settings and gives only these two values to the session. The agent can see them too. Values not set are filled with `PieCrust` and `piecrust@localhost`. The account or computer name is not used.
- **If git settings `include` a file in the working folder, that file is not read.** An earlier session may have changed it. If the settings also `include` a file outside the working folder, who the user is cannot be decided, and the author becomes `PieCrust <piecrust@localhost>`.
- **The content of commits is not checked.** A `Makefile`, editor tasks, and settings that point into the workspace such as `core.hooksPath=.husky` run files the agent changed with the user's rights. Look at `git diff` before running them.
- **While a session is running, do not call git inside a folder the agent made.** A folder dressed up as a repository runs commands with just a `git status` in it. When the session ends, PieCrust looks for such folders newly made in the workspace, renames their `HEAD` and says so. A bare repository the user made in the meantime is changed too, so rename it back if needed. Those under `write_paths` and inside commits are not looked for. `git config --global safe.bareRepository explicit` blocks all of this.
- **What does not work inside**: `git init`, `git clone`, `git worktree add`, and git called in submodules and in other repositories inside the workspace. They are closed because that repository's settings may contain a token. If such a repository or linked worktree is not in `.gitignore`, `git add .` also fails inside. On Linux, a worktree that the user makes inside the workspace while a session is running cannot be blocked, so its files can get into the agent's commits. A commit that changed the commit a submodule points to does not come out. On Linux the first three work, but when the session ends PieCrust renames the new repository's `HEAD` and says so. On macOS, tools that read `.git` directly without the `git` command do not find the repository.
- **git LFS does not run inside.** It was left out because LFS is a program that git runs. Large files already fetched show as they are. But large files that the agent changes or adds are committed as ordinary files, and large files taken out inside with `git switch` or `git stash` turn into short pointer text in the workspace. Running `git lfs pull` outside the session brings them back. Requests that upload to LFS are refused. For such a repository you are told when the session starts.
- **When it starts without git**: a folder that is not the root of a repository, a sparse checkout, a repository that borrows objects from another, git older than 2.34. The reason is told at start.
- **On macOS it starts only if the workspace and `write_paths` are on an APFS disk.** On other disks other spellings of `.git` cannot be blocked. A disk mounted separately inside the workspace is not looked at.
- **Places written in `read_paths` and `write_paths` are open as they are.** The agent reads `.env` and repository settings there too.
- **On Linux, do not run `git add .` or `git add -A` on the host while a session is running.** In a workspace that started without git, do not call git at all. When the session ends, PieCrust there renames a new `.git` too and says so.
- **Linux needs `bubblewrap`.** If it is missing or the distribution blocks it, it refuses to start and says what to do. On Windows use it inside WSL2, and keep the workspace inside WSL too. It refuses to start in a folder under `/mnt/c`.
- **On Linux, if the Secret Service does not answer, keys are read from files.** The LLM key is `~/.local/share/piecrust/anthropic-api-key`, the GitHub token `github-token` next to it. PieCrust tells the command that makes it when the LLM key is missing, and the token is made with the same command with the name changed. It stays in plain text, so the user's programs outside the session can read it and it goes into backups. A file that other users can reach is not used. For the key, the session does not start; for the token, the first fetch or push fails.

## Skills and commands

Put them in the PieCrust folder (`~/Library/Application Support/PieCrust` on macOS, `~/.local/share/piecrust` on Linux). A read-only copy goes into the sandbox.

- `skills/<name>/SKILL.md`: my skills. On in every session. pi uses one only if its front matter has `description`.
- `commands/<name>.md`: my commands. Called with `/<name>` in the input box; `$1` and `$@` in the text take the words written after it.

A repository's `.agents/skills/<name>/` is the words of whoever wrote the repository, so you have to read it and turn it on in the instructions and memory panel before it is used. If the content changes it has to be turned on again. What is on and off is written per working folder and followed from the next session. A skill gives no rights that the sandbox and approvals do not give.

- The limits are 32 skills, 64 files, 4 levels of folders and 1 MiB per skill, 64 KiB per `SKILL.md` and per command, and 64 commands. Up to 128 files of repository skills in total are looked at. Beyond a limit the whole thing is left out and the reason is shown in the panel.
- For a repository skill, you see the text of all files in the panel as read when the session started, and turn it on. A skill with more than 256 KiB of text to show cannot be turned on. Bytes that are not text are shown written like `\xff`. A file that does not fit into 256 KiB written that way (an image, a font) shows only its name and size, and the place for turning on says that the file is turned on too.
- Names are made only of characters that show as they are. A skill, file or command whose name has a newline or an invisible character is not given, and the reason is shown in the panel.
- Links in a skill, files starting with `.` and `node_modules` are not copied. The folder of my skills itself is followed even if it is a link, but it is not given if a place the agent can write to is involved.

`/review` (`/검토`, "review") has it look over what this session changed, and `/init` (`/지침 초안`, "draft instructions") has it propose an `AGENTS.md`.

## Own agents and advice

Put an agent of your own into `agents/<name>.md` in the PieCrust folder. For example `agents/reviewer.md`:
```markdown
---
name: reviewer
description: Reviews the changed code
model: claude-haiku-4-5
tools: read, grep, bash
---
Read what was changed and write down only the problems.
```
- The tools are `read`, `ls`, `grep`, `find`, `bash`, `edit`, `write` and `web_search`. Without a `tools` line an agent only reads. One with `bash`, `edit` or `write` runs alone. It cannot call another agent, ask you, run a host command or use MCP. Plan mode, approvals, the cost limit and your tool hooks hold for it too. At most 32 files of up to 64 KiB each. An agent ends after 100 answers or 30 minutes. `model` must be one of the maker chosen now; without it the agent has the model of the one that calls it. Agents in `.claude/agents` and `.agents/agents` of the repository are only named, in the panel for instructions and memory (`지침과 기억`). A change takes effect in the next session.
- A `#` after a value starts a comment in this format, and such a file is refused. Put comments on a line of their own, and quote a value that contains `#`.
- **Advice** is off, and you turn it on for each session in the cost panel. Then the agent may ask a stronger model of the same maker, at most three times for one message of yours (Haiku and Sonnet ask Opus 5.5, Opus asks Fable 5.2, MiniMax M3.1 Flash asks M4). Only what the agent writes and the files it picks are sent. The conversation is not, and no other company is asked.

## Approvals

When the agent asks for a push, a domain not in the policy or a host command, the screen asks you. **An approval is for that one action shown on screen, once.** The text of the question contains values the agent chose, so read it to the end. With no answer for 30 minutes it is a refusal. There is no setting that turns approvals off and no "항상 허용" ("always allow").

Approving a domain opens port 443 of that host **until that session ends**. During that time any program inside the sandbox can send there whatever it can read, and it is not asked again. Code that has its own token can also push to that host.

## Policy file

If nothing is written, the agent cannot fetch or push a git repository, cannot reach ports of this computer, and other domains are asked about before they open. Each working folder can have one `policy.toml`. PieCrust does not make it for you. Calling the following in the working folder creates the folder for the file and prints the path.

```sh
base="$HOME/Library/Application Support/PieCrust"     # macOS
# base="$HOME/.local/share/piecrust"                  # Linux, WSL2
dir="$base/workspaces/$(pwd -P | sed 's/%/%25/g; s,/,%2F,g; s/:/%3A/g')"
(umask 077; mkdir -p "$dir"); echo "$dir/policy.toml"
```

```toml
git_repositories = ['github.com/owner/name']   # repositories to fetch and push. Only github.com works
domains = ['crates.io', '*.crates.io']         # domains to open without asking
denied_domains = []                            # domains to refuse without asking
loopback_ports = [5432]                        # ports of this computer to let it reach directly
read_paths = []                                # more places to read (absolute paths)
write_paths = []                               # more places to write (absolute paths)
denied_paths = []                              # places to close (absolute paths)
```

Delete the lines you do not need. Write strings in single quotes, and paths as real paths that do not go through a symlink. With an unknown key or a wrong value the session does not start and says why. The file is read once when a session starts, so reopen the session after changing it. What is open now is seen with `/환경` ("environment") in a UI.

## push and the GitHub token

The agent runs `git push` inside as usual, and PieCrust holds that request and asks on screen. The token does not go into the sandbox. What is accepted is only **a push that creates or moves one branch** of a repository written in `git_repositories`. Deletion, tags and several branches are refused without asking.

An approval means the following.

- **PieCrust does not check the content of commits.** Look with `git log` and `git diff` in your repository before approving.
- **A push that moves an existing branch can remove existing commits.** A force push cannot be told apart from an ordinary one. Protect branches that must be protected with GitHub's branch protection.
- **Data unrelated to the commits shown can go up with them**, and can remain on the remote even after GitHub has rejected the push.
- **A commit that changed `.github/workflows` can, by the push alone, run a workflow that has the repository's secrets.**
- A push whose result is unknown is not sent again. Check on GitHub yourself.

A [fine-grained token](https://github.com/settings/personal-access-tokens/new) is recommended. Give **Repository access** only to the repositories written in the policy, and in **Permissions** only Read and write of Contents, **do not give Workflows**, and set an expiry date. The documentation says that without the Workflows permission GitHub rejects a push that changed a workflow file (not tested directly). The token of `gh auth token` can usually write to all repositories, so do not use it. Without a token, fetch and push both fail. The command asks for the token.

To open pull requests and see their CI in PieCrust, give the token three more permissions: **Pull requests: Read and write**, **Actions: Read-only** and **Commit statuses: Read-only**. [This link](https://github.com/settings/personal-access-tokens/new?name=PieCrust&contents=write&pull_requests=write&actions=read&statuses=read) fills them in. Pushes work without them. PieCrust sends these requests only when you press something, and code in the sandbox cannot cause one ([ADR 0023](docs/adr/0023-pull-requests.md)).

```sh
security add-generic-password -s PieCrust -a github-token -T "" -w              # macOS
secret-tool store --label=PieCrust service PieCrust account github-token        # Linux, WSL2
```

## Container ports

If tests inside need something like a database in Docker, start the container outside (yourself, or with an approved host command) and write its port in `loopback_ports` of the policy file. Write the numbers one by one; ranges cannot be written.

- **Bind a container's port to `127.0.0.1` only.** Write it like `docker run -p 127.0.0.1:5432:5432`. `-p 5432:5432` is open to other computers on the network too.
- **Whatever is on that port, the sandbox reaches it directly.** It does not pass the proxy or the domain policy, and is not asked about.
- **If a reachable container has an outside network, code inside can get out through it.** Put in only test data that may leak.

## Host commands

The agent can ask to have a program that does not work inside the sandbox, such as `docker` or `xcrun simctl`, run outside. **Every request is asked about.** The same command is asked about again.

- **An approved command does everything the user can.** Workspace files that the command reads may have been written by the agent, and change while it runs. Look at those files before approving `make` or `docker compose up`.
- **A file name in the workspace can lead to a file outside.** The agent can make links, so `cat notes.txt` can read another file. If an argument leads outside, the question shows the real path, but not every case is found.
- **Only the environment variables `PATH`, `HOME` and `LANG` go.** If you change settings with `DOCKER_HOST`, `DOCKER_CONFIG` or `DEVELOPER_DIR`, the command does not know. Changing them with `docker context use` for Docker and `sudo xcode-select -s` for Xcode works.
- **The program is found in the `PATH` of the shell that started PieCrust.** One inside the workspace or `write_paths` is not run. `git` runs only inside the sandbox.
- **There is no input, no terminal and no time limit.** To stop it, stop the work. When the command ends, processes it left in the background end too. On Linux even servers that detached themselves, such as a Gradle daemon, end; on macOS such things remain. Things it asked another program to do, such as Docker containers, remain.
- **The output is read by the model and goes to the LLM maker.** Do not approve a command that prints secrets.

## Servers inside

A development server the agent started inside the sandbox appears in the browser list of both UIs (GUI ⇧⌘U, TUI `/브라우저` ("browser")). When the user selects and confirms it, it opens in the user's browser.

- **A page you open has none of the sandbox's limits.** A page the agent wrote can reach the internet and other services on this computer, and while it is open, code inside can reach the outside through that page. When you are done, close the page and press `공유 중지` ("stop sharing"). The address also closes when the session ends.
- **On macOS only servers running on Node work.** Nobody can listen on a port inside, so a file slipped into Node connects them instead. Python, Go, Ruby, Bun, Deno and esbuild's `--serve`, workerd do not start. On Linux and WSL2 all work.
- **On macOS, Next.js's Turbopack does not start if there is a PostCSS config (Tailwind).** Use `next dev --webpack` and `next build --webpack`. `experimental.turbopackPluginRuntimeStrategy: 'forceWorkerThreads'` in `next.config` also makes the dev server start, but Next.js warns that with this setting Node can die of a known defect.
- **Inside on macOS, programs other than Node call `http://localhost:5173`, not `http://127.0.0.1:5173`.** A client made with Go does not use the proxy when calling `localhost`, so neither works.
- **On macOS a server of a script that overwrites `NODE_OPTIONS` does not start.** Keep the existing value and add to it (`NODE_OPTIONS="$NODE_OPTIONS --inspect"`).
- Up to 32 servers are shown. On macOS, a `cluster` with more than 8 workers fails with `ENOBUFS` from the ninth, and `req.socket.localPort` is not the port that was called. A server started with `https` inside appears in the list but does not open.
- **webpack-dev-server does not update the opened page by itself**, because the page calls the server's own port, not the port shown in the address. Reload to see the changes. To have it change by itself, add `client: { webSocketURL: 'auto://0.0.0.0:0/ws' }` to `devServer` in the config. vite, Next.js and astro work as they are.

## The agent's browser

The agent opens a page it made in a headless browser and sees its text, its picture and console errors. It uses the Chrome installed on this computer (159 or later; Chromium, Edge and Brave are also found); without one, only this feature is missing. PieCrust does not download it.

- **It does not mix with your Chrome.** It starts with an empty profile for each session and the profile is deleted when the session ends. Your logins, history and extensions are not used.
- **A page reaches only the same places as the sandbox.** `localhost` is the server inside the sandbox, and outside it only https to the hosts the policy opens. When the agent tries to open a new host, you are asked for domain approval. A new host that the page calls by itself is blocked without asking.
- **Every time it starts, it checks that Chrome keeps these limits, and does not use it if it does not.** Leaks through name lookup cannot be checked at start and are checked only in tests.
- **The agent clicks, types and scrolls in its own tab like a person. It does not ask for each action.** The page reaches the same places as `curl` inside, and your logins are not there. It can also submit forms to hosts the policy opens.
- Downloads, new windows, file pickers and the text inside a frame of another site do not work. Neither does anything that uses this computer, such as the camera, Bluetooth or screen sharing.
- The model reads the page's text and pictures, and they go to the LLM maker.

In the GUI's `브라우저` ("browser") panel (⇧⌘U) you can also open tabs in the same Chrome and click and type. You see the agent's tab here too. The TUI's `/브라우저` shows the tabs' titles and addresses, blocked places and errors, and the errors can be put into the conversation. It does not draw the picture.

- **The address decides the kind of tab.** `localhost` (also `127.0.0.1`, `[::1]`) is a project tab, and any other address is a web tab. The agent is not told whether you have tabs.
- **A project tab shares cookies with the agent's tab.** So you cannot enter text into an outside page that appears in a project tab. When it tries to go somewhere the policy does not open, the address is shown, and if you press, it opens in a web tab.
- **A web tab does not follow the policy and opens any https address on the internet.** It keeps its cookies separately, so log in here. It does not reach the servers inside the sandbox, this computer or the local network. The login disappears when the session ends or 1 minute after you close the last tab.
- When a page calls a blocked host, the panel shows its name, and from there you can ask to allow it. If allowed, it is opened to the whole sandbox.
- You can put the visible screen, a picked element and the page's errors into the conversation's input box. You see all of it before sending, and once sent it goes to the LLM maker. A web tab's content also reaches the agent only when you put it into the draft and send it.
- The page is hidden while an approval card is up.
- What is in the panel is a picture of the page. If you need a screen reader or developer tools, use `내 브라우저에서 열기` ("open in my browser").

## Terminal inside

A shell where the user runs commands directly inside the session (GUI ⇧⌘T, Ctrl+Shift+T on Linux, TUI `/터미널` ("terminal")). It runs in a sandbox with the same rules as the agent's, one per session. The agent can neither read nor end this terminal ([ADR 0016](docs/adr/0016-terminal.md)).

- **Do not type passwords or keys.** A program run here reads the input, and the agent may have changed that program or its settings. Common ones such as `git`, `vim` and `npm` also read settings from folders the agent can write to, and some leave what you typed in those folders.
- The shell keeps running if you close it or go to another screen. To end it, use `끝내기` ("End"; TUI `/터미널끄기`) or `exit`. It ends with the session. In the TUI, leave with `Ctrl+]`; other keys go to the shell.
- A push or a domain outside the policy from here is asked about too. So that keys being typed into the shell do not become an answer, the asking screen accepts only keys pressed after you have let go and 0.5 s (2.5 s for the same key) have passed. The one asking may be the agent, so read the repository and host written there before answering. A commit made here comes out into your repository when the terminal ends.
- The shell does not read your settings files. It is `zsh` on macOS, `bash` on Linux and WSL2.
- **On macOS, programs that open `/dev/tty` (`top`, `script`) and programs that listen on a port do not work.** Have the agent start servers.
- The screen is up to 200 columns and 60 rows, and past lines up to 1,000. There are 16 colors, and the mouse does not go to programs.

## Remaining risks

These are what the sandbox and approvals do not stop. Do not use it on a computer or repository where you cannot accept them.

- **Approving one host command can hand over the whole account.** A compose file or build script the agent wrote can read the home folder and send it out, and can reach PieCrust and approve later requests itself. Do not press without reading just because you are asked often.
- **The UIs and the session process run outside the sandbox with the user's rights.** If a memory defect in font, Markdown or GPU code is attacked, it can reach the user's files. [rune](https://github.com/anomalyco/rune), which the GUI uses, is a new library with no release yet.
- **What the agent can read goes to the LLM maker.** That is all files of the workspace and all content that has ever been in git.
- **Traps can be left in the workspace.** A `Makefile`, scripts and editor settings that the agent changed run with your rights when you run them later. Look at `git diff` before running them.
- **What leaves through places you opened is not stopped.** These are allowed or approved domains, `loopback_ports`, and web search and image making that you turned on.
- **The macOS sandbox rests on `sandbox-exec`, which Apple lists as deprecated.** If after a macOS upgrade it cannot block what it must, the session does not start.
- **WSL2 has been tested only by CI.** See the Windows section above.

## Repository settings (owner)

The rules of `main` are in [`.github/ruleset-main.json`](.github/ruleset-main.json). Apply them after `ci-required` has succeeded once on a PR.

```sh
gh api --method POST repos/HyeokjaeChoi/PieCrust/rulesets --input .github/ruleset-main.json
```

Install [Renovate](https://github.com/apps/renovate) on this repository, and turn on Dependabot alerts in the repository settings. Push protection was already on on 2026-12-23.

## License

Choose either [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).
