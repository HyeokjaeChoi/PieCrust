# M3 push, fetch, 도메인 승인이 실제로 하는 것

2026-12-23과 24일에 macOS(arm64) 한 대에서 돌렸다. git 2.54.0, pi 1.10.0. **샌드박스 안의 평범한 `git fetch`와 `git push`가 proxy를 지나고, push는 사람이 승인할 때까지 기다렸다가 한 번 나간다.** 안쪽에서는 token이 보이지 않는다.

서버는 이 기계에서 도는 `git http-backend`이고 그 앞에 가짜 TLS가 있다. **실제 GitHub, 실제 token, 실제 Keychain은 쓰지 않았다.** GitHub가 붙잡아 둔 push를 받는다는 것은 [S4](m0-s4-approvals-push-llm.md)에서 보았다.

코드는 `crates/proxy/src/git*`, `crates/proxy/src/tunnel.rs`, `crates/boundary/src/approvals.rs`에 있다. 판정은 모두 `policy::{git, push, approval}`의 순수 함수다.

## 1. UI와 주고받는 것

`protocol::approval`의 타입이고(protocol 3) git이나 proxy의 타입은 하나도 없다. 글은 모두 그대로 그려도 된다. 각 사건에 UI가 할 일은 그 모듈의 머리에 한 번만 적었다.

UI는 `piecrust-client`의 `Update::Approval(사건)`으로 듣고 `Command::Answer { id, unknown, answer }`로 답한다. 연결마다 따로 붙으므로, 다시 붙은 UI는 세션 전체를 받은 바로 뒤에 "결과 알 수 없음"의 목록과 지금 질문을 새로 받는다. **client는 지금 보이는 세션의 질문에 대한 답만, 그 질문을 가져온 연결로만 보낸다.** 연결이 끊기면 답을 다시 보내지 않고, 질문이 다시 오면 다시 답해야 한다. 세션을 열라고 한 뒤 다 열리기 전에 한 답은 같은 세션을 다시 열었어도 버린다.

요청 ID에는 세션의 ID가 들어 있다. 번호는 세션마다 1부터 세므로 두 세션의 첫 질문은 번호가 같다. protocol 2에는 세션이 없었고, 세션 A의 질문에 한 "예"가 막 열린 세션 B의 첫 질문을 승인했다. 보안 검토가 찾았고 전체 길에서 재현했다(`cp01_yes_to_one_session_sends_the_push_of_another`). 이제 client와 세션 프로세스가 따로 확인하므로 한쪽이나 UI가 틀려도 지나가지 않는다.

**세션 프로세스는 화면을 모른다.** 기다리는 바로 그 질문의 ID와 `unknown`이 맞으면 붙어 있는 어느 연결의 답이든 센다. 사람이 그것을 보았는지, `hold`만큼 보였는지는 UI와 client에 달려 있다. 세션 목록의 `SessionEntry.approvals`는 답을 기다리는 요청의 수다.

세션 프로세스 안에서는 `Handle::approvals().attach()`가 연결 하나를 뜻하는 `Ui`를 준다. `Approvals::abort()`는 기다리는 모든 요청을 끝내고 돌아온다. `Handle::abort()`가 pi를 멈추기 전에 이것부터 부른다.

| 사건 | 든 것 |
|---|---|
| `Unknown` | 했거나 했을지 모르는데 결과를 모르는 행동의 목록. 붙었을 때 있으면 맨 먼저 온다 |
| `Asked` | 질문 하나. 화면에는 한 번에 하나만 있고, 새 질문이 앞의 것을 대신한다 |
| `Approved`, `Ended` | 요청 ID, 끝난 까닭 |
| `TooLate` | 중단했지만 이미 시작했다. `Ended`가 뒤에 온다 |
| `NotCounted` | 승인이 효력이 없었다. 디스크에 적을 수 없기 때문이다 |
| `CannotRecord`, `Records` | 디스크에 적을 수 없는 까닭, 다시 적을 수 있음 |
| `Over` | 이 세션에서는 더 승인할 수 없다. 질문을 화면에서 지운다 |

