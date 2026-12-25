# Rust 1.100.1을 작업공간 전체에 쓴다

rune은 1.99.1을 고정했지만 1.100.1을 쓴다. macOS, Linux, Windows의 CI에서 창, headless 테스트, clippy, release 빌드가 두 버전 모두 통과했다([기록](../evidence/m0-s2-rune-toolchain.md)). 1.100.1에서는 갓 배포된 crate를 막는 Cargo의 `global-min-publish-age`가 동작하고, 1.99.1에는 aarch64의 `opt-level = 1`에서 안전한 코드를 잘못 컴파일하는 문제가 있다.

## Consequences

- upstream이 시험하는 버전과 다르다. rune을 올릴 때마다 세 OS에서 다시 확인한다.
- `rust-toolchain.toml`도 `rustup run`도 Homebrew의 Rust가 `PATH` 앞에 있으면 고정을 보장하지 않는다. 스크립트는 고정한 toolchain의 `bin`을 `PATH` 맨 앞에 두고 버전을 확인한다.

## 검사

- 검사 없음: Rust 1.100.1을 쓰는 것. `cpNN_` 시험이 없다. `scripts/toolchain.sh`가 `rust-toolchain.toml`의 버전으로 도는지만 확인하고, 그 값이 1.100.1인지는 보지 않는다.
