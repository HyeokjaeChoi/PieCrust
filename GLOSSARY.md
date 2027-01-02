# PieCrust

A coding assistant made by putting a Rust UI and a sandbox on top of a base harness.

The two UIs are in Korean. Each entry gives the Korean word that the product uses, and under _Avoid_ both the English words and the Korean words not to use instead.

## Language

**harness** (`하네스`):
The base program that does model calls, the agent loop, tool execution and sessions. PieCrust does not build one; it uses an existing one (pi, opencode and so on).
_Avoid_: agent, backend, engine (`에이전트`, `백엔드`, `엔진`)

**harness layer** (`하네스 레이어`):
PieCrust's own set of behavior put on top of the harness without changing it. It is loaded through the harness's extension points.
_Avoid_: plugin bundle, custom harness (`플러그인 묶음`, `커스텀 하네스`)

**UI** (`UI`):
A Rust program that attaches to a session process. There are a TUI and a GUI. It only does rendering and input and holds no harness logic.
_Avoid_: client, front end (`클라이언트`, `프론트`)

**session process** (`세션 프로세스`):
A trusted process that runs outside the sandbox, one per session. It holds the boundary manager, the proxy and the session state, and UIs attach to it and detach from it.
_Avoid_: daemon, server, backend (`데몬`, `서버`, `백엔드`)

**sandbox** (`샌드박스`):
An isolated environment, separated from the host, in which the harness and everything it runs execute. There is one per session, and one more when a terminal is opened. Nothing inside is trusted.
_Avoid_: container (`컨테이너`; it is only one of the means)

**boundary manager** (`경계 관리자`):
The part inside the session process that starts the sandbox, enforces the sandbox policy and decides approvals. It also runs approved host commands on the sandbox's behalf.
_Avoid_: broker, daemon, approval hook (`브로커`, `데몬`, `승인 hook`)

**approval** (`승인`):
The procedure in which the user decides in a UI whether to allow a request that crosses the sandbox's boundary. Execution inside the sandbox does not ask for one.
_Avoid_: permission request, confirmation (`권한 요청`, `컨펌`)

**maker** (`제공사`):
A company that builds models and sells them through an API. When the user picks a model in a session, the conversation goes to that maker, and only that maker's key is used.
_Avoid_: provider, vendor (`프로바이더`, `벤더`)

**workspace** (`워크스페이스`):
The project directory the agent works on. It is the only place on the host that can be written freely from inside the sandbox, and its content is not trusted.
_Avoid_: project folder, working directory, cwd (`프로젝트 폴더`, `작업 디렉터리`, `cwd`)

**own folder** (of a session; `전용 폴더`):
Another working place of the repository that PieCrust makes when the user chooses it while starting a new session. It has its own branch and becomes that session's workspace. The files and branch of the original folder stay as they are. A forked session uses the same own folder.
_Avoid_: worktree, copy, session folder (`워크트리`, `사본`, `세션 폴더`)

**sandbox policy** (`샌드박스 정책`):
The rules that set the file paths, network domains, git repositories and loopback ports that the sandbox allows. It is read when a session starts. It is kept only in user settings outside the workspace.
_Avoid_: permissions (`권한 설정`, `퍼미션`)

**job** (background; `작업`):
A command that the agent leaves running in the background inside the sandbox. It keeps running after a run ends; stopping a run ends the jobs that run started, and ending the session ends all jobs. Its state is reported from inside. The job panel also shows approved host commands, separately.
_Avoid_: daemon, server, task (`데몬`, `서버`, `태스크`)

**terminal** (`터미널`):
A shell that the user uses inside a session. It runs in a second sandbox with the same rules as the agent's, one per session. It stays when the agent's run is stopped and ends when the session ends. What is shown on it is reported from inside. Where the TUI is meant, write "terminal screen" (`터미널 화면`).
_Avoid_: console, PTY (`콘솔`, `PTY`)

**hook** (`훅`):
A user's command that runs inside the sandbox at set times (session start, message, before and after a tool, end). It can only block or add text. Code inside can skip it, so it is a convenience and not a safety device. Hooks from a repository do not run.
_Avoid_: approval hook, checker, trigger (`승인 hook`, `검사기`, `트리거`)

**plugin** (`플러그인`):
A bundle of skills, commands, hooks and MCP servers that the user installed by copying from a folder and turned on after seeing its name, where it came from and all its commands. What is turned on is tied to the hash of its content.
_Avoid_: extension (that is pi's), harness layer, marketplace (`확장`, `하네스 레이어`, `마켓플레이스`)

**fork** (of a session; `갈라내기`):
Picking a message sent earlier and opening a new session with the conversation up to just before it. The current session stays as it is, and the picked message is put in the new session's input box. On screen it is called `이전 대화에서 새 세션` ("new session from an earlier conversation"), and the button on a message is `여기서 새 세션` ("new session from here"). The commands are `/갈라내기` and `/fork`.
_Avoid_: branch (`포크`, `분기`, `브랜치`)

**undo** (`되돌리기`):
Forking and also returning the workspace's files to how they were before that message was sent. What will change is shown first, and only the chosen files are changed. The undo can be cancelled within 30 days; on screen that is called `되돌린 파일을 다시 살리기` ("bring the files back"). Commits and what has already gone outside are not undone.
_Avoid_: rollback, checkpoint, reset (`롤백`, `체크포인트`, `리셋`)

**explorer** (`탐색자`):
Another model inside the same sandbox that the agent hands looking-things-up to. It is only set up to read; its rights are the same as the agent's. It does not know the conversation, cannot ask the user and cannot start another explorer. Its state, model and answer are reported from inside. It appears separately in the job panel.
_Avoid_: subagent, read-only agent (`서브에이전트`, `읽기 전용 에이전트`)

**goal** (`목표`):
Something the user sets, that the agent then goes on toward by itself, run after run. The session process lets it go on and counts the runs, and it ends at the number that the user set. That it is reached is the agent's word. The commands are `/목표` and `/goal`.
_Avoid_: mission, task, automatic mode (`미션`, `태스크`, `자동 모드`)

**side question** (`곁질문`):
A question that is answered from the conversation but does not stay in it. It does not touch a run that goes on, uses no tool, and is gone when the session ends. The commands are `/곁질문` and `/btw`.
_Avoid_: side chat, temporary question (`사이드 채팅`, `임시 질문`)

**own agent** (`내 에이전트`):
A role that the user writes down as a file in their own folder: name, description, model, tools and instructions. The agent calls it and gives it a task, as it does with an explorer. It runs in the same sandbox with the same rights as the agent. A file of the same shape in a repository is not an own agent.
_Avoid_: subagent, custom agent, teammate (`서브에이전트`, `커스텀 에이전트`, `팀원`)

**advice** (`조언`):
One hard question that the agent asks once of a stronger model of the maker chosen now. The adviser sees only the text and files that the agent picked for it, and has no tools.
_Avoid_: oracle, advisor, consultation (`오라클`, `어드바이저`, `자문`)

**part** (`파트`):
One of two to four sessions that the user starts from a proposal of the agent, each in an own folder and with a share of the cost limit. Its first message is the text that the user has read. Its result is a branch. PieCrust does not say whether the work succeeded.
_Avoid_: teammate, worker, subagent (`팀원`, `워커`, `서브에이전트`)

**lead** (`이 세션`):
The session whose agent proposed the parts and in which the user started them. It only has a list of them: it does not steer them, and nothing that they do reaches its agent.
_Avoid_: leader, orchestrator, parent (`리더`, `오케스트레이터`, `부모`)
