# MCP servers

An MCP server lets agents use tools from a service or a local program. As the
owner, open Settings, MCP Servers on the machine that runs the agents. Add
the server once for the [supported agents](#supported-agents) there. Paired
devices cannot manage servers.

## Add a server

![Installed servers, Add custom server and the server catalog](images/settings-mcp.png)

1. Choose Add next to a server in Server catalog. For a local server,
   check the prerequisites on its card. Install Node.js for `npx` or
   uv for `uvx` on the machine that runs the server.
2. Fill in the requested fields. For a root directory, choose an existing
   folder on that machine. On its desktop app you can use Browse. For an
   HTTP token, Boite keeps the scheme you enter or adds `Bearer` if you
   leave it out. Gmail, Linear, Notion, Sentry, Stripe and Supabase use
   [sign-in after saving](#connect-a-server-that-signs-in).
3. Choose All projects or Selected projects, then Save. Boite leaves the
   server off if it cannot find the command. Install the missing command
   and turn the server on.
4. Boite tests the connection when you save. Expand the tool count to
   see the tools. Press Test to try again, or Cancel to stop waiting.
   A test takes up to about 12 seconds. You can still edit the server
   and use its switch during the test.

If the test fails, check the message on the row.

| Problem | What to check |
| --- | --- |
| Missing command or early exit | Check the program and arguments on the host. A URL needs the HTTP transport. |
| No reply or unknown host | Check the address and whether the service is running. |
| HTTP error | Check the server's MCP endpoint in Documentation. |
| Sign-in required | Choose Connect or Reconnect on the server row. |

Choose Add custom server to supply your own command and arguments
(`stdio`) or an HTTP endpoint (`HTTP`). Enter one command argument per line.
Escape closes the form, as Cancel does. Each installed row shows the
command or address its server runs with.
Turn on Secret for each credential. Do not place tokens in the server URL
or command arguments: only Secret environment variables and headers are
kept out of server definitions and masked. Boite keeps saved credentials out of
your conversations in a local owner-only file in its data folder on that
machine (protected by your operating system account permissions, not a separate
passphrase). When you edit a saved secret, leave the field blank to keep it.
Remove its row to delete it. Save credentials over an encrypted
connection to Boite or from your private network. HTTP servers with secret headers use HTTPS unless they run on this
machine's loopback. If you change the server's scheme, host, or port, re-enter
the credentials for the new address. Environment variable names are
case-sensitive on Linux and macOS, and case-insensitive on Windows.

## Connect a server that signs in

Some servers sign in with your account on their own page instead of a token.
Their row says Not connected:

1. Choose Connect. The server's sign-in page opens in your browser.
2. Sign in and allow access. You sign in on that page: Boite only receives the
   access the server grants, and the mochi never sees your password.
3. The page says Boite is connected. Close it: the row now says Connected.

On a phone, or on a computer connected to another machine, the page ends on a
`localhost` address that does not load. Copy that address from the browser,
paste it in the field under Open the sign-in page, then choose Finish.
Cancel stops a sign-in in progress.

If the server does not let Boite register itself, the row asks for a client
ID: create an OAuth app in the server's settings with the redirect address the
row shows, then enter its client ID, and its secret if it has one.

Gmail is one of them: Google registers no app, so you create your own Google
client ([Create your own Google client](mail-trigger.md#create-your-own-google-client))
and enter its client ID and secret. Boite asks Gmail for read-only access and
nothing more: the tools that send, reply, draft, label, delete or move a mail
are refused, and no Reconnect offers more access. A
[Mail trigger](mail-trigger.md) reads the mailbox through this server even
when it is off for every mochi.

Agents can use a server that requires sign-in once you connect it. When
the server supports renewal and reports an expiry time, Boite tries to
renew access in the background, even while the server is idle. Choose
Reconnect if the server withdraws access, renewal fails and the connection
expires, or you want to grant additional permissions the server requests.

Disconnect signs out and asks the service to revoke access. Removing the
server or changing its address also signs you out. Boite stores access
like other saved credentials. To switch to a token, choose Edit or open
Connection settings when adding the server. Turn off Sign in with OAuth
and add an `Authorization` header marked Secret.

## Use a server

Installed servers are enabled by default. Start a conversation or send the
next message to load changes. Use the switch to disable a server, Edit to
change its scope or connection, or Remove to delete it and its credentials.
Saving edits preserves the switch setting.

## Give a server to a mochi

A mochi's settings list every server installed on its machine under
Connectors (Connecteurs in French), with what each one reads and what
it writes. A tool that does not say it only reads counts as one that writes.
Click Test on a server nobody has tested yet to see its tools.

Use the switch to give a server to that mochi or keep it away. The choice
applies to the mochi and its subagents from its next message, and leaves your
other conversations as they are. A mochi you have not set keeps the servers set to
All projects. A server turned off on this page stays off for every mochi.
All connectors opens this page. The choices stay on the machine: a mochi
moved to another machine gets that machine's servers. A server that signs in
shows Connect there too: you sign in, never the mochi.

## Supported agents

Boite passes these servers to Claude, Codex, OpenCode 2, Muse 1.4.13 or later
and ACP agents that support HTTP MCP. A conversation with MCP turned off or
protected execution active skips these servers. When the machine's admin
policy blocks MCP, the page says so, Test is unavailable and no
conversation gets these servers.

Claude, Codex, OpenCode 2, Muse and some ACP agents look up the tools they
need instead of reading every tool of every server before each message.
Other agents, such as OpenCode 1, get two tools in place of your servers:
one finds tools by words, the other runs the tool it found. A conversation
then shows the server and tool behind each call in that call's details.
