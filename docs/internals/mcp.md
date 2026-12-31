# MCP servers

The [MCP Servers settings](../mcp.md) use the owner-only `mcp.list`, `mcp.save`,
`mcp.toggle`, `mcp.remove` and `mcp.test` RPCs, and a mochi's Connectors card
(`AgentConnectors.svelte`) uses `mcp.agent.list` and `mcp.agent.toggle`. Both
mount `McpConnect.svelte` for a server that signs in, on the `mcp.oauth.*`
RPCs ([OAuth sign-in](#oauth-sign-in)). `mcp.changed` tells open owner
clients to refresh the list. Configuring a server can start programs and
send credentials, so agents, plugins and paired sessions cannot call these
methods. The fake client shares the validation and simulates tests.

## Registry and credentials

The core stores definitions in the journal setting `mcp:servers`. RPC
results include non-secret values and credential names. The core keeps
credential values in a local owner-only JSON file in its data directory
(`mcp-secrets.json`, not in the conversation journal and not encrypted with a
separate passphrase), written with an atomic file replacement and protected by
Unix mode `0600` (or the user profile ACL on Windows). A missing credential key
in an edit preserves it. A string replaces it and `null` deletes it. Removal
also clears the cached manifest and drops the server's active masking scope. A
journal marker commits a staged credential file together with its definition so
a core restart can finish the replacement. Saving non-null credential updates
requires an RPC connection that is encrypted or stays in a private network
([the rule](secrets.md#transport-and-card)); deleting a saved credential (`null`) is
allowed over any owner link. HTTP secret headers travel over HTTPS or loopback
and stay bound to the saved URL origin. Changing scheme, host or port discards
the previous headers unless the save supplies replacement values.

The registry resolves enabled global definitions and definitions for the
thread's project. If `mcp-secrets.json` is unreadable or malformed, errors name
the file path, a sanitized reason (omitting JSON parser token excerpts so
credentials cannot leak into logs), and the expected JSON shape so the owner
can fix or remove it to reset stored credentials; server removal still succeeds
without touching the unreadable file, and session startup logs a warning and
skips managed servers instead of blocking threads or dropping user stdio
servers. Only `secretEnv` and `secretHeaders` are stored in `mcp-secrets.json`
and masked (stripping any leading HTTP authorization scheme so bare tokens are
masked alongside full header values); tokens placed in `url` or `args` stay in
`mcp:servers` unmasked. In the Settings UI form, HTTP `Authorization` fields
prefix bare tokens on add and edit (a preset field's own prefix, `Bearer `
otherwise) while preserving any explicit scheme; raw `mcp.save` RPC callers
supply the exact header value. Provider session keys include the revision for
that project and, on a mochi's threads, for the mochi's own choices. Edits, disabling and removal revoke the affected server in warm
sessions. New provider sessions load the current registry. A protected turn or
a context mode with MCP disabled skips registration.

## A mochi's connectors

A definition's optional `agents` map holds the mochis given a choice of their
own, by profile id: `true` gives the server to that mochi outside its scope,
`false` keeps it away. `mcpServerReaches` (`packages/contracts/src/mcp-input.ts`)
decides for a thread: a disabled server is off for everyone, then the mochi's
own choice applies, then the scope. A mochi's thread is projectless, so a mochi
with no choice gets the global servers, as before. The mochi of a thread is
`core.workforce.resident.ownerOf(threadId)`: the mochi's own threads and the
subagent threads they start, one level down. Any other thread follows the scope.

`mcp.agent.list` returns each server with `on`, what the mochi's thread gets
under the `mcp: false` policy too, and `tools`: names and read-only flags from
the last successful test (journal setting `mcp-tools:<id>`), else from the
`tools/list` a conversation cached (`mcp-manifest:managed:<id>`), else `null`.
A tool is read-only only when its `annotations.readOnlyHint` is `true`. The
server's global switch keeps the last successful test's tool list but clears
the cached manifest. If the server has never passed a test, its tool list stays
empty until a test succeeds or a conversation starts the server and caches a
fresh manifest. An edit or a removal clears both caches. A test that finishes
after an edit records nothing.

`mcp.agent.toggle` writes only the `agents` map. A choice equal to the scope's
answer is dropped, and ids of mochis that no longer exist are pruned on the next
toggle; `mcp.save` keeps the map (`McpServerInput` has no `agents`). The toggle
bumps a revision of that mochi's, which `revision(projectId, agentId)` adds to
the session key: the mochi's next message starts a new provider session while
other threads keep theirs. Turning a server off also revokes it at once in the
warm sessions of the mochi's threads (`LazyMcp.revoke(id, true, only)`). The
choices live in this machine's registry, so a mochi moved to another machine
gets that machine's servers. Both methods are owner-only: a mochi cannot give
itself a connector.

## Proxy and tests

The loopback route `/mcp/lazy/<registration>/<name>` accepts the owning
thread's agent token and disables the HTTP server idle timeout only after
authenticating the token and resolving the server. For stdio, it starts a
traced child in the agent's working directory and gives the child the
configured environment plus platform paths, locale, certificate paths, and
proxy/package-index variables (`HTTP_PROXY`, `HTTPS_PROXY`, `NO_PROXY`,
`ALL_PROXY`, `NPM_CONFIG_REGISTRY`, `UV_INDEX_URL`, `PIP_INDEX_URL`) from the
core. Cached handshakes and lists for managed stdio servers key on the command,
arguments, and environment key names so they can answer across working
directories without spawning a new child. For Streamable HTTP, the proxy adds
the configured headers, maps upstream MCP session IDs to local IDs, forwards
JSON and event streams, and refuses redirects. The proxy masks reflected
credential values (4 characters or longer) before returning results or caching
manifests while keeping JSON-RPC protocol keys intact. POST requests allow a
5-minute (`300 s`) upstream idle timeout (returning `504` on timeout) and keep
event streams open while receiving data. An upstream 404 expires the session
locally. Release stops stdio children and closes upstream HTTP sessions with
the negotiated protocol version.

Every tool call of a managed server reaches the core at `LazyMcp.http`
(`packages/core/src/mcp/lazy.ts`): a stdio server's goes through `#post` to
`#forward`, which writes `tools/call` to the child, and a Streamable HTTP
server's through `HttpMcpProxy.handle` (`packages/core/src/mcp/http.ts`).

Tests perform `initialize`, `notifications/initialized` and `tools/list`
against the actual server with a 12 second deadline. A stdio test uses the
first available scoped project folder, or a fresh temporary directory for
global servers, masks stderr before taking its tail if the server exits early,
and waits for its child to stop. An HTTP test attempts to close its remote
session. The PostgreSQL preset uses the restricted `postgres-mcp` command
because it accepts the connection URI from its environment. The GitHub preset
takes a `Bearer ` token from the owner. Linear, Notion, Sentry, Stripe and
Supabase point at their official remote servers and sign in with OAuth
(`oauth: {}`); their metadata announced PKCE `S256` and open registration when
the presets were checked (2026-12-03). Vercel accepts only reviewed clients or
a client metadata document, and Atlassian's announced endpoints disagreed with
each other, so neither is in the catalog. A test of a server that signs in uses
its token. Tests still speak `initialize`: a server that answers only the
stateless 2026-07-28 protocol fails the test while the proxy serves it.

The proxy forwards the 2026-07-28 request headers (`Mcp-Method`, `Mcp-Name`,
`Mcp-Param-*`) and passes a non-2xx JSON body through masked, so a stateless
server's JSON-RPC error (`-32020`, `-32022`) reaches the agent. A configured
header may not use these names, `Proxy-*` or the other protocol headers.

The `mcp: false` [machine policy](enterprise.md) blocks tests and new managed
registrations, revokes active ones and aborts in-flight tests (core shutdown
also aborts in-flight tests). See [network flows](network.md) for
the traffic it controls.

## OAuth sign-in

A definition with `oauth` (`{ clientId?, scope? }`, HTTP only, HTTPS or
loopback URL, no `Authorization` secret header) signs in with OAuth 2.1 as the
MCP authorization specification (2026-07-28) describes. `McpOAuth`
(`packages/core/src/mcp/oauth.ts`) owns the flows and the tokens and lazily
imports the protocol (`oauth-protocol.ts`), the store (`oauth-store.ts`) and the
loopback listener (`oauth-callback.ts`). The four RPCs are owner-only: an
agent cannot start a sign-in or read a token, and no RPC result carries one.

- `mcp.oauth.start` sends an unauthenticated `initialize` and reads the 401's
  `WWW-Authenticate` (`resource_metadata`, `scope`), else the protected
  resource metadata at `/.well-known/oauth-protected-resource/<path>` then at
  the root. The metadata's `resource` must share the server's origin and
  prefix its path. The authorization server metadata comes from the RFC 8414
  and OpenID addresses in the specification's order and must name the same
  `issuer`. A server that names no authorization server falls back to its own
  origin. Metadata without `S256` in `code_challenge_methods_supported` is
  refused. Bodies are capped at 256 KiB, requests time out after 15 seconds
  and POSTs refuse redirects.
- The client, in this order: the one the owner gives with `start` (an ID and
  an optional secret, refused over a plain link from outside a private network), the definition's
  `clientId`, a client the owner gave earlier for this issuer, a client
  metadata document when `CLIENT_METADATA_URL` is set and the server supports
  it, a client registered earlier for the same redirect address, then dynamic
  registration
  (`application_type: native`, public with `none` when the server allows it).
  Without any, the status is `needsClient` with the redirect address to
  register.
- The authorization URL carries PKCE `S256`, a random `state`, `resource`
  (RFC 8707) and the scope: the definition's, else the challenge's, else
  `scopes_supported`, with `offline_access` when the server lists it. A
  listener on `127.0.0.1` (the port of the last sign-in when free; for a
  server that takes only the owner's client, that port or none, since its
  redirect address names it: a busy one refuses the sign-in naming the port)
  waits 10 minutes for `GET /callback` and closes on the first answer.
  `mcp.oauth.complete` takes the same address pasted from another device. The
  answer must carry the flow's `state` and the `iss` the server announced
  (RFC 9207); an error code is shown sanitized, its description never.
- Tokens live in `mcp-oauth.json`, per server and per issuer with the clients,
  written like `mcp-secrets.json` (owner-only, atomic replacement). Boite has
  no OS vault for MCP credentials, so that file's permissions are the
  protection. Each token and client secret is masked (`mcp-oauth:<id>`) in
  logs and transcripts, and the proxy's redaction replaces them in results.
- The proxy (`mcpFetch`) adds the access token, renews it 60 seconds before
  expiry under one lock per server, keeps the old refresh token when the
  server rotates none, and retries once after a 401. A renewal whose answer
  has no `expires_in` keeps no end date.
- A connected server also renews in the background, used or not, so an idle
  server's refresh token does not lapse: one timer per server, armed from its
  latest tokens about 5 minutes before they end, at core startup, after a
  sign-in or a renewal, and when the policy opens MCP again. A failed renewal
  is tried again a minute later, never sooner; a sign-in counts as a renewal,
  so a token that ends within 5 minutes waits a minute too. Signing out, a lost sign-in,
  removing or moving the server, `mcp: false` and core shutdown clear the
  timer; tokens without a refresh token or a known end arm none. `invalid_grant`,
  `invalid_client` and `unauthorized_client` drop the tokens: the status
  becomes `reconnect` and the proxy answers 503, not 401, so the agent does not
  start an OAuth flow of its own. A 403 `insufficient_scope` records the scope
  asked for: the status stays `connected` with `insufficientScope`, and the
  next sign-in asks for the union.
- A server that signs in reaches sessions only once connected.
  `mcp.oauth.disconnect` revokes both tokens (RFC 7009, 5 seconds, best
  effort) and keeps the clients; when a sign-in is in progress it cancels that
  instead, keeping an earlier connection. Removing the server, turning `oauth`
  off or changing its URL forgets the sign-in and revokes. Under `mcp: false`
  nothing starts and no revocation goes out.

`CLIENT_METADATA_URL` is `null`. Turning it on needs an HTTPS document Boite
hosts, whose URL is the `client_id`: `client_name`, `redirect_uris`
(`http://127.0.0.1/callback`, `http://localhost/callback`), `grant_types`
(`authorization_code`, `refresh_token`), `response_types` (`code`) and
`token_endpoint_auth_method: none`. Servers that support it then need no
registration, show one stable client, and Vercel becomes possible.

## Gmail

The `gmail` preset is Google's Gmail MCP server (`GMAIL_MCP_URL`,
`packages/contracts/src/mcp-presets.ts`). Google offers no registration, so it
signs in with the owner's own Google client: pasted in MCP Servers or a Mail
trigger's form, or handed over by a mochi as its browser's download
(`McpOAuth.keepClient`, [Mail trigger](mochis.md#mail-trigger)).
`hasOwnClient` says whether one is kept. For any server at that URL:

- The scope is frozen at `gmail.readonly` (`GMAIL_MCP_SCOPE`): the
  definition's, a saved record's, or a challenge's scope is ignored, an
  `insufficient_scope` is not recorded and offers no wider sign-in.
- A 403 from Google on a tool call reaches the agent as an `isError` tool
  result that says the connector is read-only (`readOnlyRefusal`), so it
  neither retries nor asks the user for more access. Boite filters no tool.
- Google sign-ins (issuer `https://accounts.google.com`) add
  `access_type=offline` and `prompt=consent`, Google's way to a refresh token
  (`oauth-protocol.ts` `authorizationUrl`).

Mail triggers read through the same server and its tokens even when it is off
for conversations.

## Provider support

| Provider | Configuration |
| --- | --- |
| Claude | Streamable HTTP entries alongside user stdio entries proxied by the core. |
| Codex | Streamable HTTP overrides on thread start and resume. Codex reads the thread token from its environment. |
| ACP | HTTP entries in session new and load, when the agent advertises HTTP MCP. OpenCode 2 native receives remote MCP entries in its launch environment. |
| Muse | Native `mcp_servers` overrides with `transport: streamable_http`, the loopback URL and an authorization header expanded from the environment. Requires Muse 1.4.13+ (verified with Muse 1.4.14). If `.muse-version` is absent and `--version` (bounded to 2 s) fails transiently, the host is not reused across turns so the next turn retries the check. |
| pi and echo | No Boite-managed MCP transport. |
| dsh | Streamable HTTP via the SDK MCP manager, with the thread token resolved at launch and Boite tool search. |

## Tool search

An agent that sends every tool definition with each model request pays for
the whole catalog on every turn. The agents whose descriptor sets
`capabilities.toolSearch` find MCP tools with a search of their own and get
every server as above. Any other agent, OpenCode 1 and ACP agents added by
the user among them, gets one entry, `mcp`, in place of all its servers
(`drivers/mcp.ts` `sessionMcp`, `LazyMcp.register` with `search`). That entry
is `/mcp/lazy/<registration>` with no server name, served by `mcp/search.ts`:

- `search` takes words (`query`, optional `limit`) and answers at most 10
  tools as JSON: server, tool name, title, description (cut at 1,000
  characters) and argument schema. A schema over 4,000 characters of JSON is
  shortened in steps (descriptions cut, nested ones dropped, then each
  top-level argument cut to its type, then only the arguments that fit,
  required ones first) and marked `schemaShortened`. Tool name words weigh 3, server and title words 2,
  description words 1; camelCase and snake_case split, a word that starts a
  longer one counts half, a word many tools share counts less. When nothing
  matches, the answer lists each server's tool names instead.
- `call` takes `server`, `tool` and `arguments` and sends `tools/call` to that
  server through `LazyMcp.http`, with the token the agent presented: the same
  thread check, cached lists, lazy start, HTTP proxy, redaction and result as
  a direct call. The call's `_meta` (a progress token) passes through. A
  server's notifications during the call go to the call's stream; its
  requests (roots, elicitation) go to the agent's GET stream, else the call's
  stream, and the agent's answer goes back to the server. A cancel reaches the
  server.

The lists come from each server's cached manifest while it does not run, so a
search starts no server that answered before. An agent that asks for
permission before an MCP tool asks for `call`, with the server, tool and
arguments as its input, and Boite allows only that one call, as for any
tool. Rules an
agent's own configuration sets by MCP tool name see `mcp_call`, not the
tool behind it. A context mode without MCP still gives no entry at all.

Measured on 2026-12-11 with five common servers run from test credentials
(GitHub MCP server 2.3.0 default toolsets, 46 tools; Playwright MCP, 25;
Notion MCP, 24; filesystem, 16; memory, 9: 120 tools, 37,163 tokens of
definitions alone). Each agent's first model request was captured by a local
endpoint with and without the servers, and counted with the `o200k_base`
tokenizer:

| Agent | Own search | First request, tokens without, with servers |
| --- | --- | --- |
| Claude Code 2.1.332 | `ToolSearch`, deferred tools | 12,487, 14,083 (+1,596) |
| Codex 0.177.1 | `tool_search` | 8,154, 8,539 (+385) |
| Muse 1.4.14 | `tool_search` | 29,472, 29,595 (+123) |
| Mistral Vibe | `search_tool_functions` | 9,974, 10,003 (+29) |
| OpenCode 2.5.1 | code mode, catalog searched | 8,751, 9,250 (+499) |
| OpenCode 1.19.6 | none | 12,267, 51,328 (+39,061) |

Grok 1.0.106 carries `search_tool` and `use_tool` for MCP tools and
Antigravity 1.5.2 loads them lazily through tool search unless
`force_all_tools_eager` (read from their binaries, not captured). Hermes
does not advertise HTTP MCP and gets no Boite server.
