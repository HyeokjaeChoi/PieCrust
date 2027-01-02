# What the M1b proxy really does

Measured on 2026-12-23 on one macOS (arm64) machine. This records hyper 1.13.1, rustls 0.23.49 (ring) and pi 1.10.0. On Linux (ubuntu-26.04) and Windows (windows-2025) only the tests were run, in CI. Measuring the tools was not done there.

No real network and no real key was used. Everything outside is a fake server on this machine.

## 1. Hostile HTTP

Parsing is done by hyper. What follows is not something we took on trust but a result the tests pin down. If upgrading hyper changes even one of them, `crates/proxy/src/tests/hostile.rs` fails. "Rejected" always means that not even a connection to the LLM side was opened.

| What was sent | Result | Why |
|---|---|---|
| `Content-Length` and `Transfer-Encoding` together, in either order | 400 | hyper drops the length and keeps only `Transfer-Encoding`. The proxy rejects anything with `Transfer-Encoding` |
| Variants of `Transfer-Encoding`: upper case, `gzip, chunked`, twice, `identity`, `xchunked`, spaces around the name, a folded line | 400 | Same as above |
| Chunk size overflow, a line break inside a chunk extension, a chunk with LF only | 400 | Chunks are not read |
| No length, two different lengths, `5, 5`, `+5`, hexadecimal, an empty value, an overflowing number | 400 | Only one length made of digits alone is accepted |
| Two equal lengths, a leading 0, spaces around the value | accepted | hyper reads them as one. Only the one length the proxy counted goes upstream |
| Bytes appended after the body, a second request | not read | One request per connection. There is one response, and it is `connection: close` |
| A head over 16 KiB, more than 64 headers | 431 | hyper's limit |
| Length 33,554,433 | 413 | Rejected before the body is read |
| A body of exactly 32 MiB | accepted | A short body with the same meaning goes upstream |
| **A line ended with LF only** | **accepted** | hyper reads it as the end of a line. Putting an LF into a header value to make one more `x-api-key` makes two of them and gives 401 |
| `#x` at the end of the target | accepted | hyper drops it. The upstream target is a constant |
| The head ended early with an empty line | 401 | The token is pushed out of the head |
| A line with CR only, a folded line, NUL, a space or non-ASCII inside a name, a line without a colon, a broken request line, `HTTP/1.2`, `HTTP/2.0`, `HTTP/0.9`, the first byte of a TLS handshake | 400 | hyper |
| The HTTP/2 opening preface | closed with no response | hyper |
| HTTP/1.0 | accepted with `Host`, 403 without | |
| A client that does not finish the head | closed after 3 seconds. No response, or 408 | |
| A client that does not finish the body | 408 after 60 seconds | |
| A body that ends before the length | 400 | |
| The 129th connection that has not yet shown a token | waits in the operating system's queue | It is not accepted until a slot is free. One slot lasts up to 3 seconds |
| The 129th tunnel, the 33rd LLM request | 503 after waiting 3 seconds | The two do not share slots. However many tunnels there are, pi's slots remain |
| The bodies being read at the same time add up to more than 64 MiB | not read until an earlier one finishes | |
| A client that showed a token keeps sending the body even after being rejected | the response arrives intact | Before closing, sending is finished and input is read and thrown away for up to 3 seconds. Otherwise the connection is reset, and on this machine the write failed with `EPIPE` |
| A client without a token does the same | the response is written and it is closed at once. The response may be lost in the reset | Waiting for it would let any program hold a slot |

hyper does not do the last two rows for us. hyper closes as soon as it has responded. So the socket is taken back from hyper and closed directly.

## 2. How tools authenticate on `CONNECT`

`HTTPS_PROXY` and `https_proxy` were set to `http://piecrust:<token>@127.0.0.1:<port>` and two things were looked at. First, the head a tool sent to a listener that answers only 407 and 403. Second, whether it reaches a TLS server on this machine through the real proxy with a fake outside attached. The home was an empty directory and the token a marker value.

| Tool | Reads `HTTPS_PROXY` | When it sends the token | Through the real proxy |
|---|---|---|---|
| curl 8.7.1 | yes | first `CONNECT`. With `--proxy-anyauth`, after 407 | received the body |
| git 2.54.0 | yes | **after 407.** Not in the first `CONNECT` | the server received the request |
| cargo 1.100.1 | yes | first `CONNECT` | the server received the request |
| npm 11.19.1 | yes | first `CONNECT` | the server received the request |
| pnpm 12.21.0 | yes | first `CONNECT`. On failure it tries again after an interval | only the head was looked at |
| `fetch` of Node 24.22.1, `NODE_USE_ENV_PROXY=1` | yes | first `CONNECT`. `Host` has no port and it adds `connection: close` | received the body |
| `https` of Node 24.22.1, `NODE_USE_ENV_PROXY=1` | yes | first `CONNECT` | received the body |
| urllib of Python 3.9.6, pip 21.2.4 | yes | first `CONNECT`. HTTP/1.0 with no `Host` | the tunnel opened. Python then rejected the test certificate |
| open-uri of Ruby 2.6.10 | yes | first `CONNECT` | received the body. Verification of the test certificate was turned off |
| net/http of Ruby 2.6.10 | **no.** It reads only `http_proxy`. It uses a proxy given in code | first `CONNECT` when given one | received the body when given one |
| **Node 24.22.1, without `NODE_USE_ENV_PROXY`** | **no** | does not send it. It tries to connect to the host directly | the sandbox must block it |

