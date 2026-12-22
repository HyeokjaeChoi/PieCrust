# M1b proxy가 실제로 하는 것

2026-12-23에 macOS(arm64) 한 대에서 쟀다. hyper 1.13.1, rustls 0.23.49(ring), pi 1.10.0의 기록. **Linux와 Windows에서는 돌리지 않았다.** PR을 열지 않아 CI가 돌지 않았다.

실제 네트워크와 실제 키는 쓰지 않았다. 바깥은 전부 이 기계의 가짜 서버다.

## 1. 적대적 HTTP

해석은 hyper가 한다. 아래는 믿은 것이 아니라 테스트가 고정한 결과다. hyper를 올려서 하나라도 달라지면 `crates/proxy/src/tests/hostile.rs`가 실패한다. "거부"는 모두 LLM 쪽으로 연결조차 열지 않았다는 뜻이다.

| 보낸 것 | 결과 | 까닭 |
|---|---|---|
| `Content-Length`와 `Transfer-Encoding`을 함께, 어느 순서로든 | 400 | hyper가 길이를 버리고 `Transfer-Encoding`만 남긴다. proxy는 `Transfer-Encoding`이 있으면 무엇이든 거부한다 |
| `Transfer-Encoding`의 변형: 대문자, `gzip, chunked`, 두 번, `identity`, `xchunked`, 이름 앞뒤의 공백, 접은 줄 | 400 | 위와 같다 |
| chunk 크기 넘침, chunk 확장 안의 줄바꿈, LF만 쓴 chunk | 400 | chunk는 읽지 않는다 |
| 길이 없음, 서로 다른 길이 둘, `5, 5`, `+5`, 16진수, 빈 값, 넘치는 수 | 400 | 숫자만으로 된 길이 하나만 받는다 |
| 같은 길이 둘, 앞에 붙인 0, 값 둘레의 공백 | 받는다 | hyper가 하나로 읽는다. 업스트림에는 proxy가 센 길이 하나만 간다 |
| 본문 뒤에 붙인 바이트, 두 번째 요청 | 읽지 않는다 | 연결 하나에 요청 하나. 응답은 하나이고 `connection: close`다 |
| 16 KiB를 넘는 head, 64개를 넘는 header | 431 | hyper의 한도 |
| 길이 33,554,433 | 413 | 본문을 읽기 전에 거부한다 |
| 정확히 32 MiB인 본문 | 받는다 | 업스트림에는 뜻이 같은 짧은 본문이 간다 |
| **LF만으로 끝낸 줄** | **받는다** | hyper가 줄 끝으로 읽는다. header 값에 LF를 넣어 `x-api-key`를 하나 더 만들면 둘이 되어 401이다 |
| target 끝의 `#x` | 받는다 | hyper가 버린다. 업스트림 target은 상수다 |
| head를 빈 줄로 일찍 끝냄 | 401 | token이 head 밖으로 밀린다 |
| CR만 쓴 줄, 접은 줄, NUL, 이름 안의 공백과 비ASCII, colon 없는 줄, 깨진 요청 줄, `HTTP/1.2`, `HTTP/2.0`, `HTTP/0.9`, TLS handshake의 첫 바이트 | 400 | hyper |
| HTTP/2의 여는 말 | 응답 없이 닫는다 | hyper |
| HTTP/1.0 | `Host`가 있으면 받고 없으면 403 | |
| head를 끝내지 않는 클라이언트 | 10초 뒤 닫는다. 응답이 없거나 408 | |
| 본문을 끝내지 않는 클라이언트 | 60초 뒤 408 | |
| 길이보다 먼저 끝난 본문 | 400 | |
| 129번째 동시 연결 | 운영체제의 대기열에서 기다린다 | 자리가 나기 전에는 accept하지 않는다 |
| 동시에 읽는 본문의 합이 64 MiB를 넘음 | 앞의 것이 끝날 때까지 읽지 않는다 | |
| 거부된 뒤에도 본문을 계속 보냄 | 응답이 온전히 도착한다 | 닫기 전에 보내기를 끝내고 10초까지 읽어 버린다. 그러지 않으면 연결이 reset되고 이 기계에서는 쓰기가 `EPIPE`로 실패했다 |

마지막 줄은 hyper가 해 주지 않는다. hyper는 응답하자마자 닫는다. 그래서 socket을 hyper에게서 돌려받아 직접 닫는다.

## 2. 도구가 `CONNECT`에서 인증하는 방식

`HTTPS_PROXY`와 `https_proxy`를 `http://piecrust:<token>@127.0.0.1:<port>`로 주고 두 가지를 보았다. 첫째, 407과 403만 답하는 listener에 도구가 보낸 head. 둘째, 가짜 바깥을 붙인 실제 proxy를 지나 이 기계의 TLS 서버에 닿는지. 홈은 빈 디렉터리, token은 표식 값이다.