| 질문의 필드 | 뜻 |
|---|---|
| `id` | 세션의 ID와 번호 둘. 답에 그대로 돌려준다. 번호만으로 만들지 않는다 |
| `what` | push면 저장소, branch, 이전 SHA(새 branch면 없음), 새 SHA, 올리는 크기. 도메인이면 host |
| `warnings` | 고정 문구. 계획 2.7절의 문장이다 |
| `unknown` | 결과를 모르는 행동의 수. 화면에 적고 답에 그대로 돌려준다. 다르면 승인이 효력이 없다 |
| `unanswered` | 바로 앞 질문이 답 없이 끝났으면 그 까닭 |
| `hold` | 이만큼은 승인 키를 버린다 |

끝난 까닭은 `Refused`, `Expired`, `Aborted`, `Left`(요청한 쪽이 떠남), `NotRecorded`, `Done`, `Failed(이유)`, `Unknown`이다.

읽지 않는 UI는 사건 64개가 밀리면 끊는다. 멈춘 UI도 끊는다([M2a](m2a-attach.md) 2절). 다시 붙으면 지금 질문을 새로 받는다. UI가 없는 동안 요청이 어떻게 끝났는지는 다시 알리지 않는다.

UI 없이 도는 `piecrust-session`의 한 차례(`one_turn`)는 UI가 붙을 때까지 모든 질문을 거부하고 무엇을 거부했는지 적는다.

## 2. 순서

push를 묻기 전에 세션의 commit을 사용자의 저장소로 꺼낸다. 그래서 질문이 화면에 있을 때 `git show <새 SHA>`가 된다. 꺼낸 결과는 차례가 끝났을 때와 같은 알림으로 한 번 보인다. 꺼낸 뒤에도 그 commit이 사용자의 저장소에 없으면(꺼내기가 실패했거나, branch에 없는 commit을 push했거나) 묻기는 하되 그 사실을 `warnings`에 더한다. 그동안 도메인 질문은 기다리지 않고, 중단하면 묻지 않고 거부한다.

승인 기록은 세션마다 하나다(`sessions/<ID>/approvals`). 같은 세션의 다음 프로세스만 읽으므로 "결과 알 수 없음"도 그 세션에서만 보인다. 샌드박스가 닿는 곳에 있는 기록이면 세션이 시작을 거부한다.

의도가 디스크에 있기 전에는 push가 나가지 않고, 결과가 디스크에 있기 전에는 아무도 결과를 듣지 못한다. 테스트는 기록 파일의 잠금을 쥐고 있거나 가짜 GitHub를 붙잡아 두고 그 사이를 본다.

세션 프로세스를 `kill -9`한 지점마다, 그다음 프로세스가 하는 것:

| 죽은 때 | 서버의 branch | 다음 프로세스 |
|---|---|---|
| 묻는 동안 | 그대로 | 아무 말이 없다. 같은 push를 새로 물을 수 있다 |
| 승인했고 의도를 적는 중 | 그대로 | 위와 같다. 의도가 이미 적혔으면 보내지 않았어도 "결과 알 수 없음"이다 |
| GitHub가 받았고 답하지 않았다 | 바뀐다 | "결과 알 수 없음"으로 알린다. 다시 보내지 않는다 |
| GitHub가 답했고 결과를 적는 중 | 바뀐다 | 위와 같다 |
| 끝난 뒤 | 바뀐다 | 아무 말이 없다 |

디스크가 찬 때(파일 크기 제한으로 흉내 냈다):

| 모자란 곳 | 결과 |
|---|---|
| 의도를 적을 자리 | 보내지 않는다. git은 "could not record the approval"을 본다 |
| 결과를 적을 자리 | 이미 나갔으므로 "결과 알 수 없음"이다. 다음 프로세스도 그렇게 말한다 |
| 둘 다, 고치지 못함 | 까닭을 모든 UI에 알리고, 그 뒤의 승인은 `NotCounted`다 |

GitHub의 답에서 "거절"로 세는 것은 `ng` 한 줄과 상태 401, 403, 404뿐이다. 이 셋은 GitHub가 push를 받기 전에 token과 저장소를 보고 하는 말이다. 실제 GitHub에서 확인하지는 않았다. 408이나 429처럼 다른 4xx는 이미 시작한 뒤에도, 중간의 다른 서버에서도 올 수 있어서 "결과 알 수 없음"이다.