What came out of this:

- The 407 must have `Proxy-Authenticate: Basic realm="piecrust"`. Without it git does not send the token.
- `Host` on `CONNECT` may be absent, and the port may be left out. The target is read only from the request line.
- **A program that does not read `HTTPS_PROXY` does not send the token and does not even come to the proxy.** Node above and Ruby's net/http are like that; Java and wget, which are not on this machine and could not be measured, are unknown. gh 2.105.0 (made with Go), Deno 2.9.8, Bun 1.4.2 and uv 0.11.3 read it and reached the server through the real proxy. ssh and sockets opened directly cannot use this route at all. The sandbox blocks such connections.
- The heads the tools sent are in `cp07_tunnel_asked_for_as_a_tool_does_it_is_refused` as they were.

## 3. The name inside the tunnel

It is common for one address to serve several sites and choose by the name written in the first TLS message (ClientHello). So if only the `CONNECT` name is checked, the sandbox can open a tunnel with an allowed name and call another site inside it. We reproduced reaching the API with its own key when the allowed name has the same address as the LLM API. Now the name in the hello must equal the `CONNECT` name, and not one byte is sent to the server before that. The decision is a pure function in `policy::tls`.

**The second hello.** A TLS 1.3 server can ask for the hello once more with HelloRetryRequest. An allowed name was written in the first hello and `denied.example` in the second, and they were sent to the servers on this machine.

| Server | Result |
|---|---|
| **OpenSSL 4.1.0 `s_server`** | **Accepts it. It answered with the certificate of the second name** |
| LibreSSL 3.3.6 `s_server` | rejected with alert 70 |
| rustls 0.23.49 | rejected with `ServerNameDifferedOnRetry` |

So the server's answer is read to see whether it asks for a second hello, and if it does, that hello is checked in the same way. What the client sends after it until then is held back.

**Encrypted ClientHello (ECH).** An extension that hides the real name so that only the server can read it. The number `0xfe0d` and the specification RFC 9849 were checked in the IANA registry and the RFC. Some clients send a fake one (GREASE) even to servers that do not support it; it is made to be indistinguishable from a real one, so both are rejected. The first hello sent with an empty home and default settings was measured.

| Tool | ECH |
|---|---|
| curl 8.7.1, git 2.54.0, Node 24.22.1 (`fetch`, `https`), npm 11.19.1, pnpm 12.21.0, cargo 1.100.1, pip 21.2.4, Python 3.9.6 urllib, Ruby 2.6.10, gh 2.105.0 (Go 1.27.4), Deno 2.9.8, Bun 1.4.2, uv 0.11.3 | does not send it |
| **Google Chrome 159.0.8154.113, headless** | **Puts it into every hello.** The same even with `--disable-features=EncryptedClientHello` |
| Firefox | not measured. The default in its source is to put it in (`network.dns.echconfig.enabled` is `true`, `security.tls.ech.grease_probability` is `100`) |

- **Chromium-based browsers and Firefox inside the sandbox cannot open any site with their default settings.** Tests run with a browser (Playwright, Puppeteer) are the same when they open an outside site. Chrome shows `ERR_SSL_PROTOCOL_ERROR`.
- We could not confirm a way to turn it off. Chrome has the administrator policy `EncryptedClientHelloEnabled` and Firefox has the two settings above. Whether GREASE stops too must be measured by trying it.
- At the time of rejection `200` has already gone out and the client reads only TLS. So the reason cannot be given as text and is reported only with a TLS alert.

| What is rejected | alert |
|---|---|
| A hello with ECH | 110 `unsupported_extension` |
| A different name | 112 `unrecognized_name` |
| No name | 109 `missing_extension` |
| The name twice | 47 `illegal_parameter` |
| Not a hello, broken, or over 16 KiB | 50 `decode_error` |

**What it cannot stop.** Everything after that is ciphertext. Calling another site of the same server with the HTTP `Host` (domain fronting) and changing the name in a TLS 1.2 renegotiation are not visible. Putting a host into the policy opens everything that server gives to a connection with that name.

