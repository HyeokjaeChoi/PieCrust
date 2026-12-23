# PieCrust

샌드박스 안에서 도는 코딩 에이전트에 터미널과 GUI 화면을 붙이는 프로젝트다. 무엇을 왜 만드는지는 [마스터플랜](docs/master-plan.md)에 있다.

**아직 만드는 중이다.** macOS에서 터미널 화면과 GUI로 에이전트와 대화할 수 있다. push, 정책 밖의 도메인, 호스트 명령을 승인하는 화면과 바뀐 내용을 보는 화면은 아직 없다. Linux와 Windows에서는 세션이 시작되지 않는다.

## 빌드

필요한 것: [rustup](https://rustup.rs), Node 24 이상, Bash(Windows는 Git Bash), [cargo-nextest](https://nexte.st).

```sh
rustup toolchain install                       # rust-toolchain.toml의 버전
cargo install --locked cargo-nextest@0.9.154
corepack enable; pnpm install --frozen-lockfile --prod   # 계약 테스트가 띄울 pi
git config core.hooksPath .githooks            # commit과 push 전에 게이트를 돌린다
scripts/gate.sh full
```

화면은 자기 옆에 있는 `piecrust-session`을 띄운다. `cargo run -p <화면>`은 그것을 빌드하지 않으므로 먼저 `cargo build --workspace`로 전부 빌드한다. 없으면 화면이 이 명령을 알려 준다.

`PATH`에서 Homebrew의 cargo가 앞에 있으면 `rust-toolchain.toml`은 조용히 무시된다. `gate.sh`는 고정한 버전을 직접 찾아 쓰고, 다르면 멈춘다.

| 명령 | 하는 일 |
|---|---|
| `scripts/gate.sh fast` | repo 규칙과 형식. commit 전에 돈다 |
| `scripts/gate.sh check` | 코드가 바뀌었으면 lint와 순수 crate의 테스트까지. 에이전트가 멈출 때 돈다 |
| `scripts/gate.sh full` | 전부. push 전과 CI에서 돈다 |

## 실행 (macOS)

Anthropic API key를 Keychain에 한 번 넣는다. 명령이 key를 묻는다.

```sh
security add-generic-password -s PieCrust -a anthropic-api-key -T "" -w
cargo build --workspace --release
cd <프로젝트 폴더>
<이 저장소>/target/release/piecrust        # 터미널
<이 저장소>/target/release/piecrust-gui    # 창
```

폴더에서 그냥 부르거나 경로를 주면 거기서 새 세션을 시작한다. `--resume`은 세션 목록을, `--resume <ID>`는 그 세션을 연다. 바이너리를 옮길 때는 옆의 `piecrust-session`과 `piecrust-inside`도 함께 옮긴다. 세션이 시작될 때 Keychain이 접근을 물을 수 있다.

화면을 닫아도 도는 작업은 끝까지 돈다. 쉬는 세션은 마지막 화면이 닫히면 끝나고, 에이전트가 띄운 서버도 그때 끝난다. 대화는 남아서 다시 열면 이어진다.

## 저장소 설정 (소유자)

`main`의 규칙은 [`.github/ruleset-main.json`](.github/ruleset-main.json)에 있다. `ci-required`가 PR에서 한 번 성공한 뒤에 적용한다.

```sh
gh api --method POST repos/HyeokjaeChoi/PieCrust/rulesets --input .github/ruleset-main.json
```

[Renovate](https://github.com/apps/renovate)를 이 저장소에 설치하고, 저장소 설정에서 Dependabot 알림을 켠다. push protection은 2026-12-23에 이미 켜져 있었다.

## 라이선스

[MIT](LICENSE-MIT) 또는 [Apache-2.0](LICENSE-APACHE) 중에서 고른다.
