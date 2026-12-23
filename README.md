# PieCrust

샌드박스 안에서 도는 코딩 에이전트에 터미널과 GUI 화면을 붙이는 프로젝트다. 무엇을 왜 만드는지는 [마스터플랜](docs/master-plan.md)에 있다.

**아직 쓸 수 있는 것은 없다.** 샌드박스 안에서 pi를 돌리는 세션 프로세스와, 화면이 거기 붙고 떨어지는 길까지 macOS에서 된다. 화면은 아직 없다.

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

## 저장소 설정 (소유자)

`main`의 규칙은 [`.github/ruleset-main.json`](.github/ruleset-main.json)에 있다. `ci-required`가 PR에서 한 번 성공한 뒤에 적용한다.

```sh
gh api --method POST repos/HyeokjaeChoi/PieCrust/rulesets --input .github/ruleset-main.json
```

[Renovate](https://github.com/apps/renovate)를 이 저장소에 설치하고, 저장소 설정에서 Dependabot 알림을 켠다. push protection은 2026-12-23에 이미 켜져 있었다.

## 라이선스

[MIT](LICENSE-MIT) 또는 [Apache-2.0](LICENSE-APACHE) 중에서 고른다.