client가 떠나거나 사용자가 중단하면, 승인이 디스크로 가는 중이었어도 나가지 않는다. 이미 나간 push는 어느 쪽으로도 멈추지 않고 결과까지 적는다.

요청을 수행하던 코드가 버그로 죽으면(panic) 그 세션의 승인을 모두 끝낸다. 했는지 알 수 없기 때문이고, 다음 프로세스가 그렇게 말한다. 그 뒤에 붙는 UI는 사건 없이 끝난다.

## 3. 자격 증명

token은 proxy의 `SecretString`에만 있고, 저장소 목록에 든 저장소로 가는 요청에만 붙는다. `Start::git_token`은 값이 아니라 읽는 함수다. 정책이 받아들인 첫 fetch나 push가 올 때 한 번 부르고, git을 쓰지 않는 세션은 부르지 않는다. 제품은 Keychain의 서비스 `PieCrust`, 계정 `github-token`에서 읽는다. 항목이 없거나 읽기를 거절당하면 그 세션에서는 git의 요청을 모두 거부하고 까닭을 말한다. 다시 묻지 않는 까닭은, 안의 코드가 허락할 때까지 Keychain의 창을 띄울 수 있기 때문이다. 거부하는 글은 새 세션이 다시 묻는다고 말한다.

안쪽의 git은 홈의 `.gitconfig`에서 proxy의 주소와 세션 token을 읽는다. 저장소의 `origin`은 `https://github.com/...` 그대로다. 다만 안에서 `git remote -v`는 바뀐 주소를 보인다.

샌드박스로 들어가는 descriptor는 0, 1, 2와 감시자의 3뿐이다. std가 연 것에는 상속하지 않는다는 표시가 있지만 라이브러리가 표시 없이 열 수 있다. 그래서 프로그램을 띄우기 직전에 4번부터 한도까지 표시한다(`cp04_descriptor_that_a_library_opened_is_inherited`). 세션 프로세스를 띄운 쪽이 열어 둔 것은 한도보다 큰 번호일 수 있어서, 시작하자마자 번호와 상관없이 표시한다(`cp04_descriptor_without_a_mark_is_inherited`). 다른 thread가 막 열어 아직 표시하지 않은 것도 이렇게 막힌다. 안쪽이 아니라 바깥에서 돌리는 git에는 하지 않는다.

표식 token을 심고 기다리는 동안과 끝난 뒤에 찾은 곳: 세션, 워크스페이스, 상태 디렉터리의 모든 파일, 모든 프로세스의 인수와 환경, 안쪽의 `env`와 git의 출력, 질문과 사건의 글. 없다. 부호화한 값도 없다. proxy와 boundary는 log를 쓰지 않는다. 같은 검색이 세션 token은 찾고, 서버에는 요청마다 표식이 도착했다.

## 4. 기다리는 동안의 pack

이름이 없는 파일이다. 만들자마자 지우므로 닫히거나 프로세스가 죽으면 사라진다. 성공, 거부, 만료, 중단, client가 떠남, 세션 종료, `kill -9` 뒤에 모두 0개다. 상태 디렉터리에 만들므로 샌드박스가 닿지 않는다.

| 한도 | 값 |
|---|---|
| pack 하나 | 2 GiB |
| 저장된 pack | 2개. 셋째는 바로 거부 |
| 기다리는 요청 | 16개, 종류를 가리지 않고. 다음 것은 거부 |
| 답을 기다리는 시간 | 30분 |
| push에 대한 질문 사이 | 5초. 안쪽이 push를 넣고 빼서 화면을 채우지 못한다 |
| push를 다 받는 시간 | 10분 |
| GitHub의 침묵 | 300초. 보내는 중에도, 답을 기다릴 때도 |
| git의 동시 요청 | 16개. LLM과 자리를 나누지 않는다 |

push 둘이 기다리고 git의 자리가 모두 차도 LLM 요청은 지난다. descriptor가 떨어진 listener의 테스트도 그대로 통과한다.

## 5. git 사용자가 보는 말

