# The harness stays entirely inside the sandbox, and everything that goes out is approved one by one

As [ADR 0001](0001-whole-harness-in-sandbox.md) says, the harness and everything it runs are inside the sandbox. Only three things cross the boundary, and the boundary manager gets approval for each one. A fourth, tool calls to remote MCP servers, was added by [ADR 0011](0011-mcp-servers.md).

- **git push**: run as usual inside the sandbox. The proxy outside holds the request, shows the repository, branch, commit SHA and size being uploaded (the content is not checked), and after approval attaches the credentials and sends it.
- **Network domain**: the proxy holds a connection to a host that is not allowed and asks. The answer holds for this session only. The name that TLS asks for inside the tunnel must also equal the approved host.
- **Host command**: a command that cannot be done inside, such as Docker or the iOS simulator, is approved each time it runs and run outside. It is not remembered. Its working directory is the root of the workspace or an empty directory made by the session process.
- **Handing a server from inside to the user's browser**: added after the three above by [ADR 0012](0012-built-in-browser.md). The harness cannot request it; the user starts it. A confirmation sentence appears first, and it closes when the user closes it or the session ends. While it is open, code inside may reach the outside through that page.

## Considered Options

- **Putting only commands in a sandbox**: the way of Codex and Claude Code locally. pi has no single point that all execution passes through, so extensions, MCP servers and file tools would have to be blocked separately, and third-party extensions would run with the user's rights.
- **The boundary manager pushing with the host's git**: the workspace's git configuration can run commands on the host.
- **No host commands at all**: the safest, but then Docker and the simulator cannot be used.

## Consequences

- An approved host command runs with all of the user's rights. The workspace files that the command reads may have been written by the agent. The approval screen says exactly this.
- The proxy cannot tell a force push from an ordinary push. Branches that must be protected are protected by branch protection on the remote. An administrator's token may get past that protection, depending on settings (unconfirmed).
- A push may carry data unrelated to the commits, and the remote may keep it even after rejecting the push. All the proxy knows is the size.
- A fetch may ask only for objects that this repository has announced in this session. This blocks objects of other repositories that the server shares between forks. In exchange, fetching by commit ID alone and partial clone do not work.
- The Docker socket and the simulator services are not opened directly to the sandbox. Of the ports that containers open, only those written in the sandbox policy are opened, at session start.
- The host's git is not run in the workspace. Tools that call git inside, such as `gh`, are also run only in an empty directory.
- Encrypted ClientHello, which hides the real host name in the first TLS message, is refused entirely, including the fake one (GREASE). The two cannot be told apart, and the hidden name may be a host that was not approved. So Chromium-based browsers and Firefox inside the sandbox cannot open outside sites with their default settings. The development tools we measured did not send it ([record](../evidence/m1b-proxy.md)).
- Only TLS passes on port 443 too. A server of an approved host serving another site inside the encryption (domain fronting) cannot be prevented.

## Tests

- A push is held outside, and sent only after repository, branch, SHA and size have been shown: `cp02_push_reaches_github_before_it_is_approved`, `cp01_approved_push_and_what_the_server_does_differ`
- A host that is not allowed is asked about, is opened for this session only, and the name in TLS must be the same: `cp07_unlisted_host_is_reached_before_the_user_opened_it`, `cp07_approved_host_stays_open_after_a_restart`, `cp07_tunnel_carries_a_hello_for_another_host_than_the_one_checked`
- A host command is approved each time, and the screen tells the risk of the workspace: `cp14_command_runs_without_a_yes_or_with_more_than_was_shown`, `cp14_question_does_not_say_where_an_argument_leads_or_that_code_runs`
- The host's git is not run in the workspace: `cp14_git_of_the_host_runs_in_the_workspace`
- A server inside is handed out only after the user confirms, and is gone once closed: `cp25_server_is_offered_without_the_users_word`, `cp25_offer_outlives_its_withdrawal_or_uses_its_name_again`
- A fetch asks only for objects that this repository announced: `cp06_object_that_this_repository_did_not_list_is_fetched`
- Encrypted ClientHello is refused, and only TLS passes on 443 too: `cp07_hello_with_an_encrypted_hello_passes`, `cp07_first_message_that_is_not_a_client_hello_passes`
- The Docker socket and simulator services are not opened, and only the loopback ports written in the policy are opened: `cp04_service_of_the_host_is_reached`, `cp04_port_beside_a_listed_loopback_port_is_reached`
- A remote MCP tool call is the fourth approval, and only tools written in `allow` are not asked about (ADR 0011): `cp02_mcp_call_without_an_approval`, `cp02_mcp_call_that_nobody_approved_goes_out`, `cp20_allowed_mcp_call_goes_out_untold`
- No test: that a force push cannot be told apart, and domain fronting. These are limits written down as not prevented.
