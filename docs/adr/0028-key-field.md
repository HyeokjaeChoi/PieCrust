# The window takes the key of a maker and hands it to the credential store of the system itself

The page of a maker's key in the GUI has a field. The user pastes the key, presses Enter, and the key is in the Keychain or the Secret Service. Until now the page only showed a command for a terminal ([ADR 0019](0019-model-makers.md#keys)). The owner approved on 2027-01-02 that the window takes keys. The command stays as the second way, behind `터미널에서 넣기` (put in with the terminal), and the TUI has only the command. Tokens for GitHub and for MCP servers are not part of this.

**The window writes, and nobody else is involved.** The process of the window starts the system's own program, writes one line into its standard input, and reads what it says:

| System | Program | What it gets |
|---|---|---|
| macOS | `/usr/bin/security -i` | The command on standard input, the key in it as hex (`-X`) |
| Linux, WSL2 | `/usr/bin/secret-tool store --label=PieCrust service PieCrust account <name>` | The key on standard input |
| Windows, or Linux without `secret-tool` | none | No field. The page shows the command as before |

The program gets an empty environment (on Linux only the two variables that say where D-Bus is), `/` as its folder, and 120 seconds. So the key is in no argument, no environment variable, no file, no command to the session process, no event and no record. The session process, the proxy, pi and the protocol do not change. The session process reads the key later, as before.

## Who may read it, and what the user is asked

- The entry is the same as that of the command: service `PieCrust`, account `<maker>-api-key`, and **an empty list of programs** (`-T ""`). An empty list means that macOS asks for every program, `security` itself included. The page says so beside the field.
- The next question comes when a session reads the key. `항상 허용` (always allow) puts `piecrust-session` on the list of this one entry. Other programs are still asked for.
- Linux has no such list. Whoever reaches the unlocked Secret Service of the user can read it, as with the command.

## Replacing, removing, and what goes wrong

- **Replacing: add first. Only if the Keychain says that there is one, delete it and add again.** `-U` would change the entry in place and keep its old list of readers. Deleting first would lose the old key if the user then does not unlock the Keychain. That is a real danger: a locked Keychain deletes an entry without asking.
- Each command is a process of its own, and the window says "stored" only after that process has said so. The status in its words decides (`-25299`), not the exit code, which is only the last byte of the status.
- A refusal is shown on the page, and what was typed stays in the field for another try. If the old key is already gone by then, the page says that too. What the program itself wrote is never shown, because nobody promises that it does not repeat its input.
- After 3 seconds the page says that the system may be asking for a password. After 120 seconds the program is stopped, and the page says that it is not known whether the key was stored.
- **After a success the page stays, without its field.** It says what comes next, and `닫기` has the keyboard. With the keyboard back in the conversation, a user who pastes a second time would leave the key there in plain sight.
- If the page is closed meanwhile, the result comes as a line above the input.
- **"Stored" means that the program reported no error.** The window does not look whether the entry is there. `find-generic-password` without `-w` would do that without the secret, but we could not rule out that it brings up a second dialog, and it says only that some entry has the name. Of `secret-tool` we do not know whether it reports an error when the user dismisses the dialog of the Secret Service.
- **If the window ends between deleting the old key and adding the new one, neither is there, and nothing says so.** The next session reports that the key is missing.
- Deleting takes the first entry of that name in the user's search list, and adding uses the default keychain. With several keychains these can differ. Then the message about another window can be wrong, but the window never says "stored" wrongly because of it.
- **Spaces and line breaks around the key are cut off.** Anything else than 1 to 1024 visible ASCII characters is no key. The length is that of what was pasted, blanks included: the field holds 1025 characters and cuts the rest, so what was cut is always refused.
- **The key of another maker is refused** where its beginning tells: `sk-ant-`, `sk-or-`, `xai-`, `AIza`. Otherwise it would be sent to the wrong company. Nothing else is guessed.
- A key that is merely wrong shows when the maker answers 401. The window does not try it, since that would be a request to the maker that nobody asked for.
- Two windows: the last one wins, and both say that the key is stored. If both replace at once, a window tries three times and then says so.
- Removing stays a command (README). The window has no button for it.
- A session that did not start for want of a key starts as soon as the key is stored, without a new app. In a session that runs, the harness already has its list of makers, so the window says to end and reopen the session or to start a new one.

**An address of the user's own** ([ADR 0019](0019-model-makers.md#addresses-written-by-the-user)): the key belongs to the address, not to the name in `models.toml`. So the entry is `llm:<address>`, and the page shows the address. Another address under the same name has no key. Such a server may take the key of any maker, so no beginning is refused.

