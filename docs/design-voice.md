# 음성 입력(받아쓰기) 설계

상태: 구현함(#73). 조사와 시험 날짜는 2026-12-24다.

말한 것을 입력란의 커서 자리에 글로 넣는다. 그것으로 끝이다. 보내기, 승인, 명령 실행은 하지 않는다.

## 1. 정한 것

1. macOS 26 이상: 작은 Swift 앱 `PieCrustVoice.app`이 마이크를 열고 `SpeechTranscriber`(기기 안 인식)로 글을 만든다. 창과 터미널이 같은 길을 쓴다. UI가 LaunchServices(`/usr/bin/open`)로 띄우므로 마이크 허용을 헬퍼 이름으로 묻고 기록한다. 터미널은 마이크 허용을 받지 않는다(2.1).
2. Linux, WSL2: 사용자가 whisper.cpp를 설치하고 설정에 모델을 적으면 같은 버튼과 `/받아쓰기`가 된다. 아니면 방법을 한 줄로 알린다.
3. 사람 목소리의 품질은 소유자가 만든 뒤에 확인한다(5.2). 합성 음성 시험에서는 한국어 문장에 섞인 영어 기술 용어가 자주 틀렸다. 그래서 글은 커서 자리에 넣기만 하고, 보내지 않으며, 한 번에 되돌릴 수 있다. 규칙으로 고치지 않는다.

## 2. 비교

### 2.1 macOS

| | `SpeechAnalyzer` + `SpeechTranscriber` | `SFSpeechRecognizer` (기기 안) | 시스템 받아쓰기 |
|---|---|---|---|
| 버전 | macOS 26 이상 | 10.15 이상 | 있음 |
| 한국어 | 지원. 이 Mac에는 `ko-KR` 모델이 이미 있다 | 지원(`supportsOnDeviceRecognition` = true) | 지원. Apple 목록의 기기 안 받아쓰기에 한국어가 있다(모델 내려받기 필요) |
| 권한 | 마이크. 파일 인식은 아무 권한 없이 됐다(5.1) | 마이크 + 음성 인식 | PieCrust는 권한이 없다 |
| Rust에서 | 못 부른다. Swift 전용 API다(SDK 27.2의 `Speech.framework/Headers`에는 `SF*`만 있다) | `objc2-speech` 0.3.2(2025-10-04), 호출마다 `unsafe`. workspace는 `unsafe_code = "deny"` | 코드 없음 |

`SpeechAnalyzer`는 Objective-C 인터페이스가 없으므로 헬퍼 프로그램이 가장 작은 길이다. 새 crate와 `unsafe`가 없고, 마이크를 여는 코드가 UI 프로세스 밖에 있다. `whisper.cpp`를 macOS에 쓰는 길(`whisper-rs` 0.16.0, 2026-03-12)은 모델 내려받기와 C++ 빌드가 더 들어서 뒤로 둔다.

권한과 서명:

- 마이크를 쓰는 앱의 `Info.plist`에 `NSMicrophoneUsageDescription`이 있어야 한다. 헬퍼 앱에만 넣는다. `NSSpeechRecognitionUsageDescription`은 `SFSpeechRecognizer`의 권한 요청에 필요하다. `SpeechAnalyzer`만 쓰므로 넣지 않는다. 실제 마이크로 첫 실행 때 확인한다.
- 서명은 ad hoc이고 hardened runtime이 아니다. hardened runtime을 켜면 `com.apple.security.device.audio-input` entitlement가 필요하다. ad hoc 서명의 designated requirement는 그 빌드에만 맞으므로 헬퍼를 다시 빌드하면 macOS가 다시 묻는다(TN3127).
- TCC는 요청한 프로세스가 아니라 그 "책임 프로세스"에 허용을 묻고 기록한다. 터미널에서 직접 띄운 프로그램의 책임 프로세스는 터미널 앱이고, LaunchServices가 띄운 앱은 자기 자신이다. Apple의 문서에서는 이 규칙을 찾지 못했다(여러 프로젝트의 보고뿐이다). 그래서 이 Mac에서 재 보았다. 권한을 요청하지 않는 시험 앱이 `responsibility_get_pid_responsible_for_pid`와 `AVCaptureDevice.authorizationStatus`를 적었다.

| 띄운 방법 | 책임 프로세스 | 마이크 상태 |
|---|---|---|
| 셸에서 직접 실행 | 그 셸을 띄운 앱 | `authorized`(부모의 허용을 물려받음) |
| `open -n -g` | 시험 앱 자신 | `notDetermined` |

실제 권한 창은 띄우지 않았다. 창의 이름이 PieCrustVoice인지는 소유자가 확인한다.

### 2.2 시스템이 이미 주는 받아쓰기

- 창: rune의 입력 view는 `NSTextInputClient`를 구현하므로(rune 770d599) macOS 받아쓰기도 될 것으로 본다. 확인하지 않았다.
- 터미널: 받아쓴 글은 키 입력으로 들어온다. 확인하지 않았다. "새 줄"이 Return으로 들어가면 TUI는 메시지를 보낼 수 있다. PieCrust의 받아쓰기는 줄바꿈을 만들지 않는다.
- Windows 음성 입력(Win+H): 한국어가 되지만 Azure의 클라우드 인식이라 소리가 컴퓨터를 나간다. PieCrust의 조건에 맞지 않으므로 권하지 않는다. 사용자가 자기 Windows 기능으로 쓰는 것은 막을 일이 아니다.

### 2.3 Linux와 WSL2

- WSLg는 PulseAudio 서버를 띄우고 마이크 입력을 Windows에서 넘겨준다(`PULSE_SERVER`). WSL2에는 `/dev/snd`가 없으므로 ALSA만 쓰는 녹음 도구는 안 된다.
- 인식은 whisper.cpp(MIT). 모델은 Hugging Face `ggerganov/whisper.cpp`(MIT)에서 받는다.

| 파일 | 크기 | 한국어 WER (FLEURS, 원본 모델) |
|---|---|---|
| `ggml-small-q5_1.bin` | 190 MB | small 19.6 % |
| `ggml-medium-q5_0.bin` | 539 MB | medium 16.4 % |
| `ggml-large-v3-turbo-q5_0.bin` | 574 MB | 논문에 없음(large-v2는 14.3 %) |

WER는 Whisper 논문(arXiv 2212.04356) Table 13의 값이다. 양자화 모델의 값이 아니고, 섞인 기술 용어의 값도 아니다.

- 다음 단계의 모양: 사용자가 whisper.cpp와 모델을 설치하면, `parecord`로 받은 소리를 `whisper-cli`에 넘긴다. PieCrust는 모델을 받지 않고 Rust dependency도 늘지 않는다.

### 2.4 참고: 다른 도구

Claude Code의 `/voice`는 Space를 누르고 있거나 한 번 눌러 켜고, 10분 제한이 있으며, 소리를 Anthropic 서버로 보낸다. 한국어를 지원한다. PieCrust는 소리를 밖으로 보내지 않는다.

## 3. 설계

### 3.1 사용자가 보는 것

- 창: 입력란의 마이크 버튼, ⇧⌘R(Linux는 Ctrl+Shift+R), `/받아쓰기`. 터미널: `/받아쓰기`. 누르면 켜고 다시 누르면 끝낸다. 누르고 있기는 없다(터미널은 키를 뗀 것을 모른다). 터미널에는 단축키가 없다. 남은 Ctrl 글자가 없다. 그래서 빈 입력란에서만 켤 수 있고, 녹음 중에는 평소처럼 쓰고 커서를 옮길 수 있다.
- 녹음 중의 Enter는 녹음만 끝내고 보내지 않는다.
- 듣는 동안 한 줄: `● 듣는 중 0:07 / 1:00`과 지금까지 알아들은 글의 끝부분. 입력란은 바뀌지 않는다.
- 끝내면 글 전체를 커서 자리에 한 번 넣는다(`Chat::mention`). 보내지 않는다. 한 번에 되돌릴 수 있다: 창은 ⌘Z, 터미널은 그 뒤 글을 고치기 전의 Ctrl+Z.
- Esc는 버린다. 승인 창이 열리면 녹음을 끝내고 그때까지의 글을 넣는다. 다른 세션이나 화면으로 가면 버린다.
- 1분에 멈추고 글을 넣는다. 4,000자를 넘으면 자른다.
- 안 될 때의 한 줄: 프로그램 없음(만드는 방법, macOS 26 미만도 같은 줄), 마이크 거절(시스템 설정의 자리), 마이크 없음, 지원 안 하는 기기, 알아들은 말 없음. 모델이 없으면 창에는 "받기" 버튼이, 터미널에는 `/받아쓰기 받기`가 있고(그 줄에 적힌다), 그때만 macOS가 모델을 받는다(크기는 Apple이 알리지 않는다).

### 3.2 프로세스

```
UI ── /usr/bin/open -n -g PieCrustVoice.app --args --connect <socket> ko-KR
UI ◀── ~/.piecrust/voice-<pid>-<n>/s (0700) ──▶ 헬퍼 ── 마이크 → SpeechTranscriber
        JSON 한 줄씩 ◀          ▶ "stop", 닫히면 헬퍼가 끝남
```

- 세션 프로세스, 샌드박스, protocol은 바뀌지 않는다. 코드는 `crates/client/src/voice.rs`에 있고 두 UI가 같이 쓴다.
- socket은 UI가 만든다. 폴더는 0700이고, 양쪽이 상대의 사용자를 확인하며, 헬퍼는 상대의 프로그램도 확인한다. 샌드박스는 Unix socket을 열 수 없고 그 폴더에도 닿지 못한다.
- 헬퍼는 UI 실행 파일 옆, 또는 앱의 `Contents/Helpers`에서만 찾는다. `PATH`와 workspace는 보지 않는다.
- 헬퍼가 보내는 것: `listening`, `partial`, `final`, `installed`, `error{code}`. 한 줄이 64 KiB를 넘거나 모르는 모양이면 실패다.
- 시간: 헬퍼와 UI가 각각 60초를 지킨다. 끝내고 15초 안에 글이 없으면 실패다. 10초 안에 헬퍼가 오지 않으면 실패다. 온 헬퍼가 60초 안에 듣기 시작하지 않아도 실패다(macOS가 마이크 허용을 묻는 시간이 여기에 든다).
- 소리를 파일에 쓰지 않고 글을 log에 남기지 않는다. 모델은 `--install`로만 받고, 사용자가 "받기"를 눌렀을 때만 부른다.
- `piecrust-voice --file <녹음 파일>`은 파일의 말을 글로 적는다. 권한이 필요 없다.

Linux, WSL2: `parec`(16 kHz raw)의 출력을 메모리에 모으고, 끝나면 0700 폴더에 0600 wav로 적어 `whisper-cli -l ko`에 주고, 지운다. 설정은 `~/.local/share/piecrust/voice.json`(샌드박스가 못 쓰는 PieCrust의 폴더)의 `{"model": "...", "whisper": "...", "recorder": "..."}`이고, 전체 경로만 받는다. `whisper`의 기본값은 `/usr/local/bin/whisper-cli`, `recorder`는 `/usr/bin/parec`다. PieCrust는 모델을 받지 않는다. 받은 모델은 `shasum <파일>`의 값을 whisper.cpp [`models/README.md`](https://github.com/ggml-org/whisper.cpp/blob/master/models/README.md)의 표에 있는 SHA와 견줘 확인한다. 가짜 프로그램으로만 시험했다.

### 3.3 위협

| 위협 | 막는 것 |
|---|---|
| 소리가 밖으로 나간다 | 기기 안 인식만 쓴다. 클라우드, API key, 계정이 없다 |
| 터미널에 준 마이크 허용을 다른 프로그램이 쓴다 | 터미널은 허용을 받지 않는다. 헬퍼 앱만 받는다 |
| 샌드박스 안의 코드가 마이크나 socket에 닿는다 | seatbelt `(deny default)`: 마이크, 음성 서비스, Unix socket이 모두 없다 |
| 샌드박스가 설정을 바꿔 UI가 다른 프로그램을 실행한다 | 설정은 PieCrust의 폴더에만 있다. workspace의 설정은 읽지 않는다 |
| 녹음이 켜진 채 남는다 | 보이는 상태 줄, 60초 제한, UI가 죽으면 socket이 닫혀 헬퍼가 끝남, macOS의 마이크 표시. 대화가 가려지면 버리고 그렇게 알린다 |
| 옆 사람이나 영상의 말이 지시가 된다 | 입력란에 넣기만 한다. 음성으로 보내기, 승인, 명령 실행이 안 된다. 받아쓴 글이 화면에 나온 뒤 1초 안의 Enter는 보내지 않는다. 60초 제한이나 승인 카드로 끝났으면 저절로 끝났다고 알린다 |
| 받아쓰던 것이 디스크와 프로세스에 남는다 | UI는 나가기 전에 녹음 프로그램과 whisper가 끝나는 것을 잠시 기다린다. UI가 죽었으면 다음에 받아쓰기를 시작할 때 그 `voice-*` 폴더를 지운다. 쓰는 중인 폴더는 잠겨 있어 건드리지 않는다. 죽은 UI가 띄운 whisper는 하던 일을 마치고 끝난다 |
| 글에 제어 문자나 방향 문자가 섞인다 | 붙여넣기와 같은 정리를 거치고 줄바꿈은 빈칸으로 바꾼다 |
| 샌드박스 밖의 다른 프로그램이 헬퍼를 띄워, 이미 허용한 마이크를 빌려 쓴다 | 막는 것은 다른 사용자와 샌드박스 안의 코드까지다. 샌드박스 밖에서 도는 같은 사용자의 프로그램은 헬퍼를 빌려 한 번에 60초까지 받아쓴 글을 얻을 수 있고, 그동안 macOS의 마이크 표시가 뜬다. 헬퍼는 상대의 이름과 폴더를 보지만, 듣고 나서 `piecrust`가 되는 프로그램은 이것으로 가를 수 없다 |
| 다른 프로그램의 코드가 헬퍼 안에서 돌며 마이크를 쓴다 | 헬퍼는 hardened runtime과 `com.apple.security.device.audio-input` 하나로 서명한다. `DYLD_INSERT_LIBRARIES`는 무시된다. 이 막음은 System Integrity Protection이 켜져 있을 때(Mac의 기본값)만 선다. 꺼진 Mac에서는 막지 못한다. `scripts/build-voice.sh`가 서명을 확인하고, SIP가 켜진 곳에서는 무시되는 것도 확인한다. 꺼진 곳에서는 확인하지 않았다고 알린다 |

### 3.4 시험

마이크 없이 돈다(`issue_73_*`, `crates/client`와 두 UI). 녹음 프로그램과 whisper의 자리에는 shell script를, 헬퍼의 자리에는 socket에 붙는 thread를 둔다. Swift 코드는 macOS의 gate와 CI에서 `-warnings-as-errors`로 빌드만 한다.

### 3.5 시스템마다 받는 것

| 시스템 | 창과 터미널 |
|---|---|
| macOS 26+ (Apple silicon) | 버튼과 `/받아쓰기`, 한국어, 기기 안 |
| macOS 26 미만, Swift 컴파일러 없이 빌드 | 방법을 알리는 한 줄. macOS 받아쓰기는 그대로 쓸 수 있다 |
| Linux, WSL2 | whisper.cpp와 모델을 설치하면 된다 |
| Windows | 없음 |

v1의 언어는 `ko-KR` 하나다.

## 4. 사람이 확인할 것

1. `scripts/build-voice.sh target/debug` 뒤 창이나 터미널에서 켜면 마이크만, PieCrustVoice 이름으로 묻는지.
2. 터미널 앱이 시스템 설정의 마이크 목록에 새로 생기지 않는지.
3. 말한 글의 품질(5.2).

## 5. 시험(spike)

### 5.1 한 것

macOS 27.2.1, arm64, SDK 27.2. `say`로 만든 파일만 `SpeechAnalyzer.analyzeSequence(from:)`에 넣었다. 마이크, 권한 요청, 모델 내려받기는 없었다. `SFSpeechRecognizer.authorizationStatus()`가 `notDetermined`인 채로 글이 나왔다. 설치된 모델: `SpeechTranscriber`는 `ko-KR`, `DictationTranscriber`는 `ko-KR`, `en-US`. 6초쯤의 파일이 0.2~0.6초(`SpeechTranscriber`), 1~3초(`DictationTranscriber`).

| 말한 것 (음성) | `SpeechTranscriber` ko-KR | `DictationTranscriber` |
|---|---|---|
| 카고 테스트를 다시 돌리고, 세션 러스트 파일의 타임아웃을 삼십 초로 바꿔줘. (Yuna) | 하고 테스트를 다시 돌리고 세션 러스트 파일의 타임아웃을 30초로 바꿔줘. | (ko) 태국 텍스트를 다시 돌리고 섹션 레스트 파일의 타임아웃을 30 초로 바꿔줘 |
| 이 function 의 timeout 을 30초로 바꾸고 git commit 한 다음 pull request 를 만들어줘. (Yuna) | 이 펑크션을 타임아웃을 30초로 바꾸고 직 커밋 한 다음 풀 리퀘스트를 만들어줘. | (ko) 이 30 초로 바꾸고 들어줘 |
| README 파일에 macOS sandbox 설명을 추가하고, CI 가 실패한 이유를 log 에서 찾아줘. (Yuna) | 리에을 파일에 메고S 샌드국스 설명을 추가하고 시I가 실패한 이유를 로그에서 찾아줘. | (ko) 파일 설명을 추가 하고 실패한 이유를 로그에서 찾아줘 |
| Run cargo test again, change the timeout in session dot rs to thirty seconds, then open a pull request. (Samantha) | (ko 모델) Run Cargo Test agin Change time out insion Dores t 3secons Than open apl request. | (en-US) Run cargo test again change the timeout in session.test to 30 seconds then open a pool request |

- 같은 섞인 문장을 다른 한국어 음성(Reed)으로 만들면 영어 낱말이 철자 읽기처럼 나와 결과가 훨씬 나빴다. 합성 음성이 영어 낱말을 어떻게 읽느냐에 크게 좌우된다.
- `AnalysisContext.contextualStrings`에 기술 용어를 넣어도 결과가 한 글자도 바뀌지 않았다.
- 결론: 한국어 문장은 쓸 만하고 `SpeechTranscriber`가 `DictationTranscriber`보다 분명히 낫다. 섞인 영어 용어는 믿을 수 없다. 합성 음성은 사람 말이 아니므로 품질 판정은 5.2로 한다.

### 5.2 품질 확인

평소 말투의 지시 문장을 녹음해(m4a, wav) `target/debug/PieCrustVoice.app/Contents/MacOS/piecrust-voice --file <파일>`로 글을 본다. 고쳐 쓰는 것이 타자보다 빠르지 않으면 whisper `large-v3-turbo-q5_0`(574 MB, MIT)의 비교 시험을 승인받는다.

## 6. 음성 대화

말로 주고받는다(패리티 C13, 3절의 셋째 길). 인식은 위의 받아쓰기 그대로고, 답은 시스템의 읽어 주기가 읽는다. 새 dependency, 클라우드, 내려받기가 없다. 마이크 헬퍼가 하는 일은 늘지 않는다.

### 6.1 사용자가 보는 것

- 처음에는 꺼져 있다. 창과 터미널은 `/음성대화`로 켜고 끄고, 창은 아래 줄의 `음성 대화 끄기`로도 끈다. 켜져 있는 동안 어느 페이지에서나 `● 음성 대화`가 보인다(승인 카드가 덮은 동안은 빼고).
- 눌러야 보낸다. 한 번 눌러 듣기 시작하고, 다시 눌러 끝내면 들은 말을 보낸다. 누르는 것은 창은 마이크 버튼, ⇧⌘R, `/받아쓰기`, 녹음 중의 Enter고, 터미널은 빈 입력란의 Enter(시작)와 녹음 중의 Enter(보내기)다.
- 저절로 끝난 녹음(60초 제한, 말이 멎음, 승인 카드, 오류)은 보내지 않고 글을 입력란에 둔다. 1초 안의 Enter를 보내지 않는 것은 그대로다. 입력란에 다른 글이 있거나, 모델이 질문하고 있거나, 들은 말이 `/`나 `!`로 시작하면 눌러 끝냈어도 보내지 않는다.
- 읽는 것은 답의 글뿐이고 오는 대로 문장마다 읽는다. 도구 사이의 짧은 답도 읽는다. 생각, 도구 출력, code block, 표, 주소는 읽지 않고, 답마다 한 번 `코드 생략`이라고 한다. 한 답에서 2,000자까지 읽고 `나머지는 화면에서 보세요`라고 한다.
- 승인을 기다리면 `승인을 기다립니다`, 모델이 질문하면 `답을 기다립니다`라고만 한다. 내용은 읽지 않고, 읽고 있던 것은 버리고 이 말을 먼저 한다.
- 바로 멎는 때: 읽는 중의 Esc(터미널은 Ctrl+C도. 첫 번은 읽기만 멈춘다), 듣기 시작, 작업 멈춤, 다른 세션, 창 닫기. 그 답의 나머지도 읽지 않는다.

### 6.2 읽어 주는 프로그램

| 시스템 | 프로그램 | 글을 주는 길 |
|---|---|---|
| macOS | `/usr/bin/say` (시스템 설정의 음성) | stdin |
| Linux, WSL2 | `/usr/bin/espeak-ng`, 없으면 `/usr/bin/spd-say` | stdin |

둘 다 없으면 켜지지 않고 무엇을 설치할지 알린다. `PATH`는 보지 않는다. 한 문장에 프로그램 하나를 띄우고, 멎을 때는 그것을 죽인다. `spd-say`는 데몬이 말하므로 `spd-say -C`도 부른다(다른 프로그램이 맡긴 말도 함께 멎는다). 그래서 `espeak-ng`를 먼저 고른다.

### 6.3 위협

답의 글은 모델이 만들고, 샌드박스 안의 코드가 지어낼 수 있다.

| 위협 | 막는 것 |
|---|---|
| 글이 읽어 주는 프로그램의 option이 되거나 다른 사용자에게 보인다 | 인자로 주지 않고 stdin으로만 준다 |
| `say`의 `[[...]]` 명령(소리 크기, 쉼, 속도), `espeak-ng`의 `[[...]]` 음소 | 잇닿은 `[` 사이에 빈칸을 넣는다. `say -o`로 파일에 만들어 보아 그대로면 따르고 빈칸을 넣으면 따르지 않는 것을 확인했다 |
| `spd-say`가 `!-!`로 시작하는 줄을 명령으로 읽는다 | 줄 앞에 빈칸을 넣는다 |
| 제어 문자 | 화면에 그리는 글(이미 지운 것)만 읽는다 |
| 읽는 말을 마이크가 다시 듣는다 | 듣기를 시작하면 멎고, 녹음 중에는 새로 읽지 않는다 |
| 읽는 말이나 옆의 말이 승인이 된다 | 음성으로는 승인, 질문의 답, `/`와 `!` 명령이 안 된다 |
| 끝없이 읽는다 | 답마다 2,000자, 문장마다 500자 |
| 비밀을 소리로 읽는다 | 켠 사람에게만, 화면에 있는 답의 글만 읽는다. 가려 주지는 않는다 |
| UI가 끝난 뒤에도 말한다 | UI가 끝날 때 죽인다(창은 종료 hook에서도). 신호로 죽은 UI가 띄운 것은 읽던 한 문장을 마치고 끝날 수 있다 |

### 6.4 시험

소리와 마이크 없이 돈다(`issue_…`, `crates/client`와 두 UI): 읽어 주는 프로그램의 자리에 stdin을 파일에 적는 shell script를 둔다. 실제 음성의 품질과 Linux의 두 프로그램은 확인하지 않았다.

## 7. 출처 (2026-12-24에 읽음)

- Apple `SpeechTranscriber`, `DictationTranscriber`, `AssetInventory` (macOS 26.0부터): https://developer.apple.com/documentation/speech/speechtranscriber , https://developer.apple.com/documentation/speech/assetinventory
- Apple, 음성 인식 권한: https://developer.apple.com/documentation/speech/asking-permission-to-use-speech-recognition
- Apple `NSMicrophoneUsageDescription`, `com.apple.security.device.audio-input`: https://developer.apple.com/documentation/bundleresources/information-property-list/nsmicrophoneusagedescription
- Apple TN3127 (2022-05-03, 2024-04-02 고침): https://developer.apple.com/documentation/technotes/tn3127-inside-code-signing-requirements
- Apple, Mac 받아쓰기: https://support.apple.com/guide/mac-help/use-dictation-mh40584/mac
- Apple, macOS 기능 지원 지역: https://www.apple.com/macos/feature-availability/
- Microsoft 음성 입력: https://support.microsoft.com/en-us/windows/use-voice-typing-to-talk-instead-of-type-on-your-pc-fec94565-c4bd-329d-e59a-af033fa5689f
- WSLg: https://github.com/microsoft/wslg
- whisper.cpp 모델: https://github.com/ggml-org/whisper.cpp/blob/master/models/README.md , https://huggingface.co/ggerganov/whisper.cpp
- Whisper 논문 (2022-12): https://arxiv.org/abs/2212.04356
- Claude Code 음성 입력: https://code.claude.com/docs/en/voice-dictation
- Secure Keyboard Entry 보고(업체 블로그, 확인 못 함): https://www.getvoibe.com/resources/dictate-in-terminal/
- crates.io: `objc2-speech`, `whisper-rs`
