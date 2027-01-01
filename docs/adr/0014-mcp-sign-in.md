# Signing in to remote MCP servers is done outside, and the session process writes the received token to the store

An MCP server that needs a sign-in (OAuth) is signed in to only when the user presses `로그인` ("sign in") in the MCP panel. Finding the addresses, waiting for the answer, and receiving and refreshing the token are all done by the session process. The sign-in page appears in **the user's browser**. pi inside the sandbox does not even know that a sign-in exists, and talks, as now, only to the server that the proxy puts on ([ADR 0011](0011-mcp-servers.md)).

In [ADR 0007](0007-credentials.md) the user put in the credentials and the session process only read them. An OAuth token is received by a program and changes on every refresh, so **the session process writes it.** What it writes is only this item (`mcp-oauth <address>`).

- The token endpoint found at sign-in is stored together, and refreshes are sent only there. Even if the server later points to another login server, the refresh token does not follow.
- The access token goes only to the server at that address.
- When you sign out, other sessions know before their next request. A session that wrote or removed a sign-in adds one character to `oauth.lock`, a file with no secrets, and other sessions read the store again if its length changed.
- Only one refresh at a time is done on this computer. A login server changes the refresh token on refresh, and if the old one comes again it may regard it as stolen and cut off all of them.

## Differences from the specification

- **A `resource_metadata` that points to another host is not read; the server's set place (`/.well-known/oauth-protected-resource`) is read.** The specification says to use it if `WWW-Authenticate` has it. This request goes out outside the sandbox, and the policy's host list does not block it. If the server could choose that address too, it could have requests sent to any host. A server that keeps the document only on another host cannot be signed in to, and the panel says the server does not tell where to sign in.
- **`client_id` must come with an `issuer`.** This is a rule of our settings that is not in the specification. Even if the server later points to another login server, the id that the user registered at one place is not shown there.

`resource` must, as the specification says ([RFC 9728, 3.3](https://www.rfc-editor.org/rfc/rfc9728#section-3.3)), be the same string as the address the user wrote. There is one exception: the root document writing only the origin. Then the token works for the whole host, and this is said before opening the browser.

## Considered Options

- **Using pi's OAuth**: the token appears inside.
- **Signing in in the built-in browser**: the agent sees that browser too. It is not a place for the user's password to pass. The address bar and password manager are in the user's browser too.
- **Remembering only for the session**: the smallest, with no storing and no refresh races. In exchange, each server needs signing in every time a session is opened.
- **Accepting only pre-made tokens**: already works (`token = true`). Some servers do not give one, so this decision is needed.

## Consequences

- A malicious server can point to someone else's login server to try to obtain another service's token. This works on a login server that does not look at the specification's `resource`. So before opening the browser, the place to sign in and the place the token is received are shown side by side.
- A login server may write only its authorization endpoint as someone else's. The user signs in at a place they know, but the code goes to that server. If the other server does not send `iss`, the specification's check does not know. So when the two hosts differ, the place receiving the result is shown too.
- **On Linux without a store (where the Secret Service does not answer), the sign-in holds only for that session.** PieCrust does not write the token to a plain text file. This is said before signing in.
- Signing in after opening a session makes the tools appear from the next session. pi asks for the list once when a session is opened, and the panel says so.
- Signing out always makes that session forget. If the store does not answer, it remains there, and that is said. Whether it was cut off on the server side is known only when the server answers.
- If the store does not answer when a session first reads the sign-in, it looks in that session as if not signed in. It is not distinguished from there being no store. It is resolved when another session changes the sign-in or the user signs in again.
- The arguments of the program that opens the browser (`open`, `xdg-open`) contain `state` and the PKCE challenge, and other programs on this computer can see them. Such a program can finish the sign-in **with its own account** and sign the user in to that account. PKCE does not prevent this. It does not get the user's code or token.
- PieCrust does not put its own client document (Client ID Metadata Document) on the web. The [specification](https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization) regards dynamic registration as outdated and recommends this document. For a server without dynamic registration, the user has to write the `client_id`.

## Tests

- A sign-in starts only when the user presses, and code inside cannot start one: `cp22_sandbox_has_a_sign_in_started`
- The browser opens only when pressed once more after showing where to sign in, where the token is received and where the result is received: `cp22_sign_in_opens_without_the_users_word`, `cp22_gui_sign_in_opens_without_the_users_word`, `cp22_card_leaves_out_where_something_goes`, `cp22_code_goes_to_a_host_that_nobody_was_shown`
- Only the answer to that sign-in is accepted, and only that login server's documents are used: `cp22_answer_of_somebody_else_is_taken`, `cp22_answer_of_another_login_server_is_taken`, `cp22_metadata_of_another_is_used`
- Another host's `resource_metadata` is not read, and `resource` must be the same string: `cp22_document_is_looked_for_at_another_host`, `cp22_metadata_of_another_resource_is_used`, `cp22_token_for_a_whole_host_is_not_said_to_be_one`
- `client_id` is shown only to the `issuer` written with it: `cp22_client_id_is_used_at_any_login_server`, `cp22_client_id_is_shown_to_another_login_server`
- No secret is in the screen, errors, arguments or sandbox: `cp06_oauth_secret_is_shown_or_seen_inside`, `cp06_oauth_secret_is_in_an_error`, `cp06_sign_in_is_an_argument_or_a_file_of_its_own`
- Code inside cannot set the pace of refreshing: `cp22_sandbox_sets_the_pace_of_refreshes`, `cp22_login_server_out_of_order_is_asked_at_the_same_pace`, `cp22_token_that_has_worked_counts_as_one_in_vain`
- Failing to store a new sign-in does not go back to the old one, and a store that does not answer is not called empty: `cp22_old_account_comes_back_after_a_new_sign_in`, `cp22_silent_store_is_taken_for_an_empty_one`
- Refreshing is done by one session at a time, and the refresh token goes only to where it was given: `cp22_two_sessions_refresh_at_once`, `cp22_two_sessions_have_the_lock_at_once`, `cp22_refresh_token_goes_to_another_place`
- Signing out leaves nothing and other sessions know: `cp22_sign_out_leaves_something_behind`, `cp22_session_does_not_hear_of_a_change_by_another`
- No test: a real login server, the real Keychain and Secret Service. The tests use a fake server on loopback and a fake store in memory.