## What the line for `security` can hold

`security -i` splits lines itself: quotes hold words together, a backslash takes the next character as it is, and a new line starts the next command. A key or a name with any of these could run a second command. So none of them gets there:

- The key goes as hex, which has only `0-9a-f`.
- The name of the entry has only `A-Za-z0-9-._~/:[]`, at most 1024 of them, and no `-` at the start. Anything else is refused, not escaped.
- It reads at most 4095 bytes at once and takes the rest for the next command. The line has at most 4000, and the longest key with the longest name fits.

## Why nothing from inside opens, fills or covers the field

- Only the user's press on `API key 넣기` or on a maker in the menu opens the page. There is no event, command, tool, link or slash command of the agent for it. The button stands only under a line that begins with the words of PieCrust itself, and never under text of the agent or the error output of pi.
- The page shows a maker from PieCrust's own table or from `models.toml`, and nothing that came from inside. The field always starts empty, and the program has no way to fill it.
- The sandbox cannot see the window, and nothing tells it that the page is open.
- **A page in the built-in browser can paint something that looks like this page,** and what is typed there goes into the sandbox. The real one covers the whole window and has the maker's name in its title. A page stays inside the frame of its panel.
- **While the page is open, nothing that comes by itself opens over it or takes the keyboard.** Otherwise the rest of a key would be typed into the conversation. That goes for an approval, the end of the connection, another session, a notification and a log, and for a server that the user wanted in their own browser: it does not open there until they press again. A search in the conversation and a closing panel can still change what is behind the page. It keeps the keyboard.
- **An approval therefore waits, and must not run out unseen.** The page says that one waits and until when, the title of the window counts it, and Escape closes the page at any time. Then the approval opens.
- The field is a secure one of the toolkit: dots instead of letters, no copy, no cut, no undo, no spell check and no dictation. On macOS the window turns on secure keyboard entry while the field has the keyboard, so that other programs do not see the keys. The toolkit turns it off when the window or the field loses the keyboard and when the page closes.
- A screen reader hears a password field with the name `API key`, and not what is in it.

## What stays in memory

The text of the field is overwritten when the page closes and when the key is stored, and so are the copies that go to the program. Not overwritten:

- The clipboard, when the key was pasted. PieCrust does not empty the clipboard of the user.
- Copies that the toolkit and the system make of a key press or of pasted text on the way to the field.
- The last key that was pressed, one letter, until the next one. A paste is not in it.

Against a program of the same user outside the sandbox, this protects no more than the command did. Such a program could also replace `piecrust-gui`.

## No test and no build reaches the real store

`system_keys()` is the only way to the real programs. It returns nothing unless the running program is called `piecrust-gui`. Only `main.rs` of the window asks for it. Every window gets its store from outside, and the tests and the examples hand in one of their own or none.

## Seen running, and only read

On 2027-01-02 at 14:05:07 on macOS 27.2.1, in a throwaway keychain file with made-up keys, in a sandbox that could not reach the folders of the user's keychains. `security` was called with the file named in each line. No dialog came up, the login keychain did not change, and the file is deleted.

| Seen | Result |
|---|---|
| An entry added with `-T ""` through `security -i`, beside one added by arguments as the command does | The same access list: no program for reading, and no program for changing the list |
| Adding the same again | Exit code 45, `add-generic-password: returned -25299` |
| Deleting, and deleting what is not there | Exit code 0, and 44 with `returned -25300` |
| A key of 1024 characters, and the name `llm:https://llm.example.com/v1` | Exit code 0 |
| **Deleting from a locked keychain** | **Exit code 0, no question** |

Only read, in Apple's source of `security` and the Security framework, and in the source of the toolkit:

- How lines are split, the 4095 bytes, and that `-U` keeps the old list.
- That adding to a locked Keychain asks for the password first and says only then that the entry is there, and that a user who cancels gets `-128`.
- That the login keychain is found without `HOME`.
- That the toolkit turns secure keyboard entry off in the cases above. That macOS turns it off when the program is killed is an assumption.

Not done: the real Keychain, the real dialog of macOS, a real key, a real window, a real Secret Service, WSL2.

## A check for the owner

With a made-up key and a maker that has none yet. Replace `/Users/you/PieCrust` with the folder of the repository. Go on only if the result is the one that is written there.

