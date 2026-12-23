# M1b proxy가 실제로 하는 것

2026-12-23에 macOS(arm64) 한 대에서 쟀다. hyper 1.13.1, rustls 0.23.49(ring), pi 1.10.0의 기록. Linux(ubuntu-26.04)와 Windows(windows-2025)에서는 CI로 테스트만 돌렸다. 도구를 재는 일은 하지 않았다.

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
| head를 끝내지 않는 클라이언트 | 3초 뒤 닫는다. 응답이 없거나 408 | |
| 본문을 끝내지 않는 클라이언트 | 60초 뒤 408 | |
| 길이보다 먼저 끝난 본문 | 400 | |
| token을 아직 보이지 않은 129번째 연결 | 운영체제의 대기열에서 기다린다 | 자리가 나기 전에는 accept하지 않는다. 자리 하나는 3초까지다 |
| 129번째 tunnel, 33번째 LLM 요청 | 3초 기다린 뒤 503 | 둘은 자리를 나눠 쓰지 않는다. tunnel이 아무리 많아도 pi의 자리는 남는다 |
| 동시에 읽는 본문의 합이 64 MiB를 넘음 | 앞의 것이 끝날 때까지 읽지 않는다 | |
| token을 보인 클라이언트가 거부된 뒤에도 본문을 계속 보냄 | 응답이 온전히 도착한다 | 닫기 전에 보내기를 끝내고 3초까지 읽어 버린다. 그러지 않으면 연결이 reset되고 이 기계에서는 쓰기가 `EPIPE`로 실패했다 |
| token이 없는 클라이언트가 그렇게 함 | 응답을 쓰고 바로 닫는다. 응답이 reset에 묻힐 수 있다 | 기다려 주면 아무 프로그램이나 자리를 잡고 있을 수 있다 |

끝의 두 줄은 hyper가 해 주지 않는다. hyper는 응답하자마자 닫는다. 그래서 socket을 hyper에게서 돌려받아 직접 닫는다.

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
| Ruby 2.6.10의 open-uri | 예 | 첫 `CONNECT` | 본문을 받았다. 시험용 인증서의 검증은 껐다 |
| Ruby 2.6.10의 net/http | **아니오.** `http_proxy`만 읽는다. 코드에서 proxy를 주면 쓴다 | 주었을 때 첫 `CONNECT` | 주었을 때 본문을 받았다 |
| **Node 24.22.1, `NODE_USE_ENV_PROXY` 없이** | **아니오** | 보내지 않는다. 호스트로 직접 연결하려 한다 | 샌드박스가 막아야 한다 |

여기서 나온 것:

- 407에는 `Proxy-Authenticate: Basic realm="piecrust"`가 있어야 한다. 없으면 git이 token을 보내지 않는다.
- `CONNECT`의 `Host`는 없어도 되고, port가 빠져도 된다. 대상은 요청 줄에서만 읽는다.
- **`HTTPS_PROXY`를 읽지 않는 프로그램은 token을 보내지 않고 proxy에 오지도 않는다.** 위의 Node와 Ruby의 net/http가 그렇고, 이 기계에 없어서 재지 못한 Java와 wget은 모른다. Go로 만든 gh 2.105.0, Deno 2.9.8, Bun 1.4.2, uv 0.11.3은 읽었고 실제 proxy를 지나 서버에 닿았다. ssh와 직접 여는 socket은 처음부터 이 길을 쓸 수 없다. 그런 연결은 샌드박스가 막는다.
- 도구가 보낸 head는 `cp07_tunnel_asked_for_as_a_tool_does_it_is_refused`에 그대로 들어 있다.

## 3. tunnel 안의 이름

주소 하나가 여러 사이트를 맡고 TLS의 첫 메시지(ClientHello)에 적힌 이름으로 고르는 일이 흔하다. 그래서 `CONNECT`의 이름만 확인하면 샌드박스가 허용된 이름으로 tunnel을 열고 그 안에서 다른 사이트를 부를 수 있다. 허용된 이름의 주소가 LLM API와 같을 때 자기 키로 API에 닿는 것을 재현했다. 이제 hello의 이름이 `CONNECT`의 이름과 같아야 하고, 그 전에는 서버에 한 바이트도 보내지 않는다. 판정은 `policy::tls`의 순수 함수다.

**두 번째 hello.** TLS 1.3 서버는 HelloRetryRequest로 hello를 한 번 더 청할 수 있다. 첫 hello에는 허용된 이름을, 두 번째에는 `denied.example`을 적어 이 기계의 서버들에 보냈다.

| 서버 | 결과 |
|---|---|
| **OpenSSL 4.1.0 `s_server`** | **받는다. 두 번째 이름의 인증서로 답했다** |
| LibreSSL 3.3.6 `s_server` | alert 70으로 거부 |
| rustls 0.23.49 | `ServerNameDifferedOnRetry`로 거부 |