| 도구 | `HTTPS_PROXY`를 읽나 | token을 보내는 때 | 실제 proxy를 지나서 |
|---|---|---|---|
| curl 8.7.1 | 예 | 첫 `CONNECT`. `--proxy-anyauth`면 407 뒤 | 본문을 받았다 |
| git 2.54.0 | 예 | **407 뒤.** 첫 `CONNECT`에는 없다 | 서버가 요청을 받았다 |
| cargo 1.100.1 | 예 | 첫 `CONNECT` | 서버가 요청을 받았다 |
| npm 11.19.1 | 예 | 첫 `CONNECT` | 서버가 요청을 받았다 |
| pnpm 12.21.0 | 예 | 첫 `CONNECT`. 실패하면 간격을 두고 다시 한다 | head만 보았다 |
| Node 24.22.1의 `fetch`, `NODE_USE_ENV_PROXY=1` | 예 | 첫 `CONNECT`. `Host`에 port가 없고 `connection: close`를 붙인다 | 본문을 받았다 |
| Node 24.22.1의 `https`, `NODE_USE_ENV_PROXY=1` | 예 | 첫 `CONNECT` | 본문을 받았다 |
| Python 3.9.6의 urllib, pip 21.2.4 | 예 | 첫 `CONNECT`. HTTP/1.0이고 `Host`가 없다 | tunnel이 열렸다. 그 뒤 Python이 시험용 인증서를 거부했다 |
| Ruby 2.6.10의 net/http | 예 | 첫 `CONNECT` | tunnel이 열렸다. 그 뒤 Ruby가 시험용 인증서를 거부했다 |
| **Node 24.22.1, `NODE_USE_ENV_PROXY` 없이** | **아니오** | 보내지 않는다. 호스트로 직접 연결하려 한다 | 샌드박스가 막아야 한다 |

여기서 나온 것:

- 407에는 `Proxy-Authenticate: Basic realm="piecrust"`가 있어야 한다. 없으면 git이 token을 보내지 않는다.
- `CONNECT`의 `Host`는 없어도 되고, port가 빠져도 된다. 대상은 요청 줄에서만 읽는다.
- **`HTTPS_PROXY`를 읽지 않는 프로그램은 token을 보내지 않고 proxy에 오지도 않는다.** 위의 Node가 그렇고, 이 기계에 없어서 재지 못한 Go, Java, Deno, Bun, wget은 모른다. ssh와 직접 여는 socket은 처음부터 이 길을 쓸 수 없다. 그런 연결은 샌드박스가 막는다.
- 도구가 보낸 head는 `cp07_tunnel_asked_for_as_a_tool_does_it_is_refused`에 그대로 들어 있다.

## 3. 실제 API 없이는 확인하지 못한 것

| 무엇 | 확인한 데까지 | 남은 것 |
|---|---|---|
| prompt cache | pi 1.10.0이 쓴 본문을 다시 쓰면 바이트가 같다. key 순서, 숫자 표기, escape가 `JSON.stringify`와 같다(`cp06_body_as_pi_writes_it_is_changed_on_the_way`) | cache 토큰이 직접 연결과 같은지. 마스터플랜의 S5이고 소유자의 키가 필요하다 |
| header | 업스트림에는 `host`, `content-length`, `content-type`, `accept`, `accept-encoding: identity`, `user-agent: piecrust`, `anthropic-version`, 허용된 `anthropic-beta`, `x-api-key`만 간다 | pi가 보내던 `user-agent`와 `x-stainless-*`가 없어도 API가 똑같이 답하는지 |
| stream | 가짜 서버가 보낸 조각이 끝을 기다리지 않고 pi에 닿는다. pi가 떠나면 업스트림 연결이 닫힌다 | 실제 API의 긴 stream과 ping |
| 압축 | `identity`만 청한다. 그래도 압축된 응답이 오면 502로 바꾼다 | 실제 API가 `identity`를 지키는지 |
| 키 | 가짜 서버가 `x-api-key`로 받은 값이 준 키와 같다 | 실제 키가 받아들여지는지 |
| 인증서 | 이름이 다르거나 모르는 CA가 서명한 서버에는 키를 보내지 않는다 | webpki-roots의 목록으로 실제 LLM host가 검증되는지 |
| 이름 풀이 | proxy가 resolver에 넘기는 이름은 점으로 끝난다 | 운영체제의 resolver가 그런 이름에 search list를 붙이지 않는지. 표준은 그렇다 |
| OS | macOS | Linux, Windows |

## 4. 소유자가 정할 것

- **ring.** rustls 0.23.49는 ring provider를 deprecated로 표시한다. 양자내성 키 교환이 없어서다. aws-lc-rs로 바꾸면 C 빌드와 라이선스 예외가 는다. 지금은 ring이고 그 자리에 `#[expect(deprecated)]`가 있다.
- **webpki-roots.** OS의 신뢰 저장소를 읽지 않는다. TLS를 가로채는 회사 proxy 뒤에서는 LLM 연결이 실패한다.
- **게이트 파일.** `deny.toml`에 ring, rustls-webpki, untrusted, subtle, webpki-roots의 라이선스 예외를 crate별로 넣었다. 두 `clippy.toml`의 `tokio::process::Command::new` 항목에 `allow-invalid`를 붙였다. tokio의 `process` 기능을 켜지 않으면 그 경로가 없어 clippy가 경고하기 때문이다. `scripts/arch-check.mjs`에는 proxy의 의존성과, `fake-outside` 기능을 dev-dependency 밖에서 켜지 못하게 하는 규칙을 넣었다.