1. `/usr/bin/security find-generic-password -s PieCrust -a deepseek-api-key` says `could not be found`. If it lists an entry, stop, or take a maker without one. The command never prints the key.
2. `cd /Users/you/PieCrust && cargo build --workspace --release` ends without an error.
3. `/Users/you/PieCrust/target/release/piecrust-gui` opens the window. In the menu of the models choose `API key가 없는 제공사`, then DeepSeek. The field has the keyboard.
4. In a terminal run `sleep 5; /usr/sbin/ioreg -l -w 0 | /usr/bin/grep -c SecureInput` and click into the field within the 5 seconds. It prints 1 or more. Run it again and stay in the terminal: it prints 0, unless another program has a field for a password open.
5. Paste `FAKE-check-1` and press Enter. The page says that the key is stored, and `닫기` has the keyboard. Press it.
6. The command of step 1 now lists an entry with `"acct"<blob>="deepseek-api-key"`.
7. Open the page again, paste `FAKE-check-2`, press Enter. It is stored, and step 1 lists one entry with a new `mdat`.
8. `/usr/bin/security find-generic-password -s PieCrust -a deepseek-api-key -w` makes macOS ask. Press Deny. If it prints `FAKE-check-2` without asking, the access list is wrong.
9. Lock the login keychain in the app Keychain Access, and store `FAKE-check-3` in the window. macOS asks for the password. Cancel. The page says that nothing was stored, and step 1 still lists the entry. Unlock the keychain.
10. Open the page again, click into the field, and press Cmd+Q. The command of step 4, run in the terminal, prints 0. Open the window again and close it from the field with its red button: 0 again.
11. `/usr/bin/security delete-generic-password -s PieCrust -a deepseek-api-key`, and step 1 says `could not be found` again.

On Ubuntu and WSL2 the same with `secret-tool search service PieCrust account deepseek-api-key` (it prints the key) and `secret-tool clear service PieCrust account deepseek-api-key`.

## Dependencies

None new. The dialog for a file, the process and the pipe are `std`, and the field is the toolkit's. `security-framework` is in the session process already. It was not taken for the window: with it `piecrust-gui` itself would own the entry and be on its list of readers, and nothing would remain that a test could look at without a Keychain.

## Considered Options

- **Send the key to the session process, which writes it.** One program less. But the key would pass the connection, and that carries everything that is recorded.
- **`security add-generic-password -w <key>`.** Every process of the user can read arguments.
- **A file or an environment variable.** The same, and a file stays after a crash.
- **Keep only the command.** The key never touches the window. But it was the first thing that a new user had to do, in another program, with a command that fails if an entry exists. The owner decided against it.
- **Check the key with a request to the maker.** It costs a request that the user did not ask for. The first answer of the maker says the same.

## Tests

- Nowhere but in the store, no argument, no variable, no Debug text, and the access list of the entry: `cp10_key_is_in_an_argument_or_others_read_it_unasked`, `cp10_key_is_in_the_debug_text`, `cp10_gui_key_goes_anywhere_but_into_the_store`.
- One line is one command: `cp10_key_or_name_is_more_than_one_command_to_security`, a property, and `cp10_longest_key_is_cut_or_a_maker_cannot_be_named`, `cp10_gui_long_key_is_cut_and_stored`.
- Replacing: `cp10_replaced_key_is_lost_or_keeps_its_old_readers`.
- A refusal: `cp10_refusal_of_the_store_is_taken_for_a_yes_or_shows_the_key`, `cp10_gui_refusal_of_the_store_is_not_shown_or_loses_the_key`.
- What is no key of this maker: `cp10_field_takes_what_is_no_key_of_this_maker`.
- Nothing else opens it, fills it or takes the keyboard: `cp10_gui_something_else_opens_fills_or_leaves_the_field_of_the_key`, `cp10_gui_text_from_inside_gets_the_button_of_the_key`, `cp10_gui_server_opens_in_the_browser_while_a_key_is_typed`, `cp13_gui_approval_waits_unseen_behind_the_field_of_a_key`.
- The first start: `cp30_gui_stored_key_starts_no_session`. The rest of the page: `cp30_gui_key_page_leaves_a_part_out`.
- No way to the real store from a test, and no field without one: `cp10_test_gets_the_store_of_the_system`, `cp10_gui_field_is_there_without_a_store`.
- No test: the real Keychain and Secret Service, and what macOS asks. The tests play the program with a script.
- No test on Linux without `secret-tool`: that the program of the test gets no store. There it would get none anyway.
- No test: that memory is overwritten. Looking at it afterwards needs `unsafe`.
- No test: that secure keyboard entry is turned on and off. The toolkit does not ask macOS for it in a test.
- No test: that a break inside a pasted key is noticed. The field of one line drops it, and the joined key gets the maker's 401.