**What no longer works.** Non-TLS protocols on port 443 (for example `ssh.github.com:443`) and clients that connect without a name.

## 4. Slots and endings

| What | Value | Why |
|---|---|---|
| Connections that have not yet shown a token | 128, 3 seconds each | Any program on this machine can take them. Measured with 128 token-less connections held open, pi's request was 2 seconds late. Before the fix it was held for up to 20 seconds |
| Tunnels | 128 | |
| LLM requests | 32 | |
| A tunnel that one side has finished | closed after 10 seconds | Having left and having only finished sending look the same. Before, the slot was lost for good if the server did not close |
| A tunnel with no bytes in either direction | closed after 10 minutes | |
| An open tunnel to a host the user rejected during the session | the next byte does not get through and it is closed | |
| File descriptors | at most 448 | 128 + 2 × (128 + 32). The macOS default of 256 is not enough, and the session raises it to 1024 with `harden_process` |

**When descriptors run out.** Before, if accept failed once and there was no open connection, the listener closed and nobody knew. Another program can take the empty port, and then pi sends the token there. Now the listener closes only when the proxy goes away. While they are short, a new connection is closed at once without waiting, and if this lasts 5 seconds `Proxy::stalled` returns. This was checked on macOS by setting the limit to 256 and holding all the descriptors for 7 seconds.

CI showed two ways in which sockets behave differently between operating systems.

| What | macOS | Linux | Windows |
|---|---|---|---|
| A connection that was waiting for accept when there is no descriptor | the kernel closes it | **stays in the queue.** If it is not closed for it, the client hangs | not measured |
| A duplicate of a listener set to non-blocking | is non-blocking | is non-blocking | **is blocking.** Unless set separately, accept stops the thread |

So the proxy holds one spare descriptor from the start. While they are short it uses it to accept and close a connection and takes it again at once. If another thread takes it before that, on Linux new connections wait until one descriptor is freed. Even then `Proxy::stalled` returns after 5 seconds.

**What remains.** Code inside the sandbox knows the token. We do not stop that code from using up its own session's slots and slowing pi down. A program outside can also delay each request by several seconds by continually opening new connections without a token.

## 5. What could not be checked without the real API

S5 has since asked the real API once, on 2027-01-02 on macOS. The last column says what is left after it. The numbers are in [s5-prompt-cache.md](s5-prompt-cache.md).

| What | Checked this far | What is left |
|---|---|---|
| prompt cache | Rewriting a body that pi 1.10.0 wrote gives the same bytes. Key order, number notation and escapes equal `JSON.stringify` (`cp06_body_as_pi_writes_it_is_changed_on_the_way`) | Nothing for a short conversation with one model: the cache tokens equal those of a direct connection |
| headers | Only `host`, `content-length`, `content-type`, `accept`, `accept-encoding: identity`, `user-agent: piecrust`, `anthropic-version`, the allowed `anthropic-beta` and `x-api-key` go upstream | Nothing. The API gives the same answers and counts the same tokens without the `user-agent` and `x-stainless-*` that pi used to send |
| stream | Pieces sent by the fake server reach pi without waiting for the end. When pi leaves, the upstream connection closes | An answer of 11 seconds came through with its one ping. A silence that only pings fill was not seen |
| compression | Only `identity` is asked for. If a compressed response comes anyway, it is turned into 502 | Nothing. The real API kept to `identity` in every answer |
| key | The value the fake server received as `x-api-key` equals the key given | Nothing. A real key is accepted |
| certificates | The key is not sent to a server whose name differs or that an unknown CA signed | Nothing. The real LLM host is verified with the webpki-roots list |
| name resolution | The name the proxy hands to the resolver ends with a dot | macOS resolves such a name. Whether its resolver leaves the search list out was not looked at. The standard says so |
| OS | macOS. Linux and Windows are tests in CI | Real tools on Linux and Windows. When handles run out on Windows |

## 6. For the owner to decide

- **ring.** rustls 0.23.49 marks the ring provider as deprecated, because it has no post-quantum key exchange. Switching to aws-lc-rs adds a C build and license exceptions. For now it is ring, with `#[expect(deprecated)]` at that spot.
- **webpki-roots.** The OS trust store is not read. Behind a company proxy that intercepts TLS, the LLM connection fails.
- **Gate files.** License exceptions for ring, rustls-webpki, untrusted, subtle and webpki-roots were put into `deny.toml` per crate. `allow-invalid` was added to the `tokio::process::Command::new` entry of both `clippy.toml` files, because without tokio's `process` feature that path does not exist and clippy warns. `scripts/arch-check.mjs` got the proxy's dependencies and a rule that keeps the `fake-outside` feature from being turned on outside dev-dependencies. Turning it on through another feature is blocked too, and a release build with that feature on does not compile.
