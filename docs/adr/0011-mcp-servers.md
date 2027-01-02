# MCP servers are only those the user wrote or turned on, and each call to a remote server is approved

The only MCP servers used are those the user wrote in `mcp.toml` next to the policy file, and the local servers of plugins whose content the user read and turned on ([ADR 0018](0018-hooks-and-plugins.md)). MCP settings found in a repository are only reported as present and are not read. The two tools that let a repository's settings start servers were broken at exactly that place (CVE-2025-59536, CVE-2025-54136).

- **Local servers (stdio)** are started inside the sandbox by the MCP built into pi. They do only what code inside can already do, so nothing new is opened. **They get no secrets.** A secret put inside is read by all code inside. A server that needs a secret is used as remote HTTP.
- **Of a plugin's servers, only local ones are used.** The owner approved this on 2026-12-27. Only the very content that the user read and turned on starts, inside the same sandbox. Updated content is not used until it is read and turned on again. A server with `env` is not used. For a remote server, only its address and the way to write it in `mcp.toml` are shown, because the token and `allow` are for the user to decide. If names collide, `mcp.toml` wins.
- **Remote servers (HTTP)** are called from outside by the proxy. pi inside talks only to a small MCP server that the proxy makes up, and the proxy does not forward the request it received but builds its own anew. The token is in the OS credential store as in [ADR 0007](0007-credentials.md) and is bound to the server's address.
- **`tools/call` is the fourth approval.** It replaces "there are only three things that cross the boundary" of [ADR 0004](0004-boundary-crossings.md). The server, address, tool and all arguments are shown, and it is sent only once per approval. As with a push, it cannot be undone once it has left, and if the result is unknown it is not sent again.
- A tool written **by its exact name** in `allow` of `mcp.toml` is not asked about. The approval screen has no `항상 허용` ("always allow").

Hiding the token alone is not protection. One who cannot steal it but can use it writes in the user's name and reads private material. An LLM key lets money be spent, but an MCP token does things that other people see.

## Considered Options

- **Running local servers outside**: it feeds input chosen by an attacker into a program that has all of the user's rights, so it is the same as a host command without approval.
- **Connecting straight to a remote server through a tunnel**: the token has to be inside, and it is within TLS, so what is being called cannot be asked about.
- **Filtering requests and passing them on**: whatever the filter forgot leaks out. If they are built anew, only what was built goes out.
- **Allowing one tool for the duration of a session**: anyone inside could then call it with any arguments. Rules must not grow at a place where one presses in a hurry.
- **Using a repository's settings after approval**: it needs pinning the content and reapproval on every change, and the two CVEs above came from around exactly that.

## Consequences

- The MCP servers started inside that [ADR 0001](0001-whole-harness-in-sandbox.md) speaks of are the local servers written in `mcp.toml` and the local servers of plugins that are turned on.
- A tool written in `allow` is called by **all code** inside, with any arguments, without asking. If a tool that writes is listed, even a push can go out without approval (GitHub's MCP server provides such tools). The documentation says so.
- A tool's description is text the server wrote, and the model reads it. A poisoned description cannot be prevented. The defence is that a manipulated model can only do what can be done inside and what gets approved. The approval screen does not carry the server's description.
- If a server does something else under a tool of the same name, there is no way to know. What the user can do is narrow the token's rights.
- What a remote server asks midway (elicitation, sampling), and resources and prompts, cannot be used.

## Tests

- Only what the user wrote in `mcp.toml` is used, and a repository's settings are not read: `cp18_server_of_the_repository_starts`, `cp18_sandbox_changes_the_servers`
- Local servers run inside the sandbox: `cp18_local_server_runs_outside_the_sandbox`, `cp18_server_of_a_plugin_runs_outside_the_sandbox`
- A plugin's servers start only after it is turned on and cannot take a name in `mcp.toml`: `cp29_plugin_is_run_while_it_is_installed`, `cp29_plugin_takes_the_place_of_what_the_user_has`
- There is no key for writing a secret: `cp18_secret_has_a_place_in_the_configuration`
- Remote servers are called from outside by the proxy, which builds requests anew instead of forwarding the ones received: `cp20_something_else_reaches_the_server`, `cp20_something_else_is_in_a_message_to_the_server`
- `tools/call` is sent only once, after an approval that showed server, address, tool and arguments, and is not sent again even if it fails: `cp02_mcp_call_without_an_approval`, `cp03_mcp_call_is_sent_twice`, `cp03_lost_mcp_session_sends_the_call_again`
- A tool written in `allow` is not asked about, and is sent after one line is left in the conversation: `cp20_allowed_mcp_call_goes_out_untold`
- The token is bound to the server's address and does not go inside: `cp06_mcp_token_of_one_address_is_used_for_another`, `cp06_mcp_token_goes_to_another_address`, `cp06_mcp_token_is_seen_inside`
- Other methods such as resources and prompts are not accepted: `cp20_other_method_is_passed_on`
- No test: that the approval screen has no `항상 허용` ("always allow"), poisoned tool descriptions, and a server that does something else under the same name. No test guards a button that does not exist, and the other two are limits that are written down as not preventable.
