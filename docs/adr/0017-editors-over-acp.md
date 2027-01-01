# Editors use a session over ACP, and approval happens only on PieCrust's screens

`piecrust acp` is a program that an editor starts over stdio. As an agent of version 1 of the [Agent Client Protocol](https://agentclientprotocol.com/protocol/v1/overview), it passes the editor's words to the session process and the session's events to the editor. To the session process it is one screen like the TUI or GUI ([ADR 0003](0003-session-process.md)). So the same session can also be opened on PieCrust's screens at the same time.

**Nothing can be approved in the editor.** When an approval is needed, the editor is told only the kind of thing waiting (git push, new domain, host command, MCP call) and the command that opens that session in PieCrust (`piecrust --resume <ID>`). PieCrust's screen draws the question and it is answered there. If nobody opens it, it is refused after 30 minutes like other questions. The line saying it is waiting appears once in the conversation and stays in the status of the running tool call the whole time it waits, and when it is refused after 30 minutes, that is said in the conversation. Stopping in the editor (`session/cancel`) refuses the waiting approval too. This program has no code that sends an approval, so nothing the editor sends becomes an approval.

**The file reading and writing and the terminal that the editor offers are not used.** The editor does them outside the sandbox with the user's rights. Reading would bring in `.env*`, which the sandbox blocks, `denied_paths` and files outside the workspace, and the terminal is a host command without approval. The specification only recommends that the editor check paths (SHOULD), and version 2 removed both features. The agent reads files on disk inside the sandbox as now.

**MCP servers that the editor gives are not used either.** The only servers used are those the user wrote in `mcp.toml` ([ADR 0011](0011-mcp-servers.md)). The editor's list may have come from the repository's settings. The conversation says how many were not used. Names and environment variables are not written.

**Content attached to a prompt follows the rules of attached files.** The editor sends bytes, so no path is opened to read. Images and pasted text (`image`, `resource`) are, like files attached on other screens, told apart by content, counted and measured, kept as read-only copies, and their names go to the model only as data. If the name or content looks like a secret, or the path is `.env*` or `denied_paths`, that prompt is not sent and the answer says which file caused it. A `file:` address is not sent even if which file it is cannot be known. Other screens ask once more here, but here there is no place to ask. A link (`resource_link`) passes only the path, and the sandbox reads it inside. Audio is not accepted.

Finding a path in an address that is not `file:` is **help that prevents mistakes, not a boundary.** The editor runs with the user's rights and can send the same text without an address. Each editor has its own addresses and most are not files (conversation, diagnostics, diff), so unknown ones are sent. Web addresses are not looked at. For the rest, `%XX` and `+` are decoded up to twice in the path and each query value, and if a closed path or a secret's name comes out, it is not sent.

**Mode, model and reasoning effort are chosen in the editor.** They are offered as version 1's session config options, only the names the session put out are accepted, and they are sent with the same command as other screens. Limits and notices are as they are. Choosing another maker's model opens that maker as when chosen on PieCrust's screen ([ADR 0019](0019-model-makers.md)). The cost limit is changed only on PieCrust's screens.

**Text reaching the editor shows where it came from.** PieCrust's lines always start with `◈ PieCrust: `, and `◈` in other text is changed to `◇`. It is only help for telling lines apart, not proof. There are many look-alike characters. **An approval is one only if made on PieCrust's screen.** Notices and errors from inside come after that mark together with where they came from, as one line inside quotes and code. The model's answer goes as an answer and tool output inside the tool call.

**Text from inside must not load anything by itself.** ACP text is Markdown. If the editor draws `![…](https://…)` and fetches that address, data goes out without domain approval. Programs that read Markdown differ on what is code. So the last step just before sending does not ask whether something is code, looks only at characters, and puts `\` into what could load.

- Images: a `](` preceded by `![` without a blank line (a line of only spaces and tabs) becomes `]\(`. `] (` too. `![[` becomes `![\[`.
- Address definitions: every `]:` becomes `]\:`.
- Tags: `<img` becomes `<\img`. A tag is read from where it starts to its end like a browser does (up to 1,024 bytes), and `\` is put in if it is one of the following five.
  - A tag that loads or runs: `img`, `picture`, `source`, `video`, `audio`, `track`, `iframe`, `frame`, `object`, `embed`, `applet`, `link`, `style`, `script`, `svg`, `image`, `input`, `meta`, `base`, `math`.
  - A tag with an attribute that has a value and is `src`, `srcset`, `srcdoc`, `dynsrc`, `href`, `poster`, `data`, `style`, `background`, `manifest` or starts with `on`.
  - At a place where only the front part may pass as a tag, a tag that does not end on that line or has `>` inside quotes. If the rest becomes text, `\=` and `&#61;` change to `=` and become attributes of that tag. Such places are from a `<` with no characters before it to a blank line, and after `<!` or `<?`. If a line started with `<!`, `<?`, `<pre` or `<textarea`, it is to the end of the text.
  - After `<pre`, `<code` or `<kbd`, a tag that contains a quote (`"`, `'`) or `[`, or has `\` before `=` or `>`. Some program (marked) passes the text after it almost as is, removing only `\`.
  - A tag that does not end with `>` within 1,024 bytes or by the end of the message. So `i<n`, `Vec<T>` and `cat <<EOF` in the middle of a line also change like `i<\n` if there is no `>` after them.
- Outside a tag, when `<<EOF` falls under these five, a space is put in instead of `\`. In a shell `<<EOF` and `<< EOF` are the same and `<<\EOF` is different. Inside a tag, or after earlier text that was not seen, `\` is put in, because a space can cut off a preceding name or value.
- An attribute with `{` before it on the same line: `{style=` becomes `{style\\=`. Some programs read `{…}` after a title as attributes.

Putting `\` in front of tags and images does not work. Inside HTML `\<img` is an image too, a `\` after a web address is taken by the address, and some programs turn `\[` inside link text back into `[`. Messages, titles and output of tool calls, to-dos, choices, commands, `rawInput`, session titles and errors all pass this step. Only diff does not. It must show exactly as in the file and is not Markdown.

There are two steps that change text. The earlier step changes `<`, `![` and `&` outside code to character references or blocks them with `\`. It decides by itself what is code, so it cannot be trusted in front of a program that reads differently. The list above belongs to the last step, which also blocks what the earlier step missed. So only the last step was measured separately (2026-12-27, outside the gate). pulldown-cmark (11 sets of options) and marked (3) turned 2 million slightly varied hard texts into HTML, and that HTML and the text itself were read by the rules of HTML. Nothing that loads was found. By the same method, text without this step loaded in 5,788 out of 20,000 in marked. It is not a proof but a result about those texts and those two programs. Other programs were not measured. The tests of the gate look only at characters.

The price is that `\` shows in code too. Of 32,267 pieces of code in 337 Markdown files of this repository and its dependencies, 146 changed, 87 of them because of this step. Counting files by lines: of this repository's 172,031 lines of Rust 192 lines, of 32,542 lines of TypeScript 55, of 70,926 lines of JavaScript 33, of 238,235 lines of C 26, of 5,953 lines of Python 54, of 2,061 lines of HTML 197. There were no JSX files to measure. It shows most in projects that use much HTML and JSX. TypeScript's `[key: string]:` and Python's `a[0]:` are caught too. HTML copied from the editor may need the `\` removed. Files do not change. In text, footnotes and links in paragraphs containing `![` show as characters.

The earlier step only makes it look nice. It shows images, tags and character references such as `&#9672;` outside code as written. It counts something as code only when everyone would see it as code, so `\` or `&#91;` shows more in some code: code inside a quote, code containing `|`, code whose matching mark follows `*`, `_`, `~` or `[` in the same paragraph, code that did not close `{` and the rest of the code in that paragraph, a code block attached directly to text inside a list. Tool output and tool call titles are put wholly inside code. In an editor that does not draw titles as Markdown, those backticks show. The judgment continues when text comes in pieces, and a piece cut off in the middle of a mark is held until the next piece or the end.

Only the protocol goes out on stdout. The limits are 16MiB per line, 16 open sessions and a set number of waiting requests per kind.

## Considered Options

- **Always refusing** (like `piecrust -p`): the smallest. But `-p` has no person, and there is one in front of an editor. Work that pushes or uses a new domain would not work in the editor.
- **Refusing at once if no PieCrust screen is attached**: a person who opened only the editor is the usual case. The first approval would always be refused, and after opening a screen the work would have to be asked for again. A new message telling whether a screen is attached would be needed too. Waiting needs neither.
- **Asking with ACP's `session/request_permission`**: the most convenient, ending inside the editor. All we can keep is binding one answer to one question. The rest we cannot keep.
  - We do not know whether a person answered. The specification allows allowing by itself according to settings (MAY).
  - We do not know what was shown. Showing every field and warning, not shortening, and revealing direction-changing characters are not obligations. There is also no `hold` that blocks pressing briefly after drawing.
  - It appears in the same place and shape as the common question that allows a tool. Push and host commands get mixed into it.
  - The agent can write the editor's settings files that are in the workspace. We did not check whether there is an editor whose setting to allow by itself is there.
- **A `request_permission` with only refusal**: the editor draws attention and one can refuse there. We do not know how editors handle a question with no option to allow, so it is put off.
- **The session process distinguishing "a screen that cannot approve"**: the attaching side sets that mark itself. It blocks only our own mistakes, and with no code that sends approvals there is no such mistake either.
- **Using the official Rust crate**: the currently usable version (5.9.0) brings in several async tools and derives. We use only about ten messages, so we read and write them directly with `serde_json`.

## Consequences

- This decision prevents an honest editor from showing things wrongly or answering in someone's place. **It cannot stop a malicious editor.** The editor runs with the user's rights, so it can read the session's token and pretend to be a screen. This is the same as what ADR 0003 writes about screens.
- While waiting for an approval, the editor's turn looks like it is running. An ACP client without a person waits up to 30 minutes per question. For such work use `piecrust -p`.
- In the editor, PieCrust's words and the model's words appear in the same place. To a user who does not know the mark (`◈`), the model can fake "to approve, run this command". Even following those words, what is approved in PieCrust is only the question drawn on the screen.
- The agent knows unsaved editing content only if it was attached to the prompt.
- The model's questions to the user (`ask_user`) have no place to be asked in the editor, so the model is told to write them in the answer and end the turn. The user answers with the next prompt.
- Even if the editor dies or closes, running work runs to the end, as when closing a screen. `session/close` stops only the work the editor asked for.
- A prompt that arrives while work that another screen asked for is running is not queued but answered with an error.
- The specification says every agent must accept stdio MCP servers (MUST). This is not followed here.
- Whether an editor that draws code as images (mermaid, math and the like) fetches addresses inside it depends on the editor. The same for an editor that puts images with its own syntax not in Markdown.
- A brace attribute list spanning several lines (`{…}` of extended syntax like pandoc or djot) passes both steps as it is. Editors or programs that read such syntax were not measured.
- A 16MiB line finely filled uses nearly 2GiB of memory while being read, because the whole line is made into a JSON value. Only a broken editor sends such a line, so it is left as it is.
- Only version 1 is spoken. An editor that knows only version 2 ends the connection.

## Tests

- Nothing can be approved in the editor, and the words that it is waiting stay in the tool call: `cp28_editor_approves_something`, `cp28_call_that_waits_for_an_approval_looks_like_one_that_runs`
- The editor hears why it was refused and why it ended: `cp28_editor_does_not_hear_that_nobody_answered`, `cp28_prompt_ends_in_another_way_than_its_run`, `cp28_run_that_failed_without_a_connection_looks_whole`
- The model's question goes back to the model, and another screen's question is answered by that screen: `cp28_question_of_the_model_waits_or_is_answered_for_another_screen`
- It writes that the MCP servers the editor gave are not used, and the conversation arrives without gaps: `cp28_editor_does_not_get_the_conversation_it_has_opened`
- Attached content follows the rules of attachments: `cp28_content_from_the_editor_goes_around_the_rules_for_attached_files`, `cp28_file_that_the_sandbox_may_not_read_comes_in_through_its_name`, `cp28_denied_file_comes_in_under_another_scheme`, `cp28_harmless_address_is_refused_as_a_closed_file`
- Model, reasoning effort, mode and attachments reach the model: `cp28_choice_or_file_of_the_editor_does_not_reach_the_model`
- Where it came from shows: `cp28_words_from_inside_stand_as_a_line_of_piecrust`, `cp28_text_from_inside_has_the_sign_of_piecrust`
- Text from inside does not load anything by itself: `cp28_image_or_tag_loads_from_some_place_in_a_text`, `cp28_changed_text_loads_something`
- Text from inside does not become an image or tag: `cp28_text_from_inside_is_drawn_as_an_image_or_a_tag`, `cp28_editor_draws_an_image_a_tag_or_a_character_from_inside`, `cp28_message_stands_in_the_code_of_the_one_before`, `cp28_fence_that_was_left_open_turns_the_next_message_round`, `cp28_words_from_inside_leave_the_code_that_they_stand_in`, `cp28_code_from_inside_gets_marks_that_nobody_wrote`
- A path that the model named outside the workspace is not given to the editor: `cp28_model_names_a_file_outside_the_workspace_to_the_editor`, `cp28_link_of_the_workspace_leads_the_editor_out`
- Limits and errors: `cp28_broken_or_hostile_editor_gets_more_than_an_error`, `cp28_line_without_an_end_fills_the_memory_or_hides_the_next_one`, `cp28_editor_opens_or_asks_without_a_limit`, `cp28_place_that_does_not_answer_holds_the_editor`, `cp28_folder_that_does_not_answer_holds_the_editor`
- Work runs to the end even if the editor dies, and another's work is not stopped: `cp28_work_stops_or_is_lost_with_the_editor`, `cp28_two_editors_in_one_session_show_different_conversations`, `cp28_work_of_a_session_that_the_editor_has_closed_goes_on`
- No test: that the editor's file and terminal features are not used. It is a decision that there is no code calling them, and the test editor fails on any request other than `session/update`.
