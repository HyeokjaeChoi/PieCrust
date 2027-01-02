# M0 S2: rune, toolchain, build cost

2026-12-23. **Result: pass. Use `1.100.1`.** Window, headless tests, clippy and release build work on `ubuntu-26.04`, `macos-26` and `windows-2025` with both `1.100.1` and `1.99.1`. One fix was needed: on Windows the debug window needs a larger main-thread stack.

Throwaway code: branch `spike/s2-rune` (`a536309`), directory `spike/s2`, workflow `.github/workflows/spike-s2.yml`. No PR, no setting changed, this spike pushed nothing to `main` (`main` moved from `cbf36a0` to `ce6b252` during the run through other work).

## Two things that change the plan

1. **`rustup run <ver> cargo` does not pin the toolchain on this Mac** (plan 2.8, `gate.sh`). `cargo` is rustup's, but it finds `rustc` and `cargo-clippy` on `PATH`, where Homebrew comes first: `rustup run 1.99.1 cargo build` compiled with Homebrew `rustc 1.100.0` (the version the plan bans), and `clippy` reported `0.1.100`. A `rust-toolchain.toml` with plain `cargo` also used Homebrew. What works (checked: `cargo`, `rustc`, `clippy` all match):

   ```sh
   PATH="$(dirname "$(rustup which --toolchain 1.100.1 rustc)"):$PATH" cargo build
   ```

   `gate.sh` should also assert that `rustc -V` equals the pin.
2. **Windows debug window: stack overflow** (`0xC00000FD`, "thread 'main' has overflowed its stack") with the default 1 MiB, both toolchains. Headless tests passed, so **headless tests alone do not catch this**. Fix in `spike/s2/gui/build.rs`: `cargo::rustc-link-arg-bins=/STACK:8388608` (MSVC only). Measured on a patched exe: debug fails at 1 MiB and works at 2 and 4 MiB; release works at 1 MiB. I did not find which frame overflows. Upstream asks native builds without stack growth for at least 4 MiB of UI-thread stack (`rune-kit-core/src/markdown.rs` docs).

## Recommendation

