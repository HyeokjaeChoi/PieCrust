# PieCrust

샌드박스 안에서 도는 코딩 에이전트에 터미널과 GUI 화면을 붙이는 프로젝트다. 무엇을 왜 만드는지는 [마스터플랜](docs/master-plan.md)에 있다.

**아직 만드는 중이다.** macOS와 Linux에서, Windows에서는 WSL2 안에서 터미널 화면과 GUI로 에이전트와 대화할 수 있다. push, 정책 밖의 도메인, 호스트 명령은 화면이 승인을 물은 뒤에만 한다.

## 빌드

**PieCrust를 쓰기만 하려면 이 절은 건너뛰고 [실행](#실행)을 본다.** 아래는 고치는 사람의 것이다. 필요한 것: [rustup](https://rustup.rs), Node 24 이상, Bash(Windows는 Git Bash), [cargo-nextest](https://nexte.st), [cargo-deny](https://github.com/EmbarkStudios/cargo-deny). cargo-deny는 CI와 같은 버전이어야 하고, 없거나 다르면 `gate.sh full`이 설치 명령을 알려 준다.

```sh
rustup toolchain install 1.100.1                # rust-toolchain.toml의 버전
cargo install --locked cargo-nextest@0.9.154
corepack enable; pnpm install --frozen-lockfile --filter @piecrust/pi-extension   # pi와 TypeScript
git config core.hooksPath .githooks            # commit과 push 전에 게이트를 돌린다
scripts/gate.sh full
```

화면은 자기 옆에 있는 `piecrust-session`을 띄운다. `cargo run -p <화면>`은 그것을 빌드하지 않으므로 먼저 `cargo build --workspace`로 전부 빌드한다. 없으면 화면이 이 명령을 알려 준다.

`PATH`에서 Homebrew의 cargo가 앞에 있으면 `rust-toolchain.toml`은 조용히 무시된다. `gate.sh`는 고정한 버전을 직접 찾아 쓰고, 다르면 멈춘다.

| 명령 | 하는 일 |
|---|---|
| `scripts/gate.sh fast` | repo 규칙과 형식. commit 전에 돈다 |
| `scripts/gate.sh check` | 코드가 바뀌었으면 lint와 순수 crate의 테스트까지. 에이전트가 멈출 때 돈다 |
| `scripts/gate.sh full` | 전부: 위에 더해 모든 테스트, 확장의 타입 검사(`tsc`), 의존성의 라이선스와 출처(`cargo deny`). push 전과 CI에서 돈다. CI는 타입과 의존성을 따로 도는 job에서 본다 |

## 실행

[rustup](https://rustup.rs), Node 24 이상, git이 필요하다. Node 25부터는 `corepack`이 들어 있지 않으므로 `npm install -g corepack`을 먼저 한다. macOS는 Xcode Command Line Tools(`xcode-select --install`)도 필요하다. 시스템마다 더 필요한 것과 API key를 넣는 법은 아래에 있다. 그다음은 모두 같다. 저장소를 clone해 그 안에서 빌드하고, 프로젝트 폴더에서 화면을 부른다.

```sh
rustup toolchain install 1.100.1                           # rust-toolchain.toml의 버전
corepack enable; pnpm install --frozen-lockfile --prod   # pi
cargo build --workspace --release
scripts/build-voice.sh target/release    # 받아쓰기(macOS 26 이상, Swift 컴파일러)
cd <프로젝트 폴더>
<이 저장소>/target/release/piecrust        # 터미널
<이 저장소>/target/release/piecrust-gui    # 창
```

시작하지 않거나 이상하면 그 폴더에서 `<이 저장소>/target/release/piecrust doctor`를 부른다. 까닭과 고치는 법을 알려 준다. 문제를 알릴 때는 `piecrust --version`의 출력(빌드한 commit, 프로토콜 번호, pi와 rune의 버전)을 함께 적는다.

폴더에서 그냥 부르거나 경로를 주면 거기서 새 세션을 시작한다. `--resume`은 세션 목록을, `--resume <ID>`는 그 세션을 연다. `--continue`(`-c`)는 이 폴더에서 마지막으로 쓴 세션을 이어서 연다. 대화는 `/내보내기`로 Markdown 파일에 저장하고, `/가져오기`로 Claude Code나 Codex의 세션 파일에서 가져온다. 바이너리를 옮길 때는 옆의 `piecrust-session`과 `piecrust-inside`도 함께 옮긴다. `node`는 화면을 시작한 셸의 `PATH`에서 찾는다.

말로 적으려면 창에서는 마이크 버튼이나 ⇧⌘R(Linux는 Ctrl+Shift+R), 터미널 화면에서는 `/받아쓰기`다. 글은 입력란에 들어갈 뿐이고 보내지 않는다. Linux와 WSL2는 whisper.cpp가 필요하다([설계](docs/design-voice.md)).

비용 패널(⇧⌘E, Linux는 Ctrl+Shift+E, 터미널 화면에서는 `/비용`)에서 세션의 비용 한도를 정하고, 가격이 2배인 빠른 모드와 거부할 때 대신 답할 모델을 켠다. 처음에는 모두 꺼져 있다. 비용은 샌드박스 밖에서 셈한 **추정**이고, 한도를 넘을 수 있는 요청은 보내지 않는다. 계정 전체의 한도는 각 제공사의 콘솔에 있다([ADR 0015](docs/adr/0015-cost-limit.md)).

모델은 터미널 화면의 `/모델`에서 제공사별로 고른다. API key가 없는 제공사를 고르면 누가 무엇을 받는지와 API key를 넣는 명령이 나온다. 대화는 세션에서 고른 모델의 제공사에만 간다([ADR 0019](docs/adr/0019-model-makers.md)). A model that runs on this computer, or another server, appears in the list once it is written into `models.toml` ([how](docs/adr/0019-model-makers.md#직접-적은-주소)).

화면을 닫아도 도는 작업은 끝까지 돈다. 쉬는 세션은 마지막 화면이 닫히면 끝나고, 에이전트가 띄운 서버도 그때 끝난다. 대화는 남아서 다시 열면 이어진다.

### 권하는 API key

PieCrust만 쓰는 Anthropic API key를 따로 만들고 [Claude Console](https://console.anthropic.com)에서 지출 한도를 건다. 문제가 생기면 그 key만 지우면 된다. key는 샌드박스에 들어가지 않고 세션 프로세스만 읽는다. 다만 샌드박스 안의 코드는 그 key로 모델 요청을 **보낼 수는** 있고, 그 비용은 사용자에게 청구된다.

### macOS

Anthropic API key를 Keychain에 넣는다. 명령이 key를 묻는다. 세션이 시작될 때 Keychain이 접근을 물을 수 있다.

```sh
security add-generic-password -s PieCrust -a anthropic-api-key -T "" -w
```

### Linux

Ubuntu 26.04에서 시험한다. 다른 배포판에서는 같은 것을 그 이름으로 설치한다. git은 2.34부터 되고, 바뀐 내용을 보려면 2.41 이상이어야 한다. Node는 nvm이나 fnm처럼 자기 폴더를 따로 두는 방법으로 설치한다.

```sh
sudo apt install bubblewrap git build-essential curl                   # 샌드박스와 빌드
sudo apt install libfontconfig1 libxkbcommon-x11-0 libwayland-client0 \
  libvulkan1 mesa-vulkan-drivers                                       # 창. 데스크탑과 WSL의 Ubuntu에는 거의 다 있다
sudo apt install libsecret-tools gnome-keyring                         # key를 둘 곳
secret-tool store --label=PieCrust service PieCrust account anthropic-api-key
```

`bwrap`이 막히거나 Secret Service를 둘 수 없으면 세션이 시작하지 않고, 화면이 할 일을 명령으로 알린다. 글꼴은 PieCrust에 들어 있다.

### Windows

Windows에서는 **PieCrust 전체를 WSL2 안에서 Linux 빌드로 쓴다.** 저장소, 프로젝트, git, Node가 모두 그 배포판 안에 있다. 네이티브 빌드는 세션을 시작하지 않는다.

1. PowerShell에서 `wsl --install -d Ubuntu-26.04`를 부르고, 물으면 사용자 이름과 암호를 정한다. root로는 시작하지 않는다.
2. 시작 메뉴에서 Ubuntu를 열고 거기서 위의 Linux 절을 따른다. 저장소와 프로젝트는 `~` 아래에 둔다. `/mnt/c`의 폴더에서는 시작을 거부한다.
3. 터미널 화면은 그 Ubuntu 창에서 부른다. 창도 거기서 부르면 WSLg가 Windows의 창으로 띄운다. WSLg는 Windows 11과 새 Windows 10의 WSL에 들어 있다.

WSL2 안에서 두 화면이 세션을 처음부터 끝까지 돌리는 것은 CI가 시험한다. 사람이 쓰는 Windows에서는 아직 써 보지 않았다. **한글 입력과 클립보드가 되는지, 창의 글자가 또렷한지 모른다.**

## 화면 없이 실행

```sh
piecrust -p "테스트를 돌리고 실패를 고쳐 줘"           # 답만 출력한다
git log -3 | piecrust -p                              # 글을 표준 입력에서 읽는다
piecrust -p "이어서 해" --continue --timeout 10m --max-cost 1
piecrust -p "…" --json                                # 한 줄에 사건 하나
piecrust -p "어제 바뀐 것을 요약해" --at 09:00         # 예약 파일을 출력하고 켜고 끄는 법을 알려 준다
```

지금 폴더에서 새 세션을 만들고, 끝나면 세션과 그 안에서 띄운 것을 모두 끝낸다. 대화는 목록에 남는다. **승인할 사람이 없으므로 승인이 필요한 일은 모두 거절하고**, 무엇을 거절했는지 stderr에 적는다. 승인하거나 샌드박스를 끄는 옵션은 없다. `--web-search`는 이 실행에서만 웹 검색을 켠다. 에이전트가 정한 검색어가 묻지 않고 Anthropic이나 OpenAI(대화하는 모델의 제공사가 먼저다)로 나가고, 한 번에 $0.01 넘게 든다. `--images <회사>`는 이 실행에서만 이미지 만들기를 켠다. 에이전트가 쓴 설명이 묻지 않고 그 회사로 나가고, 한 장에 약 $0.04가 든다. 정책이 이미 허락하는 일은 된다. 계획 모드인 세션을 이어서 하면 계획 모드가 그대로이고 답으로 계획이 나온다. 끄는 것은 화면에서 한다. **pipe와 파일에서는 답이 모델이 쓴 그대로다.** 제어 문자도 남으니 `| cat`이나 `| tee`로 terminal에 잇거나 log를 그대로 열 때는 모델의 글임을 알고 본다. PieCrust의 줄은 stderr에 있다. 종료 코드는 0 끝남, 1 실패, 2 잘못된 인수, 3 거절한 것이 있음, 4 시간이나 비용 한도(도는 다른 요청이 남은 금액을 잡아 두어 답을 받지 못한 것도), 130/143 Ctrl+C나 TERM이다. `--max-cost 1`은 세션의 비용 한도를 지금까지 쓴 것에 $1을 더한 금액으로 정한다. 추정한 비용이 한도를 넘을 수 있는 요청은 보내지 않고 멈추며, 한도는 실행이 끝나도 세션에 남는다. `--model`, `--effort`, `--resume <ID>`와 전체 옵션은 `piecrust --help`에 있다. `kill -9`로 죽이면 세션 프로세스는 화면 없는 세션처럼 남아서 돈다.

`--json`의 줄은 `type`으로 가른다. 글의 제어 문자는 언제나 지운다. 첫 줄의 `format`이 1인 동안 아래 필드는 없어지거나 뜻이 바뀌지 않고, 새 `type`과 필드는 더해질 수 있다.

| `type` | 필드 |
|---|---|
| `start` | `format`, `session`, `workspace` |
| `text` | `text` (모델의 답 한 덩어리) |
| `tool`, `tool_end` | `id`, `name`, `input` / `id`, `failed`, `output` |
| `refused` | `kind` (`push`, `host`, `command`), `what` |
| `notice`, `problem` | `text` (PieCrust의 말 / 잘못된 것. 안에서 온 이름과 글은 따옴표 안에 한 줄로 든다) |
| `inside` | `from` (`stderr`, `error`), `text` (샌드박스 안 pi의 오류 출력과 오류를 그대로) |
| `end` | `status` (`done`, `failed`, `refused`, `limit`, `interrupted`), `reason`, `answer`, `refused`, `cost_usd`(추정), `session` |

`text`, `tool`, `tool_end`, `inside`, `end`의 긴 글은 1 MiB에서 잘리고, 그러면 그 줄의 `dropped`에 뺀 byte 수가 있다. 앞 판과 다른 점: pi의 오류 출력과 오류는 `problem`이 아니라 `inside`로 온다. 릴리스하기 전에 바꿨으므로 `format`은 1이다.

예약은 `--at 09:00`(매일)이나 `--every 2h`다. macOS는 launchd plist, Linux는 systemd user timer를 출력하고 아무것도 설치하지 않는다. `--timeout`이 없으면 1시간을 적는다. 지금 셸의 `PATH`를 함께 적어 node를 찾게 한다. 예약 파일은 작업 폴더, PieCrust의 폴더, 정책이 샌드박스에서 쓰게 하는 폴더에는 쓰지 않는다. 안에서 바꾼 파일을 켜면 샌드박스 밖에서 돌기 때문이다. `--out ~/Library/LaunchAgents`(Linux는 `~/.config/systemd/user`)로 바로 넣거나 그 밖의 폴더를 고른다. **다른 때 작업 폴더로 여는 폴더에는 두지 않는다.** PieCrust는 지금 폴더만 알고, 그 폴더에서 연 세션은 거기 있는 예약 파일을 바꿀 수 있다. launchd의 답과 PieCrust의 줄은 `~/Library/Logs`의 `<이름>.log`와 `<이름>.err.log`에 따로 쌓인다. 글은 그 파일과 프로세스의 인수에 그대로 보인다.

## 편집기에서 쓰기 (ACP)

[Agent Client Protocol](https://agentclientprotocol.com) 1판을 말하는 편집기에 `piecrust acp`를 에이전트로 등록한다. 편집기마다 설정하는 곳이 다르다. 명령은 `piecrust`의 절대 경로, 인수는 `acp` 하나다.

편집기에서 세션을 새로 열고, 목록에서 이어서 하고, 답과 도구 호출과 할 일을 보고, 멈추고, 모드(기본, 계획)와 모델과 추론 강도를 고른다. 그림과 글을 붙일 수 있고 `.env`처럼 닫힌 파일이 붙은 프롬프트는 보내지 않는다. 같은 세션을 PieCrust의 화면에서도 함께 연다.

**승인은 편집기에서 할 수 없다.** 필요하면 대화와 도구 호출에 "승인을 기다립니다"와 여는 명령(`piecrust --resume <ID>`)이 나온다. PieCrust의 화면에서 답하고, 30분 동안 답이 없으면 거절된다. PieCrust가 쓴 줄은 `◈ PieCrust:`로 시작하지만, 에이전트가 비슷하게 꾸밀 수 있다. **PieCrust의 화면에서 한 승인만 승인이다.** 에이전트의 글에 든 그림과 HTML은 그려지지 않고 글자로 보인다. 그래서 편집기에서 복사한 HTML과 JSX에는 `\`가 더 들어 있을 수 있고, 파일 자체는 이 때문에 바뀌지 않는다. mermaid처럼 코드를 그림으로 그리는 편집기가 그 안의 주소를 가져가는지는 편집기에 달렸다. 편집기가 주는 파일 기능, 터미널, MCP 서버는 쓰지 않는다. 까닭은 [ADR 0017](docs/adr/0017-editors-over-acp.md)에 있다.

## 앱으로 쓰기 (macOS)

```sh
scripts/bundle-macos.sh          # target/bundle/PieCrust.app
open target/bundle/PieCrust.app
```

앱에는 창, 세션 프로세스, `piecrust-inside`, pi와 PieCrust의 확장, 받아쓰기 헬퍼, 글꼴, 라이선스 고지가 들어 있고 이 저장소를 가리키는 것이 없어 옮겨도 된다. node, git, 그 밖의 도구는 컴퓨터의 것을 쓴다. Finder에서 띄우면 로그인 셸의 `PATH`를 한 번 물어 쓴다. 서명은 ad hoc이고 notarize하지 않았으므로 만든 컴퓨터에서 쓰는 것이다. 다시 만들 때마다 Keychain이 key를 읽어도 되는지 다시 물을 수 있다.

## 세션과 git

에이전트는 세션마다 따로 만든 git 디렉터리에서 일한다. 사용자의 `.git`은 고치지 못한다.

- **commit은 turn이 끝날 때 나타난다.** 사용자의 branch가 그 commit의 조상이면 앞으로 옮긴다. 작업 파일과 stage한 것은 건드리지 않는다. PieCrust가 강제로 끝났으면 다음 세션을 시작할 때 나오고, 그 화면이 알린다.
- **옮길 수 없으면 보관하고 알린다.** 사용자가 그사이 commit했거나, 다른 branch로 갔거나, stage한 것이 부딪칠 때다. `git diff --merge-base HEAD refs/piecrust/<세션>/…`으로 가져올 것을 모두 보고 직접 합친다. `git log -p`는 merge commit이 넣은 파일을 보이지 않는다. 세션이 도는 동안 합치면 PieCrust가 그 ref를 지운다. 에이전트가 `git stash`한 것도 세션이 끝나면 여기에 있다. 이 ref는 `git log --all`에 보이고 `git push --mirror`에 딸려 나간다. 끝난 세션의 것은 `git update-ref -d <ref>`로 지운다.
- **브랜치 패널이 이것을 모아 보여 준다.** TUI는 Ctrl+R이나 `/브랜치`, GUI는 ⇧⌘B다. 이 세션의 commit이 어디에 있고 왜 보관했는지, 무엇이 push되었는지, 보관한 commit을 살펴보고 가져오는 명령이 있다. push의 결과는 승인 기록에서만 읽고 네트워크는 쓰지 않는다. 메시지와 시각과 파일 이름은 안에서 적은 것이라 세로줄 뒤에 둔다.
- **`git reset`으로 버린 commit은 돌아오지 않는다.** 에이전트의 commit을 branch에서 떼어 내면, 그 뒤의 commit은 branch를 옮기지 않고 보관한다. 버린 것 위에 쌓여 있어서 함께 딸려 오기 때문이다. 그 ref를 fast-forward로 합치거나 원래 자리로 돌아가면 다시 옮긴다.
- **세션에 닫힌 파일을 건드린 commit도 보관만 한다.** `.env`와 `.env.*`(`.example`, `.sample`, `.template`은 제외), 정책의 `denied_paths`가 그렇다. branch에 오르면 다음 `git commit -a`가 그 파일의 내용을 세션에 내주거나 `git checkout .`이 덮어쓰기 때문이다. 밖에서 받은 merge가 그런 파일을 바꿔도 같다. 디스크에 아직 폴더로 있는 자리에 파일을 넣은 commit도 보관만 한다. `git checkout .`이 그 폴더를 안에 든 `.env`째 지우기 때문이다. 알림이 파일 이름을 댄다. **합치거나 `git stash apply`를 하면 그 파일이 에이전트의 것으로 바뀌므로 먼저 내용을 본다.**
- **git에 들어간 적이 있는 내용은 에이전트가 읽는다.** commit한 `.env`, stage하거나 stash한 것, 다른 branch의 파일이 모두 그렇다. 안의 git이 사용자의 object를 읽어야 하기 때문이다. 그런 비밀은 이미 샌 것으로 보고 바꾼다.
- **사용자의 hook과 서명은 에이전트의 commit에 쓰이지 않는다.** 필요하면 push 전에 직접 돌리거나 서명한다.
- **에이전트가 만든 commit의 작성자는 사용자다.** PieCrust가 세션을 열 때 사용자의 git 설정에서 `user.name`과 `user.email`을 읽고, 이 두 값만 세션에 준다. 에이전트도 볼 수 있다. 설정하지 않은 값은 `PieCrust`와 `piecrust@localhost`로 채운다. 계정이나 컴퓨터의 이름은 쓰지 않는다.
- **git 설정이 작업 폴더의 파일을 `include`하면 그 파일은 읽지 않는다.** 앞선 세션이 고쳤을 수 있다. 설정이 작업 폴더 밖의 파일도 `include`하면 누구인지 정할 수 없어 작성자가 `PieCrust <piecrust@localhost>`가 된다.
- **commit의 내용은 확인하지 않는다.** `Makefile`, 편집기 작업, `core.hooksPath=.husky`처럼 워크스페이스를 가리키는 설정은 에이전트가 고친 파일을 사용자 권한으로 돌린다. 돌리기 전에 `git diff`를 본다.
- **세션이 도는 동안에는 에이전트가 만든 폴더 안에서 git을 부르지 않는다.** 저장소처럼 꾸민 폴더는 그 안의 `git status`만으로 명령을 돌린다. 세션이 끝나면 PieCrust가 워크스페이스에 새로 생긴 그런 폴더를 찾아 `HEAD`의 이름을 바꾸고 알린다. 그사이 사용자가 만든 bare 저장소도 바뀌므로 필요하면 이름을 되돌린다. `write_paths`와 commit 안에 든 것은 찾지 않는다. `git config --global safe.bareRepository explicit`이 모두 막아 준다.
- **안에서 안 되는 것**: `git init`, `git clone`, `git worktree add`, 그리고 submodule과 워크스페이스 안의 다른 저장소에서 부르는 git. 그 저장소의 설정에 token이 있을 수 있어서 닫는다. 그런 저장소나 linked worktree가 `.gitignore`에 없으면 안에서 `git add .`도 실패한다. Linux에서 세션이 도는 동안 사용자가 워크스페이스 안에 만든 worktree는 막지 못해서, 그 파일이 에이전트의 commit에 들어갈 수 있다. submodule이 가리키는 commit을 바꾼 commit은 나오지 않는다. Linux에서는 앞의 셋이 되지만, 세션이 끝나면 PieCrust가 새 저장소의 `HEAD` 이름을 바꾸고 알린다. macOS에서 `git` 명령을 거치지 않고 `.git`을 직접 읽는 도구는 저장소를 찾지 못한다.
- **git LFS는 안에서 돌지 않는다.** LFS는 git이 돌리는 프로그램이라서 뺐다. 이미 받은 큰 파일은 그대로 보인다. 하지만 에이전트가 고치거나 더한 큰 파일은 보통 파일로 commit되고, 안에서 `git switch`나 `git stash`로 꺼낸 큰 파일은 워크스페이스에서 짧은 포인터 글로 바뀐다. 세션 밖에서 `git lfs pull`을 돌리면 돌아온다. LFS로 올리는 요청은 거부한다. 그런 저장소면 세션을 시작할 때 알린다.
- **git 없이 시작하는 때**: 저장소의 뿌리가 아닌 폴더, sparse checkout, 다른 저장소에서 object를 빌리는 저장소, 2.34보다 오래된 git. 시작할 때 까닭을 알린다.
- **macOS에서는 워크스페이스와 `write_paths`가 APFS 디스크에 있어야 시작한다.** 다른 디스크에서는 `.git`의 다른 철자를 막지 못한다. 워크스페이스 안에 따로 mount한 디스크는 보지 않는다.
- **`read_paths`와 `write_paths`에 적은 곳은 그대로 열린다.** 거기 있는 `.env`와 저장소 설정도 에이전트가 읽는다.
- **Linux에서는 세션이 도는 동안 호스트에서 `git add .`과 `git add -A`를 하지 않는다.** git 없이 시작한 워크스페이스에서는 git을 아예 부르지 않는다. 세션이 끝나면 PieCrust가 거기서는 새 `.git`도 이름을 바꾸고 알린다.
- **Linux에는 `bubblewrap`이 필요하다.** 없거나 배포판이 막으면 시작을 거부하고 할 일을 알린다. Windows에서는 WSL2 안에서 쓰고, 워크스페이스도 WSL 안에 둔다. `/mnt/c`의 폴더에서는 시작을 거부한다.
- **Linux에서 Secret Service가 답하지 않으면 키를 파일에서 읽는다.** LLM 키는 `~/.local/share/piecrust/anthropic-api-key`, GitHub token은 그 옆의 `github-token`이다. 만드는 명령은 LLM 키가 없을 때 PieCrust가 알리고, token도 이름만 바꿔 같은 명령으로 만든다. 평문으로 남아서 세션 밖의 사용자 프로그램이 읽을 수 있고 백업에도 들어간다. 다른 사용자가 닿을 수 있는 파일이면 쓰지 않는다. 키라면 세션이 시작하지 않고, token이라면 첫 fetch나 push가 실패한다.

## 스킬과 명령

PieCrust 폴더(macOS는 `~/Library/Application Support/PieCrust`, Linux는 `~/.local/share/piecrust`)에 둔다. 샌드박스 안에는 읽기 전용 복사본이 간다.

- `skills/<이름>/SKILL.md`: 내 스킬. 모든 세션에 켜진다. 머리말에 `description`이 있어야 pi가 쓴다.
- `commands/<이름>.md`: 내 명령. 입력란에서 `/<이름>`으로 부르고, 글 안의 `$1`, `$@`에 뒤에 쓴 말이 들어간다.

저장소의 `.agents/skills/<이름>/`은 저장소를 쓴 사람의 말이라서 지침과 기억 패널에서 읽고 켜야 쓴다. 내용이 바뀌면 다시 켜야 한다. 켜고 끈 것은 작업 폴더마다 따로 적고 다음 세션부터 따른다. 스킬은 샌드박스와 승인이 주지 않는 권한을 주지 않는다.

- 한도는 스킬 32개, 스킬 하나에 파일 64개와 4단 폴더와 1 MiB, `SKILL.md`와 명령 하나에 64 KiB, 명령 64개다. 저장소 스킬의 파일은 모두 128개까지 본다. 넘으면 통째로 빼고 까닭을 패널에 보인다.
- 저장소 스킬은 패널에서 모든 파일의 글을 세션이 시작할 때 읽은 그대로 보고 켠다. 보일 글이 256 KiB보다 많은 스킬은 켤 수 없다. 글이 아닌 바이트는 `\xff`처럼 적어 보인다. 그렇게 적어 256 KiB에 들지 않는 파일(그림, 글꼴)은 이름과 크기만 보이고, 켜는 자리에 그 파일도 함께 켜진다고 적는다.
- 이름은 그대로 보이는 글자로만 짓는다. 줄바꿈이나 보이지 않는 글자가 든 이름의 스킬, 파일, 명령은 주지 않고 까닭을 패널에 보인다.
- 스킬 안의 link, `.`으로 시작하는 파일, `node_modules`는 복사하지 않는다. 내 스킬 폴더 자체는 link여도 따라가지만, 에이전트가 쓸 수 있는 곳이 걸리면 주지 않는다.

`/review`(`/검토`)는 이 세션이 바꾼 것을 살펴보게 하고, `/init`(`/지침 초안`)은 `AGENTS.md`를 제안하게 한다.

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

## 승인

push, 정책에 없는 도메인, 호스트 명령은 에이전트가 부탁하면 화면이 묻는다. **승인은 화면에 나온 그 일 한 번에 대한 것이다.** 묻는 글은 에이전트가 고른 값이 들어 있으므로 끝까지 읽는다. 30분 동안 답이 없으면 거절이다. 승인을 끄는 설정과 "항상 허용"은 없다.

도메인을 승인하면 그 host의 443 port가 **그 세션이 끝날 때까지** 열린다. 그동안 샌드박스 안의 어떤 프로그램이든 거기에 자기가 읽을 수 있는 것을 보낼 수 있고, 다시 묻지 않는다. 자기 token을 가진 코드는 그 host에 push도 할 수 있다.

## 정책 파일

아무것도 적지 않으면 에이전트는 git 저장소를 fetch하거나 push하지 못하고, 이 컴퓨터의 port에 닿지 못하고, 다른 도메인은 열기 전에 묻는다. 작업 폴더마다 `policy.toml`을 하나 둘 수 있다. PieCrust가 만들어 주지 않는다. 작업 폴더에서 다음을 부르면 그 파일을 둘 폴더가 생기고 경로가 나온다.

```sh
base="$HOME/Library/Application Support/PieCrust"     # macOS
# base="$HOME/.local/share/piecrust"                  # Linux, WSL2
dir="$base/workspaces/$(pwd -P | sed 's/%/%25/g; s,/,%2F,g; s/:/%3A/g')"
(umask 077; mkdir -p "$dir"); echo "$dir/policy.toml"
```

```toml
git_repositories = ['github.com/owner/name']   # fetch와 push를 할 저장소. github.com만 된다
domains = ['crates.io', '*.crates.io']         # 묻지 않고 열 도메인
denied_domains = []                            # 묻지 않고 거부할 도메인
loopback_ports = [5432]                        # 직접 닿게 할 이 컴퓨터의 port
read_paths = []                                # 더 읽게 할 곳(절대 경로)
write_paths = []                               # 더 쓰게 할 곳(절대 경로)
denied_paths = []                              # 닫을 곳(절대 경로)
```

필요 없는 줄은 지운다. 문자열은 작은따옴표로 쓰고, 경로는 symlink를 거치지 않는 실제 경로를 적는다. 모르는 key나 잘못된 값이 있으면 세션이 시작하지 않고 까닭을 알린다. 파일은 세션을 시작할 때 한 번 읽으므로 고친 뒤에는 세션을 다시 연다. 지금 열린 것은 화면의 `/환경`에서 본다.

## push와 GitHub token

에이전트는 안에서 평소처럼 `git push`를 하고, PieCrust가 그 요청을 붙잡아 화면에서 묻는다. token은 샌드박스에 들어가지 않는다. 받는 것은 `git_repositories`에 적은 저장소의 **branch 하나를 만들거나 옮기는 push**뿐이다. 삭제, tag, branch 여럿은 묻지 않고 거부한다.

승인의 뜻은 다음과 같다.

- **PieCrust는 commit의 내용을 확인하지 않는다.** 승인하기 전에 내 저장소에서 `git log`와 `git diff`로 본다.
- **있는 branch를 옮기는 push는 기존 commit을 없앨 수 있다.** 강제 push는 보통 push와 구별할 수 없다. 지켜야 할 branch는 GitHub의 branch protection으로 지킨다.
- **보이는 commit과 상관없는 데이터도 함께 올라갈 수 있고**, GitHub가 push를 거부한 뒤에도 원격에 남을 수 있다.
- **`.github/workflows`를 바꾼 commit은 push만으로 저장소의 secret을 가진 workflow를 돌릴 수 있다.**
- 결과를 모르는 push는 다시 보내지 않는다. GitHub에서 직접 확인한다.

token은 [fine-grained token](https://github.com/settings/personal-access-tokens/new)을 권한다. **Repository access**는 정책에 적은 저장소만, **Permissions**는 Contents의 Read and write만 주고 **Workflows는 주지 않으며**, 만료일을 둔다. Workflows 권한이 없으면 GitHub가 workflow 파일을 바꾼 push를 거부한다고 문서에 적혀 있다(직접 시험하지는 않았다). `gh auth token`의 token은 보통 모든 저장소에 쓸 수 있으므로 쓰지 않는다. token이 없으면 fetch와 push가 모두 실패한다. 명령이 token을 묻는다.

To open pull requests and see their CI in PieCrust, give the token three more permissions: **Pull requests: Read and write**, **Actions: Read-only** and **Commit statuses: Read-only**. [This link](https://github.com/settings/personal-access-tokens/new?name=PieCrust&contents=write&pull_requests=write&actions=read&statuses=read) fills them in. Pushes work without them. PieCrust sends these requests only when you press something, and code in the sandbox cannot cause one ([ADR 0023](docs/adr/0023-pull-requests.md)).

```sh
security add-generic-password -s PieCrust -a github-token -T "" -w              # macOS
secret-tool store --label=PieCrust service PieCrust account github-token        # Linux, WSL2
```

## 컨테이너 port

안의 테스트가 Docker의 데이터베이스 같은 것을 써야 하면 컨테이너는 밖에서 띄우고(직접, 또는 승인한 호스트 명령으로) 그 port를 정책 파일의 `loopback_ports`에 적는다. 번호를 하나씩 적고 범위는 적지 못한다.

- **컨테이너의 port는 `127.0.0.1`에만 묶는다.** `docker run -p 127.0.0.1:5432:5432`처럼 쓴다. `-p 5432:5432`는 네트워크의 다른 컴퓨터에도 열린다.
- **그 port에 무엇이 떠 있든 샌드박스가 직접 닿는다.** proxy와 도메인 정책을 거치지 않고 묻지도 않는다.
- **닿는 컨테이너에 바깥 네트워크가 있으면 안의 코드가 그것을 거쳐 밖으로 나갈 수 있다.** 안에 든 것이 새도 되는 시험용 데이터만 둔다.

## 호스트 명령

에이전트는 `docker`나 `xcrun simctl`처럼 샌드박스 안에서 안 되는 프로그램을 밖에서 돌려 달라고 부탁할 수 있다. **부탁마다 묻는다.** 같은 명령도 다시 묻는다.

- **승인한 명령은 사용자가 할 수 있는 일을 다 한다.** 그 명령이 읽는 워크스페이스 파일은 에이전트가 썼을 수 있고, 도는 동안에도 바뀐다. `make`나 `docker compose up`을 승인하기 전에는 그 파일을 본다.
- **워크스페이스의 파일 이름이 밖의 파일로 이어질 수 있다.** 에이전트가 링크를 만들 수 있어서 `cat notes.txt`가 다른 파일을 읽을 수 있다. 인수가 밖으로 이어지면 질문이 진짜 경로를 보이지만, 모든 경우를 찾지는 못한다.
- **환경 변수는 `PATH`, `HOME`, `LANG`만 간다.** `DOCKER_HOST`, `DOCKER_CONFIG`, `DEVELOPER_DIR`로 설정을 바꿔 쓰면 명령은 그것을 모른다. Docker는 `docker context use`로, Xcode는 `sudo xcode-select -s`로 바꾸면 통한다.
- **프로그램은 PieCrust를 시작한 셸의 `PATH`에서 찾는다.** 워크스페이스와 `write_paths` 안에 있는 것은 돌리지 않는다. `git`은 샌드박스 안에서만 돈다.
- **입력과 터미널이 없고, 시간 제한도 없다.** 멈추려면 작업을 중지한다. 명령이 끝나면 백그라운드에 남긴 프로세스도 끝난다. Linux에서는 Gradle daemon처럼 스스로 떨어져 나간 서버까지 끝나고, macOS에서는 그런 것은 남는다. Docker의 container처럼 다른 프로그램에게 시킨 일은 남는다.
- **출력은 모델이 읽고 LLM 제공자에게 간다.** 비밀을 찍는 명령은 승인하지 않는다.

## 안의 서버

에이전트가 샌드박스 안에서 띄운 개발 서버는 두 화면의 브라우저 목록에 나온다(GUI ⇧⌘U, TUI `/브라우저`). 사용자가 골라 확인하면 자기 브라우저로 열린다.

- **A page you open has none of the sandbox's limits.** A page the agent wrote can reach the internet and other services on this computer, and while it is open, code inside can reach the outside through that page. When you are done, close the page and press `공유 중지` ("stop sharing"). The address also closes when the session ends.
- **macOS에서는 Node로 도는 서버만 된다.** 안에서는 아무도 port를 듣지 못하므로, Node에 끼운 파일이 대신 이어 준다. Python, Go, Ruby, Bun, Deno와 esbuild의 `--serve`, workerd는 뜨지 않는다. Linux와 WSL2에서는 모두 된다.
- **macOS에서 Next.js의 Turbopack은 PostCSS 설정(Tailwind)이 있으면 뜨지 않는다.** `next dev --webpack`과 `next build --webpack`을 쓴다. `next.config`의 `experimental.turbopackPluginRuntimeStrategy: 'forceWorkerThreads'`로도 개발 서버가 뜨지만, Next.js는 이 설정에서 Node가 알려진 결함으로 죽을 수 있다고 경고한다.
- **macOS의 안에서 Node가 아닌 프로그램은 `http://127.0.0.1:5173`이 아니라 `http://localhost:5173`으로 부른다.** Go로 만든 client는 `localhost`를 부를 때 proxy를 쓰지 않아서 둘 다 안 된다.
- **macOS에서 `NODE_OPTIONS`를 덮어쓰는 script의 서버는 뜨지 않는다.** 있던 값을 남기고 더한다(`NODE_OPTIONS="$NODE_OPTIONS --inspect"`).
- 서버는 32개까지 보인다. macOS에서 일꾼이 8개를 넘는 `cluster`는 아홉째부터 `ENOBUFS`로 실패하고, `req.socket.localPort`는 부른 port가 아니다. 안에서 `https`로 띄운 서버는 목록에는 나와도 열리지 않는다.
- **webpack-dev-server는 연 페이지를 저절로 고치지 않는다.** 그 페이지가 주소에 보이는 port가 아니라 서버 자신의 port를 부르기 때문이다. 새로 고치면 바뀐 것이 보인다. 저절로 바뀌게 하려면 설정의 `devServer`에 `client: { webSocketURL: 'auto://0.0.0.0:0/ws' }`를 더한다. vite, Next.js, astro는 그대로 된다.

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

## 안의 터미널

사용자가 세션 안에서 직접 명령을 돌리는 셸이다(GUI ⇧⌘T, Linux는 Ctrl+Shift+T, TUI `/터미널`). 에이전트와 같은 규칙의 샌드박스에서 돌고 세션마다 하나다. 에이전트는 이 터미널을 읽지도 끝내지도 못한다([ADR 0016](docs/adr/0016-terminal.md)).

- **비밀번호나 키를 적지 않는다.** 여기서 돌리는 프로그램은 입력을 읽고, 에이전트가 그 프로그램이나 설정을 고쳐 두었을 수 있다. `git`, `vim`, `npm`처럼 흔한 것도 에이전트가 쓸 수 있는 폴더에서 설정을 읽고, 어떤 것은 친 글을 그 폴더에 남긴다.
- 닫거나 다른 화면으로 가도 셸은 돈다. 끝내려면 `끝내기`(TUI `/터미널끄기`)나 `exit`다. 세션이 끝나면 함께 끝난다. TUI에서는 `Ctrl+]`로 나오고 나머지 키는 셸로 간다.
- 여기서 하는 push와 정책 밖의 도메인도 묻는다. 셸에 치던 키가 답이 되지 않게, 묻는 화면은 손을 떼고 0.5초(같은 키는 2.5초)가 지난 뒤에 누른 키만 받는다. 묻는 것이 에이전트일 수도 있으니 적힌 저장소와 호스트를 읽고 답한다. 여기서 한 commit은 터미널이 끝날 때 내 저장소로 나온다.
- 셸은 내 설정 파일을 읽지 않는다. macOS는 `zsh`, Linux와 WSL2는 `bash`다.
- **macOS에서는 `/dev/tty`를 여는 프로그램(`top`, `script`)과 port를 듣는 프로그램이 되지 않는다.** 서버는 에이전트에게 띄우게 한다.
- 화면은 200칸과 60줄까지, 지난 줄은 1,000줄까지다. 색은 16색이고 마우스는 프로그램에 가지 않는다.

## 남는 위험

샌드박스와 승인이 막지 못하는 것이다. 이것을 받아들일 수 없는 컴퓨터나 저장소에서는 쓰지 않는다.

- **호스트 명령 한 번을 승인하면 계정 전체를 넘겨줄 수 있다.** 에이전트가 쓴 compose 파일이나 빌드 스크립트가 홈 폴더를 읽어 밖으로 보낼 수 있고, PieCrust에 닿아 그 뒤의 요청을 스스로 승인할 수도 있다. 자주 묻는다고 읽지 않고 누르지 않는다.
- **화면과 세션 프로세스는 샌드박스 밖에서 사용자 권한으로 돈다.** 글꼴, Markdown, GPU 코드의 메모리 결함이 공격당하면 사용자의 파일에 닿을 수 있다. GUI가 쓰는 [rune](https://github.com/anomalyco/rune)은 아직 릴리스가 없는 새 라이브러리다.
- **에이전트가 읽을 수 있는 것은 LLM 제공자에게 간다.** 워크스페이스의 파일과 git에 들어간 적이 있는 내용이 모두 그렇다.
- **워크스페이스에 덫이 남을 수 있다.** 에이전트가 고친 `Makefile`, 스크립트, 편집기 설정은 나중에 내가 돌리면 내 권한으로 돈다. 돌리기 전에 `git diff`를 본다.
- **열어 준 곳을 거쳐 나가는 것은 막지 못한다.** 허용하거나 승인한 도메인, `loopback_ports`, 켠 웹 검색과 이미지 만들기가 그렇다.
- **macOS의 샌드박스는 Apple이 deprecated로 적은 `sandbox-exec`에 기댄다.** macOS를 올린 뒤에 막아야 할 것을 못 막으면 세션이 시작하지 않는다.
- **WSL2는 CI만 시험했다.** 위의 Windows 절을 본다.

## 저장소 설정 (소유자)

`main`의 규칙은 [`.github/ruleset-main.json`](.github/ruleset-main.json)에 있다. `ci-required`가 PR에서 한 번 성공한 뒤에 적용한다.

```sh
gh api --method POST repos/HyeokjaeChoi/PieCrust/rulesets --input .github/ruleset-main.json
```

[Renovate](https://github.com/apps/renovate)를 이 저장소에 설치하고, 저장소 설정에서 Dependabot 알림을 켠다. push protection은 2026-12-23에 이미 켜져 있었다.

## 라이선스

[MIT](LICENSE-MIT) 또는 [Apache-2.0](LICENSE-APACHE) 중에서 고른다.