거부한 push는 HTTP 200에 `ng`로, 거부한 fetch는 `ERR` packet으로 답해서 git이 까닭을 보여 준다. 첫 요청의 거부는 `remote: PieCrust: ...`로 보인다.

| 한 일 | git이 보이는 까닭 |
|---|---|
| push를 했다 | `this push waits for your approval` |
| 거부, 만료, 중단 | `the user refused it`, `nobody answered in time`, `the work was stopped before the user approved it` |
| 목록 밖 저장소 | `the policy of this session does not list <이름>` |
| tag, 삭제, branch 여럿 | `only branches are pushed`, `branches are not deleted from here`, `push one branch at a time` |
| shallow clone에서 push | `run git fetch --unshallow first` |
| commit ID만 주는 fetch | `GitHub listed no branch or tag at <ID>; fetch a branch or tag by name` |
| git LFS | `git LFS is not forwarded; the user can fetch and push its files outside this session` |
| 보냈고 답을 못 들었다 | `the result is unknown; look at the branch on GitHub before you push again` |

fetch에서 안 되는 것은 계획 2.7절 그대로다: commit ID만 주는 fetch, 주로 shallow인 고정 submodule의 일부, partial clone.

git LFS는 JSON으로 답한 까닭만 보이고 다른 답이면 접근 권한이 없다고만 한다([소스](https://github.com/git-lfs/git-lfs/blob/main/lfshttp/errors.go)). 그래서 LFS의 경로만 JSON으로 거부한다. 이 기계에는 git LFS가 없어서 답의 모양만 테스트했다. 세션의 git에는 사용자의 filter가 없다. 그래서 LFS 저장소에서는 이렇게 된다(LFS 대신 같은 자리의 가짜 filter로 돌려 보았다). 이미 받은 큰 파일은 그대로 보인다. 고치거나 더한 큰 파일은 보통 파일로 commit된다. 안의 git이 꺼낸 파일은 워크스페이스에서 포인터가 된다. 추적하는 `.gitattributes`에 `filter=lfs`가 있으면 세션이 시작할 때 알린다.

## 6. 도메인

정책에 없는 host는 연결을 붙잡고 묻는다. 이름을 풀거나 접속하는 것은 승인한 뒤다. 같은 host를 기다리는 연결은 질문 하나를 나눠 쓰고, 처음 물은 연결이 떠나도 답은 남는다. 거부는 세션이 끝날 때까지 간다. 만료나 중단은 결정이 아니라서 다시 물을 수 있다.

`github.com`과 그 아래의 host에는 "샌드박스 안의 코드가 자기 token으로 여기에 push할 수 있다"는 문구가 붙는다. 이 문구와, 2절의 "이 commit은 사용자의 저장소에 없어서…"는 새로 지었고 소유자가 아직 보지 않았다.

## 7. 막지 못하는 것

- **commit과 상관없는 object를 거부하지 않는다(v1의 결정).** 원격은 push를 거부한 뒤에도 갖고 있을 수 있다. 질문에는 크기와 고정 문구가 있을 뿐이다.
- pack의 checksum이 맞아도 pack이 하나라는 증거는 아니다. 뒤에 다른 pack을 붙이고 checksum을 맞출 수 있다. 크기에는 들어간다.
- 강제 push는 보통 push와 같아 보인다.
- 승인한 push는 새 commit이 pack에 없어도 나간다. 서버가 그 object를 이웃 저장소와 나눠 갖고 있으면 branch가 그 commit을 가리킬 수 있다.
- fetch의 `have` 줄로 서버가 어떤 ID를 아는지 알아낼 수 있다.
- 승인한 host를 거쳐 다른 곳으로 가는 것(domain fronting)과, 자기 token으로 그 host에 push하는 것.
- 요청 뒤에 바이트를 더 남기고 떠나는 client는 떠난 것이 만료 때까지 보이지 않을 수 있다. 그동안 승인하면 나간다.
- 시작하기 직전에 client가 떠난 push는 나간다. 어느 순간에는 시작해야 한다.
- 세션을 끝내면 나가던 push도 끊는다. 다음 프로세스는 결과를 모른다고 말한다.
- 디스크를 4 GiB까지 쓴다. 파일을 만들고 이름을 지우기 전에 죽으면 빈 파일이 하나 남는다.
- 거부한 push는 나머지를 읽는 동안, 읽지 않는 fetch client는 떠날 때까지 git의 자리를 차지한다. LLM과 도구의 tunnel은 다른 자리를 쓴다.
- 화면이 질문을 그렸는지, `hold`를 지켰는지는 여기서 알 수 없다.

## 8. 계획과 다른 것

계획은 `Content-Length`와 `Transfer-Encoding`이 함께 있는 요청을 거부하라고 했다. hyper 1.13.1이 길이를 먼저 버려서 proxy에는 보이지 않는다. git의 큰 push는 `chunked`이므로 LLM 요청처럼 모두 거부할 수도 없다. 대신 `chunked` 하나만 받고, 본문은 한 번만 풀고, GitHub로 가는 요청은 길이까지 새로 만든다. 두 가지로 읽힐 수 있는 것이 밖으로 나가지 않는다. 계획의 문장을 이에 맞게 고쳤다.

## 9. 보지 않은 것

- GitHub를 상대로 이 코드를 돌리지 않았다. 소유자의 token과 시험 저장소가 필요하다.
- Keychain에서 token 읽기는 컴파일만 했다.
- 실제 Secret Service에서 token을 읽는 전체 길. 시험은 흉내 낸 `secret-tool`을 쓴다. 실제 `secret-tool`이 항목이 있을 때, 없을 때, 잠겼을 때, 서비스가 없을 때 하는 답은 Ubuntu 26.04에서 따로 보았고 흉내와 같다. push의 전체 길은 Ubuntu 26.04와 WSL2의 CI에서도 돌았다. git은 배포판의 것과 2.34.1이다. Windows의 네이티브 빌드는 시작을 거부한다.
- 2 GiB인 pack을 실제로 보내지 않았다. 한도의 판정은 순수 함수의 테스트가 본다.

## 10. 손으로 심은 버그

proxy와 boundary에서는 mutation을 돌리지 않는다. 바꾼 코드가 이 기계에서 실제로 돌기 때문이다. 대신 고른 버그를 하나씩 심고 테스트가 실패하는지 보았다.

| 심은 곳 | 수 | 결과 |
|---|---|---|
| proxy: 저장, 순서, 시간과 크기의 한도, header, 본문의 두 해석, 침묵하는 GitHub | 26 | 모두 잡혔다 |
| 승인을 수행하는 쪽: 기록 전에 보내기, 기록 전에 알리기, 떠난 client, 중단, 알 수 없음, UI, host | 33 | 32개가 잡혔다. 남은 하나(같은 고장을 거듭 알리기)는 테스트가 가끔 놓쳤다. 테스트를 고친 뒤 6번 모두 잡혔다 |
| 다른 세션에 한 답: 세션 프로세스가 세션을 보지 않음, client가 보지 않음, 여는 동안에 한 답을 셈 | 3 | 모두 잡혔다 |
| 멈춘 UI: 끊지 않음, 쓰는 동안에는 재지 않음, 끝난 세션을 말없이 다시 띄움, 죽은 세션을 끝난 세션으로 봄 | 4 | 모두 잡혔다 |
| descriptor: 낮춘 한도까지만 표시함 | 1 | 잡혔다 |
| UI와 전체 길: 꺼내지 않고 묻기, 꺼낸 것을 알리지 않기, 샌드박스가 닿는 승인 기록, 정책보다 먼저 token 읽기 | 4 | 모두 잡혔다 |

전체 길은 실제 pi, 실제 git, 실제 세션 프로세스와 UI의 client로 돈다. 에이전트가 commit하고 push하면 질문이 오고, UI가 떠난 뒤 다른 UI가 승인하면 서버에 한 번 도착한다. GitHub가 받고 답하지 않은 동안 세션 프로세스를 `kill -9`하면 다시 연 세션이 "결과 알 수 없음"으로 시작하고 push를 되풀이하지 않는다.

`policy`에서 이 브랜치가 바꾼 줄의 mutant는 39개이고 31개가 잡혔다. 8개는 컴파일되지 않는다.
