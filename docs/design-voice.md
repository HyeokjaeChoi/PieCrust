# 음성 입력(받아쓰기) 설계

상태: 제안. 제품 코드는 아직 없다. 조사와 시험 날짜는 2026-12-24다.

말한 것을 입력란의 커서 자리에 글로 넣는다. 그것으로 끝이다. 보내기, 승인, 명령 실행은 하지 않는다.

## 1. 권고

1. 창(GUI): 마이크 버튼. 작은 Swift 프로그램 `piecrust-voice` 하나가 마이크를 열고 macOS의 `SpeechTranscriber`(기기 안 인식)로 글을 만든다. macOS 26 이상.
2. 터미널(TUI): 첫 단계에서는 만들지 않는다. macOS 받아쓰기(시스템 기능)를 쓰라고 도움말에 한 줄 적는다. 터미널에 마이크를 허용하면 그 터미널에서 띄운 모든 프로그램이 같은 허용을 받을 수 있어서다. 4.3의 확인에서 시스템 받아쓰기가 안 되거나 눈에 띄게 나쁘면 `/받아쓰기`를 더한다(헬퍼와 client 코드를 그대로 쓴다).
3. Linux, WSL2: 첫 단계에 없다. 다음 단계 후보는 사용자가 직접 설치한 whisper.cpp다.
4. 코드를 쓰기 전에 사람 목소리로 한 번 시험한다(5.2). 합성 음성 시험에서는 한국어 문장에 섞인 영어 기술 용어가 자주 틀렸다.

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

- 마이크를 쓰는 앱의 `Info.plist`에 `NSMicrophoneUsageDescription`이 있어야 한다. `NSSpeechRecognitionUsageDescription`은 `SFSpeechRecognizer`의 권한 요청에 필요하다. `SpeechAnalyzer`만 쓰므로 넣지 않는다. 실제 마이크로 첫 실행 때 확인한다.
- `scripts/bundle-macos.sh`는 ad hoc 서명이고 hardened runtime이 아니다. hardened runtime을 켜면 `com.apple.security.device.audio-input` entitlement가 더 필요하다.
- ad hoc 서명의 designated requirement는 그 빌드에만 맞으므로 다시 빌드하면 macOS가 마이크 허용을 다시 묻는다(TN3127). 그대로 둔다.
- 터미널에서 띄운 프로그램의 마이크 요청은 터미널 앱의 것으로 묻는다. Terminal.app은 물을 수 있고(private entitlement `tcc.allow-prompting`), VS Code에는 사용 설명 문구가 있다(둘 다 이 Mac에서 확인). 문구가 없는 터미널에서는 거절되거나 프로그램이 죽을 수 있다(확인 못 함).

### 2.2 시스템이 이미 주는 받아쓰기

- 창: rune의 입력 view는 `NSTextInputClient`를 구현하고 받아쓰기의 여러 줄 입력을 다루는 시험이 있다(rune 770d599, `rune-window/src/macos/view.rs`, `tests.rs`의 `macos_ime_multiline_dictation_commits_marked_and_direct_text`). 그래서 될 것으로 보지만, 마이크를 켜지 않았으므로 PieCrust에서 실제로는 확인하지 않았다. 받아쓰기 단축키나 마이크 키로 켠다. PieCrust에는 메뉴 막대의 "받아쓰기 시작" 항목이 없다.
- 터미널: 받아쓴 글은 키 입력으로 들어온다. 확인 못 함. 알려진 함정은 터미널의 Secure Keyboard Entry가 받아쓰기를 막는다는 보고(업체 블로그)다. "새 줄"이라고 말해 Return이 들어가면 TUI는 메시지를 보낼 수 있다. 이것도 확인할 것.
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

## 3. 설계 (macOS 첫 단계)

### 3.1 사용자가 보는 것

창:

- 입력란 옆의 마이크 아이콘 버튼. 단축키 ⇧⌘R. 누르면 켜고 다시 누르면 끝낸다. 누르고 있기는 만들지 않는다(터미널은 키를 뗀 것을 모르고, 방식은 하나가 낫다).
- 듣는 동안 입력란 위에 한 줄: `● 듣는 중 0:07 / 1:00 · 다시 눌러 끝내기 · Esc 취소`와 지금까지 알아들은 글(흐리게). 입력란은 그동안 바뀌지 않는다.
- 끝내면 글 전체를 커서 자리에 한 번 넣는다. 앞이 낱말이면 한 칸 띄운다. 보내지 않는다.
- Esc는 버린다(이때 Esc는 작업을 멈추지 않는다).
- 승인 창이 열리면 녹음을 끝내고 그때까지의 글을 넣는다. 다른 세션이나 화면으로 가면 버린다.

