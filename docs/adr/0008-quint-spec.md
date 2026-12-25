# 승인 규약은 Quint로 명세하고 TLC로 검사한 뒤 Rust에 재생한다

승인 상태기계는 틀리면 비신뢰 코드가 밖에서 행동하는 곳이다. 규약을 Quint로 쓰고, TLC로 정한 범위의 모든 상태를 검사하고, 명세가 만든 실행 순서를 실제 Rust `step`에 재생해 상태와 effect를 비교한다. 시험에서 명세에 심은 버그 7개와 Rust에 심은 버그 5개를 모두 잡았다([기록](../evidence/m0-s6-quint.md)).

- **PR**: 요청 2, 대기 상한 2, UI 2, 충돌 1. 약 2만 상태이고 몇 초 걸린다. 명세가 바뀔 때와 매주 한 번은 요청 3으로 넓힌다.
- **재생**: 이름 붙인 순서 10개와 임의 순서 10개를 저장소에 커밋한다. 그래서 `cargo test`와 mutation test에 Quint나 Java가 필요 없다. CI는 임의 순서 1,000개를 더 만들어 재생한다.

## Considered Options

- **Apalache**: Quint의 기본 검사기지만 이 명세에서는 심은 버그 대부분에서 시간이 초과됐다.
- **quint-connect**: Rust 1.100.1에서 돌지만 이름 붙인 순서와 커밋한 파일을 재생하지 못한다. 약 140줄의 테스트로 대신한다.
- **TLA+와 Stateright**: 소유자가 Quint를 골랐다.

## Consequences

- 완전한 검사는 명세에만, 정한 범위 안에서만 적용된다. Rust는 재생한 순서와 property test, mutation test로 확인한다.
- Quint는 실행할 때 도구를 내려받고 digest를 확인하지 않는다. 우리 스크립트가 SHA-256으로 고정해 먼저 받는다.
- 명세를 쓴 맥락과 다른 에이전트가 `piecrust-policy`의 상태기계를 쓴다. 시험용 Rust 코드는 옮겨 쓰지 않는다.

## 검사

- Rust `step`이 커밋한 순서에서 명세와 같다: `cp02_step_differs_from_the_specification_on_a_recorded_run`
- 검사 없음: TLC로 모든 상태를 보는 것, 임의 순서 1,000개. `cpNN_` 시험이 아니라 CI의 `spec` job과 `model-deep.yml`이 `scripts/spec-check.sh`, `scripts/spec-traces.mjs`로 한다.
- 검사 없음: 명세를 쓴 에이전트와 코드를 쓴 에이전트가 다른 것. 기록으로만 남는다.
