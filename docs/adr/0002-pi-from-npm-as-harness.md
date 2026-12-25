# 하네스는 npm 배포판 pi를 포크 없이 쓴다

하네스 후보는 pi, opencode v2, goose, oi-kit(goose의 루프를 떼어 낸 Rust crate)이었다. upstream pi(`@earendil-works/pi-coding-agent`)를 npm에서 정확한 버전으로 고정해 설치하고 `pi --mode rpc`로 그대로 실행한다. 하네스 전체를 샌드박스에 넣기로 하면서(ADR 0001) opencode의 내장 권한 모델은 이점이 아니게 됐고, pi는 필요한 확장 지점이 모두 문서로 확인됐으며 RPC가 stdin/stdout만 써서 샌드박스 경계를 넘기 쉽다. goose는 루프 단계를 바꾸려면 재빌드해야 해서, oi-kit은 알파이고 세션 저장과 코딩 도구를 직접 만들어야 해서 고르지 않았다. pi가 샌드박스 안에서 돌지 않으면 goose를 같은 방법으로 시험한다.

## Consequences

- 확장 API로 안 되는 것이 나오면 다음 순서로 올라간다. 포크는 마지막이다.
  1. pi SDK(`createAgentSession()`) 위에 얇은 Node 호스트를 만든다. UI와의 프로토콜을 직접 정의할 수 있다.
  2. 그 호스트에서 `pi-agent-core`에 PieCrust의 루프를 얹는다. 세션, compaction, retry, 확장 실행 환경을 다시 만들어야 한다.
  3. 포크한다. upstream 릴리스 태그 위에 패치 커밋을 rebase로 올리고 포크의 커밋 SHA로 고정한다.
- npm 버전 고정만으로는 간접 의존성이 고정되지 않으므로 lockfile을 커밋한다.
- pi RPC를 아는 Rust 모듈은 하나로 제한한다. 정책, 승인 기록, UI 상태는 pi 타입을 쓰지 않는다.
- pi의 확장 API와 SDK는 minor 릴리스에서도 자주 깨진다. RPC 타입은 1.0.0부터 1.11.0까지 바뀌지 않았지만 호환성 약속은 없다. 버전 업그레이드는 Renovate가 주 1회 여는 PR로 확인하고 자동 병합하지 않는다. 보안 취약점 알림은 Dependabot이 맡는다.
- RPC에 JSON Schema가 없어 Rust 쪽 타입을 직접 쓴다.

## 검사

- 설치한 pi를 `--mode rpc`로 띄워 그 말을 읽는다: `cp09_real_pi_says_something_we_do_not_understand`
- 검사 없음: 정확한 버전 고정, lockfile, 포크하지 않기, 업그레이드 순서. 설치와 Renovate 설정의 일이라 시험이 없다.
- 검사 없음: pi RPC를 아는 Rust 모듈이 하나라는 것. crate 사이의 의존은 `scripts/arch-check.mjs`가 보지만 pi의 형태를 다른 곳에서 손으로 다시 쓰는 것은 보지 않는다.
