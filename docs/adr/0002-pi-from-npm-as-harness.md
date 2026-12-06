# 하네스는 npm 배포판 pi를 포크 없이 쓴다

하네스 후보는 pi와 opencode v2였다. upstream pi(`@earendil-works/pi-coding-agent`)를 npm에서 정확한 버전으로 고정해 설치하고 `pi --mode rpc`로 그대로 실행한다. 하네스 전체를 샌드박스에 넣기로 하면서(ADR 0001) opencode의 내장 권한 모델은 이점이 아니게 됐고, pi는 필요한 확장 지점이 모두 문서로 확인됐으며 RPC가 stdin/stdout만 써서 샌드박스 경계를 넘기 쉽다.

## Consequences

- 확장 API로 안 되는 것이 처음 나올 때 포크한다. 그때는 upstream 릴리스 태그 위에 패치 커밋을 rebase로 올리고 포크의 커밋 SHA로 고정한다.
- pi는 minor마다 breaking change가 있다. 버전 업그레이드는 Renovate가 주 1회 여는 PR로 확인하고 자동 병합하지 않는다. 보안 취약점 알림은 Dependabot이 맡는다.
- RPC에 JSON Schema가 없어 Rust 쪽 타입을 직접 쓴다.