| | Choice | Why |
|---|---|---|
| Toolchain | `1.100.1` | Passes everywhere; honours `global-min-publish-age` (`1.99.1` warns and ignores it); upstream notes that `1.99.1` miscompiles a safe `PartialEq` on aarch64 at `opt-level = 1`. rune itself pins `1.99.1`, so `1.100.1` gets less testing upstream |
| rune | `770d5997031ed8b092f0b4903035e06f94d26528` | Oldest commit with the Windows Korean IME preedit caret fix (#10118) |

**The rev is under 7 days old until 2026-12-26T05:01:01Z (14:01 KST).** Commit date `2026-12-19T16:01:01+11:00`. No rev is both after the fix and 7 days old today. Cargo's age rule does not cover git dependencies, so this is a manual check.

Not in the rev: `07af780` (2026-12-21, Windows IME reconversion, target cursor, composing state, #10689) and `6405208` (2026-12-22, macOS IME press-and-hold). Consider them at the next bump if the manual Korean test below shows problems.

### What the `rev` pins

- Pins: the rune repository at that commit, so every first-party crate from it (39 compiled for macOS, 49 across all targets; all rune dependencies must use the same URL and rev), including committed prebuilt shaders (`.metallib`, `.dxbc`, `.spv`).
- Does not pin: crates.io dependencies (our `Cargo.lock` does; rune's lock file is not used), rune's `rust-toolchain.toml`, its `.cargo/config.toml` (for example `rust-lld` on Windows MSVC is not applied to us) or its profiles.

### Features used

```toml
rune = { git = "https://github.com/anomalyco/rune", rev = "770d5997...", default-features = false, features = [
    "full-runtime", "text-edit", "accessibility", "metal-backend", "uber-shaders", "x11" ] }
rune-kit = { git = "https://github.com/anomalyco/rune", rev = "770d5997...", default-features = false, features = ["markdown"] }
# dev-dependency only: rune features = ["json"] for Runtime::accessibility_json
```

`rune-kit-core` adds `css-grid`, `icons`, `text-full`, `virtual-list`. Off: embedded fonts (system fonts are used), syntax highlighting (code blocks are plain), devtools, headless/`--snap` tooling. Not tried: `cpu-boot`, `retained-paint`, `partial-damage`, `layer-effects`.

rune and rune-kit bring only 3 registry crates into the macOS build (`bytemuck`, `libc`, `raw-window-handle`). `Cargo.lock` has 248 packages; all 193 registry entries (both members, all targets) were checked against the crates.io index `pubtime`: none is younger than 7 days (newest `autocfg 1.5.2`, 2026-12-14). `tokio` resolved to `1.54.2` because `1.55.0` was 45 hours old.

## CI

Final run [51117595918](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51117595918): all 8 jobs green. First run [51113177544](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51113177544): only the two Windows window probes failed (the stack overflow).

Each runner job: build, 5 tests (4 GUI headless, 1 TUI), `clippy -D warnings`, release build, real window probe.

Seconds, build / test / clippy / release, cold `target` (final run):

| Image | `1.100.1` | `1.99.1` |
|---|---|---|
| `ubuntu-26.04` | 99 / 72 / 44 / 253 | 90 / 64 / 41 / 255 |
| `macos-26` | 165 / 96 / 65 / 386 | 204 / 132 / 78 / 485 |
| `windows-2025` | 117 / 75 / 44 / 338 | 137 / 77 / 47 / 344 |

One sample each; runner variance is large (first run: Windows release 547 s and 427 s). Whole runner job in the final run: 8.4 to 15.6 min.

### Linux system packages (`ubuntu:26.04` bare container, both toolchains)

| For | Packages | Evidence |
|---|---|---|
| Build | `gcc libc6-dev` (plus `ca-certificates git rustup` to get the source and toolchain) | Build passed. `ldd`: only `libgcc_s`, `libm`, `libc`; everything else is `dlopen`ed |
| Headless tests | add `libfontconfig1` (pulls `libfreetype6`, DejaVu fonts) | Without it 3 GUI tests pass and the link test fails: `NotFound { role: "link" }`. With it all pass |
| Real window | add `libxkbcommon0 libxkbcommon-x11-0 libwayland-client0 libxcb1 libx11-6 libvulkan1` and a Vulkan driver (`mesa-vulkan-drivers`); `fonts-noto-cjk` for Hangul | Window opened under Xvfb with these installed; they were not removed one by one |
| CI without a display | `xvfb xauth`, and `python3` for the probe | |

On the hosted `ubuntu-26.04` image only `xvfb xauth libvulkan1 mesa-vulkan-drivers libxkbcommon-x11-0` were installed for the probe (that apt step once took 3 minutes).

## Network: does anything connect without a click?

**No.** A Markdown document with `![remote image](http://127.0.0.1:PORT/image.png)`, `[remote link](.../link)` and `<img src=".../html.png">`:

- Real window (macOS, Ubuntu/Xvfb, Windows): 0 TCP connections in about 10 s; the control request counted 1. On macOS `lsof` showed no socket.
- Headless test: render, hover, 500 ms wait give 0 connections and no `open_url` request.
- The image shows its alt text. The HTML `<img>` is not loaded.

Why, from source: images load only through the app's `.images(resolver)` callback, and `rune-http` is not in the dependency tree. So there is nothing to turn off. To keep it that way:

- Do not call `Markdown::images`, or give it a resolver that does no network I/O.
- Without `on_link`, links are styled text. With `on_link`, a click only calls the handler; show a confirmation and call `tx.open_url` there.
- The default right-click menu offers "Copy Link", and "Open Link" only when `on_link` exists, running the same handler. `.link_menu(false)` removes it (read in source, not exercised).
- Ban `El::href` (opens on press) and direct `open_url` elsewhere, for example with clippy `disallowed_methods`. `Tx::open_url` accepts only `http`, `https`, `mailto`.

## Build cost on this Mac

Apple M2 Pro, 12 cores, 32 GB, macOS 27.2.1. Another build was running; the 1-minute load at step start is in the last row. Downloads excluded (cached). Workspace: `s2-gui` + `s2-tui` (`ratatui 0.30.2`, `tokio`).

| Step | `1.100.1` | `1.99.1` |
|---|---|---|
| Cold `check --all-targets` | 32.7 s | 31.0 s |
| Incremental check | 0.5 s | 0.5 s |
| `clippy` after check | 1.0 s | 0.5 s |
| Incremental clippy | 0.4 s | 0.4 s |
| Test build (after check and clippy) | 46.7 s | 41.1 s |
| Incremental test build | 2.1 s | 1.7 s |
| Release build (thin LTO, 1 codegen unit) | 211.1 s | 156.1 s |
| `target` debug / release | 1.6 G / 1.6 G | 1.6 G / 1.6 G |
| Release `s2-gui` / `s2-tui` | 33.1 MB / 1.11 MB | 33.1 MB / 1.09 MB |
| Load | 10.0 to 13.6 (rose to 50 during release) | 7.3 to 9.5 |

The release difference is load, not the toolchain: an earlier `1.100.1` run at load 6 to 8 gave cold check 28.3 s, test build 41.7 s, release 154.2 s. Incremental means one string literal changed in the small `s2-gui` library; real crates will cost more.

Incremental release build after the same edit (`1.100.1`, load 14.6): 59.7 s, almost all of it recompiling and linking `s2-gui` with thin LTO.

The release profile is the one in plan 7.3, which also keeps `apps/gui` out of `default-members`; these numbers support that.

## APIs for the implementation

Complete, compiling code: `spike/s2/gui/src/{lib,main}.rs` and `gui/tests/headless.rs`.

### Window setup

```rust
let spec = AppSpec {
    setup: Some(|s: &mut State, waker| { let _ = s.waker.set(waker); }), // fn pointer, no captures
    poll: Some(poll),                                                    // start of every frame
    ..AppSpec::without_init("PieCrust", (720.0, 560.0), view)            // view: fn(&State, &mut Cx<State>) -> El
};
spec.with_state(state).run();
```

macOS draws the traffic lights over the content: pad the top when `cx.titlebar_inset() > 0.0`.

Transcript: `col().scroll(ScrollSpec { stick_bottom: true }).child(rows)`, where `rows` is `col().w_full().growth(GrowthSpec::default()).virtual_rows(len, estimate_px, key_fn, row_fn).virtual_rows_append_only()`, each row `Markdown::new(src).missing_image(MissingImage::AltText).on_link(f).build(&kit)`.

### Wake the UI from another thread

Queue, then wake (`Waker = Arc<dyn Fn() + Send + Sync>`):

```rust
if tx.send(markdown).is_ok() && let Some(wake) = waker.get() { wake(); }

fn poll(s: &mut State, _now: f64, _: &mut Tx) -> bool {   // true only if the screen changed
    let before = s.messages.len();
    s.messages.extend(s.inbox.try_iter());
    s.messages.len() != before
}
```

Or without a channel (checked in a real window on macOS):

```rust
let handle = app.handle();   // AppHandle<State>: Clone; take it before run()
std::thread::spawn(move || handle.update(|s: &mut State, _tx| s.messages.push("hi".into())));
// also handle.wake(), handle.quit()
```

A headless test cannot prove waking (it drains on `frame()`); the window probe does.

### Text input

```rust
TextArea::new(&s.draft)                       // s.draft: rune::TextEdit
    .label("Prompt").placeholder("...").width(None).auto_grow(1, 6)
    .on_edit(|s: &mut State| &mut s.draft)
    .on_submit(|s: &mut State, _: &mut Tx| { /* take s.draft.text, reset to TextEdit::default() */ })
    .build(&kit)
```

Return submits, Shift+Return inserts a newline. While composing, the preedit is not in `draft.text` and Return does not submit (checked headless).

### Headless test harness

```rust
let mut rt = app.headless_runtime((720.0, 560.0), Env::new(true /* dark */, 1.0));
for _ in 0..10 { rt.frame(1.0 / 60.0); }
rt.click_by_role("textbox", "Prompt");
rt.ime(Ime::Preedit("한".into(), Some((3, 3)), Vec::new()));   // byte offsets
rt.ime(Ime::Commit("한".into()));
rt.key(KeyEvent::from(Key::Enter));
rt.key(KeyEvent { key: Key::Enter, mods: rune::Mods::SHIFT });
rt.paste("a\nb");
let link = rt.find_by_role("link", "remote link").unwrap();    // rect, role, label, key, path
rt.pointer_move(link.rect[0] + 2.0, link.rect[1] + 2.0);
assert!(rt.take_url_requests().is_empty());                    // opens are recorded, not run
rt.state.messages;                                             // direct state access
```

No display or GPU is needed. It skips `on_ready` (`headless_runtime_with_on_ready` opts in). In debug it needs between 512 KiB and 1 MiB of thread stack (macOS).

### Accessibility tree

```rust
let json = rt.accessibility_json().to_string();   // needs rune feature "json"
// {"role":"multiline-text-input","name":"Prompt","value":"","placeholder":"...","bounds":[..],"actions":[..]}
// {"role":"link","name":"remote link","url":"http://..."}, "heading" with "level", "image" with the alt name
```

`rt.accessibility_tree()` returns the typed `TreeUpdate` (not used). The `accessibility` feature connects NSAccessibility, UIA and AT-SPI in a real window; no screen reader was tried.

## Korean input: steps for the owner

IME behaviour cannot be judged without a person. Run on each real computer:

```sh
git clone -b spike/s2-rune https://github.com/HyeokjaeChoi/PieCrust.git && cd PieCrust/spike/s2
rustup toolchain install 1.100.1 --profile minimal
# macOS / Linux:
PATH="$(dirname "$(rustup which --toolchain 1.100.1 rustc)"):$PATH" cargo run -p s2-gui
# Windows (PowerShell):
#   $env:RUSTUP_TOOLCHAIN="1.100.1"; cargo run -p s2-gui
```

Click the input box, switch to 2-beolsik. Note pass/fail and the OS for each:

| # | Do | Pass |
|---|---|---|
| 1 | Type `안녕하세요` slowly | Each syllable composes in place; the caret sits right after the composing syllable; no loose jamo |
| 2 | With `요` still composing, press Return once | Exactly one message `안녕하세요`; box empty; no leftover or doubled `요`. If a second Return is needed, write that down |
| 3 | Type `가다`, press Left, type `나` | `가나다`; `나` composes between the two; caret after `나` |
| 4 | Type `닭`, press Backspace until empty | `닭`, `달`, `다`, `ㄷ`, empty |
| 5 | Type `한`, Shift+Return while composing, type `글`, then Return | One two-line message `한` / `글` |
| 6 | With `한` composing, press the Hanja key (macOS Option+Return, Windows Hanja key), pick `韓` | Candidate window next to the syllable; `한` becomes `韓`; no newline |
| 7 | While composing, switch to another app and back | The syllable appears once |
| 8 | Type `한`, switch to English, type `abc` | `한abc` |
| 9 | Repeat 1 and 2 after enough messages that the list scrolls, and with 3 or more lines in the box | Same; the candidate window still follows the caret |

Linux: try ibus or fcitx5, on X11 and on Wayland.

## Not tested

- Real Korean IME on any OS (only synthetic IME events). Screen reader.
- A Wayland window; a real GPU on Linux or Windows; x86_64 macOS and Linux aarch64.
- Right-click link menu at runtime; `--snap`; visual check on Windows and Linux (only "window opened").
- The macOS screenshot was taken before the title bar padding fix.
- Where the Windows stack overflow happens, and whether deeply nested Markdown in a release build stays within 1 MiB (the 8 MiB setting covers it).
- Long-transcript performance.

## Rerun

```sh
cd spike/s2                                             # on branch spike/s2-rune
export PATH="$(dirname "$(rustup which --toolchain 1.100.1 rustc)"):$PATH"
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --workspace --release --locked
python3 -I probe.py target/release/s2-gui               # opens a window for 10 s, counts connections
python3 -I stack.py target/debug/s2-gui.exe x.exe 1     # Windows: try another stack reserve
```

CI reruns on any push to `spike/s2-rune`. Local timing used an empty `CARGO_TARGET_DIR` and one string-literal edit per incremental step.

Local side effects: installed toolchains `1.99.1` and `1.100.1` (default still `stable`); rustup updated itself from 1.29.3 to 1.29.4 during that install.