터미널: 첫 단계는 도움말 한 줄("음성 입력: macOS 받아쓰기를 켜고 말하세요"). 나중에 `/받아쓰기`를 더하면 상태 줄은 위와 같고 Enter가 끝내기(보내지 않음), Esc가 취소다.

오류와 빈 상태(짧은 한국어):

- macOS 26 미만, 헬퍼 없음, 지원 안 되는 기기: 버튼을 보이지 않는다. 도움말에 시스템 받아쓰기를 적는다.
- 마이크 거절: `마이크를 쓸 수 없습니다. 시스템 설정 > 개인정보 보호 및 보안 > 마이크에서 허용하세요.`
- 모델 없음: `한국어 음성 모델이 없습니다.`와 "받기" 버튼. 누를 때만 Apple의 시스템 모델을 받는다(크기는 Apple이 알리지 않는다).
- 입력 장치 없음, 알아들은 말 없음, 인식 실패: 각각 한 문장.
- 시간 끝: 1분에 멈추고 글을 넣는다. 4,000자를 넘으면 자르고 알린다.

### 3.2 프로세스

```
UI (창) ── piecrust-voice ko-KR ── 마이크 → SpeechTranscriber (기기 안)
  ↑ stdout: JSON 한 줄씩          ↓ stdin: "stop\n", 끊기면 취소
  커서 자리에 글 넣기
```

- 세션 프로세스, 샌드박스, protocol은 바뀌지 않는다. 소리와 헬퍼는 UI 쪽에만 있다.
- 헬퍼는 UI 실행 파일 옆에서만 찾는다(`piecrust-session`과 같은 규칙). `PATH`와 workspace는 보지 않는다. 환경 변수는 비우고 `HOME`만 주며 작업 폴더는 `/`다.
- 출력: `listening`, `partial`, `final`, `error{code}`. 한 줄 64 KiB를 넘거나 모르는 모양이면 죽이고 실패로 본다.
- 헬퍼는 stdin이 끊기면 바로 끝난다. 60초 제한은 헬퍼가 지키고, UI는 75초에 죽인다. 소리를 파일에 쓰지 않고 글을 log에 남기지 않는다.
- 모델 내려받기는 `piecrust-voice install ko-KR`이고 사용자가 버튼을 눌렀을 때만 부른다. 헬퍼가 혼자 받지 않는다.

### 3.3 위협

| 위협 | 막는 것 |
|---|---|
| 소리가 밖으로 나간다 | 기기 안 인식 API만 쓴다. 클라우드, API key, 계정이 없다 |
| 샌드박스 안의 코드가 UI에 준 마이크 허용을 물려받는다 | seatbelt `(deny default)`: `device-microphone`도 음성 서비스 mach-lookup도 없다. 시험으로 고정한다 |
| 녹음이 켜진 채 남는다 | 보이는 상태 줄, 60초 제한, UI가 죽으면 stdin이 끊겨 종료, macOS의 마이크 표시 |
| 옆 사람이나 영상의 말이 지시가 된다 | 입력란에 넣기만 한다. 사용자가 읽고 보낸다. 음성으로 보내기, 승인, slash 명령 실행이 안 된다 |
| 글에 제어 문자나 방향 문자가 섞인다 | 붙여넣기와 같은 정리를 거치고 줄바꿈은 빈칸으로 바꾼다 |
| 터미널에 준 마이크 허용을 다른 프로그램이 쓴다 | 첫 단계에서 TUI는 녹음하지 않는다 |
| 다른 프로그램이 헬퍼를 바꿔치기한다 | 다른 헬퍼와 같은 신뢰(앱 안, 서명으로 봉인) |

`/` 로 시작하는 받아쓴 글도 메뉴를 고르지 않는다. 고르기는 키 입력만 한다.

### 3.4 중요 경로와 시험

마이크 없이 돈다. 가짜 헬퍼(정해진 줄을 내는 script)를 쓴다. 첫 단계에서 `docs/critical-paths.md`의 끝에 더한다(게이트 파일이라 소유자가 병합한다).

