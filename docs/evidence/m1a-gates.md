# M1a 게이트가 막는 것

2026-12-23에 쟀다. 게이트마다 하나씩 깨뜨린 draft PR을 열어 `ci-required`를 보았다. PR은 병합하지 않고 닫았고 `probe/m1a-*` branch는 지웠다.

`policy`가 아직 비어 있어서, 기준 branch에는 함수 하나와 테스트 열 개짜리 **가짜 `policy`**를 넣었다. 아래에서 "진짜 `policy`"라고 적은 것만 합친 뒤의 코드로 확인했고, 나머지는 게이트가 도는 방식을 증명한다.

## CI

| 넣은 것 | 기대 | `ci-required` | 막은 곳과 메시지 | 실행 |
|---|---|---|---|---|
| 없음 (기준) | 초록 | 초록 | | [51123794185](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51123794185) |
| `policy`의 `std::fs` | 빨강 | 빨강 | `rust` 세 OS: `use of a disallowed method` | [51124334440](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51124334440) |
| `policy`의 허용하지 않은 외부 crate | 빨강 | 빨강 | `rust` 세 OS: `arch-check: piecrust-policy -> itoa` | [51124334598](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51124334598) |
| 이름 규칙을 어긴 테스트 | 빨강 | 빨강 | `rust` 세 OS: `test names must start with` | [51124350292](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51124350292) |
| 필수 테스트의 삭제 (진짜 `policy`) | 빨강 | 빨강 | `rust` 세 OS: `required test is missing` | [51130593244](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51130593244) |
| 놓친 mutant (진짜 `policy`) | 빨강 | 빨강 | `mutation-critical`만. 나머지는 초록 | [51130573446](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51130573446) |
| 진짜 `policy`를 합친 PR | 초록 | 초록 | 모두 통과. `mutation-critical` 122초, 가장 느린 `rust`는 Windows 85초 | [51130525621](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51130525621) |
| 필수 테스트의 삭제 (가짜 `policy`) | 빨강 | 빨강 | `rust` 세 OS: `required test is missing` | [51124363451](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51124363451) |
| `unsafe` 한 줄 | 빨강 | 빨강 | `rust` 세 OS: `usage of an unsafe block` | [51124379029](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51124379029) |
| 놓친 mutant (가짜 `policy`) | 빨강 | 빨강 | `mutation-critical`만: `3 missed` | [51124393835](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51124393835) |
| 코드는 두고 테스트만 약하게 | 빨강 | 빨강 | `mutation-critical`만: `2 missed` | [51125621994](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51125621994) |
| `#[allow]` | 빨강 | 빨강 | `repo-rules`, `rust` | [51125661352](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51125661352) |
| 금지한 mock crate | 빨강 | 빨강 | `deps`: `explicitly banned`, `rust`: `arch-check` | [51125634561](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51125634561) |
| 취약점이 알려진 crate | 빨강 | 빨강 | `deps`: `RUSTSEC-2021-0003`, `rust`: `arch-check` | [51126163696](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51126163696) |
| 본문에 이슈 번호가 없음 | 빨강 | 빨강 | `repo-rules` | [51124513151](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51124513151) |
| 변경 감지 job의 실패 | 빨강 | 빨강 | `rust`와 `deps`가 건너뛰어졌지만 통과로 세지 않았다 | [51124525742](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51124525742) |
| 문서만 바꿈 | 초록 | 초록 | `rust`와 `deps`를 건너뛰었다 | [51124480679](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51124480679) |
| 게이트 파일을 바꾸고 목록에서도 뺌 | 초록과 경고 | 초록과 경고 | `Gate files changed` | [51124495970](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51124495970) |

일부러 깨뜨리지 않았는데 막힌 것도 둘 있다. actionlint가 `grep -q`의 경합을([51122790240](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51122790240)), zizmor가 commit이 아닌 tag 객체에 고정한 action을([51123283521](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51123283521)) 잡았다. 둘 다 고쳤다.

처음 만든 "테스트만 약하게" PR([51124410681](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51124410681))은 증거가 아니다. 남은 테스트가 mutant를 모두 잡았고 `rust`는 형식 때문에 빨갰다. 표의 것은 다시 만든 PR이다.

## 로컬

- 시험용 clone에서 형식을 어긴 commit은 `pre-commit`이, `std::fs`를 넣은 push는 `pre-push`가 막았다. 원격에 branch가 생기지 않았다.
- `.claude/hooks/`와 `scripts/`의 테스트 71개가 세 OS에서 통과했다. 금지 규칙마다 깨뜨린 예가 있다.
- Homebrew의 cargo 1.100.0이 `PATH`에서 앞에 있어도 `gate.sh`는 rustc, cargo, clippy 모두 1.100.1을 썼다. Windows의 Git Bash에서도 같다.

## 걸린 시간

| 무엇 | 시간 |
|---|---|
| `gate.sh full`, 가짜 `policy`, Apple silicon Mac, 첫 실행과 다음 실행 | 9.2초, 4.9초 |
| `gate.sh check`와 `gate.sh fast`, 같은 조건 | 0.8초, 0.3초 |
| `gate.sh full`, 작업 중이던 진짜 `policy`(테스트 81개), 첫 실행과 다음 실행 | 15.2초, 8.2초 |
| CI의 `gate.sh full`: Linux, macOS, Windows | 4초, 13초, 32초 |
| CI 전체, 기준 PR, cache 없음 | 100초 |
| `policy` 전체 mutation(126개, 놓친 것 0), 같은 Mac | 92초 |

진짜 `policy`의 숫자는 commit 전 사본으로 연습한 값이다. `arch-check.mjs`의 허용 목록에 `toml`과 `unicode-normalization`을 더해야 통과했다.

## 아직 증명하지 못한 것

- ruleset. 적용하지 않았으므로 지금은 빨간 PR도 병합할 수 있다.
- `advisories`. `main`에 들어가야 예약과 수동 실행이 된다. 이슈를 만드는 단계도 돌려 보지 못했다.
- Renovate. 설정 검사는 통과했지만 앱이 설치되지 않았다.
- 실제 Claude Code 세션 안의 hook. script에 입력을 직접 넣어 시험했다.
