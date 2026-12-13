# MCP servers

Open **Settings, MCP Servers** on the machine that runs your agents. Add a
server once and Boite makes it available to supported agents on that machine.
Only the owner opens this page; a paired device does not have it.

## Add a server

1. Choose **Add** next to a server in **Server catalog**. A server that runs
   on your machine says what it needs there: Node.js (`npx`) or uv (`uvx`).
2. Enter any directory or credentials the form requests. A root directory
   must be a folder that exists on the machine, or the form says so; in the
   desktop app on that machine, **Browse** picks it in the folder dialog. For HTTP
   servers, paste the token directly when adding or editing: the Settings form
   adds the expected authorization scheme (`Bearer `) when none is present, and
   keeps any scheme you include explicitly. Gmail, Linear, Notion, Sentry,
   Stripe and Supabase ask for no token: you connect them after saving (see
   [Connect a server that signs in](#connect-a-server-that-signs-in)). Use
   **Documentation** for the server's setup instructions.
3. Choose **All projects** or **Selected projects**, then **Save**. A new
   server whose command is not installed on the machine is saved switched off.
   As long as the command is missing, its row says which one, switched on or
   off, and for `npx` or `uvx` what installs it (Node.js or uv) with a link to
   the server's documentation: install it, then switch the server on. An
   address typed as the command is not a program: the row asks you to choose
   **HTTP** as the transport.
4. A new server is tested as soon as it is saved; click **Test** to test it
   again. Expand the tool count to see the available tools, or use the error
   to diagnose the connection: it says when the server's command is not
   installed on that machine, when the command stopped before it answered (it
   may not be an MCP server, or need other arguments), when the server did
   not answer in time, when nothing answers at an HTTP server's address or
   its host name is unknown, when it answered with an HTTP error (often an
   address that is not its MCP endpoint), or when a server that signs in is
   not connected yet (select **Connect** or **Reconnect** on its row first). A test waits at
   most about 12 seconds; **Cancel** stops waiting sooner. The server's switch
   and **Edit** stay usable meanwhile.

Choose **Add custom server** to supply your own command and arguments
(`stdio`) or an HTTP endpoint (`HTTP`). Enter one command argument per line.
Escape closes the form, as **Cancel** does. Each installed row shows the
command or address its server runs with.
Turn on **Secret** for each credential. Do not place tokens in the server URL
or command arguments: only **Secret** environment variables and headers are
kept out of server definitions and masked. Boite keeps saved credentials out of
your conversations in a local owner-only file in its data folder on that
machine (protected by your operating system account permissions, not a separate
passphrase). When you edit a saved secret, leave the field blank to keep it.
Remove its row to delete it. Use an encrypted connection to Boite to save
credentials. HTTP servers with secret headers use HTTPS unless they run on this
machine's loopback. If you change the server's scheme, host, or port, re-enter
the credentials for the new address. Environment variable names are
case-sensitive on Linux and macOS, and case-insensitive on Windows.

## Connect a server that signs in

Some servers sign in with your account on their own page instead of a token.
Their row says **Not connected**:

1. Choose **Connect**. The server's sign-in page opens in your browser.
2. Sign in and allow access. You sign in on that page: Boite only receives the
   access the server grants, and the mochi never sees your password.
3. The page says Boite is connected. Close it: the row now says **Connected**.

On a phone, or on a computer connected to another machine, the page ends on a
`localhost` address that does not load. Copy that address from the browser,
paste it in the field under **Open the sign-in page**, then choose **Finish**.
**Cancel** stops a sign-in in progress.

If the server does not let Boite register itself, the row asks for a client
ID: create an OAuth app in the server's settings with the redirect address the
row shows, then enter its client ID, and its secret if it has one.

Gmail is one of them: Google registers no app, so you create your own Google
client ([Create your own Google client](mail-trigger.md#create-your-own-google-client))
and enter its client ID and secret. Boite asks Gmail for read-only access and
nothing more: the tools that send, reply, draft, label, delete or move a mail
are refused, and no **Reconnect** offers more access. A
[Mail trigger](mail-trigger.md) reads the mailbox through this server even
when it is off for every mochi.

A server that signs in reaches your agents only once connected. When the
access expires or the server withdraws it, the row says so: choose
**Reconnect**. When the server asks for more access than you allowed, a line
offers **Reconnect** as well. **Disconnect** signs out and asks the server to
withdraw the access. Removing the server or changing its address signs out
too. The access is kept like other saved credentials. To use a token instead,
choose **Edit** (or **Connection settings** when adding it), turn off **Sign
in with OAuth** and add an `Authorization` header marked **Secret**.

## Use a server

Installed servers are enabled by default. Start a conversation or send the
next message to load changes. Use the switch to disable a server, **Edit** to
change its scope or connection, or **Remove** to delete it and its credentials.
Saving edits preserves the switch setting.

## Give a server to a mochi

A mochi's settings list every server installed on its machine under
**Connectors** (**Connecteurs** in French), with what each one reads and what
it writes. A tool that does not say it only reads counts as one that writes.
Click **Test** on a server nobody has tested yet to see its tools.

Use the switch to give a server to that mochi or keep it away. The choice
applies to the mochi and its subagents from its next message, and leaves your
other conversations as they are. A mochi you have not set keeps the servers set to
**All projects**. A server turned off on this page stays off for every mochi.
**All connectors** opens this page. The choices stay on the machine: a mochi
moved to another machine gets that machine's servers. A server that signs in
shows **Connect** there too: you sign in, never the mochi.

## Supported agents

Boite passes these servers to Claude, Codex, OpenCode 2, Muse 1.4.13 or later
and ACP agents that support HTTP MCP. A conversation with MCP turned off or
protected execution active skips these servers. When the machine's admin
policy blocks MCP, the page says so, **Test** is unavailable and no
conversation gets these servers.

Claude, Codex, OpenCode 2, Muse and some ACP agents look up the tools they
need instead of reading every tool of every server before each message.
Other agents, such as OpenCode 1, get two tools in place of your servers:
one finds tools by words, the other runs the tool it found. A conversation
then shows the server and tool behind each call in that call's details.