그래서 서버의 답을 읽어 두 번째 hello를 청하는지 보고, 청하면 그 hello도 똑같이 확인한다. 그때까지 클라이언트가 이어 보낸 것은 붙잡아 둔다.

**Encrypted ClientHello(ECH).** 진짜 이름을 서버만 읽을 수 있게 숨기는 확장이다. 번호 `0xfe0d`와 규격 RFC 9849는 IANA 등록부와 RFC에서 확인했다. 지원하지 않는 서버에도 가짜(GREASE)를 넣어 보내는 클라이언트가 있고, 진짜와 구별할 수 없게 만든 것이라 둘 다 거부한다. 빈 홈, 기본 설정에서 보낸 첫 hello를 쟀다.

| 도구 | ECH |
|---|---|
| curl 8.7.1, git 2.54.0, Node 24.22.1(`fetch`, `https`), npm 11.19.1, pnpm 12.21.0, cargo 1.100.1, pip 21.2.4, Python 3.9.6 urllib, Ruby 2.6.10, gh 2.105.0(Go 1.27.4), Deno 2.9.8, Bun 1.4.2, uv 0.11.3 | 보내지 않는다 |
| **Google Chrome 159.0.8154.113, headless** | **모든 hello에 넣는다.** `--disable-features=EncryptedClientHello`를 주어도 같다 |
| Firefox | 재지 않았다. 소스의 기본값은 넣는 쪽이다(`network.dns.echconfig.enabled`가 `true`, `security.tls.ech.grease_probability`가 `100`) |

- **샌드박스 안의 Chromium 계열 브라우저와 Firefox는 기본 설정으로는 어느 사이트도 열지 못한다.** 브라우저로 돌리는 테스트(Playwright, Puppeteer)도 바깥 사이트를 열면 그렇다. Chrome은 `ERR_SSL_PROTOCOL_ERROR`를 보인다.
- 끄는 방법은 확인하지 못했다. Chrome에는 관리자 정책 `EncryptedClientHelloEnabled`가 있고 Firefox에는 위의 두 설정이 있다. GREASE까지 멈추는지는 켜 보고 재야 한다.
- 거부하는 때에는 이미 `200`이 나갔고 클라이언트는 TLS만 읽는다. 그래서 까닭을 글로 줄 수 없고 TLS alert로만 알린다.

| 거부하는 것 | alert |
|---|---|
| ECH가 든 hello | 110 `unsupported_extension` |
| 다른 이름 | 112 `unrecognized_name` |
| 이름이 없음 | 109 `missing_extension` |
| 이름이 두 번 | 47 `illegal_parameter` |
| hello가 아니거나 깨졌거나 16 KiB를 넘음 | 50 `decode_error` |

**막지 못하는 것.** 그 뒤는 모두 암호문이다. 같은 서버의 다른 사이트를 HTTP의 `Host`로 부르는 것(domain fronting)과 TLS 1.2의 재협상에서 이름을 바꾸는 것은 보이지 않는다. 정책에 host를 넣는 것은 그 서버가 그 이름의 연결에 내주는 것을 모두 여는 일이다.

**더는 되지 않는 것.** 443 port의 TLS가 아닌 프로토콜(예: `ssh.github.com:443`)과 이름 없이 연결하는 클라이언트.

## 4. 자리와 끝

| 무엇 | 값 | 까닭 |
|---|---|---|
| token을 아직 보이지 않은 연결 | 128개, 하나에 3초 | 이 기계의 아무 프로그램이나 차지할 수 있다. token 없는 연결 128개를 열어 두고 재니 pi의 요청이 2초 늦었다. 고치기 전에는 20초까지 붙잡혔다 |
| tunnel | 128개 | |
| LLM 요청 | 32개 | |
| 한쪽이 끝낸 tunnel | 10초 뒤 닫는다 | 떠난 것과 보내기만 끝낸 것이 똑같아 보인다. 전에는 서버가 닫지 않으면 자리를 영영 잃었다 |
| 어느 쪽으로도 바이트가 없는 tunnel | 10분 뒤 닫는다 | |
| 세션 중에 사용자가 거부한 host의 열린 tunnel | 다음 바이트가 지나가지 못하고 닫힌다 | |
| 파일 descriptor | 많아야 448개 | 128 + 2 × (128 + 32). macOS의 기본값 256으로는 모자라고, 세션이 `harden_process`로 1024까지 올린다 |