| 불변식 | 첫 시험 |
|---|---|
| 받아쓴 글은 입력란에 들어갈 뿐 보내지지 않는다 | `dictated_text_is_inserted_and_not_sent` |
| 붙여넣기처럼 정리한다 | `dictated_text_loses_control_and_direction_characters` |
| 녹음은 UI보다 오래 살지 않는다 | `dropping_a_recording_ends_the_helper` |
| 제한 시간이 지나면 끝난다 | `a_recording_past_its_limit_is_killed` |
| 승인 창이 열리면 끝나고, 화면을 떠나면 버린다 | `an_approval_ends_the_recording`, `leaving_the_chat_cancels_the_recording` |
| 헬퍼가 살아 있는 동안 상태가 보인다 | `the_recording_row_stays_while_the_helper_runs` |
| 이상한 출력은 실패다 | `an_unknown_or_overlong_line_fails_the_recording` |
| 헬퍼는 옆에서만 가져온다 | `the_voice_helper_is_only_taken_from_beside_the_program` |
| 샌드박스는 마이크를 못 연다 | `the_sandbox_profile_grants_no_microphone_or_audio_service` |

Swift 코드는 macOS CI(`macos-26`)에서 컴파일만 확인한다. 인식은 그 runner에 모델이 있다고 볼 수 없어 CI에서 돌리지 않는다. 릴리스 전에 사람이 한 번 말해 본다.

### 3.5 시스템마다 받는 것

| 시스템 | 창 | 터미널 |
|---|---|---|
| macOS 26+ (Apple silicon) | 마이크 버튼, 한국어, 기기 안 | 시스템 받아쓰기 |
| macOS 26 미만 | 시스템 받아쓰기 | 시스템 받아쓰기 |
| Linux | 없음 | 없음 |
| WSL2 | 없음 | 없음(Win+H는 클라우드라 권하지 않는다) |

v1의 언어는 `ko-KR` 하나다. `en-US`의 `SpeechTranscriber` 모델은 이 Mac에 없어서 시험하지 못했다.

### 3.6 크기와 파일

새 dependency와 `unsafe` 없음. 대략 450줄(시험 포함).

- `apps/voice/main.swift` (새, 약 150줄): 마이크, 인식, JSON 출력, `install`.
- `scripts/build-voice.sh` (새): `swiftc`로 `target/<profile>/piecrust-voice`. Command Line Tools만으로 빌드된다(확인).
- `scripts/bundle-macos.sh`: 헬퍼 빌드, 복사, 서명, `NSMicrophoneUsageDescription`. 문구: `받아쓰기를 켠 동안에만 마이크를 씁니다. 소리는 이 Mac에서만 글로 바꾸며 저장하거나 보내지 않습니다.`
- `crates/client/src/voice.rs` (새, 약 120줄 + 시험): 헬퍼 시작, 줄 읽기, 끝내기.
- `apps/gui`: 버튼, 상태 줄, `kit/icons.rs`의 `mic`.
- `apps/tui`: 도움말 한 줄.
- `GLOSSARY.md`에 "받아쓰기", `docs/critical-paths.md`에 위의 줄.

입력란과 그 주변 줄은 `m7/composer`의 것이다. 이 작업이 입력란에 바라는 것은 "이 글을 커서 자리에 넣기" 하나(그 branch의 `mention`과 같은 모양)이고, 버튼과 상태 줄의 자리는 그 branch가 병합된 뒤에 더한다.

## 4. 사람이 확인할 것

4.1 첫 실행의 권한 창: 마이크만 묻는지, ad hoc 앱 이름으로 묻는지.
4.2 창에서 시스템 받아쓰기가 입력란에 들어가는지(한국어, 조합 중인 글자 포함).
4.3 터미널(쓰는 것)에서 시스템 받아쓰기: 한국어가 들어가는지, "새 줄"이 메시지를 보내 버리는지.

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

### 5.2 코드를 쓰기 전에

사용자가 평소 말투로 지시 문장 3~5개를 녹음해 파일(m4a, wav)로 주면, 같은 시험 프로그램에 넣어 글을 본다. 우리 쪽은 권한이 필요 없다. 고쳐 쓰는 것이 타자보다 빠르지 않으면 버튼을 만들지 않고, whisper `large-v3-turbo-q5_0`(574 MB, MIT)의 비교 시험을 승인받는다.

## 6. 출처 (2026-12-24에 읽음)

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
