# Voice input (dictation) design

Status: implemented (#73). The research and the trials are dated 2026-12-24.

What you say is put into the input field as text, at the cursor. That is all it does. It does not send, approve or run a command.

## 1. Decisions

1. macOS 26 or later: a small Swift app, `PieCrustVoice.app`, opens the microphone and makes the text with `SpeechTranscriber` (on-device recognition). The window and the terminal take the same route. The UI starts it through LaunchServices (`/usr/bin/open`), so macOS asks for and records the microphone permission under the helper's name. The terminal does not get the microphone permission (2.1).
2. Linux, WSL2: if the user installs whisper.cpp and names a model in the configuration, the same button and `/받아쓰기` ("dictate") work. If not, one line says how to set it up.
3. The quality on a human voice is checked by the owner after it is built (5.2). In the trials with synthetic speech, English technical terms mixed into Korean sentences were often wrong. So the text is only put at the cursor, is not sent, and can be undone in one step. It is not corrected by rules.

## 2. Comparison

### 2.1 macOS

| | `SpeechAnalyzer` + `SpeechTranscriber` | `SFSpeechRecognizer` (on-device) | System dictation |
|---|---|---|---|
| Version | macOS 26 or later | 10.15 or later | present |
| Korean | Supported. This Mac already has the `ko-KR` model | Supported (`supportsOnDeviceRecognition` = true) | Supported. Apple's list of on-device dictation includes Korean (the model must be downloaded) |
| Permission | Microphone. Recognition of a file worked with no permission at all (5.1) | Microphone + speech recognition | PieCrust has no permission |
| From Rust | Cannot be called. It is a Swift-only API (`Speech.framework/Headers` in SDK 27.2 has only `SF*`) | `objc2-speech` 0.3.2 (2025-10-04), `unsafe` on every call. The workspace has `unsafe_code = "deny"` | No code |

`SpeechAnalyzer` has no Objective-C interface, so a helper program is the smallest route. There is no new crate and no `unsafe`, and the code that opens the microphone is outside the UI process. The route that uses `whisper.cpp` on macOS (`whisper-rs` 0.16.0, 2026-03-12) also needs a model download and a C++ build, so it is left for later.

Permission and signing:

- The `Info.plist` of an app that uses the microphone must have `NSMicrophoneUsageDescription`. It is put only in the helper app. `NSSpeechRecognitionUsageDescription` is needed for the permission request of `SFSpeechRecognizer`. Only `SpeechAnalyzer` is used, so it is not included. This is checked on the first run with a real microphone.
- The signature is ad hoc and does not use the hardened runtime. Turning the hardened runtime on needs the `com.apple.security.device.audio-input` entitlement. The designated requirement of an ad hoc signature matches only that build, so macOS asks again when the helper is rebuilt (TN3127).
- TCC asks for and records a permission for the "responsible process", not for the process that requested it. The responsible process of a program started directly from a terminal is the terminal app, and an app started by LaunchServices is responsible for itself. We did not find this rule in Apple's documentation (only reports from several projects). So it was measured on this Mac. A test app that does not request permission wrote down `responsibility_get_pid_responsible_for_pid` and `AVCaptureDevice.authorizationStatus`.

| How it was started | Responsible process | Microphone status |
|---|---|---|
| Run directly from a shell | The app that started the shell | `authorized` (inherits the parent's permission) |
| `open -n -g` | The test app itself | `notDetermined` |

The real permission dialog was not shown. The owner checks whether the name in the dialog is PieCrustVoice.

### 2.2 Dictation the system already provides

- Window: rune's input view implements `NSTextInputClient` (rune 770d599), so we expect macOS dictation to work too. Not checked.
- Terminal: dictated text arrives as key input. Not checked. If "새 줄" ("new line") arrives as Return, the TUI can send the message. PieCrust's dictation does not make line breaks.
- Windows voice typing (Win+H): it handles Korean, but it is Azure cloud recognition, so the sound leaves the computer. It does not meet PieCrust's conditions, so we do not recommend it. Users using it as their own Windows feature is not something to prevent.

### 2.3 Linux and WSL2

- WSLg starts a PulseAudio server and passes the microphone input over from Windows (`PULSE_SERVER`). WSL2 has no `/dev/snd`, so recording tools that use only ALSA do not work.
- Recognition is whisper.cpp (MIT). The model is downloaded from Hugging Face `ggerganov/whisper.cpp` (MIT).

| File | Size | Korean WER (FLEURS, original model) |
|---|---|---|
| `ggml-small-q5_1.bin` | 190 MB | small 19.6 % |
| `ggml-medium-q5_0.bin` | 539 MB | medium 16.4 % |
| `ggml-large-v3-turbo-q5_0.bin` | 574 MB | Not in the paper (large-v2 is 14.3 %) |

The WER values are from Table 13 of the Whisper paper (arXiv 2212.04356). They are not the values of the quantized models, and not values for mixed-in technical terms.

- Shape of the next step: if the user installs whisper.cpp and a model, the sound captured with `parecord` is handed to `whisper-cli`. PieCrust does not download a model, and no Rust dependency is added.

### 2.4 For reference: other tools

`/voice` in Claude Code is turned on by holding Space or pressing it once, has a 10 minute limit, and sends the sound to Anthropic's servers. It supports Korean. PieCrust does not send sound out.

## 3. Design

### 3.1 What the user sees

- Window: the microphone button on the input field, ⇧⌘R (Ctrl+Shift+R on Linux), and `/받아쓰기`. Terminal: `/받아쓰기`. Pressing turns it on and pressing again ends it. There is no press-and-hold (the terminal does not know when a key is released). The terminal has no shortcut. No Ctrl letter is left. So it can be turned on only from an empty input field, and while recording you can type and move the cursor as usual.
- Enter while recording only ends the recording and does not send.
- One line while listening: `● 듣는 중 0:07 / 1:00` ("listening") and the end of the text recognized so far. The input field does not change.
- When it ends, the whole text is put at the cursor once (`Chat::mention`). It is not sent. It can be undone in one step: ⌘Z in the window; in the terminal, Ctrl+Z before you edit the text after that.
- Esc discards it. When an approval card opens, the recording ends and the text up to then is put in. Moving to another session or screen discards it.
- It stops after 1 minute and puts the text in. Text over 4,000 characters is cut.
- The one line when it does not work: no program (how to build it; macOS older than 26 gets the same line), microphone denied (where in System Settings), no microphone, unsupported device, no speech recognized. If there is no model, the window has a "받기" ("download") button and the terminal has `/받아쓰기 받기` ("dictate download"; the line says so), and only then does macOS download the model (Apple does not state its size).

### 3.2 Processes

```
UI ── /usr/bin/open -n -g PieCrustVoice.app --args --connect <socket> ko-KR
UI ◀── ~/.piecrust/voice-<pid>-<n>/s (0700) ──▶ helper ── microphone → SpeechTranscriber
        one JSON line at a time ◀   ▶ "stop", the helper exits when it closes
```

- The session process, the sandbox and the protocol do not change. The code is in `crates/client/src/voice.rs`, and both UIs use it.
- The UI creates the socket. The folder is 0700, each side checks the other's user, and the helper also checks the other side's program. The sandbox cannot open a Unix socket and cannot reach that folder either.
- The helper is looked for only next to the UI executable, or in the app's `Contents/Helpers`. `PATH` and the workspace are not searched.
- What the helper sends: `listening`, `partial`, `final`, `installed`, `error{code}`. A line over 64 KiB or of an unknown shape is a failure.
- Time: the helper and the UI each keep to 60 seconds. It is a failure if there is no text within 15 seconds after ending. It is a failure if the helper does not arrive within 10 seconds. It is also a failure if a helper that arrived does not start listening within 60 seconds (the time in which macOS asks for the microphone permission falls here).
- Sound is not written to a file and the text is not left in a log. A model is downloaded only with `--install`, which is called only when the user presses "받기" ("download").
- `piecrust-voice --file <audio file>` writes the speech in the file as text. No permission is needed.

Linux, WSL2: the output of `parec` (16 kHz raw) is collected in memory; when it ends, it is written as a 0600 wav in a 0700 folder, given to `whisper-cli -l ko`, and deleted. The configuration is `{"model": "...", "whisper": "...", "recorder": "..."}` in `~/.local/share/piecrust/voice.json` (PieCrust's folder, which the sandbox cannot write), and only full paths are accepted. The default of `whisper` is `/usr/local/bin/whisper-cli` and of `recorder` is `/usr/bin/parec`. PieCrust does not download a model. Check a downloaded model by comparing the value of `shasum <file>` with the SHA in the table in whisper.cpp [`models/README.md`](https://github.com/ggml-org/whisper.cpp/blob/master/models/README.md). It was tested only with fake programs.

### 3.3 Threats

| Threat | What stops it |
|---|---|
| Sound leaves the computer | Only on-device recognition is used. There is no cloud, API key or account |
| Another program uses the microphone permission given to the terminal | The terminal does not get the permission. Only the helper app does |
| Code inside the sandbox reaches the microphone or the socket | seatbelt `(deny default)`: the microphone, the speech services and Unix sockets are all absent |
| The sandbox changes the configuration so that the UI runs another program | The configuration is only in PieCrust's folder. Configuration in the workspace is not read |
| Recording is left on | A visible status line, the 60 second limit, the socket closes and the helper exits if the UI dies, and the macOS microphone indicator. If the conversation is covered, it is discarded and you are told so |
| Speech from a person nearby or from a video becomes an instruction | It is only put into the input field. Sending, approving and running a command by voice do not work. Enter within 1 second after the dictated text appears on screen does not send. If it ended because of the 60 second limit or an approval card, you are told that it ended by itself |
| What was being dictated stays on disk and in processes | Before the UI quits it waits a little for the recording program and whisper to end. If the UI died, that `voice-*` folder is deleted the next time dictation starts. A folder in use is locked and is not touched. A whisper started by a dead UI finishes its work and exits |
| Control characters or direction characters are mixed into the text | It goes through the same cleanup as a paste, and line breaks become spaces |
| Another program outside the sandbox starts the helper and borrows the already permitted microphone | The protection covers only other users and code inside the sandbox. A program of the same user running outside the sandbox can borrow the helper and get dictated text for up to 60 seconds at a time, and the macOS microphone indicator is shown meanwhile. The helper looks at the other side's name and folder, but this cannot tell apart a program that becomes `piecrust` after listening |
| Another program's code runs inside the helper and uses the microphone | The helper is signed with the hardened runtime and `com.apple.security.device.audio-input` alone. `DYLD_INSERT_LIBRARIES` is ignored. This protection holds only when System Integrity Protection is on (the default on a Mac). It cannot stop this on a Mac where it is off. `scripts/build-voice.sh` checks the signature, and where SIP is on it also checks that the variable is ignored. Where SIP is off, it says that this was not checked |

### 3.4 Tests

They run without a microphone (`issue_73_*`, `crates/client` and both UIs). A shell script stands in for the recording program and whisper, and a thread that connects to the socket stands in for the helper. The Swift code is only built, with `-warnings-as-errors`, in the gate on macOS and in CI.

### 3.5 What each system gets

| System | Window and terminal |
|---|---|
| macOS 26+ (Apple silicon) | Button and `/받아쓰기`, Korean, on-device |
| macOS older than 26, or built without a Swift compiler | One line saying how. macOS dictation can still be used |
| Linux, WSL2 | Works after installing whisper.cpp and a model |
| Windows | None |

The only language in v1 is `ko-KR`.

## 4. For a person to check

1. After `scripts/build-voice.sh target/debug`, whether turning it on in the window or the terminal asks only for the microphone, under the name PieCrustVoice.
2. Whether the terminal app does not newly appear in the microphone list of System Settings.
3. The quality of the text from speech (5.2).

## 5. Trials (spike)

### 5.1 What was done

macOS 27.2.1, arm64, SDK 27.2. Only files made with `say` were fed to `SpeechAnalyzer.analyzeSequence(from:)`. There was no microphone, permission request or model download. Text came out while `SFSpeechRecognizer.authorizationStatus()` stayed `notDetermined`. Installed models: `SpeechTranscriber` has `ko-KR`; `DictationTranscriber` has `ko-KR`, `en-US`. A file of about 6 seconds took 0.2~0.6 seconds (`SpeechTranscriber`) and 1~3 seconds (`DictationTranscriber`).

The sentences and the recognized text are test data and are quoted as they were. Row 1 says "run cargo test again and change the timeout in the session Rust file to thirty seconds". Row 2 says "change the timeout of this function to 30 seconds, git commit, then make a pull request". Row 3 says "add a description of the macOS sandbox to the README file, and find in the log why CI failed".

| What was said (voice) | `SpeechTranscriber` ko-KR | `DictationTranscriber` |
|---|---|---|
| 카고 테스트를 다시 돌리고, 세션 러스트 파일의 타임아웃을 삼십 초로 바꿔줘. (Yuna) | 하고 테스트를 다시 돌리고 세션 러스트 파일의 타임아웃을 30초로 바꿔줘. | (ko) 태국 텍스트를 다시 돌리고 섹션 레스트 파일의 타임아웃을 30 초로 바꿔줘 |
| 이 function 의 timeout 을 30초로 바꾸고 git commit 한 다음 pull request 를 만들어줘. (Yuna) | 이 펑크션을 타임아웃을 30초로 바꾸고 직 커밋 한 다음 풀 리퀘스트를 만들어줘. | (ko) 이 30 초로 바꾸고 들어줘 |
| README 파일에 macOS sandbox 설명을 추가하고, CI 가 실패한 이유를 log 에서 찾아줘. (Yuna) | 리에을 파일에 메고S 샌드국스 설명을 추가하고 시I가 실패한 이유를 로그에서 찾아줘. | (ko) 파일 설명을 추가 하고 실패한 이유를 로그에서 찾아줘 |
| Run cargo test again, change the timeout in session dot rs to thirty seconds, then open a pull request. (Samantha) | (ko model) Run Cargo Test agin Change time out insion Dores t 3secons Than open apl request. | (en-US) Run cargo test again change the timeout in session.test to 30 seconds then open a pool request |

- When the same mixed sentences were made with another Korean voice (Reed), the English words came out as if spelled out and the results were much worse. It depends heavily on how the synthetic voice reads English words.
- Putting technical terms into `AnalysisContext.contextualStrings` did not change a single character of the results.
- Conclusion: Korean sentences are usable, and `SpeechTranscriber` is clearly better than `DictationTranscriber`. Mixed-in English terms cannot be trusted. Synthetic speech is not human speech, so the quality is judged by 5.2.

### 5.2 Quality check

Record instruction sentences in your usual way of speaking (m4a, wav) and look at the text with `target/debug/PieCrustVoice.app/Contents/MacOS/piecrust-voice --file <audio file>`. If fixing the text is not faster than typing, get approval for a comparison trial of whisper `large-v3-turbo-q5_0` (574 MB, MIT).

## 6. Voice conversation

Speaking back and forth (parity C13, the third route of section 3). Recognition is the dictation above, unchanged, and answers are read by the system's read-aloud. There is no new dependency, cloud or download. The microphone helper does nothing more than before.

### 6.1 What the user sees

- It is off at first. The window and the terminal turn it on and off with `/음성대화` ("voice conversation"), and the window also turns it off with `음성 대화 끄기` ("turn voice conversation off") on the bottom line. While it is on, `● 음성 대화` ("voice conversation") is visible on every page (except while an approval card covers it).
- You press to send. Press once to start listening; press again to end, and what was heard is sent. What you press is, in the window, the microphone button, ⇧⌘R, `/받아쓰기`, or Enter while recording; in the terminal, Enter on an empty input field (start) and Enter while recording (send).
- A recording that ended by itself (60 second limit, speech stopping, approval card, error) is not sent, and the text is left in the input field. Enter within 1 second still does not send. If the input field has other text, the model is asking a question, or what was heard starts with `/` or `!`, it is not sent even if you ended it by pressing.
- Only the text of the answer is read, sentence by sentence as it arrives. Short answers between tools are read too. Thinking, tool output, code blocks, tables and addresses are not read, and once per answer it says `코드 생략` ("code omitted"). Up to 2,000 characters of one answer are read, then it says `나머지는 화면에서 보세요` ("see the rest on the screen").
- When it waits for an approval it says only `승인을 기다립니다` ("waiting for approval"), and when the model asks a question only `답을 기다립니다` ("waiting for an answer"). The content is not read; what was being read is dropped and this is said first.
- It stops at once on: Esc while reading (in the terminal Ctrl+C too; the first one only stops the reading), the start of listening, stopping the work, another session, closing the window. The rest of that answer is not read either.

### 6.2 The read-aloud programs

| System | Program | How the text is given |
|---|---|---|
| macOS | `/usr/bin/say` (the voice set in System Settings) | stdin |
| Linux, WSL2 | `/usr/bin/espeak-ng`, otherwise `/usr/bin/spd-say` | stdin |

If neither exists, it does not turn on and says what to install. `PATH` is not searched. One program is started per sentence, and it is killed to stop. `spd-say` has a daemon do the speaking, so `spd-say -C` is also called (speech queued by other programs stops too). That is why `espeak-ng` is chosen first.

### 6.3 Threats

The text of an answer is made by the model, and code inside the sandbox can make it up.

| Threat | What stops it |
|---|---|
| The text becomes an option of the read-aloud program or is visible to another user | It is not given as an argument, only through stdin |
| The `[[...]]` commands of `say` (volume, pause, speed), the `[[...]]` phonemes of `espeak-ng` | A space is put between adjacent `[`. Making a file with `say -o` showed that it follows them as they are and does not follow them with the space added |
| `spd-say` reads a line starting with `!-!` as a command | A space is put in front of the line |
| Control characters | Only the text drawn on the screen (already stripped) is read |
| The microphone hears the spoken words again | It stops when listening starts, and nothing new is read while recording |
| Words being read or spoken nearby become an approval | Approvals, answers to questions, and `/` and `!` commands do not work by voice |
| It reads without end | 2,000 characters per answer, 500 characters per sentence |
| A secret is read out loud | It reads only for the person who turned it on, and only the answer text that is on the screen. It does not hide anything |
| It speaks after the UI has ended | It is killed when the UI ends (in the window, also in the exit hook). What was started by a UI that died from a signal can finish the one sentence being read and then end |

### 6.4 Tests

They run without sound and without a microphone (`issue_…`, `crates/client` and both UIs): a shell script that writes its stdin to a file stands in for the read-aloud program. The quality of the real voices and the two Linux programs were not checked.

## 7. Sources (read on 2026-12-24)

- Apple `SpeechTranscriber`, `DictationTranscriber`, `AssetInventory` (from macOS 26.0): https://developer.apple.com/documentation/speech/speechtranscriber , https://developer.apple.com/documentation/speech/assetinventory
- Apple, speech recognition permission: https://developer.apple.com/documentation/speech/asking-permission-to-use-speech-recognition
- Apple `NSMicrophoneUsageDescription`, `com.apple.security.device.audio-input`: https://developer.apple.com/documentation/bundleresources/information-property-list/nsmicrophoneusagedescription
- Apple TN3127 (2022-05-03, revised 2024-04-02): https://developer.apple.com/documentation/technotes/tn3127-inside-code-signing-requirements
- Apple, dictation on Mac: https://support.apple.com/guide/mac-help/use-dictation-mh40584/mac
- Apple, regions where macOS features are supported: https://www.apple.com/macos/feature-availability/
- Microsoft voice typing: https://support.microsoft.com/en-us/windows/use-voice-typing-to-talk-instead-of-type-on-your-pc-fec94565-c4bd-329d-e59a-af033fa5689f
- WSLg: https://github.com/microsoft/wslg
- whisper.cpp models: https://github.com/ggml-org/whisper.cpp/blob/master/models/README.md , https://huggingface.co/ggerganov/whisper.cpp
- Whisper paper (2022-12): https://arxiv.org/abs/2212.04356
- Claude Code voice input: https://code.claude.com/docs/en/voice-dictation
- Secure Keyboard Entry report (a vendor's blog, could not be checked): https://www.getvoibe.com/resources/dictate-in-terminal/
- crates.io: `objc2-speech`, `whisper-rs`