**descriptor가 떨어졌을 때.** 전에는 accept가 한 번 실패하고 열린 연결이 없으면 listener가 닫혔고, 아무도 몰랐다. 빈 port는 다른 프로그램이 잡을 수 있고 그러면 pi가 token을 거기로 보낸다. 이제 listener는 proxy가 사라질 때만 닫힌다. 모자라는 동안 새 연결은 기다리지 않고 바로 닫히고, 5초 이어지면 `Proxy::stalled`가 돌아온다. macOS에서 한도를 256으로 두고 7초 동안 descriptor를 모두 잡아 확인했다.

socket이 운영체제마다 다르게 움직이는 것 둘을 CI에서 알았다.

| 무엇 | macOS | Linux | Windows |
|---|---|---|---|
| descriptor가 없을 때 accept를 기다리던 연결 | 커널이 닫는다 | **대기열에 남는다.** 닫아 주지 않으면 클라이언트가 멈춘다 | 재지 않았다 |
| non-blocking으로 둔 listener의 복사본 | non-blocking이다 | non-blocking이다 | **blocking이다.** 따로 설정하지 않으면 accept가 스레드를 세운다 |

그래서 proxy는 여분의 descriptor 하나를 시작할 때부터 쥔다. 모자라는 동안 그것으로 연결을 받아 닫고 바로 다시 잡는다. 다시 잡기 전에 다른 스레드가 가져가면, Linux에서는 descriptor가 하나 풀릴 때까지 새 연결이 기다린다. 그때도 `Proxy::stalled`는 5초 뒤에 돌아온다.

**남는 것.** 샌드박스 안의 코드는 token을 안다. 그 코드가 자기 세션의 자리를 다 써서 pi를 늦추는 것은 막지 않는다. 바깥의 프로그램도 token 없는 연결을 계속 새로 열면 요청마다 몇 초씩 늦출 수 있다.

## 5. 실제 API 없이는 확인하지 못한 것

| 무엇 | 확인한 데까지 | 남은 것 |
|---|---|---|
| prompt cache | pi 1.10.0이 쓴 본문을 다시 쓰면 바이트가 같다. key 순서, 숫자 표기, escape가 `JSON.stringify`와 같다(`cp06_body_as_pi_writes_it_is_changed_on_the_way`) | cache 토큰이 직접 연결과 같은지. 마스터플랜의 S5이고 소유자의 키가 필요하다 |
| header | 업스트림에는 `host`, `content-length`, `content-type`, `accept`, `accept-encoding: identity`, `user-agent: piecrust`, `anthropic-version`, 허용된 `anthropic-beta`, `x-api-key`만 간다 | pi가 보내던 `user-agent`와 `x-stainless-*`가 없어도 API가 똑같이 답하는지 |
| stream | 가짜 서버가 보낸 조각이 끝을 기다리지 않고 pi에 닿는다. pi가 떠나면 업스트림 연결이 닫힌다 | 실제 API의 긴 stream과 ping |
| 압축 | `identity`만 청한다. 그래도 압축된 응답이 오면 502로 바꾼다 | 실제 API가 `identity`를 지키는지 |
| 키 | 가짜 서버가 `x-api-key`로 받은 값이 준 키와 같다 | 실제 키가 받아들여지는지 |
| 인증서 | 이름이 다르거나 모르는 CA가 서명한 서버에는 키를 보내지 않는다 | webpki-roots의 목록으로 실제 LLM host가 검증되는지 |
| 이름 풀이 | proxy가 resolver에 넘기는 이름은 점으로 끝난다 | 운영체제의 resolver가 그런 이름에 search list를 붙이지 않는지. 표준은 그렇다 |
| OS | macOS. Linux와 Windows는 CI의 테스트 | Linux와 Windows에서 실제 도구. Windows에서 handle이 떨어졌을 때 |

## 6. 소유자가 정할 것

- **ring.** rustls 0.23.49는 ring provider를 deprecated로 표시한다. 양자내성 키 교환이 없어서다. aws-lc-rs로 바꾸면 C 빌드와 라이선스 예외가 는다. 지금은 ring이고 그 자리에 `#[expect(deprecated)]`가 있다.
- **webpki-roots.** OS의 신뢰 저장소를 읽지 않는다. TLS를 가로채는 회사 proxy 뒤에서는 LLM 연결이 실패한다.
- **게이트 파일.** `deny.toml`에 ring, rustls-webpki, untrusted, subtle, webpki-roots의 라이선스 예외를 crate별로 넣었다. 두 `clippy.toml`의 `tokio::process::Command::new` 항목에 `allow-invalid`를 붙였다. tokio의 `process` 기능을 켜지 않으면 그 경로가 없어 clippy가 경고하기 때문이다. `scripts/arch-check.mjs`에는 proxy의 의존성과, `fake-outside` 기능을 dev-dependency 밖에서 켜지 못하게 하는 규칙을 넣었다. 다른 feature를 거쳐 켜는 것도 막고, 그 기능을 켠 release 빌드는 compile되지 않는다.
