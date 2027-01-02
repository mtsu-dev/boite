# Providers

This page is the technical reference for contributors. To see which agents
Boite runs and how to connect one, read [supported agents](../supported-agents.md).

## MCP servers

Boite's [MCP server manager](mcp.md) passes configured servers to Claude, Codex, dsh,
Muse versions with host config overrides, and ACP agents that support HTTP MCP.
OpenCode 2 receives them in its native remote MCP config. Pi and echo
have no Boite-managed MCP transport.

## Subscription proxy

Settings, Providers offers an optional subscription proxy for Claude, Codex and
both OpenCode versions, and for Grok and Antigravity when the gateway is Douane.
DeepSeek Harness requires [Douane and a DeepSeek source](#deepseek-harness).
Choose Douane or CLIProxyAPI, enter the gateway's API URL and its limits dashboard
URL, enable the switch and save. The API URL accepts an origin or a path ending
in `/v1`. Model discovery runs on the machine hosting the core. The agent's own
discovery runs through the gateway first, so each model keeps the effort scale,
speed tiers (Fast) and names a direct subscription shows. `GET /v1/models` then
adds the models only the gateway routes, and stands alone when the agent's
discovery fails. A route named after the vendor (`claude/claude-opus-5-5`) is
the agent's own model and is listed once, under its native id
(`nativeModelId` in contracts). A default model, draft or composer choice saved
under the route id opens on that native id with its effort. Paired phones use
that same catalog.

Claude Code is told the gateway is first-party, because the gateway relays Messages
unchanged to Anthropic on a subscription: tool search, first-party model aliases
and the one-hour prompt cache stay on (`_CLAUDE_CODE_ASSUME_FIRST_PARTY_BASE_URL`,
`CLAUDE_CODE_PROMPT_CACHE_TTL=1h`), and fast mode skips the organization check
that needs a native login (`CLAUDE_CODE_SKIP_FAST_MODE_ORG_CHECK`). Codex already
sends its service tier and prompt cache key to a custom provider. Every Codex
process starts under the gateway's provider, the setup process of a native fork
included: Codex writes the provider into a thread's rollout and refuses to
resume it under another ("This chat uses openai").

While the proxy is enabled, Claude, Codex and both OpenCode versions show one account named
after the gateway, Douane or CLIProxyAPI, with the API URL's origin, and so
do Grok and Antigravity behind Douane. It has no rename,
check, remove or add actions, and the provider row reads Ready · via Douane.
The composer, delegation profiles, the default model and Limits show the same
account. This account is a view in the UI, not a stored account. Threads,
profiles, routes and agent grants keep naming the local account they were
created with, and the proxy only replaces that account's environment, so every
reference keeps working in both states. The UI shows the first local account of
the provider under the gateway's name, and `accountOf` resolves any local id of
a proxied provider to that view. Settings and provider protocols reach every
client, so a phone computes the same view. Nothing is deleted. Turning the
proxy off brings the local accounts back unchanged. A proxied provider with no
local account at all has nothing to show and asks for a sign-in as before.

Douane's default dashboard path is `/admin/#quotas`; CLIProxyAPI uses
`/management.html#/quota`. A gateway may translate any model to any API, but a
proprietary model stays in its own harness: Claude lists Claude models and
Codex lists OpenAI models, whatever routing prefix the gateway gives them, while
Grok and Muse models are listed by neither. Grok's models are listed by Grok
alone, behind Douane. Antigravity's models run only in the Antigravity
harness, through Douane's Gemini API (`/v1beta`) or the native sign-in: Google
bans an account used anywhere else. No other harness (Claude Code, Codex, both
OpenCode versions, pi, Grok) is offered a Gemini model, under any routing
prefix, nor any model the gateway routes through Antigravity
(`antigravity/claude-opus-5-5-high`, `antigravity/gpt-oss-120b-medium`), even
when its row advertises that harness's API. Behind CLIProxyAPI, which does not
serve Antigravity, they are not reachable at all. Open
models (`gpt-oss`, Kimi, Qwen, Llama, DeepSeek, Mistral, GLM) are offered to
each harness whose API the gateway advertises for them, under any other routing
prefix. A name the rules do not recognize takes its vendor from the routing
prefix (`codex/`, `claude/`, ...). A catalog without endpoint metadata keeps
the older rule, which matches the whole id against the harness's native model
names. With Douane, the core reads `GET /v1/quotas` with the proxy key and
Limits shows native bars, described in [usage](usage.md#gateway-quotas). With
CLIProxyAPI, or a Douane that answers 404 on that route, Limits opens the
dashboard inside Boite instead of the account popup. Desktop uses the shell's
existing browser view, and browsers and phones use an iframe. The dashboard must permit embedding
and its configured URL must be reachable from the device displaying it.
HTTPS browser sessions require an HTTPS dashboard URL; Boite shows this before
creating a blocked HTTP frame. Open Douane (Open CLIProxyAPI) provides a separate sign-in page,
then Reload retries the embedded view. Some gateways refuse framing or restrict
cross-site cookies; those dashboards remain available through that button.
Show account limits opens the native limits and monitoring switches for agents
that keep their own configuration; Show proxy dashboard returns to the gateway.

### Switching the gateway from Limits

Once a gateway is saved, Limits starts with a switch, Use Douane or Use
CLIProxyAPI, beside its address (or Douane on this machine in local mode). It
saves as it flips, through `subscriptionProxy.setEnabled`, and changes only
`enabled`: the kind, the URLs and the key stay as the owner saved them. A
paired phone reaches it too, which is the one way a phone changes the gateway
([phone](phone.md)); configuring one stays owner-only. Before anything is
saved there is no switch, and the method refuses with `no subscription proxy
is configured`. Off restores native authentication as a saved Use a
subscription proxy does. `?fake=1&gateway=douane` (or `cliproxyapi`) starts
the in-memory client with a saved gateway that is off.

### Douane on this machine

The proxy card's first choice is where the gateway runs: Remote gateway (the
URLs above, typed by the user) or Douane on this machine, the Douane plugin
(Settings > Plugins, [gateways](plugins.md#gateways)). Settings store it as
`subscriptionProxy.mode`, `remote` or `local`; settings with no `mode` read as
remote, unchanged. In local mode the kind is Douane and the core writes both
URLs from the plugin's port: `baseUrl` `http://127.0.0.1:<port>/v1` and
`dashboardUrl` `http://127.0.0.1:<port>/admin/`, and follows the plugin when
it moves to another port. When no client key is saved, Boite creates a client
through the managed plugin's local admin API and stores its key privately,
before discovery, quotas or agents use it. The API key field is available in
both modes; a saved key is kept, and a rejected key reports how to replace it.
Older Douane versions without the clients API keep working. `subscriptionProxyOf`, model
discovery, the gateway account view and Limits then work as with a remote
Douane.

The card says whether the plugin runs (`Douane <version> answers on
127.0.0.1:<port>`), is stopped or starting, or is not installed, with Open
Plugins when it does not run. Choosing local mode starts nothing: the plugin
runs from its own row, whether or not the proxy uses it.

### Open Douane

Open Douane, or Open CLIProxyAPI, opens the gateway's dashboard URL in the
system browser (`openExternal`). It sits beside Save proxy in the settings, at
the top of Limits whenever the proxy is on, and in the embedded dashboard's
header. A dashboard at a loopback address (`localhost`, `127.0.0.1`, `::1`)
answers only on the core's machine, so the button shows there alone: in the
desktop app on its own core, or in a browser that reaches its core at a
loopback address. A phone or another computer gets no button for it rather
than a dead link (`gatewayDashboardReachable` in contracts,
`lib/gateway-dashboard.ts`).

### Moving connections to Douane

Move my connections to Douane, under the proxy settings, appears once a Douane
gateway is saved and the core advertises `features.gatewayMove`. The Douane
plugin's row in Settings > Plugins offers it too while the plugin runs; that
one sends `target: "plugin"` and moves into the plugin whatever the proxy
points at. It lists what
this machine's accounts hold that Douane can serve, default and isolated
accounts alike (`subscriptionProxy.movePlan`), and the user ticks what to move:

- Claude's `.credentials.json`, Codex's `auth.json` and Grok's `auth.json`,
  sent whole.
- OpenCode's `opencode/auth.json`: its `github-copilot` entry, alone, becomes a
  Copilot account. Each `type: "api"` key becomes a custom endpoint
  `{"type":"openai_compatible","route","base_url","api_key","dialect":"chat"}`.
  The route is OpenCode's provider id, lowercased, renamed when Douane keeps
  that name for a provider of its own: `opencode` (Zen) becomes `zen`, any
  other such name takes `-api`. The address is the provider's `api` field in
  OpenCode's catalog cache, `$XDG_CACHE_HOME/opencode/models.json` (else
  `~/.cache/opencode/models.json`, on every OS), which an isolated account
  shares. `opencode-go` goes to Douane's own `opencode_go` provider as its
  key instead.
- Not movable, with the reason on the line: a signed-out account, a file that
  is not JSON, a key whose provider has no `api` address in the catalog
  (`noAddress`), a provider whose package is not an OpenAI-compatible one
  (`otherApi`), an OpenCode OAuth sign-in other than Copilot's
  (`otherSignIn`). OpenCode 2 keeps its sign-ins in a database and is not
  listed.

`subscriptionProxy.move` makes the core read each ticked file again and post
it alone to `POST <gateway>/admin/api/accounts/import`. The client never
receives a value; a gateway's error that repeats a value of the payload has
it replaced by `[hidden]`, and the log line counts items only. Each line then
reads Moved, Already there or Refused with Douane's reason. Before posting,
the core reads `GET /admin/api/accounts` and skips what Douane already has
and could not tell apart by itself: an endpoint with the same route and
address, a Copilot or OpenCode Go account, a sign-in whose email matches the
Boite account's. An endpoint whose route Douane already serves at another
address is refused (`routeTaken`). Douane updates a sign-in it recognizes by
its account id instead of adding it twice; that line reads Already there.

A remote Douane can ask for a management token (`management_token_env`), or
sit behind a login page. The dialog takes an optional token, sent as
`x-management-key` and saved on the core like the proxy key (journal setting
`subscription-proxy-management-token`, never sent to a client; the plan only
says whether one is saved). A 401 or 403 asks for that token, and a redirect or
an HTML page says the API is behind a login, both with `field:
managementToken`. A local Douane answers on loopback without one. What moving
a sign-in means for Boite's own copy: [accounts](accounts.md#moving-a-login-to-douane).

Which agents the proxy serves is decided per provider, not per protocol
(`subscriptionProxyServes` in the contract): the Claude and Codex protocols
whole, and both OpenCode versions by their ids, because ACP is also what
other agents speak, and those keep their own configuration. Grok and
Antigravity are served by their ids too, and by Douane alone
(`SUBSCRIPTION_PROXY_KIND_PROVIDERS`): behind CLIProxyAPI they keep their own
sign-in.

Antigravity (agy 1.4.5 and 1.5.2) has a gateway mode of its own. The core points
`GEMINI_HOME` at `<dataDir>/subscription-proxy/antigravity/<id>`, where `<id>`
is the first 24 hex digits of the SHA-256 of the gateway's origin, and keeps
`{"auth":{"type":"gateway"}}` in its `antigravity-acp/settings.json`.
`AGY_LLM_GATEWAY_URL` carries the origin, without `/v1`, and
`AGY_LLM_GATEWAY_API_KEY` the proxy key, sent as a bearer token. The agent then
lists the gateway's models itself from `GET /v1beta/models?pageSize=1000` and
runs turns on `POST /v1beta/models/<model>:streamGenerateContent?alt=sse`,
which Douane serves from its pooled Google accounts; an image in a prompt
reaches it as an `inlineData` part with its MIME type (1.5.2, 2026-11-22). The
core reads no OpenAI catalog for it. The account's own directory, with its `oauth-personal`
settings and its sign-in, is not touched, so turning the proxy off gives the
native sign-in back. The profile's shared skills are mirrored into the gateway
home as into an account's. A conversation started under one home is not found
under the other. A sign-in started while the proxy is on runs without its
environment, so the token lands in the account's own directory, and the models
its session lists stay out of the catalog, which keeps the gateway's. Turning the
proxy on runs the startup account defaults again, so an installed agent it
starts serving gets its default account back when its last one was removed.

Grok moves to the gateway by its environment and stays the same agent. Its CLI
lists the gateway's Grok models itself, from
`GET /v1/models?provider=xai&ids=upstream`: xAI's ids, without the gateway's
prefix, in xAI's order, each row carrying the context window and the efforts
the CLI reads (`context_window`, `reasoning_efforts`). A thread therefore keeps
its model when the proxy is turned on or off, and a session opens on xAI's
default, since the CLI starts on the first model of an endpoint's list. The
core reads no catalog of its own for Grok and adds no model to that list. A
Douane older than these fields lists prefixed ids in alphabetical order, with
no effort and a 256,000 token window for every model. `XAI_API_KEY` carries
the proxy key, `GROK_MODELS_BASE_URL`, `GROK_XAI_API_BASE_URL` and
`GROK_CLI_CHAT_PROXY_BASE_URL` the gateway, so the key reaches no other host.
Turns carry `x-douane-provider: xai` (through `GROK_CONFIG`, the CLI's inline
configuration): the gateway spends the Grok subscription, never another one
that routes a model of the same name. The CLI prefers a stored sign-in to a
key and would send that token to the gateway, so `GROK_AUTH_PATH` points it at
`<dataDir>/subscription-proxy/grok-auth.json`, which nothing writes: the CLI
finds no sign-in, and the account's own stays for when the proxy is off. This
was measured on Grok CLI 1.0.46, where `GROK_AUTH_PATH` is not documented.

Muse Code uses Douane only after its quotas response announces a non-disabled
entry in the native `meta` pool and the core verifies both native routes without
inference: the catalog must contain Muse metadata, and an OPTIONS request to the
Responses route must advertise POST. Older gateways returning 404 or dashboard
HTML keep native authentication. A Muse model served by OpenCode Go does not
connect Muse Code. Without that pool, with CLIProxyAPI, or with the gateway
off, Muse keeps its native sign-in. Discovery updates the connection state
even when Meta has not reported a quota window yet.

Muse's MSP host reads an isolated gateway configuration under the core's data
directory, with `endpoint_transport.base_url` pinned to `/muse-code` and
`auth: "bearer"`. Its catalog uses `/muse-code/models` and its turns use
`/muse-code/responses`, both restricted to Meta by Douane. `META_API_KEY`
carries the proxy key only in the child environment; it overrides saved
authentication. Native settings and sign-ins remain intact. Models and
efforts still come from Muse's own MSP discovery, with their upstream ids.

Both OpenCode versions gain the gateway as an additional provider, named after
its kind (`douane` or `cliproxyapi`), calling its Chat Completions route.
OpenCode 1 uses the singular `provider` configuration with
`npm: @ai-sdk/openai-compatible` and `options.baseURL`; its `options.apiKey`
references `{env:BOITE_SUBSCRIPTION_PROXY_KEY}`. OpenCode 2 keeps its plural
`providers` configuration with `package: @opencode/ai/providers/openai-compatible`,
`settings.baseURL` and `env: [BOITE_SUBSCRIPTION_PROXY_KEY]`. Existing inline
permissions and other providers are preserved. The key is never embedded in
that configuration, and disabling the proxy restores the descriptor's original
environment and native account checks.

OpenCode 2 uses ACP for login and model discovery. Conversation execution uses
an owned `serve --stdio --port 0` process on loopback, with a random Basic-auth
password and the same isolated environment. Closing its stdin ends its lease.
The native event stream draws tools, reasoning, permissions and usage; plain
tool text stays output, while images and file diffs stay attached documents.
Follow-ups use the native prompt inbox with `delivery: "steer"`, so queued
messages join the running execution at tool boundaries. Send now interrupts
the active turn before starting its queued input. OpenCode 2's ACP endpoint
rejects concurrent prompts and uses the queued-input cancellation path below.
Events received during a follow-up submission wait
until its acceptance is journalled, keeping the user message before its reply.
Accepted inbox IDs remain tracked until delivery or cancellation, so a previous
execution's terminal event cannot discard a late follow-up. Yolo mode approves
native permissions without opening a permission card, including child sessions.
OpenCode retries a provider error by itself, `session.retry.scheduled`, which
the thread shows as Retrying. It retries a spent quota too, ten times up to 15
minutes apart and again for each queued input, so a retry whose error is a usage
limit fails the turn at once with a usage-limit refusal and interrupts the
execution; the core resumes the turn at the reset
([usage](usage.md#usage-limit)).

The picker lists OpenCode's own models first, then the gateway's as
`douane/<gateway id>`: Muse and the open families whose catalog row includes
`openai` in `supported_endpoint_types`, or says nothing of its APIs. Claude,
GPT, Grok and Gemini models remain in their native harnesses, and nothing the
gateway routes through Antigravity is added. A catalog stored for the next
spawn before this rule is filtered the same way when it is read back. Gateway
model IDs retain their routing prefix in the provider configuration, so
selecting `douane/opencode_go/kimi-k3` calls the gateway with
`opencode_go/kimi-k3`.
The picker groups gateway models by their upstream provider, even in short
catalogs and search results. For example, `douane/opencode` and
`douane/openrouter` distinguish two MiniMax entries. Favorites show the same
source, and a model's tooltip gives its complete id.

The injected models preserve positive integer `context_length` (or
`context_window`) and `max_output_tokens` as their context and output limits.
OpenCode 1 requires both values to emit a valid limit object; an incomplete
pair is omitted. OpenCode 2 accepts either validated limit independently.
Advertised thinking budgets, dynamic thinking or effort levels enable
OpenCode 1's `reasoning` capability and its `reasoning_content` replay field;
OpenCode 2 receives `compatibility.reasoningField` instead. Missing or malformed
metadata adds no inferred limits or thinking capability. These values survive
the persisted catalog, so later spawns keep them. OpenCode still applies its
own output ceiling; the catalog does not override that runtime policy.

A custom provider's model gets OpenCode's generic effort scale (low, medium,
high), whatever the model takes. The effort levels the catalog lists
(`capabilities.effort`, without Claude's `ultrathink`) therefore go into the
injected model as its `variants`, each one sending its id as
`reasoningEffort`, so the scale reaches `xhigh` or `max` where the model does
and a pick is sent upstream as `reasoning_effort`. OpenCode 2 takes a list
(`[{ id, settings }]`), and an empty one for a model whose catalog row
refuses effort (`supportsEffort: false`, `capabilities.effort: false` or an
empty effort list) with no thinking budget, which removes the control. OpenCode 1 takes a map, in which each of its own levels the model
lacks is `{ disabled: true }`; a model that takes none gets no map and no
`reasoning` capability. A row that says nothing of effort keeps OpenCode's own
scale. The stored catalog keeps the levels (at most 12 ids), and
`providers.models` returns them before any session has probed the model.

OpenCode has no speed control of its own, so each speed tier a catalog row
lists (`capabilities.speed.options`, as Douane lists `priority` and `flex` on
OpenRouter's base models) becomes a twin of the injected model under the key
`<id>@<tier>`, with the same name, limits and variants. On OpenCode 1 the twin
carries `id: <id>` and `options: { service_tier }`; on OpenCode 2 it carries
`modelID: <id>` and `body: { service_tier }`. Both versions list the twin and
send the real id with `service_tier` (1.19.6 and 2.5.1, probed 2026-12-15).
The picker gets the tiers as the model's `speeds`, and `mergeProxyModels`
drops the twins from OpenCode's own list, so they show as the model's Speed
row and never as models. At each turn `applyConfig` sends the twin
(`openCodeSpeedModel`) when the thread has a speed and the provider block this
process was given names that twin, and the model itself otherwise; a change
of speed moves the session at the next turn, like a change of model.

OpenCode 1.19 sends `x-opencode-session-id` on every model request and
`X-Session-Id` for custom providers, using its own conversation ID. A gateway
can use that ID for signed-thinking replay between tool turns without a
shared prompt hash or a process-wide session value.

A custom provider only knows the models its configuration names, so the core
keeps the last catalog it read (the journal setting
`subscription-proxy-opencode-models`) and writes it into that block at every
spawn; a restart starts a turn on a gateway model without probing first. Linux
starts no program with one environment string over 128 KiB (E2BIG), which a
catalog of a few hundred models and their speed twins passes. Once the inline
configuration would exceed 24 KiB (Windows takes 32,767 characters per
variable), the block's `models` go to
`<XDG_CONFIG_HOME>/opencode/boite-gateway-<provider>-<kind>.json`, the
account's own configuration folder (BoiteOS maps it into a thread's sandbox),
named by `OPENCODE_CONFIG`. OpenCode merges them into the block, whose address
and key stay inline, above a project's own `opencode.json`; the driver finds a
speed twin in that file too. A profile that names its own `OPENCODE_CONFIG`
keeps the catalog inline, with a warning. While
the proxy is on, either OpenCode account reads `ok` with no native sign-in.
OpenCode 2 lists none of an injected provider's models in its ACP model option
and still takes them, and for about half a second after `session/new` it refuses
one it has not loaded yet: the driver sends a model under the injected prefix
(`BOITE_SUBSCRIPTION_PROXY_PREFIX`) though it is not listed, and asks again
after 250, 500, 1,000 and 1,500 ms before it warns. Both versions receive that
prefix; agents without it keep the normal model-option validation.

An optional API key stays on the core and is supplied through the agent's
environment, never a URL or process argument. Leave the key field empty to keep
a saved key, or select Remove saved key. Configuration and key changes are saved
in one transaction. Use HTTPS when sending a key over an untrusted network;
HTTP remains available for local and private-network gateways. Dashboard management credentials belong
to the dashboard's own sign-in and are not passed by Boite.

Claude calls the gateway's Messages API. Codex uses its Responses API with
WebSocket support enabled. Codex owns the conversation identifier and prompt
cache key, retaining them between turns and after a socket reconnect; Boite
does not override those headers. Cache-read token counts reported by the agent
remain visible in usage. Disabling the proxy restores the local accounts,
native login checks, model discovery and subscription quota monitoring. Other
agents use their existing configuration.

A provider descriptor configures an agent for an existing driver. Adding an ACP
provider can use JSON alone; adding a new protocol requires runtime code. Shipped
descriptors live in
`packages/core/src/providers/shipped/` and are read-only; a user drops their own
under `<dataDir>/providers/*.json`. The types are in the contract, the loader in
`packages/core/src/providers/loader.ts`, the field checks in `validate.ts`, the
load-time tokens in `expand.ts` and executable resolution in `resolve.ts`, all
beside it. Runtime behavior belongs to the corresponding modules under
`packages/core/src/drivers/`; this page describes their supported behavior.
Shipped descriptors and dependency manifests own version pins.

A descriptor loads or is refused with the file, the field and what was expected.
An unknown field is a refusal, a user file may not take a shipped id, and `roots`
is checked before anything else.

## The fields

OpenCode's descriptor, with the `linux` and `macos` profiles, `shared` and
`hookSources` left out:

```json
{
  "id": "opencode",
  "schemaVersion": 1,
  "name": "OpenCode", "shortName": "OpenCode",
  "protocol": "acp",
  "roots": ["{home}/.local/share/opencode", "{home}/.config/opencode", "{isolationDir}"],
  "profiles": {
    "windows": {
      "detect": {},
      "executable": [
        { "kind": "file", "value": "{agentsDir}/opencode.exe" },
        { "kind": "file", "value": "{npmRoot}/opencode-ai/bin/opencode.exe" },
        { "kind": "path", "value": "opencode", "major": 1 }
      ],
      "launch": { "args": ["acp", "--port", "0"] },
      "isolation": { "XDG_DATA_HOME": "{isolationDir}", "XDG_CONFIG_HOME": "{isolationDir}" },
      "close": { "processes": ["opencode.exe"] }
    }
  },
  "auth": { "kind": "oauth-cli", "session": ["opencode/auth.json"] },
  "login": { "command": ["opencode", "auth", "login"], "terminal": true },
  "models": [{ "id": "default", "name": "OpenCode default", "default": true }],
  "capabilities": { "approvals": true, "hooks": true, "checkpoint": false, "images": false, "planMode": false, "resume": true }
}
```

- `id` is the key everything refers to, and a user descriptor may not reuse a
  shipped one. `schemaVersion` is `1` and is checked. `name` and `shortName` are
  what the picker and the chips show.
- `protocol` picks the driver: `claude-sdk`, `acp`, `codex-appserver`, `muse`,
  `pi` or `echo`. OpenCode uses `acp`. A protocol with no driver behind it has nothing to run,
  so it is the one field that cannot be invented.
- `roots` bounds core-owned provider file access. Paths outside them and `..`
  segments are refused. It is not an OS filesystem sandbox for the agent.
- `profiles` holds one `OsProfile` per operating system, keyed `windows`, `linux`,
  `macos`. A provider with no profile for the running OS is not offered.
- `env` supplies common environment defaults for every OS profile; each profile's
  `env` overrides them before path tokens are expanded.
- `auth.kind` is `oauth-cli`, `api-key` or `none`, and `auth.session` names the
  files inside the isolation directory that carry the login, which is what the
  core reads to tell `ok` from `unauthenticated`. `auth.sqlite` is the same
  question for an agent that keeps its sign-ins in a database: a `file` inside
  the isolation directory and the `tables` that hold them. The account reads
  `ok` once one of those tables has a row, `unauthenticated` while none does or
  the file is not there yet, and `unknown` when the file will not open. The
  core opens it read-only and never writes it. `auth.optional: true` says the
  agent runs without any login, on the models it serves for free: an account
  with no login then reads `unknown` instead of `unauthenticated`, so turns
  start on it, and the summary carries `signInOptional`. The Providers page and
  the connect dialog show such a provider as ready, with the sign-in as an
  extra. Both OpenCode descriptors set it. `auth.identity` says where the
  account name comes from.
- `login` is either `command`, the argv of the provider's own login command plus
  an optional `env`, or `acp: { methodId }`, the `authenticate` method of an ACP
  agent whose sign-in has no command. `terminal: true` beside a `command` runs it
  in a real shell the user answers, for a login drawn as a menu
  ([accounts.md](accounts.md#signing-in-from-a-terminal)); it is refused on an
  `acp` login. A provider without one cannot be logged in
  from Boite; its account controls show the refusal.
- `models` is a `ModelInfo` list: `id`, `name`, an optional `default`, `legacy`
  (still accepted, folded away in the picker), `badge: "new"`, and an `effort`
  block of named levels with a default. A probed model may have `images: false`
  when it reads no images: pi reports this from the model's `input` list, and
  Codex from a `model/list` row whose `inputModalities` leaves out `image`;
  pi's `default` entry copies the flag of the model pi reports as current.
  `media` lists the sounds and videos (`audio`, `video`) a model reads
  natively, read from the same `inputModalities` (Codex) or a gateway row's
  `input_modalities` (`drivers/model-capabilities.ts`); see
  [native sound and video](#native-sound-and-video).
  A pi thread on `default` or on no model resumes its session on the model that
  session last used, so image admission and `threads.capabilities` read that
  model from the session file pi opens (the first `.jsonl` in the thread's
  session folder whose header has the session id and the thread's folder as
  pi's process sees it, symbolic links resolved outside Windows; a native fork
  writes that same folder in its copy's header),
  as pi 1.6.1 does: the newest
  `model_change`, else the model of the newest answer, unless the change before
  that answer names a router pi still lists (`virtual: true`, from its
  `pi-virtual` api; a router the catalog does not hold, which a folder's own
  extension may register, leaves the answer to pi); pi restores that provider and id as a pair, so a catalog
  entry spelling the same `provider/id` for another pair says nothing of it, and
  a session model gone from the catalog resumes on pi's saved default, which
  only pi reads. A `--model` in the profile wins over the session. Without
  a session to resume, pi starts where the folder's and the account's settings
  say as they are now: the account's probe, run in a temporary folder, never sees
  the folder's, and a model picked in pi saves itself as the account's default
  after the probe ran. Only settings that name no model leave pi's own default
  from the catalog, as the probe saw it when its settings named none either; a
  probe that ran on a named model, or whose settings changed while it ran,
  leaves "pi default" unmarked, so the images go to pi; a profile `--model`
  marks it from that model, from `get_state` when the list leaves that model
  out (`drivers/pi/start-model.ts`). pi reads each model's inputs from
  `models.json` as it starts, so a list holds only for that file's content.
  A probe discards its result when the file changes while it reads. Once the
  file is written, replaced or removed, neither the saved list nor any list
  held after a failed refresh applies. The next probe reads again. Until then,
  a launch passes the model as text for pi to resolve, including a turn that
  already captured the old list. An edit's restore that would put
  back another one in a configuration folder inside the project does the same,
  and a warm pi started on another file opens again before it takes an image. pi reads `<folder>/.pi/settings.json` over the
  account's `settings.json` only for a trusted folder: the profile's
  `--approve` or `--no-approve` (the last one wins), else a decision for it or a
  parent in the account's `trust.json`, else `defaultProjectTrust: "always"`; in
  RPC mode "ask" means no. Both files sit in the configuration folder of the
  environment the driver starts pi with (`PI_CODING_AGENT_DIR` from the core's
  environment or the profile's, as a path or `file://` URL, else `~/.pi/agent`); a relative folder is another
  one in each folder pi starts in, so neither the probe's model nor its catalog
  says anything there, for a resumed session as for a new one, and pi decides;
  that catalog marks no model text-only either, since the folder's own
  `models.json` may give it images. With a scope (the
  profile's `--models`, else `enabledModels`), the saved
  `defaultProvider`/`defaultModel` wins when the scope holds it, else the first
  scoped model; without one, the saved default when available. A `--models`
  left with no pattern clears the scope. The profile's arguments are walked as
  pi parses them, so an option's value is never read as a flag. Boite follows
  that with the account's catalog, never its own `default` entry: a pattern
  names a model only when its whole text, without case, is one id on the
  provider of the longest known `provider/` prefix (a provider id may hold a
  `/`; when two pairs spell one `provider/id`, the catalog keeps that longest
  provider's, the one pi reads the text as), else a bare id on one provider; a partial or ambiguous match is pi's pick, and a `:suffix` is
  dropped only when the whole text matches nothing. When the catalog dropped a
  shorter pair (a `gateway` + `team/base` behind `gateway/team` + `base`), whose
  name it no longer holds, a pattern resolves only when its whole text names
  the same model with or without that pair; anything else is pi's pick. With a
  relative configuration folder, a named model is left to pi as well. A leading BOM and an empty
  `enabledModels` count as pi counts them. A protected run starts a new pi
  session with `--no-approve` and settings of its own, so pi decides there,
  whatever the thread's last session was on. When
  the folder changes nothing, the probe's `default` answers; when
  only pi can name the model (a glob or fuzzy pattern, a model missing from the
  catalog, a settings, `trust.json` or extensions path the launch lets pi read
  whose way crosses a symbolic link or a junction inside the project, which
  Boite does not resolve, a trusted folder with extensions in `.pi/extensions/` or listed by its
  `extensions` or `packages`, which load only there and may register the model
  the settings name or a resumed session's pair over the catalog's), Boite lets
  the image through, for a resumed session as for a new one, and for a named
  model or the profile's `--model` too, since such an extension may register
  any pair. The composer asks the core for a named model the catalog lists
  text-only as it does for pi's own (`threads.capabilities`, else
  `drafts.images`, with `threadId` for a model picked for an open thread's next
  prompt, which runs in that thread's folder). So it does for a
  folder with settings or extensions of its own while the account or the profile
  loads extensions and no `--approve` or `--no-approve` decides: pi asks those
  extensions' `project_trust` hook before `trust.json`. And so it does wherever the account or the profile loads
  extensions at all (`-e`, the account's `extensions/` folder, its settings' `extensions` or `packages`): such an
  extension may register a pair by the folder it runs in, and the probe ran outside it. Boite lets the image through
  and pi replaces it if that model reads none. A goal or loop sent on another account starts in the same folder. On an
  open thread the composer asks the core (`threads.capabilities`), again when
  the session, the folder, the selection, the account's catalog, the turn or the
  connection changes; a draft asks `drafts.images` with its project's folder.
  A picture being added asks again, a photo the composer converts and a copied
  `[Image N]` with its picture included, since an edit of the folder's pi settings
  changes the answer without changing any of these, and the picture waits for
  that answer.
  A draft that starts in a new folder, a new worktree (`worktree`) or a
  folder of its own in the drafts (`incognito` for a private one), finds none
  of the project's untracked files there, its `.pi/settings.json` included, so
  the core reads the folder the draft's preparation made for a draft of that
  kind, asked again once it exists, and before then lets the image through to
  the first turn's admission, which reads that folder. A draft with no project
  asks for the drafts once its preparation made them, and before they exist
  leaves the image to the first turn. The client drops that reservation when
  the core does, `DRAFT_PREPARATION_LIFETIME_MS` after asking for it, and asks
  again.
  Until that answer comes, a picture is held and Send waits for it, asked again
  after a reconnection; another agent, account or model picked meanwhile cancels
  the waiting Send, as does another draft, a draft moved to another project, or a worktree or incognito switch, and an answer that never comes leaves the account's catalog
  to decide.
  Without the field, the model follows the agent's image capability.
  A native agent may declare an empty list and let the probe supply its catalog.
  The unnamed `default` alias remains accepted for existing descriptors. Echo
  requires at least one static model.
- `experimental: true` marks an agent Boite drives without long use behind it.
  It stays off until the user turns it on ([below](#turning-a-provider-off)),
  and its row on the Providers page carries an Experimental badge.
- `deprecated: { replacedBy?: ProviderId }` marks an agent as Obsolete while
  keeping it runnable. When present, `replacedBy` is a non-empty provider ID.
  Providers shows the replacement, and Connect an AI and the model picker list
  current providers first.
- `capabilities` is six booleans: `approvals`, `hooks`, `checkpoint`, `images`,
  `planMode`, `resume`, and an optional seventh, `toolSearch`: the agent keeps
  MCP tool definitions out of its model requests and searches them itself.
  An agent without it gets the user's MCP servers behind Boite's tool search
  ([MCP tool search](mcp.md#tool-search)). `approvals: false` means the thread's permission mode
  never reaches that agent, and the UI stops promising a gate that does not exist.
  `hooks: true` says the agent runs hooks of its own, which is what lets the
  descriptor name `hookSources` and puts the agent in Settings > Brain > Hooks.
  `images: false` refuses a turn's image attachments before anything is sent, so an unsupported image cannot reach the provider. Where `images` is
  true, each protocol hands an attachment over in its own shape: the Claude
  driver turns the prompt into a content-block array, one text block plus one
  `{ type: 'image', source: { type: 'base64', media_type, data } }` block per
  attachment; ACP sends a `{ type: 'image', mimeType, data }` block alongside
  the text block of `session/prompt`, but only once the agent's `initialize`
  answer says `agentCapabilities.promptCapabilities.image` is true, or the turn
  fails before anything goes out; Codex appends one
  `{ type: 'image', url: 'data:<mimeType>;base64,<data>' }` entry per attachment
  to `turn/start`'s `input`; Muse appends one
  `{ type: 'image', base64Data, mediaType }` part per attachment to its own
  `turn/start` `input`; pi adds an `images` array of
  `{ type: 'image', data, mimeType }` entries to the `prompt` command.
  Each of them takes a turn's 50 images (`ATTACHMENTS_PER_TURN`) in that one
  prompt, with no count of its own: the bytes are what weigh, and the 10 MB
  turn total keeps the frame each driver writes the size it was with 20.
  Claude's API counts the images of the whole request, earlier turns included
  (platform.claude.com, build-with-claude/vision, read 2026-10-28): past 20,
  each must be within 2000 px (`IMAGE_MAX_EDGE`); a request takes 100 images
  on a 200k-token model and 600 on a 1M one, and its body stops at 32 MB.
  What the Claude CLI does once a conversation holds more images than that is
  its own business and is not tested here.

### Native sound and video

Every file a prompt carries, a sound or a video too, is stored under the data
directory and named in the prompt with its path, so any agent can open it with
its own tools. A sound or a video also goes to the model as native input when
both sides say they can (`nativeMediaOf` in `threads/selection.ts`):

- the model's catalog row lists the kind in `ModelInfo.media`, and
- the driver lists it in `DriverCapabilities.media` with the file extensions
  its protocol takes, declared in `drivers/index.ts` so the core reads it
  before the driver module loads. A file of another extension stays a path
  only, since the agent would refuse it.

`prepareAttachments` (`attachments.ts`) then adds a `MediaAttachment` (kind,
MIME type, name, the stored copy's path and the base64 bytes) to
`TurnContext.media`, and marks that file's line in the prompt with
`"sentAs": "audio"` so the model knows it already has it. The same list rides
on a steer (`TurnHandle.steer`'s fifth argument), on `prepareSessionPrompt` and
on `continuation`. The agent's own model (`default`), a model no list knows
yet and a driver that declares nothing leave the file a path only.

| Driver | Carries | Shape |
| --- | --- | --- |
| Codex | `audio`: wav, mp3, m4a, webm, ogg (`CODEX_MEDIA`) | one `{ type: 'localAudio', path }` per sound in `turn/start` and `turn/steer` `input` (app-server 0.177, which refuses other extensions) |
| Others | nothing | path only |

Codex 0.177 lists `inputModalities: ["text", "image", "audio"]` for GPT 6.3
Astra and `["text", "image"]` for GPT 6.2 Astra; its `UserInput` has no video
variant. ACP has an `audio` content block behind
`promptCapabilities.audio`, declared per agent rather than per model, and no
video block. A driver gains a kind by mapping `TurnContext.media` and adding
the kind to its declaration: the catalogs, admission, steering and history
need no change. Uploads keep the 5 MB per file and 10 MB per message limits,
so a long recording or a video needs a separate upload channel first
(`ATTACHMENTS_TOTAL_MAX_BYTES` in `attachment-limits.ts`).

A thread's `/commands` come from wherever the protocol says an agent lists its
own, never from the descriptor: `commands(list)` on `TurnContext` carries the
whole list each time a driver learns or relearns it, and the core dedups and
tells the clients only on a change. Claude reads `Query.supportedCommands()`
once the CLI is up and takes a `{ type: 'system', subtype: 'commands_changed' }`
message on top of it for a mid-session change. ACP takes a `session/update`
whose `sessionUpdate` is `available_commands_update`, which an agent may send
right after `session/new` or `session/load`, before any turn; the driver keeps
the thread's latest `TurnContext` outside the running turn for exactly that
window, since the update carries no turn of its own to report through. pi asks
once per process, right after it comes up, with the `get_commands` RPC
command. Codex has no command listing, so its skills stand in for one: the
driver asks `skills/list` for the thread's folder once per process and again
on `skills/changed`, and lists the enabled skills whose name is one command
token, the first of a name winning; an answer older than the newest request is
dropped. A turn that opens on `/name` waits up to 5 s for the newest list; a
steer goes out at once with the skills known by then. Either way a listed
skill goes the way Codex's own composer sends one: the text with `$name` in
place of `/name`, plus a `{ type: 'skill', name, path }` item. A
Codex without `skills/list` is one log line and an empty menu. `muse.ts`
reads no commands from Muse's session protocol.

## Inside an OS profile

- `detect` is `{ command }` or `{ file }`. A provider whose detect does not
  resolve reports unavailable rather than failing at spawn.
- `executable` is an ordered candidate list, first hit wins. `kind: "file"` is
  an exact path and `kind: "path"` a name looked up on PATH. On Windows a PATH
  lookup passes over `.cmd`, `.bat` and `.ps1` launchers to the next PATH
  directory holding a real program of that name, and misses when there is none:
  the drivers spawn through node, which refuses a launcher script with EINVAL,
  so the agent reads as not installed and its row offers the install instead.
  A turn started on it is refused with the launcher script's path, so the
  reason is on screen rather than a bare "not available".
  A profile that names a launcher script as a `file` candidate keeps them, as
  Muse Code does, since its driver maps its launcher to its program. `kind: "npm"` names
  a globally installed package, `@scope/name#bin`, for the agents npm installs
  as a `.cmd` shim Bun cannot spawn. The core looks for the package under the
  npm prefix (`npm_config_prefix`, `%APPDATA%/npm`, the directory of `npm`,
  `node` or the bin on PATH), pnpm's and Bun's global directories and the usual
  Unix prefixes. It reads the bin script from the package's own `package.json`
  and runs it with the Node installed beside that prefix, else Node on PATH,
  else Bun. The script goes first on the command line, before `launch.args`, and
  the summary shows the script as the executable. Only the `pi` and `acp`
  protocols take an `npm` candidate: the SDK and app-server drivers spawn the
  program with no leading argument.
- A `path` or `file` candidate may name a `major`. It then counts only when
  the program found there reports that major version, read with the profile's
  `update.versionArgs`, `--version` by default. Two majors of one agent can
  install under one name: `opencode` on PATH is OpenCode 1 or OpenCode 2, and
  each has a descriptor of its own. A program at another major is passed over
  for the next candidate. The reading is kept per program path, with the size
  and modification time of its file, in `<dataDir>/executable-versions.json`,
  so asking costs one run of the program per install and none at a restart.
  Until a program has answered, the profile resolves to nothing rather than
  to a later candidate; the answer lists the providers again and
  `providers.updated` follows. Whoever must know what is installed right now
  waits for it, five seconds at most: `providers.list`, `providers.reload`,
  the turns a restart hands over, and the version read after an update, whose
  updater has just rewritten the program. A `providers.list` answer that shows
  a change no client has heard of yet sends `providers.updated` first.
  Reloads run one after the other, and each announces its change only once
  the default accounts of what it loaded are stored; a reload that cannot
  store them fails, announces nothing and puts back the providers last
  announced. The default accounts of one reload are stored with their first
  status in one journal transaction, all or none, and announced only once all
  are stored; text still waiting to be streamed into the journal is written
  before that transaction, so its rollback cannot drop it. Turning a provider
  on or off takes its turn in the same queue. Adding or removing a local command
  writes or deletes its descriptor in the same turn of that queue, so no other
  reload reads the file before its own; a failed add deletes the file again,
  and a removal moves the file aside (`<id>.json.removing`, which the loader
  skips) and renames it back when its reload fails, so the provider and its
  file return together. The decision that a removal stands is a journal
  setting (`provider-removed:<id>.json`) written as the last step of the
  transaction that stores the reload's default accounts, before any client
  hears of them or of the removal: when that transaction fails, at its commit
  included, the reload fails, its new default accounts and the setting with
  it, and the provider stays. The file set aside is deleted only once the
  transaction committed, then the setting; a file the disk keeps (held open on
  Windows) stays with its setting until the next start. A removal first clears
  what an earlier one of the same file left. Before the first load, and at the
  start of each turn of the queue, when no removal runs, the core deletes a
  set-aside file whose setting is there or whose `<id>.json` is back, and puts
  back one with no setting: its removal never finished, and it may be the only
  copy of a provider the clients still list. A setting whose file is gone goes
  too. What it cannot settle is logged and the start or the turn goes on. An
  account's status is judged on the providers the clients were last told of,
  and `accounts.check` waits until no reload runs or waits, so a check during
  a removal that then fails neither stores nor answers an error; a check made
  inside a reload (a sign-in ending then) reads the setup before it, and the
  account's next check reads the new one. A fresh check (`refresh`) waits,
  once the agent answered, until no reload runs or waits, and asks again under
  the setup then loaded when a reload changed or put back its provider; it
  stores nothing before, and in that same step, with no reload able to begin
  in between. It also asks again when the gateway started serving its agent
  or the agent was turned off meanwhile, and so answers as those do. A
  sign-in refusal a turn recorded since the check began is newer than its
  answer: the check leaves it in place. The check that ends a sign-in reads
  the new login, so only a refusal recorded after the agent answered stays
  over it. The end of a sign-in looks its provider up, and chooses that check,
  once no reload runs or waits: a removal waiting on a reload that fails does
  not fail the sign-in. A start or a queue turn judges removal records only
  on the names it read: a folder it cannot read or reach (a folder above it
  that cannot be crossed included), or a file it cannot reach, keeps its
  record; only a folder that is not there counts as empty.
  Adding
  an account waits until no reload runs or waits, so a provider a failing
  reload takes back does not keep an account added meanwhile. Default accounts made outside a reload (a
  gateway turned on, a Muse pool found) and the account checks that go with
  them wait until no reload runs or waits; a gateway change clears the sign-in
  refusals of the accounts it serves at once, judged on the descriptors the
  clients were last told of (a running reload's may yet be undone); once a
  reload that passed made the gateway, as it then stands, serve another
  account, that account's refusal from before the change goes too. A refusal the agent records after
  the change stays, and a model read waiting behind another in its account does
  too before it looks at the provider. A default account whose files cannot be prepared (a
  full disk) is stored all the same, with a warning in the log. A
  removal checks for running turns in that turn too, so a turn started while
  it waited keeps its agent. A `providers.list` that overlaps a reload does
  not wait for it: it answers the list last announced. A `providers.probe`
  waits until no reload runs or waits, once when asked and again when its read
  starts, after any version read it waited on, so it reads under the setup the
  clients were last told of; a read that a reload's new descriptor overtakes
  before it answers is neither published nor saved. An install that ends while
  a reload runs or waits leaves the default accounts to that reload's strict
  announce, tells the clients once the queue is empty, and only then reports
  the release installed; until that report the install counts as running, so an
  uninstall is refused. A program
  that could not be run is passed over for the candidate behind it and asked again a minute later. A
  provider that is turned off is listed from what is already known and its
  program is never asked; turning it on asks it. A launcher script that
  stays the same while the program behind it changes is covered by one check
  per run of the core, at the first resolution half a minute or more after the
  reading is first used, and by another after an agent update. A wrapper first
  on PATH is asked again as soon as any install of its name further down PATH
  changes, past the first program that is no wrapper too, since it may run any
  of them. A program
  stopped at its 20 second deadline has given no answer: it is passed over and
  asked again, never recorded as having no version. An `npm` candidate takes no `major`: it
  already names its package (`packages/core/src/providers/versions.ts`).
- A `file` candidate that starts with `{npmRoot}` is looked for under each
  global npm `node_modules` directory, the same list an `npm` candidate walks,
  with the profile's `path` names as the bin hints. That is how Claude, Codex and
  OpenCode find the program their npm package vendors under nvm-windows, fnm,
  scoop or a custom prefix, where the shim on PATH is a `.cmd`. The token is
  expanded at each resolution, not at load, and only at the start of a `file`
  value.
- A PATH lookup, for a candidate, a `detect.command` or the npm roots, is
  remembered for 30 seconds per name and PATH, so the provider list and each
  turn start do not walk PATH again. What an `npm` candidate resolves to is
  remembered the same way, per spec, PATH and npm prefix variables. A
  remembered program or script that is gone is looked up again. A reload, a
  managed install or uninstall and an update forget every lookup; a program
  installed outside Boite shows up within 30 seconds, or at once on a reload.
- On Linux and macOS, a `codex` that PATH resolves to npm's
  `@openai/codex/bin/codex.js` launcher is replaced by the executable vendor
  binary the launcher would start (the platform package beside it, or the
  launcher's own `vendor/`), found again when the link moves to another
  install even while the old one stays. The updater still runs the launcher, which tells
  `codex update` which package manager owns the install. The launcher is a
  Node process that otherwise stays up beside each Codex process. A wrapper script in front of it, which may set limits of its
  own, is still what runs (`packages/core/src/providers/codex-launcher.ts`).
- `launch.args` put the agent into the mode Boite speaks to.
- `isolation` is the environment that makes one account blind to the others, with
  `{isolationDir}` substituted per account at spawn ([accounts.md](accounts.md)).
- `close.processes` names what the core closes when an account is removed, and is
  empty for an agent running under `node`: the process in the job is `node`, not
  the agent. `install` is the optional managed release, below.

An `update` block says how the user's own install updates itself; see
[agent updates](agent-updates.md).

## Hooks and shared configuration

Three optional descriptor fields carry the user's own configuration to isolated
accounts and tell Settings where the agent's hooks are ([hooks.md](hooks.md)).
Codex's:

```json
"shared": [{
  "variable": "CODEX_HOME",
  "paths": ["config.toml", "hooks.json", "AGENTS.md", "skills", "rules", "prompts", "plugins"],
  "retarget": { "config.toml": ["hooks.json", "config.toml"] }
}],
"hookSources": [{ "variable": "CODEX_HOME", "path": "hooks.json", "format": "events" }]
```

- `shared[].variable` is an isolation variable of the profile. Each path is
  relative to the directory it names: for the default account, the user's own
  (`~/.codex`); for an isolated one, the account's. At every spawn a directory
  there is linked and a file is copied ([accounts.md](accounts.md#what-an-isolated-account-shares)).
- `retarget` maps a copied file to the shared paths whose absolute location it
  may spell. The copy has each spelling (raw, forward slashes, doubled
  backslashes) rewritten to the account's own path. Codex needs it for
  `config.toml`, which keys each hook's trust by the path of `hooks.json`.
- `hookSources[]` is a place the agent reads hooks from, with the same
  `variable` and relative `path`, or no variable and a path starting with `~/`,
  for a file another agent owns: Grok reads Claude's `~/.claude/settings.json`.
  `format` is `events`, a JSON file or directory of them shaped like Claude's
  `hooks` block, or `modules`, a directory of plugin scripts.
- `modelSources[]` names the configuration files the agent's model list
  depends on, with the same `variable` and `path` as a hook source and no
  `format`: Claude's `settings.json`, Codex's `config.toml`, OpenCode's
  `opencode.json`, Antigravity's `antigravity-acp/settings.json`. Every pi
  agent's `models.json` counts without being named, in the folder pi itself
  resolves; its `settings.json` does not, since pi rewrites it at every
  model pick and it chooses the model pi starts on, not its list. Editing one
  outside Boite reads the account's list again
  ([the models probe](#the-models-probe)). Any agent may name them, hooks or not.
- `sharedKeys[]` names top-level keys of a JSON file the account keeps as its
  own, set from the user's copy before every spawn. Claude's user-scope MCP
  servers live under `mcpServers` in `.claude.json`, beside its sign-in
  identity, so that file is never copied whole:
  `{ "variable": "CLAUDE_CONFIG_DIR", "path": ".claude.json", "home": "~/.claude.json", "keys": ["mcpServers"] }`.
  The user's file is `path` under the variable when the core's environment sets
  it, else `home`, else `path` under the variable's default.

A share or a source is refused at load when a path is absolute or has a `..`,
`.` or empty segment, when no profile isolates its variable, when a share's
variable is set outside `{isolationDir}` by any profile, when a `retarget`
entry names something outside `paths`, or when a shared path covers or sits
inside a file the account keeps to itself: `auth.session`, a profile's
`session` or a `seedFiles` entry. That is why OpenCode, whose config and data
homes are the same directory, lists `opencode/opencode.json` and its siblings
one by one and never `opencode`, which holds `opencode/auth.json`.
`hookSources` also needs `capabilities.hooks`. A `sharedKeys` file obeys the
same limits as a shared path, and needs at least one key and a `home` under `~/`.

The [account sharing guide](accounts.md#what-an-isolated-account-shares)
lists shipped configuration paths and link/copy behavior. [Hooks](hooks.md)
lists hook sources, reporting and probe exclusions.

## The tokens

Four expand when the descriptor loads, in `roots`, in every executable candidate,
in `launch.args` and in a profile's `env`. `{home}` is the home directory,
`{appdata}` the Windows roaming per-user directory, `{agentsDir}` is
`<dataDir>/agents/<providerId>/current`, where a managed install puts its files
(it resolves to a path that does not exist until they land, which is what makes
such a provider read as absent), and `{browserNoop}` is the launcher that does
nothing, for a `BROWSER` variable. A fifth, `{shippedDir}`, points at the shipped
descriptor folder, so a shipped login command can name a script beside it.
`{isolationDir}` is separate: it is per account and substituted
at spawn, in the `isolation` map and in a login command's `env`.

The driver adds model, effort and permission arguments; they are not descriptor
tokens. Grok needs it for the permission mode alone: the `grok` quirk splices
`--permission-mode <mode>` before the `agent` subcommand, or `--always-approve`
after it, on the way to the spawn. A probe has no thread, so it launches the
declared line as it is.

## Managed installs

An `install` block is how Boite ships an agent whose binary is not on the machine
and which has no installer of its own: a `version` (letters, digits and `. _ + -`,
since it names the release directory), a zip `url`, its `sha256`, its
`archiveBytes`, and every `files` entry expected out of the archive with its exact
size, the first one the executable.
Additional executable files declare `executable: true`; the installer gives
those files execute permissions on Linux and macOS. An optional `arch` field
names `x64` or `arm64`. An agent whose archives are all for another processor
has no install state (`installs::state`), so no client offers it, and a call to
install it is refused before downloading. `install` can also be a list, one release per
processor, as the macOS profiles have it: the core keeps the one this machine
runs. Antigravity's pinned archives support x64
on Windows/Linux and ARM64 on macOS.

`format` defaults to `zip`. A `binary` download installs one executable directly;
its single `files` entry must have the same size as `archiveBytes`. `tgz` is a
gzipped tar, and `files` names its members as they are in it: an npm package
tarball has them under `package/`, Codex's own archive at its root. Every format verifies the
download's length and SHA-256 before making it available. Claude on
Windows uses the official x64 binary this way. Its managed copy lives under
Boite's data directory, without replacing a CLI installation elsewhere.

A `binary` install can also name its publisher in `latest`: `versionUrl`, a
plain-text file holding the newest version; `manifest`, that version's JSON
manifest; `platform`, the key under the manifest's `platforms`; and `url`, the
binary. `manifest` and `url` contain `{version}`, and all three URLs are https.
Claude's release bucket has this shape, and its manifest gives each platform's
`binary`, `checksum` (SHA-256) and `size`. Install reads the publisher first,
unless it was read in the last minute, and downloads the release it names,
checked against the manifest's digest and size like a pinned one. The manifest's
binary name has to be the file the descriptor installs, `versionUrl` carries no
`{version}`, and a redirect off https is refused. A publisher that cannot be
reached, or a manifest that does not describe that binary, leaves the last
release read, or the pin when none was, and the core log says why. A release
that follows its publisher never goes back: an install or update naming an
older version than the one on disk is refused as up to date. The install card reads the publisher when a
client lists the providers and the last read is an hour old, never at startup.
Without this, a first install would land the release the Boite build pinned,
and an update could only reach the next pin.

Codex and OpenCode ship a Windows x64 release the same way, from their GitHub
releases; the Codex archive also carries `codex-code-mode-host.exe`,
`codex-command-runner.exe` and `codex-windows-sandbox-setup.exe`, unpacked beside
the agent as upstream ships them. Codex spawns the code-mode host from its own
directory to run its tools, so a pin whose archive lacks it, as 0.155.1's
did, leaves the agent unable to run any tool. The
managed copy is the first executable candidate, so an update reaches the agent
Boite runs even when an npm copy exists. `test/shipped-installs.live.test.ts`,
opt-in behind `BOITE_E2E_INSTALLS=1`, downloads each pinned release and runs `--version`.
Muse Code ships the same way on Windows x64, as the single binary Meta's own
installer downloads (`format: "binary"`, pinned with its SHA-256). The official
installer puts a `muse.cmd` launcher on PATH instead, which Bun cannot spawn, so
the driver reads `.muse-version` beside it and runs the `muse-bin-<version>.exe`
it names; a launcher with no such binary beside it is refused with a sentence
saying to install Muse Code from Providers.
OpenCode 2 ships on Windows x64 as the tarball of its npm platform package,
`@opencode/cli-windows-x64` (`format: "tgz"`), the package its standalone
update reads.
On macOS Claude, Codex, both OpenCodes and Muse Code ship the same way for Intel
and Apple Silicon, so that nobody needs a terminal to get an agent. Codex comes
from `codex-package-<target>.tar.gz`, whose `bin/`, `codex-path/` and
`codex-package.json` keep their places: the agent looks for `rg` and its
code-mode host from there. The person's own copy is found after the managed one.
Grok and pi have no archive Boite can pin, so their row links to the
agent's own install guide.

Settings > Providers offers the next install or sign-in step. Install adopts
an existing CLI login before `providers.updated`; otherwise it continues to
sign-in. Cancellation or leaving the page cancels that continuation. Returning
to the window checks for external installs. Provider families can group multiple
descriptors in one row. [Accounts](accounts.md#the-guided-connection) describes
the guided connection and account controls.

`providers.install` streams the archive to
`<dataDir>/agents/<id>/downloads/<version>.zip.part`, hashing as it writes, and
refuses a wrong digest or a wrong length naming both values. It unpacks with a
streaming unzip, or a streaming gunzip and tar reader, into `releases/<version>/`,
so no member is held whole in memory:
an entry that is absolute or carries a `..` segment is refused by name, a member
the descriptor does not list is skipped rather than written, and each listed file
is checked against its size once it is out. Then `current` is repointed, a
junction on Windows and a symlink elsewhere, and `.install-complete.json` is
written beside the files: that record, with its version matching the descriptor's,
is the only thing that makes a provider read as `installed`.

A bad connection does not start the download over. A dropped connection, a
server answer of 408, 429 or 5xx, or 30 seconds without a byte ends one attempt,
and the download tries again after 1, 2, 4, 8 and 16 seconds. Each retry asks
only for the missing bytes (`Range`, with `If-Range` carrying the server's ETag
or date); a server that sends the whole file again is read from the start. Once
the retries run out the install fails with how far it got, and keeps the `.part`
beside a `.part.json` naming its URL and digest. The next install of the same
archive hashes those bytes again and resumes after them. A body longer than
`archiveBytes`, or a `Content-Length` that disagrees with it, is refused at once.

Free space is checked first, against the archive plus the unpacked files plus a
256 MB margin, less what a kept `.part` already holds. A cancel aborts the fetch
and leaves no `.part`. Nothing goes into the journal, so a core that stops
mid-download comes back saying `absent`, and its `.part` stays for the next
install to resume.
`providers.uninstall` deletes `<dataDir>/agents/<id>` and is refused while a lease
is held, and one is held for every process a thread, probe or login launched.

An update installs the new release beside the old one and repoints `current`.
The old release is deleted as soon as no lease is held: right after the update,
or when the last process of that provider ends. A core that starts also deletes
every release `current` does not point at, and every download except the `.part`
of the version the descriptor pins. A provider that follows its publisher keeps
its downloads at startup, since the release it was fetching may be newer than
the pin; each successful read of the publisher then deletes every download but
the one of the release it names. A file Windows still holds is logged and
left for the next of those moments.

## What ships

Only `echo` is hidden from users. Tests and benchmarks load this deterministic
agent with `BOITE_ECHO=1`.

| Provider | Protocol | Launch |
| --- | --- | --- |
| Claude | `claude-sdk` | SDK-driven CLI |
| OpenCode 2 | `acp` | `opencode2 acp` |
| OpenCode 1 (obsolete) | `acp` | `opencode acp --port 0` |
| Antigravity | `acp` | Managed `agy_acp_server` for the host OS |
| Grok | `acp` | `grok [permission flags] agent [approval flag] stdio` |
| Hermes Agent | `acp` | `hermes acp` ([below](#hermes)) |
| Mistral Vibe | `acp` | `vibe-acp` ([below](#mistral-vibe)) |
| Codex | `codex-appserver` | `codex app-server` |
| Muse Code | `muse` | `muse serve --trust-workspace [MUSE_HOST_SETTINGS] [mode flags]` |
| pi | `pi` | Package bin through Node or `pi --mode rpc` |
| DeepSeek Harness | `dsh` | `dsh --profile sdk --patch <private patch>` over JSON-RPC |
| Echo | `echo` | In-process fixture |

[Accounts](accounts.md#the-isolation-directory) owns isolation variables,
session-file locations and login behavior. Descriptor model lists are fallbacks;
native probes supply account-specific models and capabilities. Windows npm
shims require a vendored binary or supported `npm` candidate. Managed desktop
versions are pinned in `packages/core/src/providers/shipped/*.json`; server image
CLI versions are separate pins in `docker/agents/package.json`.

pi pins an exact `minimatch`, and 1.12.0 names 11.0.13, which has three known
denial-of-service flaws. The `overrides` of that `package.json` turns this
exact pin into 11.0.25, the first release without them, or a later 11.x. It
reaches pi's separate modules, which extensions import, and `npm audit`. The
`pi` command itself runs `dist/bundle`, which carries its own older copy: only
a new pi release can fix that one. The override stops applying when pi changes
its pin: drop it then.

The Claude driver loads the SDK's `/core` entry on demand for queries, quota
reads and protected tools. This entry shares installed dependencies and leaves
the SDK's unused session helpers out of the core bundle.

Antigravity uses a managed install for personal sign-in and an explicit
[CLI account](#gemini-enterprise) for an existing login. Its
descriptor uses additional fields available to other providers:

- `env`, on an OS profile, is environment every process of the provider gets,
  whatever its account, unlike `isolation`. Antigravity uses it for the harness
  path and for a `BROWSER` pointed at `{browserNoop}`, so the agent never opens a
  window on its own. Off Windows that is a script exiting 0 that the core writes
  under the data directory. On Windows it is the command line
  `'C:\Windows\System32\cmd.exe' /d /c exit 0 '"%s"'`: Python starts a `.cmd`
  file through `cmd.exe`, which split the sign-in link at its `&`, failed, and
  left Python to open the default browser. The `%s` makes Python split the value
  like a POSIX shell, so the path keeps its backslashes (`cmd` reads `C:/Windows`
  as switches) and the link reaches `cmd` quoted.
- `unsetEnv`, on an OS profile, names variables taken out of the inherited
  environment before the spawn, so a key the user set for their own tools cannot
  redirect the agent Boite runs.
- `session`, on an OS profile, replaces `auth.session` on that OS. An empty list
  says the login can live outside any file there: the `auth.session` files still
  read `ok` when present, and without them its accounts read `unknown` and turns
  still start. A CLI that is signed out reads `unknown` as well, so its default
  account is adopted instead of leaving room for the guided sign-in. Claude's
  macOS and Windows profiles set it. Claude Code keeps its login in the macOS
  Keychain, and writes `.credentials.json` only when the Keychain is out of
  reach. On Windows, Claude Code moves the login from `.credentials.json` into
  Credential Manager once the `tengu_windows_credman` flag, cached in Claude
  Code's config, turns that storage on; the move happens at the CLI's next
  start. Without the empty list, an account that read `ok` would read
  `unauthenticated` after that move and every turn would be refused, though the
  CLI stayed signed in.
- `seedFiles`, on the descriptor, maps a relative path to content written under
  the isolation directory before anything starts. Antigravity needs
  `antigravity-acp/settings.json` holding `{"auth":{"type":"oauth-personal"}}`.
- `login.acp.methodId` is the other shape of the login block: instead of a
  command, the core starts the agent itself, sends `initialize` then
  `authenticate` with that method, and forwards the sign-in link the server
  prints. The redirect URL pasted back is fetched once by the core, which is how
  a phone finishes a sign-in whose loopback listener runs on the core's machine.
  The paste is checked against the `redirect_uri` of the link the agent printed,
  same port and same path, so the fetch lands on the agent's listener and
  nowhere else on the machine. [accounts.md](accounts.md) has the flow.

`quirks` turns on a dialect the ACP driver knows, and there are three.
`quirks: ["antigravity"]` folds a tool call's command, working directory and
output under one spelling and draws an `interaction_` permission request as the
agent's own question; its modes are `default`, `auto_edit` and `yolo`, with no
plan mode. An `invoke_subagent` call (titled `Running invoke_subagent` or `Run
invoke_subagent?`; agents before 1.4.1 name it `start_subagent`; without
`_meta.is_mcp_tool_call`) carries the batch it launched as `nativeAgents`, listed in Subagents: the call returns once the batch
is launched, its output is the launch's description, and the agent reports no
child ids, names, models or results, so the batch stays running while the turn
runs and reads unknown after it; only a failed launch is final, with its error.
From 1.5 the children of an `invoke_subagent` call, and the workers a `swarm`
call adds, outlive the prompt: the coordinator ends it to wait for them, and
when one reports, the agent wakes the coordinator and streams its next reply
with no prompt open. The protocol says none of this, so after a prompt that
ends this way the driver reads the agent's records under `GEMINI_HOME`
(`antigravity-acp/brain/<session>/.system_generated/`: `subagents/`, each
conversation's `messages/` inbox, `swarm/members.json` and
`logs/transcript.jsonl`, in `drivers/acp/detached.ts`). The turn stays open
while a child launched by one of its calls has not reported in the session's
inbox and is neither killed nor parked, while the agent owes the session a
reply, while a tool that reply started runs and while a question or a
permission waits for the user. It ends 3 s after the last of these, with no
update from the session since. The reply the agent starts on its own is drawn
into that turn. Stop on a held turn closes the
process, and its children with it. A held turn that saw every child it
launched report or be killed leaves the process free: a later prompt can be
cancelled for queued input, and an agent update replaces it. An unreadable record holds nothing open.
When the agent exits during a turn, the driver reads these records once more, and
the thread names the children that had not reported. A read past 5 s is given up
with a line in the log; a stop, a shutdown or a restart ends it at once, with
nothing to report.
Background commands need both `execute` kind and `in_progress` status. They
can arrive in either order. Later updates close the command by call ID, even
when they omit or change its kind.
The normal idle window resumes when the last tracked command finishes.
The same quirk changes three things in how Boite talks to it, found on the 1.4.5
agent on 2026-11-04:

- Every `initialize` (probe, sign-in, session) names the client `zed`. Named
  anything else the agent lists Gemini 3.8 Flash only; named `zed` it adds
  Claude Sonnet 4.6 (Thinking), Claude Opus 4.6 (Thinking) and GPT-OSS 120B
  (Medium).
- From 1.4.2, every `session/new` and `session/load` carries
  `_meta.antigravity.disabledTools: ["run_workflow", "invoke_subagent"]`.
  Without the first the agent writes `skills/system/run-workflow/SKILL.md`
  into the project; the second replaces its subagents with Boite's, and the
  agent then registers no browser subagent and its swarm orchestrator has no
  way to add workers. A release before 1.4.2 takes no `_meta` and keeps both.
- The `model` option lists each family once (`gemini-3.8-flash`), and Gemini's
  thinking is a `thinking_level` option of category `thought_level` (low,
  medium, high), so Boite shows it as that model's effort; Claude and GPT have
  none. The `models` list of the same answer still carries the pre-1.4 ids
  `gemini-3.8-flash-low`, `-medium` and `-high`, which the agent takes as a
  model and turns into the family plus that level. A thread or mochi saved on one
  of them keeps running: its id is sent as is, and the check that refuses an
  unlisted model accepts an id that is a listed family followed by `-<level>`.
A shell call (`kind: execute`) still running when the prompt answers is the
thread's background work: the process stays up past the warm window, and the
thread's next turns run on it, until the command's own update ends it, and Stop on the idle thread closes the process,
the only way to end such a command since `session/cancel` stops prompts alone.
A GIF goes to the agent as a saved file, the server taking PNG, JPEG and WebP
blocks only. On Linux the launch environment names the first CA bundle found
(`NIX_SSL_CERT_FILE`, then the usual `/etc` paths) as `SSL_CERT_FILE` unless
`SSL_CERT_FILE` or `SSL_CERT_DIR` is set, since the server's bundled Python
finds none on NixOS. `quirks: ["grok"]` selects Grok behavior
(`packages/core/src/drivers/grok.ts`). Text sent while a prompt runs, an
asynchronous answer or a coordination message, goes out as Grok's
`_x.ai/interject { sessionId, text }`, which joins the running turn at its next
tool or model gap. It is sent only while the prompt is in flight, since an
idle Grok runs the text as a turn of its own; an agent that refuses the method,
Grok before 1.0.41, keeps the text for the next turn. The probe reads each model's own effort
scale out of its `_meta.reasoningEfforts`, which is where Grok writes a per-model
scale. The thread's model and effort go out as one
`session/set_model { sessionId, modelId, _meta: { reasoningEffort } }` right
after the session opens, never as a `session/set_config_option`, which Grok
answers with method-not-found; the call is skipped when the thread is on the
agent's own model with no effort set, and skipped again when the session answer
already reports that model and that effort. And the permission mode rides on the
command line, because Grok advertises no `availableModes` for a
`session/set_mode` to match: `default`, `acceptEdits` and `plan` become
`--permission-mode <name>` before the `agent` subcommand, `bypassPermissions` and
`dontAsk` become `--always-approve` after it. A mode is fixed for the life of the
process, so it joins the session key the way Codex's approval pair does and a
change drops the process. Nothing ever sends `authenticate` to Grok: an account
with no `auth.json` is refused before a turn starts, and `authenticate` on an
empty home opens a browser. `quirks: ["hermes"]` reads a `session/load` answer
without `modes` as a session that is gone ([Hermes](#hermes)).

An agent whose session answer lists `models` but offers no `model` config
option takes the thread's model as `session/set_model { sessionId, modelId }`,
with no effort, at the start of each turn the model moved; a thread put back on
the descriptor's `default` asks for the model the first session reported as
current. Hermes Agent is that agent today.

An ACP thread resumes its session with `session/load` when the agent
advertises `loadSession`. When the agent refuses that load while its process is
alive, what the refusal says decides. -32002 (resource not found), a missing
`session/load` method, or a reason that names a missing session means the
conversation is gone: the core forgets the session id, starts a new session
generation and runs the same turn again, once, on a fresh session whose prompt
carries the conversation so far. A turn the user stopped meanwhile stays
stopped. -32000 (authentication
required) and -32800 (cancelled) leave the session alone: the turn fails with
the agent's reason and the next turn loads the session again. Any other error,
such as an internal one, keeps the session the first time; the same session
refused that way on the next load too counts as gone, since OpenCode answers a
missing session with its generic -32603 "OpenCode service failure". An agent
without `loadSession` opens a new session whenever a turn finds no process
holding the thread's session, whatever ended it (the turn itself, the idle
window, an archive, a restart); that turn's prompt carries the conversation so
far, and the log says the agent cannot load a session. Stop sends
`session/cancel` and gives the agent three seconds to end the turn before the
process is dropped; a
stop while the process or the session is still starting drops it at once. An
agent that exits before it answers `initialize`, in a turn, a probe or a login,
fails with its exit code and the last line it wrote to stderr. Stderr is read in
whole lines, a line cut at 64 KB. A tool's text output and a markdown document
are cut at 64K characters with a note saying where, and a diff whose two sides
pass that size is drawn as a sentence giving its size.

### Queued input on ACP

Grok and OpenCode 2's native server steer the running prompt. On other ACP
transports, Boite can ask the agent to cancel its prompt when the last active
tool finishes. The queued message starts through the normal turn queue. After
an acknowledged cancellation, it reuses the running process without replaying
the original input or the older stopped messages that prompt carried. A fresh
process that loads the same session gets those messages again, since its
saved history may predate the cancellation. A reported missing session uses
the normal reload and history recovery path. A restart leaves a turn whose
cancellation was acknowledged to the normal queued delivery path.
If the agent ignores cancellation, the message waits for the prompt to end.
Before cancellation, Boite checks that the working folder exists and runs the
same synchronous input and execution checks as turn admission. It rechecks the
tool boundary and queue after reading the filesystem. The composer processes
the latest completion even when several arrive together. New tool completions
and Send now can proceed while the folder check is pending. If the agent resumes
streaming its answer or reasoning, the queue waits for the next tool completion
or the end of the turn. Compaction progress reported during the active prompt
keeps the queue waiting until the compaction ends and another tool finishes,
or the turn ends. A missing folder or a choice that needs model discovery
waits for the active turn to end. A pause accepted before admission keeps the
message queued. The ACP process also checks its negotiated image support.
The next turn checks the input again at admission. Pending cards, selection
changes and active goals leave the message queued, as do prompts carrying
history from an account switch or compaction and the first result owed to
a thread's starter. A permission request arriving during cancellation can
still open a card while the agent runs. A Hermes delegation or an
Antigravity child launch can prevent automatic cancellation on later prompts
in the same process, where children can still be active. Explicit Send now
can still interrupt.

## OpenCode 2

OpenCode 2 ships as `@opencode/cli` with descriptor `opencode-v2`. It replaces
the obsolete OpenCode 1 provider, which ships as `opencode-ai` with descriptor
`opencode`. Both speak ACP to the same driver. What the OpenCode 2 descriptor
accounts for, each point read off OpenCode 2.0.24 on Linux:

- The two install under one name. The npm package and the installer both put
  a program called `opencode` on the machine, where OpenCode 1 already is, and
  add `opencode2` beside it. So `opencode-v2` looks for `opencode2` first, then
  for the npm package's own binary, and takes a program called `opencode` only
  at major 2. `opencode` takes it only at major 1, and falls back to the
  `opencode-ai` package's own binary when the name on PATH went to version 2.
- `opencode acp` takes no `--port`: version 2 refuses the flag and exits.
- Its own subagent tool is denied, as version 1's `task` is, since delegation
  goes through Boite. The profile's `env` sends it in version 2's syntax, a
  `permissions` rule on the `subagent` action, as `OPENCODE_CONFIG_CONTENT`.
- Default profiles use separate XDG homes: `~/.local/share/opencode-v2`,
  `~/.config/opencode-v2`, `~/.local/state/opencode-v2` and
  `~/.cache/opencode-v2`. OpenCode adds its `opencode/` subdirectory to each.
  This keeps version 1's database locks and incompatible plugins out of version
  2. Login checks, login terminals, hooks and isolated-account sharing use
  these same homes, rather than an inherited version 1 XDG directory.
- A sign-in is a row of `opencode/opencode.db`, in its `credential`, `account`
  or `control_account` table, which `auth.sqlite` names. Version 2 never reads
  version 1's `auth.json`: each is signed in on its own, even on the default
  account. Session databases are separate too; a thread cannot reuse a native
  session from the other version.
- Every command but `acp` talks to a background service that outlives it and
  listens on one fixed port, so a second account could never start its own.
  Boite never starts it: turns and probes run over `acp`, which serves itself,
  and the login command is `opencode2 auth login --standalone`.
  `XDG_STATE_HOME` is isolated under `{isolationDir}/state`, beside the XDG
  pair OpenCode 1 isolates, so a command typed by hand in the login terminal
  registers its service in the account's folder and not in the user's.
- OpenCode Go usage is read with the key version 2 stored for `opencode-go`
  in the `credential` table (`packages/core/src/providers/opencode.ts`).
- The plugin API changed: a plugin written for version 1 does not load in
  version 2. Version 2 loads plugins from its own configuration home only.
  Isolated version 2 accounts share those plugins; Settings counts that source.
- Its managed install on Windows x64 is the npm platform tarball, unpacked to
  `{agentsDir}/package/bin/opencode.exe`, the first executable candidate. It
  never claims the `opencode` name, so OpenCode 1 stays where it is. Linux and
  macOS have no managed install and link to the install guide.
- An `opencode2` that no installer owns, its binary copied by hand into a
  folder such as `~/.local/bin`, updates from the platform package of its
  system, `@opencode/cli-<windows|linux|darwin>-<x64|arm64>`, which Boite puts
  in its place ([standalone copies](agent-updates.md#standalone-copies)).
  `opencode2 upgrade` cannot tell how such a copy was installed and fails.

`test/opencode2.live.test.ts`, opt-in behind `BOITE_E2E_OPENCODE2=1`, turns the
provider on, runs a turn, resumes it on a new process and moves the session to
`plan`. Behind a [subscription proxy](#subscription-proxy) it was run against a
local stand-in for the gateway, which received the turn on its Chat
Completions route with the key and the gateway's own model id; no turn went
through a real Douane or CLIProxyAPI. Not verified either: Windows and macOS,
and an OAuth sign-in. Images are on: 2.0.30 answers `initialize` with
`promptCapabilities.image` true, and an ACP image block reached a stand-in
gateway, declared with the same provider block Boite writes, as a Chat
Completions `image_url` part. OpenCode 1 stays at `images: false`: 1.19.2 also
advertises images, but replaces one with an error text for a gateway model
that declares no image input, which is every model the gateway block lists.

## A local ACP command

The Providers page has a Local ACP command card for any agent that speaks ACP
over stdio: a name, the command that starts it, its arguments one per field and
its environment variables. `providers.addLocal` checks each field
(`checkLocalAcpCommand` in `packages/contracts/src/local-acp.ts`, which the
in-memory client runs too) and refuses with the field it names (`name`,
`command`, `args[1]`, `env.KEY`), which the form marks.

- The id comes from the name: lowercase letters, digits and dashes. A name
  whose id a provider already has, or whose `<id>.json` already exists, is
  refused; nothing is overwritten.
- The command is a program on PATH or an absolute path. A relative path is
  refused, and so is a program this machine cannot start; on Windows a `.cmd`,
  `.bat` or `.ps1` launcher is refused with the program to enter instead.
- Arguments go to the program as written, one argument per field, with no shell
  and no quoting. `{home}` and the other load-time tokens expand as in any
  descriptor.
- Environment values are saved in plain text in the provider file. An API key
  belongs in the agent's own sign-in. A variable named `__proto__` is refused:
  the descriptor loader builds a plain object, which drops that key.

The core writes an ordinary user descriptor to `<dataDir>/providers/<id>.json`
(`localAcpDescriptor` in `packages/core/src/providers/local-command.ts`) and
reloads, so the loader and the ACP driver treat it like a file written by
hand. It has no login and no isolation: the default account
starts the agent with its own sign-in and settings. Its only model is
`default`, which leaves the agent on the model it is configured with until the
models probe reads the agent's list. A file that fails to load is deleted again
and the refusal is returned.

The provider's details offer Remove provider. `providers.removeLocal` refuses a
shipped provider and a provider with a turn running, releases its warm
processes and removes the file; when the reload after it fails, the file
comes back and the provider stays. Accounts and threads stay, and come back when
the same name is added again. Both methods are the owner's; there is no edit,
only remove and add.

### Gemini Enterprise

The Antigravity row calls `accounts.add` with `providerId: "antigravity"`
and `antigravityCli` set to `agy` or its absolute path. After PATH, Boite
checks `%LOCALAPPDATA%\agy\bin\agy.exe` on Windows and `~/.local/bin/agy` on
Linux and macOS. An absolute path has no fallback.

The owner may attach one CLI account. Its resolved path is stored with the
account in the journal and cleared on removal. For interactive sign-in,
`accounts.loginTerminal` starts the linked executable without arguments in
the home directory. Linking an existing session skips this step. The status
reports executable availability only. Probes and turns use
`agy acp` with `AGY_CLI_DISABLE_AUTO_UPDATE=true` and the CLI's own
environment. The managed server keeps its isolated settings. Both accounts
share one provider switch and policy. The CLI alone makes Antigravity
available, even before a managed install. Only managed accounts use the
Antigravity quota reader. Enabling the Antigravity gateway blocks the CLI
account's probes and turns until the gateway is off. A missing CLI or an
active gateway never redirects the CLI account to the managed server.

## Turning a provider off

Every provider has a switch on the Providers page, for a machine that has
more agents installed than its user wants offered. `providers.setEnabled`
stores the choice per core, in the journal setting `provider-switches`, and
each summary carries it as `enabled`. A provider nobody touched follows its
descriptor: on, or off when it is `experimental`.

Off, nothing of that provider starts. A turn, a model probe and
`threads.capabilities` go through the same gate as a missing agent
(`assertDriverRunnable`) and answer with a sentence saying where to turn it
back on, and the capability reason `provider-disabled`. A sign-in and a banked
reset are refused the same way, and a connection check reads the login files
without starting the agent. The update check skips it, its program is not
even asked its version, its usage is not read, no title is written on it, a
delegated agent cannot be routed to it and no default account is adopted for
it. Its warm processes
are released at once; a turn already queued or running ends by itself. A mochi
on it keeps its event wakes, facts and letters waiting, its status says to turn
the provider back on or pick another model, and they run once one is done
([mochis](mochis.md)).

Nothing is removed. Accounts, threads, the managed install and the user's own
install stay as they are, and turning the provider back on adopts an existing
login the way a fresh install does. The page lists the off providers last,
dimmed, under Turned off, with no install or sign-in step. The clients hide an off provider from every list that offers one, the
model picker included, and a thread that was on it shows a Turned off chip in
its composer. The method is the owner's: a paired device reads `enabled` and
cannot change it.

## Retired providers

Boite once shipped `antigravity-cli`, which ran the user's own `agy` in print
mode; the managed `antigravity` ACP server replaces it. A data directory from
that Boite still names it, so `providers/retired.ts` lists the id and startup
cleans up after it (`account-retirement.ts`): its accounts and the limits
switch of its `quota:antigravity-cli` source leave. A conversation on it stays
listed and readable, and reads as on a removed account: its next turn refuses
until the user picks another account in its model picker. An installed plugin
whose account pool names it keeps loading, without that id.

## The models probe

`providers.probe` first considers the explicitly scoped composing or viewed
session for Codex and ACP. It reuses only a compatible account, descriptor,
environment, workspace and context mode. Codex asks the idle host for its list;
ACP shares compatible initialization and reads its catalog without changing its
model. Missing ACP effort metadata and invalidated catalogs use an isolated probe.

Otherwise it spawns one short-lived process under the synthetic thread
`probe:<providerId>:<accountId>`, exactly the way a session would, so it sits in
a Job Object and in the trace like any other, then asks the protocol's own question:

- Claude: SDK `supportedModels()` without a user prompt, with
  `settings.disableAllHooks` so no `SessionStart` hook fires, and
  `strictMcpConfig` with no servers so it starts none of the user's MCP servers
  (an empty `mcpServers` alone passes no flag). The CLI quota read, titles and
  side questions do the same. Effort levels, adaptive
  thinking and Fast support come from each returned model. No row says which
  level the CLI starts on, so Boite marks as default the one Claude Code applies
  with no setting: `medium` from Opus 5.5, Sonnet 5.5 and Fable 5.2 on and on
  Haiku 5.5, `high` on earlier versions (`claudeStartLevels` in
  `drivers/model-capabilities.ts`, read from Claude Code 2.1.355's
  `applied.effort` on 2026-12-22). A default the row or the gateway announces
  wins, and a model without that level starts on one it has. The CLI still runs
  models its list dropped, as 2.1.355 did with Opus 5.5 and Sonnet 5.5, and
  names one only when launched on it. For the model a conversation is already
  on, `threads.update` and `agent.model` (a new effort or speed,
  `readHeldModel`) and that conversation's composer therefore ask for one more
  launch (`providers.probe` with `model`, `readClaudeModel`), and its row joins
  the account's list as `legacy`, through later refreshes. A gateway that lists
  the model without its levels gets them from that row, which is then no
  `legacy` one. Such a launch adds a
  row for any id, so a newly picked model, or the one a draft remembers, is
  never looked up that way: it must be in the list. Descriptor effort
  controls stay hidden until that account has answered. Once answered, the
  probe and the quota read end the prompt stream, which closes the CLI's stdin,
  and give it up to 30 seconds to exit before the stop (`ProbeContext.letExit`).
  The CLI refreshes an expired login at startup and can answer before that
  refresh is written; the server has already rotated the refresh token, so a
  stop in between leaves the account a spent token and a stale
  `.oauth_refresh.lock`, and the next CLI signs it out with `invalid_grant`.
- ACP: `initialize` and `session/new`, then whichever of two answers the agent
  sent. The `configOptions` whose category is `model` and `thought_level` win
  when there is a `model` one, since that option is what a turn sets. Mistral
  Vibe files its effort under `thinking` instead; that category is read, and
  set by a turn, when no `thought_level` option is listed.
  Otherwise `models.availableModels` is read: each entry is a model of its own,
  and under the `grok` quirk, read there even beside a `model` option, it
  carries its own effort scale out of `_meta.reasoningEfforts`, the level
  flagged `default: true` the one preselected. That effort scale describes only the current model, so Boite does not
  copy it to other models. An agent that sends neither leaves the descriptor's
  models standing. OpenCode names a model's `thought_level` only once a session
  is on that model: `providers.probe` takes an optional `model`, selects it with
  `session/set_config_option` in a fresh probe process and reads the scale the
  answer carries. One read per model is cached with the list, the composer asks
  for the model it lands on, and a failed read keeps the list already cached.
  A model's scale is read once, even when the agent names none for it. The
  config options a turn's own `session/new` or `session/load` answers are kept
  for the account too. A process that resumes a session loads it first and
  opens a discovery `session/new` only when the load answered no options and
  nothing is cached; both OpenCode majors answer them on load. A probe or a
  discovery session is deleted with `session/delete` when the agent advertises
  `sessionCapabilities.delete` (OpenCode 2 does), so none of them stays in the
  agent's own session list. A refresh drops cached catalogs but keeps the one
  a session still opening reads: the composer refreshes as the app opens while
  the draft's process starts, and that answer is as fresh as a probe's.
- ACP after a sign-in: the login process, already running and signed in,
  opens one `session/new` in an empty folder and its answer becomes the
  account's catalog, told to clients as `providers.probed` with `signIn`. No
  probe process starts for it. A sign-in whose session did not open within 30
  seconds, or listed nothing, is still signed in, and its models are read as
  after any other sign-in.
- Every other sign-in that leaves the account usable (a terminal login, a
  Codex or Claude login, an ACP one without a list) reads the account's models
  at once with a `refresh` probe (`readSignedInModels` in `account-login.ts`).
  That read's `providers.probed` carries `signIn: true`, and a client moves a
  composer on that account to the provider's default model. Other reads, a
  cancelled login (`accounts.loginCancel`) and a provider a subscription proxy
  serves read nothing for the sign-in and move no composer.
- Under the `antigravity` quirk a probe waits 90 seconds instead of 20. The
  agent is a PyInstaller one-file program that unpacks itself before its
  server reads a line: 45 to 54 seconds on an 8 GB laptop with 600 MB free
  under 1.1.1, whose Windows build unpacked about 1.2 GB. The 1.5.2 builds are
  smaller (Linux 714 MB plus a 139 MB harness, Windows 58 MB plus a 155 MB
  harness).
  Each launch, probe, sign-in or session, unpacks into its own folder under
  `<isolationDir>/tmp`, set as `TEMP`, `TMP` and `TMPDIR`, and the folder goes
  once the process has exited. Every one of them ends in a forced stop, which
  would otherwise leave the unpacked copy in the user's temp folder. What a
  stopped core left there is removed the first time the account launches again.
- ACP controls on a running session: a model, effort or mode goes out only
  when the session's own last answer does not already report it. OpenCode 2
  puts the effort back on `default` with any model change, so the effort goes
  again after one; a thread with no effort sends `default` when the agent lists
  it (that value is the agent's own choice, not a level: `effortFrom` keeps it
  out of the scale, orders the levels from the lowest to the highest when it
  knows them all, and gives the scale no default, which the composer shows as
  Default beside the slider), and a thread back on the agent's own model asks for the model the
  session opened on. A refused effort is not asked again in that process.
  A model the agent lists without the selected value, or refuses after any
  injected-model retries, stops the turn before its prompt. A later turn can
  retry that model.
- Codex: `initialize`, the `initialized` notification, then `model/list` until no
  cursor comes back. Each model carries its own efforts and its own default, so
  two models on one account can offer two different scales. `serviceTiers` supplies
  speed choices without adding unlisted tiers. It answers before
  any login, so an unauthenticated account is no reason to skip the probe.
- Muse: `initialize`, `initialized`, then `model/list`, on a host started with
  `--no-session-log --disable-write --disable-shell` so a probe can neither write
  nor leave a session behind. Only models routed to `meta` are kept. `model/list`
  carries no efforts, so each model's tiers come from the catalog Muse caches
  under the `museHome` its `initialize` answer names
  (`model-catalog/*.json`, rows of the same profile with
  `reasoning_effort_variants`); a model the catalog does not describe gets
  `low` to `max` with `high` preselected, which is Muse's own default. A host
  that is not signed in lists nothing, and the descriptor's models stand.
- pi: `get_state`, `get_available_models` and `get_available_thinking_levels`.
  Each model id carries its provider prefix, because that is what pi's `--model`
  takes and two providers can ship a name. The thinking level `get_state` reports
  is the default effort of the model the probe's session is on, and of no other:
  pi does not say which level it would run another model on, so those models
  carry their scale without a default. A thread that picks one sends no level,
  pi keeps its own clamped to that model, and the reasoning chip reads Default
  until a level is picked. On such a model the reasoning popover, and the
  phone's options sheet, offer Default to hand a picked level back to pi. An unauthenticated pi answers with
  nothing, so the descriptor's models are left standing rather than replaced by an
  empty list.

The disposable child is killed through the registry on every path; a reused
session retains its ordinary lifecycle. The answer keeps the
descriptor's `default` first, so the choice can always go back to the agent, is
cached per provider and account until a `providers.reload` that changes a
descriptor, what one resolves to or a rejection, or a change to that
account, and reaches every client as `providers.probed`. A reload that changes
none of that emits no `providers.updated`. Two callers at once share
one process. `refresh: true` bypasses a completed cache entry, sharing any probe
already in flight. Until that read answers, the account's previous list still
answers model checks, and a read that fails leaves it in place; a reload or a
change to the account drops it as before. The caller is answered as soon as the
models are read: the process exits, its trace closes and its directory goes
afterwards, and the next probe of the same account that needs a fresh read waits
for that; a read the cache answers does not. Claude takes up to a second to exit. The UI keeps a persistent display cache and reads asynchronously.

A list the cache answers is read again behind the answer once it is six hours
old (`STALE_CATALOG_MS`), or at once when what it was read from changed
outside Boite: an agent updated in place (`npm i -g`, `brew upgrade`, a new
binary copied over the same path) or a configuration edited in a terminal
changes neither the descriptor, the path nor the account.
`providers/catalog-identity.ts` stamps the file PATH resolved, the program
spawned, an npm candidate's bin script, every copy of the program a wrapper
first on PATH may run behind it, the installs past the first program that is
no wrapper included (`wrapperChain` with `every`; without it, its last entry is
`programBehindWrappers`) and, for Codex, the native binary each npm
launcher among those copies starts, for a Windows `.cmd`, `.bat` or
`.ps1` launcher its folder, for Muse the `.muse-version` record and the binary
it names, plus each `modelSources` file the account's agent reads (and the
user's own copy of one `shared` copies into an isolated account). A stamp is
the path, real path, size, modification and change times, inode and device:
stamping reads no file. Finding the files reads what resolving the program
always reads, an npm package manifest, the first bytes of a script and Muse's
`.muse-version`. A version kept for a candidate that names a major
(`providers/versions.ts`) also follows the inode and the change time, since
npm unpacks every file with one fixed modification date, and the copies behind
a wrapper first on PATH, which an update replaces while the wrapper stays. Each read records the stamp it started with, a failed one
included: a look under another stamp answers the cached list and starts one
refresh for that provider and account, which reaches clients as
`providers.probed`; a look under the same stamp starts nothing. The picker asks
the core on every opening for that reason, with `refresh` only after five
minutes. A read is checked again before it is published: when the stamp moved
while the agent answered, or the agent failed after it moved (pi refusing a
`models.json` edited under it), the list is dropped from the driver's cache,
never saved or sent, and the agent is read once more; the list it replaces
answers model checks meanwhile and after a failed second read, a pi list only
while pi's `models.json` is still the one this read started under. When that second read
moves too it is dropped as well and fails like any read, recorded under the
stamp found when it ends, so an agent that rewrites its own configuration
costs one extra read, not a loop; such an agent keeps the last list it gave
until a read finishes with no move, and behind the subscription gateway the
gateway's list is not published either. A read that an account change, a reload,
a provider switch or a proxy change outdated is neither retried nor allowed to
drop what replaced it; a providers list announced only because a version read
found something, for this agent or another one updated meanwhile, leaves the
read and its retry standing, since this agent's own change shows in its stamp.
Such a list drops the cached lists only of a provider whose descriptor, switch
or policy block changed; another agent's lists, and what a read published
meanwhile, stay with their drivers. A descriptor counts as changed by its
content: a reload, which adding a local agent runs, re-reads every descriptor
into new objects and drops only the ones whose content moved. The providers it
dropped reach every client as `providers.catalogsDropped`, after the
`providers.updated` that caused it: a client drops the same lists, keeps the
others' and their confirmation, and its picker keeps asking the core about an
agent whose list stands. A core without the `catalogDrops` feature sends no such
event and dropped every list on any change: its clients drop them all on
`providers.updated`. A look takes the list the core answers to it, so an older
core that announces no `providers.probed` behind a look is still followed. An update run from Boite leaves the descriptor as
it was but drops the agent's lists itself, as soon as its updater ran and even
when the check after it fails, and so does a release of an agent Boite installs
that lands from the install card or is uninstalled. The core forgets what that agent answered and the lists it
saved, since the program keeps its path and the saved key would take the old
release's list back, and sends the same event at once, before the program is
read again: no look answers the old list meanwhile, and no list read since is
dropped late. A database that refuses to delete the saved lists is logged, and
the rows it leaves answer nothing on that core until a read replaces them: the
release is in place, so the install or update still reads as done and clients
still hear the drop. A refresh that waits on a version drops again a list a
sign-in left meanwhile, and reads the agent. A read of an agent under way when its lists were
dropped, by an update or by its switch turned off and on again, is outdated
even when the setup came back as it was: it is neither published nor saved.
A read across such a drop leaves nothing with the driver; a read the account
or the descriptors outdated leaves the driver's list, which a sign-in may have
just put there. A look asked after any of these changes joins no outdated read:
it waits behind it in the account's lane and reads again.
Before a read starts, it waits for a version read of the program under way,
twice per program at most, so a program replaced while its version was read
is read again rather than failing the request; a drop, a sign-in or another
change during that wait leaves the read nothing from before it to hold if the
agent moves while it answers. A read or a draft's model check under way in a client
is outdated only by a drop of its own provider or account, or a new
connection; a look asked after such a drop joins no read under way from before
it and asks the core again.
A list a
sign-in left with the driver has no stamp: it answers the first look, and one
refresh runs behind it, also when the sign-in lands while that look waits on a
version. The demo client refuses a read across a drop the same way, and forgets the lists it read before one. A thread's warm Codex or ACP host answers discovery
only under the stamp it recorded when it started (`TurnContext.readCatalogIdentity`,
read before the program is resolved): one started before an update still runs the old
release, so every read after the update starts a disposable agent until the
host is replaced. An idle ACP host under another stamp is replaced before the
thread's next turn, never during one, and the new process loads the session:
the old one would refuse a model the picker now lists. A command an earlier
turn left running keeps it, and so does a delegation an earlier turn launched:
Hermes says nothing of its end, and Antigravity's records cannot prove that no
child is left (one not on disk yet, or parked until a message mentions it), so
the process stays until it closes. Codex sends the model with every `turn/start` and
keeps its host. pi drops its own list as soon as its `models.json` changes;
the last list answered still answers looks while the read behind it runs, and
after that read fails until a read succeeds, but model checks do not
accept it meanwhile. A request for one model (its effort scale) after a change
drops what the driver kept and reads the agent; the list it had answers
model checks until that read succeeds, a pi list only while its `models.json`
stays as that read found it. That read is the refresh the change
called for: it records its stamp, succeeded or failed, so the next look starts
nothing. The picker's Favorites view asks the same way, once per opening, for
each provider and account it shows that the client already has a list for. A
new list that drops a scale an earlier one carried (OpenCode updated outside
Boite) lets the client ask for that account's model scales again.

What a stamp misses or overcounts: a version manager's shim whose program
is not on PATH (asdf's scripts, mise's link to its own binary, Scoop's
generic `.exe` with its `.shim` file) leaves the update unseen until the
six-hour refresh. On Windows the npm folder holds every global package's launcher,
so a `npm i -g` of anything reads each npm-installed agent once. On Linux a
new hard link (Bun's cache, pnpm's store) moves the change time and costs one
read. Either also replaces each idle warm ACP process of that agent before its
thread's next turn, which loads its session again. Credentials (`auth.json` of OpenCode and pi, refreshed with every token)
and Claude's managed settings are not sources: a sign-in in a terminal is
read at the next refresh.
Cleanup starts the registry's bounded stop before waiting for process pipes to
close. A missing close event gets one additional second, then a
`provider.probeCleanup` warning. The original models or discovery error still
reach the caller, and the next request for that account can proceed.

Every list an account answers is also saved in the journal
(`providers/saved-catalogs.ts`), under a hash of the descriptor, the resolved
executable, the account's gateway settings and its status, identity and
isolation folder. A Claude list saved while Boite started every model at `high`
is read again. When the account has not answered since the core started, or
since a reload or an account change dropped its list, a probe with no `refresh`
and no `model`, on a provider turned on, returns the saved list at once if that
hash still matches, and a `refresh` read starts behind it; its answer reaches
clients as `providers.probed`. Until that read answers the saved list answers
model checks, and a read that fails leaves it in place, as a refreshed one does. Starting
the agent is what costs: on 2026-10-22 an Antigravity probe took 12.3 s on the
desktop, an OpenCode 2 probe 3 to 5 s on the server, and the picker showed
nothing until it answered. A list a driver already holds, from a sign-in's or
a turn's own session, answers instead and starts nothing. While nothing has
been read yet, every such probe gets the saved list, a second one while the
first refresh still reads and one after it failed included, held for model
checks the same way. Any change to the account (`accounts.updated`, a sign-in under
the same identity included) and its removal delete its saved list. A pi list
also holds only for the configuration folder the driver starts pi on, which the
core's own environment may name, and for the content of that folder's
`models.json` as the probe left it (written, replaced or removed since, the
list waits for a probe):
after a restart on another one it waits for a probe.
A model picked from a list the core gave on this connection lands at once, and
a draft created on it is not read again, except an ACP effort that list carries
no scale for. A list restored from browser storage, or one the core has not
given yet, is read before the pick or the send.
A probe that finds no executable, whose agent dies or that runs past
twenty seconds, thirty for pi, throws with the reason and caches nothing. `threads.create` and
`threads.update` accept what the last probe listed on top of the descriptor's; a
model nobody probed is refused, saying to open the picker.
A model the agent stopped listing stays valid for a conversation already on it
(Claude Code 2.1.355 no longer lists Opus 5.5): its queued prompts, the subagents
and the threads its agent starts without naming a model keep it, with its effort
(`checkSelection` in `threads/selection.ts`). Choosing it anew is refused.

A probed scale lives in memory. After a core restart a thread may carry an
effort whose scale is not read yet: `turns.start` lets it through, because it
was checked when it was chosen, and refuses only an effort missing from a scale
that is known.

## Permission modes

Boite has six: `default`, `acceptEdits`, `plan`, `bypassPermissions`, `yolo`, `dontAsk`.
Drivers translate them according to their protocol capabilities.

YOLO is separate from Auto (`bypassPermissions`). It selects the agent's most
permissive execution mode and automatically accepts tool approval requests that
still reach Boite, without a permission card. It keeps the user's configured
and plugin hooks; a context mode without hooks, protected execution and Boite's
internal runs (probes, Codex titles) still turn them off. Claude runs
with `bypassPermissions` and applies the mode live; a hook that answers `ask`
reaches the permission callback, which allows it. Codex runs with approvals
set to `never` and full filesystem access, and entering or leaving YOLO
replaces its process. No settings file is rewritten. ACP and Muse use their
native unrestricted mode and Boite accepts remaining approval requests.
Antigravity uses its permission-skip flag. Questions seeking input still ask for real
answers; YOLO does not invent form values or complete a device sign-in.

In Auto, Claude Code still sends its own safety checks to the permission
callback (2.1.323: `rm -rf "$D/$p"` on possibly-empty variables). Such an ask
sets `suppressAlwaysAllowRule`; a hook's ask does not. `drivers/claude/permissions.ts`
denies the first kind without a card, with the CLI's `decisionReason`, which
names the safe form, so the agent retries it. A hook's ask and an ask rule of
the user's settings (`matchedAskRule`) keep their card.

A user who turns on Claude Code's own sandbox in their settings gets two kinds
of requests (CLI 2.1.355 on Linux, 2026-12-22). A site outside the allowed ones
reaches the permission callback as `SandboxNetworkAccess` while the command
waits, so it is a card like any other; in Auto the CLI opens it without asking.
A path under `sandbox.filesystem.ask` never reaches the callback, nor a dialog
kind the SDK documents: it stays closed, and the tool result tells the agent
that no one allowed it. The user opens the path from Claude Code's settings.

Protected shared work adds an immutable file/tool capability to the host-selected
mode and account. Claude removes native tools and user MCP/plugins/hooks and
provides only in-process protected tools. Codex disables alternate execution
features and MCP servers, applies a granular filesystem root deny and offline
profile, and provides host dynamic tools. `boite_exec` runs project commands
through the OS boundary; job-only `boite_commit` uses fixed trusted Git operations.
Default/acceptEdits require host approval, bypass/YOLO retain automatic approvals,
and plan/dontAsk refuse mediated commands. Restricted context tool lists expose
no generic command tool. Native mode changes retire/re-admit the capability.
The protected fingerprint participates in warm identity. Codex cold protected
starts replay through a fresh native thread because `thread/resume` cannot
replace dynamic tools. Ordinary local sessions keep the mappings below.
See [protected shared execution](contacts.md#native-linux-tool-execution) for
host prerequisites and the deterministic native driver proof.

OpenCode 1.19.3 uses its native ACP plugin hooks to deny every
non-core tool and command, plus a core-only remote MCP server. It supports only
its native default/build and plan modes. Other versions need a verified hook
path and bundled SDK inventory before admission. Other ACP implementations, including
OpenCode 2, cannot obtain this capability by advertising ACP permission support.
Private discovery retains the selected API/OAuth account and JSON provider/model
selection, including normalized JSONC and custom configuration files. Only SDKs
bundled by this native version may load; external SDK imports, legacy TOML and
remote-configuration credentials are refused explicitly. User plugins, MCP,
commands and project configuration cannot follow the protected session.
An explicit protected model must appear in the native catalogue or the selected
account's injected provider and be confirmed by ACP before a prompt. Missing,
refused or unconfirmed selections stop the turn without API traffic. Warm
turns recheck the current native model, including announced drift; choosing
the native default remains a separate selection. Ordinary local ACP keeps its
existing best-effort model preference.

pi 1.4.0 uses its own extension API: builtins, discovered extensions, MCP, skills,
prompts and project context are disabled, and a core extension registers only
protected tools and rejects other tool calls. Selected native account
authentication remains available to trusted provider control; model selection
is captured privately. Command-valued keys/headers and executable environment
preloads are refused before launch. Only YOLO and bypass modes
are admitted, because pi RPC has no native approval mode. The descriptor keeps
`capabilities.approvals: false`. ACP/pi fingerprints distinguish ordinary and
protected warm sessions, and every warm turn checks revocation before prompting.
Protected pi cold starts use a new private transcript and the core's captured
continuation instead of reopening ordinary or differently scoped native history.
The forced shared-turn context suppresses native resources while captured host
tool permissions control the protected tools. An actual host tool-free context
exposes neither native nor protected tools.

Muse 1.4.13 now supplies a verified mandatory MCP-only native registry gate;
its protected adapter uses the same OS executor and preserves selected native
account/model/approval semantics. Older Muse 1.3.0 remains refused because its
native file reads bypass its shell sandbox and its toolsets cannot retain only
MCP tools. Installed native production regressions cover both cases without
live inference. The exact release and gate are described under [Muse Code](#muse-code).

- Claude takes a changed mode in place through the SDK's `setPermissionMode`,
  sent before the next prompt and only when the mode moved. Claude can also move
  by itself: EnterPlanMode puts it in `plan`, and an ExitPlanMode the user
  refuses or stops leaves it there. The driver records the mode each `init`
  and `status` frame reports, so the next turn on the same process sees the
  drift and puts the thread's mode back before its prompt goes in.
- ACP standardises the call, `session/set_mode`, and standardises none of the ids
  inside `availableModes`: the same mode is spelled `acceptEdits`,
  `accept_edits` and `auto_edit` by three different agents (Mistral Vibe says
  `ask`, `accept-edits` and `auto-approve`). So each Boite mode
  carries an ordered candidate list matched without case, `_` or `-`, and the
  first spelling the agent lists wins. It goes out when the session opens and
  again at the start of any turn the agent has drifted from, and it is
  deliberately not part of the session key, so a warm session follows a change
  instead of being dropped. An agent that lists no modes or refuses the call is one
  warning in the log while the turn runs anyway: a mode is a preference, never a
  reason to refuse a turn, except for a protected turn or a
  [council](council.md#read-only) member, whose read-only rests on it. An agent may list its modes as a config option of
  category `mode` instead, with no `availableModes` at all, which is what
  OpenCode does with `build` and `plan`: the same candidates are matched
  against that option's values and the mode goes out as a
  `session/set_config_option`. A change the agent makes on its own reaches
  Boite as a `config_option_update`, which refreshes the kept value so the
  next turn puts the thread's mode back. Every Boite mode but `plan` ends its candidate
  list on the agent's plain mode (`default`, `build`, `normal`), so a thread
  that leaves `plan` for a mode the agent does not list goes back to the plain
  one instead of staying in `plan`.
- Codex takes a pair when the thread opens, an approval policy and a sandbox:
  `default` and `acceptEdits` are on-request plus workspace-write, `plan` never
  plus read-only, `bypassPermissions` and `dontAsk` never plus danger-full-access.
  On Windows `plan` also leaves the Microsoft Store's folders off the `PATH` when
  the first `pwsh` is the Store's, which cannot start under the read-only sandbox
  (`CreateProcessAsUserW failed: 5`, codex-cli 0.166); Codex then uses Windows PowerShell.
  No call changes that pair on a running turn, so the mode is part of the session
  key: changing it interrupts and resumes the active turn with the new pair,
  keeping the same Boite turn and conversation.
  Every `thread/start`, `thread/resume` and `thread/fork` also names `user` as
  the `approvalsReviewer`. Left out, codex 0.180 has a model answer the requests
  on OpenAI's own provider, and a resumed or forked thread keeps the reviewer it
  last ran with. It wins over `approvals_reviewer` in `config.toml`; a managed
  `requirements.toml` that imposes a reviewer wins over it, and the thread still
  opens. A codex too old for the field ignores it.
  Under on-request, a command, a file change, a wider sandbox
  (`item/permissions/requestApproval`, granted for the turn) and an MCP tool
  call each draw a permission card. Codex asks for the MCP tool call through
  `mcpServer/elicitation/request`, as does an MCP server asking a plain yes or
  no; an elicitation that needs a form with required fields, a url or a device
  check has no card yet and is declined, with a line in the log. Stop answers
  an open card with `cancel`, not with the user's refusal.
- Muse splits a mode in two. The approval mode goes on the wire, on
  `session/start` and through `session/setApprovalMode` when the host reports
  another, so a warm host follows it: `default` and `acceptEdits` are
  `promptUnmatched`, `plan` is `denyUnmatched`, `bypassPermissions` and `dontAsk`
  are `allowAll`. The sandbox posture is a host flag, fixed for the process:
  `plan` adds `--disable-write --disable-shell`, `bypassPermissions` and
  `dontAsk` add `--disable-sandbox`. Those flags join the session key, so only a
  change between the three postures drops the process, and the next host resumes
  the session. `acceptEdits` adds one rule of the driver's: a file write inside
  the thread's folder that Muse neither marks `protectedWrite` nor escalated
  through its own judge is approved once without a card.
- pi has no approval call anywhere in its RPC mode, so `capabilities.approvals` is
  false, the thread's permission mode never reaches the agent, and each session
  says so once in the log. A driver that waited for a permission question there
  cannot enforce a permission gate.

The composer offers four of the six and names each by what the agent may do
without asking (`lib/permission-modes.ts`): Ask, Edit freely, Auto and YOLO.
The list follows the agent. Codex loses Edit freely, which is the same pair as
its default, and its default reads "This folder", because workspace-write lets
it edit and run commands there without a card. An agent whose `capabilities.approvals` is false gets no mode chip: every
choice would describe something it does not do. No confirmation keeps the warning colour on its chip,
since it reaches the whole computer.

A permission is not the only thing an agent asks. A protocol that carries a
free-form question gives it to the core as `About::Question`
(`crates/agents/src/event.rs`), which draws a question card in the timeline. A
question is not a permission mode and is never gated by one: an agent whose
approvals are off can still ask.

#### A question that does not hold the turn

`About::Question` has a field `waits`, which each driver fills, since it alone
knows who asks. Without it the core draws the card of an asynchronous question
and answers the driver at once with `Reply::Later`. The driver puts one
sentence, `LATER` in `crates/agents/src/command.rs`, where its protocol takes an
answer: the user was asked, the answer comes as a message, go on with what does
not depend on it, silence approves nothing. The person's answer then goes the
way of an answer to `boite ask`. All the questions of a call show at once, even
where a driver asks them one after the other, as each is answered at once. With
the "Asynchronous questions" setting off, every question holds the turn.

| Driver | Goes on | Waits |
| --- | --- | --- |
| Claude Code | `AskUserQuestion`; the sentence is the answer to each question | one of a subagent (`agent_id`) |
| Codex | `item/tool/requestUserInput` | `isSecret`; the approval of an MCP tool and the install a skill needs, which use the same request; another thread than its own |
| dsh | `user-question/ask`, as `custom` | a question with an `intent`: an approval or a plan to review |
| Muse | `userInput/requested`, as `freeText`, 500 characters at most | another `toolName` than `request_user_input`, or another turn |
| OpenCode 2 | a form whose `metadata.kind` is `question` | an MCP elicitation, a provider choice, a field that takes no text, a subagent, and a bridge that says nothing of it, as one started before an update does |
| Antigravity | nothing: its questions take one of their options and no word | all |
| pi | nothing: it has no question tool, and its dialogs are those of extensions | all |

A subagent of a harness waits because a message reaches only the conversation
it works for. A subagent of Boite waits too, whatever its driver says: its
[questions close with its turn](delegation.md#questions-from-a-child). So does the
first turn of a conversation that another agent started, which hears of that turn
alone, and a mochi's turn that answers a request through
[Remote access](mochis.md#remote-access), whose last message is the reply.
Permissions, plans and sign-ins never come as such a question. A goal goes
on to its next turn with such a question open; its agent says
`[BOITE_GOAL_BLOCKED]` where nothing else is left.

An answer can carry files when the question has a free field, as T3 Code's
question attachments do: a screenshot of the bug, a mockup. The card has no
field of its own. While such a question waits, the composer is its free answer:
its placeholder reads "Or type your own answer", and its send control reads
Answer and is the one commit, taking the card's picks with the text and files
(`lib/question-reply.svelte.ts`); it stays an outline, its tooltip saying why,
until there is a pick or text. The card then keeps its options, its pager and
Skip question, with no Answer of its own; a card the composer does not answer
(a subagent's question docked in its parent, a question without free text)
keeps its own. Files arrive by the composer's paperclip, a
paste or a drop, with its caps and image reduction, and a file alone is a valid
answer. Folding the question sets the thread's questions aside, and the composer
sends ordinary messages again; the card's "Answer in writing" brings it back.
A question never takes a composer the user is writing in. One that arrives
while its thread's composer holds text or files stays out of it until that
composer is empty, so Enter still sends the draft as a message; one that
arrives within 1.5 s of a keystroke waits for that pause. "Answer in writing"
takes it at once, draft included. Once a question has the composer, typing
again does not give it back.
No protocol carries an image in
a question's answer (Claude's `AskUserQuestion` takes strings, Codex's
`requestUserInput` and Muse's `userInput` take text, pi's dialogs a value), so
the core writes each file under `<dataDir>/attachments/` like a prompt's files
and appends their paths to the answer text, with the note prompts use; the
agent reads them with its own tools (Read, `view_image`). The journalled answer
and the card keep only each file's kind, type, name and size, never its bytes
or path. ACP and Antigravity questions offer options only, so they take no files.

### Always allow and folder grants

`permissions.answer` with `always: true` and `decision: 'allow'` remembers the
answer per thread and permission mode in memory (`threads/cards.ts`), cleared
by a mode change, archive or core restart. The journal's `permission.resolved`
records `always`, plus `scope: 'folder'` and `folder` for a folder grant.

- `scope: 'call'`, the default, keys the grant by `rememberedCall` (contracts
  `permissions.ts`): the tool and every target the input names.
- `scope: 'folder'` keys it by tool name and the request's `folder`. A request
  without `folder` refuses it with `invalidParams` naming the field.

The core sets `PermissionRequest.folder` (`threads/permission-folder.ts`) from
the `filePath` a driver passes to `requestPermission`, a relative one resolved
from the thread's `cwd`. A driver passes it only for a tool it knows works on
one file: Claude's `Read`, `Write`, `Edit`, `MultiEdit` (`file_path`) and
`NotebookEdit` (`notebook_path`), and echo's `fake_read`. A command, a call
naming several targets, and every Codex, ACP, pi or Muse call get no folder,
and no folder grant covers them, even when Claude gives a `blockedPath` for a
Bash call. Neither does a Claude call the CLI marks `suppressAlwaysAllowRule`.
The folder is real: the path is followed through its links first, an existing
directory is its own folder, anything else its parent. No folder is offered for
a filesystem root or the home folder, also when reached through a link. The
grant keeps that real folder; a later call matches by its own real path against
it, so a link put in the folder's place afterwards does not move the grant.

A later request of the same tool passes without a card when `pathInside`
(contracts) holds for its path in the granted folder: whole segments after
normalisation, `..` resolved, never above the root; on Windows both separators
and any case, the root a drive or a share. The core first follows the call's
path on disk (`realReach`). It only steps back over a directory verified by
`lstat`, then resolves the deepest existing part and appends the names still
to be made. A `..` across a link or missing name, a dangling or looping link, or an unreadable
folder makes the path ambiguous: no folder is offered and no grant covers it,
so a link inside the folder that points out of it asks again. Cards already waiting
that the new grant covers resolve `allow` at once, as identical calls do for a
call grant. The fake client matches with the same `pathInside`, without the
disk.

The grant lives in the core only, keyed by tool, folder, conversation and
mode: no driver hears of it, and the Claude driver answers a covered call with
a plain `allow`, never widening the CLI session. The echo driver's
`[permission-file:<path>|<path>]` raises one `fake_read` card per path at once,
the fake client's the same with `Read` and the first path.

## Claude's system prompt

Without a `systemPrompt` option the Agent SDK sends an empty one, and the CLI
then gives the model one identity line. The driver asks for Claude Code's own
prompt instead (`preset: 'claude_code'`), the one Anthropic tunes per model, and
appends Boite's guide to it. Measured on 2026-10-15 with Claude Code 2.1.300
against a local fake API server, with memory off and the dynamic sections moved
out, the preset adds these characters to the system prompt:

| Model | Characters | What it adds |
| --- | --- | --- |
| Opus 5.5, Sonnet 5.5 | 3,260 | Harness rules, safety, code style, confirmation of hard-to-reverse actions, honest reports, context management |
| Haiku 5.5 | 6,052 | The same, plus a section on finishing a turn's work before asking |
| Fable 5.1 | 9,332 | The same, plus rules for scope and for the final message |

`excludeDynamicSections` moves the working directory and memory path to the
first message, so threads in different worktrees share one cached system
prompt. `autoMemoryEnabled: false` keeps the preset's file-based memory out:
memory belongs to the user's brain and Boite's own notes. A context mode keeps
the preset, which carries Haiku's section, and drops only Boite's guide when it
drops guides.

The CLI records a session's system prompt on its first request and sends that
record until compaction, even when a later launch passes different text. A
thread started before this change keeps its empty prompt until it compacts or
starts a new session; a change to the guide reaches a running session the same
way, except for the subagents and coordination guides: `guide/told.rs` keeps a
hash of both as the session has them and puts a changed one ahead of the next
prompt. A compaction sets the hashes again from the instructions its process was
started with. A fork, a rewind and a return to the session of another account go
on from a point that may be before the turn that carried them, so they are sent
once more there.

## Reasoning and tool summaries

What a thread shows of an agent's reasoning is what its protocol sends. Measured
on 2026-10-14 with Claude Code 2.1.299 and Codex 0.162.1:

| Provider | Reasoning text | Batch summaries |
| --- | --- | --- |
| Claude | A summary per thinking block: the driver passes `--thinking-display summarized` through `extraArgs` | `tool_use_summary` with `CLAUDE_CODE_EMIT_TOOL_USE_SUMMARIES=1`, kept as each call's `summary`; off unless `Settings.toolSummaries` |
| Codex | Summary deltas, a bold heading then a paragraph; `auto` and `detailed` gave the same shape | none |
| ACP (Grok, OpenCode), pi | What the agent streams as thought chunks | none |

A CLI the SDK drives is non-interactive, and for that case Claude Code asks the
API to leave reasoning out (`omitted`): the blocks arrive with empty text, which
is what left a thread with "Thinking" rows and nothing in them. The display only
moves what comes back; the model thinks, and is billed, the same. Whether and how
much it thinks stays with the CLI (effort, `alwaysThinkingEnabled`), which is why
the driver sets the flag rather than the SDK's `thinking` option. The API
refuses `highlights` (one title per stretch of thinking) for a subscription
login: `thinking.adaptive.display: Input should be 'summarized', 'omitted'`, and
the CLI falls back to `omitted` for the rest of the process.

Claude 5.1 and later write the short line they put ahead of a tool call ("Now
I'll run the tests.") as a thinking block, not as text. When two non-empty
thinking blocks of one API message come right before a tool call, the driver
turns the second into a text part in place, so it reads as the agent's
narration between tool groups; the first stays folded as reasoning. One
thinking block before a call is reasoning, and a model before 5.1 (the model
of the stream's `message_start`, else the thread's) writes its updates as text,
so its consecutive thinking blocks share one part as before.

Tool summaries are off by default: the driver sets the variable only when the
owner turns on Settings > General > Tool summaries (`Settings.toolSummaries`),
read when a Claude process starts. Each tool summary is one request the CLI
sends to Haiku after a batch of calls finished (`source=tool_use_summary_generation` in its debug log), on the
thread's account. It names the calls it covers, so it can arrive while the next
batch already runs; a call of an earlier turn is not redrawn. The other
progress messages the CLI sends (`thinking_tokens`, `api_retry`, `status`,
`task_progress`) feed the turn's footer (`drivers/claude/progress.ts`, see
[trace](trace.md)); `prompt_suggestion` becomes the thread's suggested next
message (see Suggested next message below) and `rate_limit_event` stays unused
by the timeline.

Each streamed API request owns its output parts. When Claude Code reports
`api_retry` after an interrupted response, the driver clears that attempt's
text, thinking and unexecuted tool cards before the replacement streams.
Completed requests and their tools remain. A `message_delta` with a stop
reason confirms completion; `message_stop` alone does not, because the CLI
also emits it when a stream is interrupted.

Four system messages say something the CLI saves or reads went wrong while the
turn goes on (fields read from CLI 2.1.325, three of them missing from the
SDK's types): `session_writes_lost` (`error_code`, `lost`,
`transcript_session_ids`), `file_attachments_missing` (`message_uuid`,
`sent_count`, `missing`), `instruction_size_warning` (`total_chars`,
`total_limit_chars`, `file_count`, `largest_chars`) and `mirror_error`
(`error`, `key`). `drivers/claude/notices.ts` turns each into a `notice` part:
the fields a client words in its own language, and the CLI's own account as
`detail`, behind the notice's "i". The turn is neither stopped nor failed. The
CLI documents `session_writes_lost` as written on exit after the last result,
when the core closes its input (idle, shutdown, a changed setup): with no turn
attached, the session hands the part to `SessionContext.notice`, and the core
writes it as a finished `system` message of the thread's last turn, without
starting a turn or the agent, masking a secret in use on the thread as a
turn's parts are. A background compaction's copy keeps its notices to itself.

A `model_refusal_fallback` of `session` scope (or none, from an older CLI)
says the session's model refused the message and the CLI retried it on
`fallback_model`, which then stays the session's model. The same file turns it
into a `model_fallback` notice (`from`, `to`; the refusal category in
`detail`); the client words it and signs that turn's answer with `to`. The
session also records `fallback_model` as the model the live query runs, as it
records a permission mode the CLI changed by itself, so the next turn's live
setup calls `setModel` with the thread's own model. The turn keeps the
range of parts of each message a `refusal` stop reason ended, and the frame
blanks them all: the CLI can send it before the fallback model's answer,
during it or after it, and one frame can stand for two refusals in a row
(CLI 2.1.337). A `model_refusal_no_fallback` leaves them on screen. Without that, a warm
session answered every later turn on the fallback model while the thread
named its own. A `local` fallback (a subagent, `/btw`) leaves both alone.

## Suggested next message

After a turn of a conversation the owner leads, the empty message box offers
the next message the agent expects (Settings > General > Suggest the next
message, `Settings.promptSuggestions`, on by default). Only the agent's own
prediction is used; Boite asks no model for one:

- Claude: the driver starts the CLI with the Agent SDK option
  `promptSuggestions: true` (`drivers/claude/options.ts`). The CLI sends one
  `prompt_suggestion` message after the turn's `result`; the session hands it
  to `TurnContext.suggestion` with the turn it ended. The CLI skips a
  conversation with fewer than two answers (`early_conversation` in CLI
  2.1.x), so the first suggestion follows the second answer. The option is read when
  the process starts, so an open conversation follows a change of the setting
  at its next process start. The CLI makes the prediction with a request of its
  own to the thread's model, after the `result`, and no line on stdout says what
  that took ([how it is counted](#what-a-suggestion-costs)).
- Codex: after a completed turn the driver asks
  `thread/prediction/request {threadId, sourceTurnId}`, the app-server's
  experimental composer prediction (`drivers/codex/prediction.ts`). The answer
  is the notification `thread/prediction/updated` with
  `result: {type: "completed", text}` or `{type: "failed"}`. A failure, or an
  app-server that refuses the method (codex 0.169 answers "not implemented
  yet"), shows nothing; the session stops asking and logs it once at debug.
  `thread/sample` is not used: it bills a hidden fork. The setting is read at
  each turn.
- ACP agents, pi, Muse and echo give none.

Both arrive after the turn ended, so they need the process still open: a
thread the owner is looking at, or warm minutes above zero. A process closed
at the end of the turn gives no suggestion.

### What a suggestion costs

Measured with CLI 2.1.358 against a local fake API: the request of a suggestion
is in the `model_usage_since_last_result` of the next `result` when the same
process has another turn, and in no line when the process closes first, as it
does with warm minutes at zero. The CLI writes its tally in the session's file as
it exits: a `cost-state` line whose `modelUsage` is the sum for the whole
conversation, in the shape of the `result`'s. The codec keeps the `modelUsage` of
the last `result` (`Claude::told`). When the process ends with no turn running,
the core reads the last `cost-state` (`turns/session/look.rs`, `bill`) and adds
the difference to the turn that ended last (`Event::Late`). Without a file or
without that line nothing is added: a private thread keeps no file, and a
request cut short by the end of the process is missing from the CLI's own tally
too.

The core (`threads/agent-state.ts`) keeps one suggestion per thread in memory
(at most 256 threads, 2,000 characters), tied to its turn, and publishes it as
`thread.suggestion` and in `threads.get` (`Thread.suggestion`). It drops a
suggestion that arrives for a turn that is no longer the last, that ended in
error or interruption, or while a question or permission waits. A new turn
(not a keep-alive), a sent message, an archive or a removal clears it. No
suggestion is asked for a subagent or delegated child, a mochi thread, a
workflow step or team member, a council member, a background turn or a bare
preparation (`threads/turn-context.ts`). Paired devices receive the event: it
is text they already read in the thread's answers.

The composer (`ComposerField`, `lib/prompt-suggestion.svelte.ts`) shows it
as ghost text with a Tab badge in the empty field, or as a chip above it on a
phone or touch screen. Tab or a tap writes it in as a draft to edit; it is
never sent. Esc or the chip's x hides it for that turn, on that page only. It
hides while text is typed, while sending, during dictation and behind a
question or permission.

## Claude's start deadline

A Claude CLI that never says `system/init`, for example while a stdio MCP
server keeps it waiting, would otherwise hold its thread for good. From the
first message handed to a new process, the session gives the CLI
`START_DEADLINE_MS` (90 s, `packages/core/src/drivers/claude/start-deadline.ts`)
to say it. CLI 2.1.326 says it in 0.4 s and waits 30 s for an MCP server that
never answers before it starts without it (measured on 2026-11-17), so the
deadline is three times the CLI's own bound. On expiry the session stops the
CLI through `procs.stopChild` and settles the turn only once it exited, as a
lost session (`ClaudeTurn.loseSession`): the core runs the turn once more on a
fresh session whose prompt carries the conversation, the path a refused resume
takes. A second miss fails the turn with "Claude Code did not start within
90 s". The deadline is not a setting: a user's `MCP_TIMEOUT` longer than 90 s
is cut short.

A resumed session whose context passed the CLI's own compaction threshold
compacts before it says `system/init`: CLI 2.1.346 sends `system/status`
`compacting` within a second, again every 30 s, and `init` only once the
summary is written (67 s and 71 s on a large session, measured on
2026-12-14). While that status says `compacting`, the deadline is held, and
it starts again in full when the status clears, so a long summary is not
taken for a CLI that never started.

## Stopping a Claude turn

Stop sends the CLI an interrupt. CLI 2.1.352 answers it within 200 ms while
it streams, runs a tool, runs a `UserPromptSubmit` or `Stop` hook, or
compacts, and the turn ends stopped on the result it writes (measured on
2026-12-18). While a `SessionStart` hook runs, it answers no control request
until the hook ends: an interrupt sent 2 s into a 6 s hook was answered at
6.5 s.

The session counts the `hook_started` frames of `SessionStart` hooks that
have no `hook_response` yet. It stops the CLI through `procs.stopChild` at
once when a stop lands during one, when the first one starts after a stop
sent while the CLI booted, or before the query opened (an exact compaction
threshold is checked through a control request that waits on the same
hooks). No prompt has run then, and such a CLI wrote no transcript, so the
session takes its ID only from `init` on: the next turn starts a new session
instead of resuming a missing one.

A CLI that has not answered the interrupt within 1 s for any other reason is
stopped the same way, and one that answered but wrote no result is stopped
after 3 s. The session stops it itself: the SDK's own `close()` waits 2 s
before `SIGTERM` and, on Windows, 7 s before it kills. A stop in an 8 s
`SessionStart` hook went from 5.1 s to 0.3 s on Linux with this.

## Claude's MCP servers on demand

Claude Code starts every stdio server of the user's `mcpServers` with each
session, called or not. A Claude turn hands the CLI each of those servers as a
Streamable HTTP entry under the core's `/mcp/lazy/<registration>/<name>`
instead (`packages/core/src/mcp/lazy.ts`). The entry carries
`Authorization: Bearer ${BOITE_AGENT_TOKEN}`: the CLI expands the variable from
its environment, so the token never reaches its command line. A token of
another thread gets 404, a wrong one 401.

The servers come from the `.claude.json` the CLI reads (`CLAUDE_CONFIG_DIR`,
else the home directory), without the ones its project lists under
`disabledMcpServers`. HTTP and SSE servers stay the CLI's own. A passed entry
replaces the config's server of the same name, so the CLI starts none of them.

The first session of a server starts it for the handshake and saves what it
answered (`initialize` result and the tools, prompts, resources and templates
lists) in the journal setting `mcp-manifest:<fingerprint>`, keyed by command,
arguments and environment. The folder is not in the key: each worktree would
start every server once more. Later sessions with the same MCP protocol version
get the handshake, the lists, `ping` and `logging/setLevel` from that manifest
without a process. The first other request starts the real server under the
thread, in the thread's folder, with the CLI's environment plus the server's
own and the agent variables, then forwards it. A request that comes during the
server's handshake waits for it, and one the CLI cancels meanwhile is dropped
unanswered. The server stays for the rest of
the session. Its own requests (roots, sampling, elicitation) reach the CLI on
its GET stream, or on its newest open POST stream when there is none. Once a
server is live, the core reads its lists again and saves them; when its tools
differ from what the session was given, the session gets
`notifications/tools/list_changed`.

The CLI's end releases the registration, not the turn's: a warm or viewed
session keeps its CLI across turns, and the servers it started with it. The
core then closes each server's stdin and, after 3 seconds, stops it with what
it started. The core reads a server's stdout as lines of at most 16 MiB
through the drivers' shared `LineSplitter`; a longer line fails every call the
server owed and stops it the same way. A server
whose command, arguments or environment hold a `${...}` reference stays with
the CLI, which expands it. Set `BOITE_LAZY_MCP=0` in the core's environment
to give the CLI the servers as configured.

## Stdio transport failures

Codex, Muse and pi use `drivers/stdio.ts` for request lifetime and newline
framing; their `rpc.ts` modules retain protocol-specific envelopes. Stdout lines
are bounded to 16 * 1024 * 1024 UTF-16 code units. A final line without a newline
is processed before EOF. Non-JSON or invalid object records produce a fixed
protocol diagnostic without copying their raw output into diagnostic logs.

Oversized stdout, failed reads/writes, stdout closure or a throwing message handler
close the transport and reject all pending requests once. The session marks
that captured child non-reusable, gives its exit diagnostic a 500 ms grace and
settles any active notification-driven turn even if the prompt response already
arrived. User Stop wins over a subsequent fault or exit. Callbacks from a retired
child cannot mutate a replacement; unrelated sessions continue running.

A clean stdin close makes the captured session non-reusable and refuses new
writes while already sent requests can still receive stdout responses, including
the final record at EOF. Their existing cancellation and expiry remain active.
Drainage ends at stdout EOF/close, an
explicit failure, a read/write error or the existing 500 ms exit grace, whichever
comes first. Stdout termination or drain expiry invokes the session fault
callback; with a live child and stdout that never closes, requests settle after
500 ms and session
teardown can take a further 500 ms for its exit diagnostic.

Request cancellation and explicit expiry remove the pending request, so late
responses cannot update its result. Prompts and reported active model runs have
no default control-read timeout. Raw provider output is classified separately
and omitted from [structured diagnostics](trace.md#structured-diagnostics);
visible provider errors retain their existing user-facing behavior.

### Codex startup

If Codex exits with code 1 while `initialize` is pending and its stderr reports
`failed to initialize sqlite state runtime`, Boite retries startup twice, after
500 ms and 1,000 ms. Each attempt uses the same account and configuration.
The native thread is created or resumed only after initialization succeeds;
the prompt is sent once. Stop cancels the retry wait. Other startup failures
and failures after initialization end the turn without an automatic retry.
Each retry is logged, and a third failure keeps the agent's exit error visible.
An initialization RPC error waits up to 2 seconds for process closure and remaining
stderr before the retry decision, so a process that stays alive cannot stall it.

Every `thread/start`, `thread/resume` and `thread/fork` sends
`mcp_optional_startup_grace_ms: 10000` in its per-thread configuration, unless
`config/read` shows the user set that key, `0` included (Codex then waits for
each server's own `startup_timeout_sec`). Codex
waits that long for the MCP servers of `config.toml` before the first model
request and leaves out any server still starting; its default of about a second
is too short for a cold `npx` or `uvx` server, whose tools would then be missing
from the first turn of each new process. A server that hangs delays only that
first turn, by 10 seconds.

A thread archived in the Codex app or CLI, which share the default account's
history, makes `thread/resume` answer `session <id> is archived`. Boite then calls
`thread/unarchive` on it and resumes once more, so the thread keeps its native
history instead of failing every turn. A rollout that is gone is different: the
turn starts a new native thread and carries the conversation in its prompt.

#### Codex settings

Codex 0.175.0 deprecated `-c`/`--config` and froze the keys it takes. Boite
never writes the user's `config.toml`, whose values stand wherever Boite sets
nothing, so its own settings go to one of these places:

| Where | What | Why there |
| --- | --- | --- |
| `config` of `thread/start`, `thread/resume` and `thread/fork` | `tools.update_plan.enabled`, the MCP startup grace, live turn settings, native subagents off, Codex's background compaction, the [context mode](context-modes.md), and a title's or a translation's own switches | Codex layers it above `config.toml` and the launch arguments, `--enable` included. An ordinary conversation starts a bare `codex app-server`. |
| `--config` at launch | `features.plugins=false` and `features.apps=false` | The app-server fetches the plugin catalog as it starts, before any thread. |
| `--config` at launch | `skills.bundled.enabled=false` | `skills/list`, the `/name` menu, reads no thread. |
| `--config` at launch, with `--strict-config` | Protected execution (`drivers/codex/protected.ts`) | Its limits hold for the whole process, and an unknown key stops it. |
| `--config` at launch | The subscription proxy's `model_providers` entry | `model/list`, the sign-in check and the provider a resumed thread must match read it from the process. Addresses only: the key stays in the environment. |
| `config.toml` of a private, temporary `CODEX_HOME` | [Computer Use](desktop.md) on macOS | That home is Boite's own, readable by its user alone. |

The process that sets up a fork runs no turn and opens it without the live turn
settings, the compaction percentage or the rest of the context mode: the fork
gets them when it resumes in its own app-server.

A Codex refuses a thread whose `config` it cannot read. Two keys therefore wait
for the version `initialize` reports: `agents.enabled` from 0.145.0 and the
background compaction percentage from 0.163.0. An older one keeps the
`features.multi_agent*` switches and the core's own background copy.

`config/read` answers with `config.toml` and the launch arguments only, so a
thread's settings show in the requests Codex sends, not there. `hooks/list`
too: a conversation that runs no hook does not ask for the skipped ones.

The app-server that writes a title or a branch name starts with
`features.plugins=false` and `features.apps=false`, reads the effective
configuration of the thread's folder with `config/read`, and opens its ephemeral
thread with every MCP server listed there set to `enabled = false`. Without it,
each title would start the user's MCP servers and plugins, and a server could act
on the prompt. A Codex that refuses `config/read` writes no title: the attempt
fails with that reason rather than start the servers, and the thread keeps the
title it has.

### Codex task tracking

Boite enables `tools.update_plan.enabled` through the per-thread configuration
on both `thread/start` and `thread/resume`. Codex disables this tool by default;
listening for `turn/plan/updated` alone does not make it available to the agent.
The native plan populates the thread's activity tasks. Goal instructions explain
this mapping so the agent uses its planning tools instead of legacy Boite todos.

### Muse Code

`packages/core/src/drivers/muse.ts` speaks MSP, Muse's session protocol:
JSON-RPC 2.0 as ndjson over `muse serve`'s stdio, with its own transport rather
than `@muse-code/sdk`, because the SDK spawns its own child and every agent
process here goes through `procs.spawnChild`. The driver refuses a host whose
`initialize` answer names another envelope version than 1.

- Every command carries a client-minted UUIDv7 `commandId`, and a new session's
  id is minted the same way. A fresh turn's id is the `commandId` of its
  `turn/start`, so an item that arrives before the answer still finds its turn.
- An item notification carries the whole item so far. Text already written from
  `item/delta` is remembered per item and field, and a snapshot only adds what
  lies past it, so an answer is drawn once whichever way it arrived. Only the
  running turn's items are recorded, and the record is emptied when the turn
  ends: a delta of another turn's item (a queued one, a replay) is dropped.
- Text sent while a turn runs, an asynchronous answer or a coordination
  message, goes out as `turn/steer` naming that turn in `expectedTurnId`. A
  host whose turn already ended refuses it, and the text waits for the next turn.
- Approvals and questions arrive as `approval/requested` and
  `userInput/requested` notifications and are answered with `approval/decide`
  and `userInput/answer`. Allow sends the narrowest approving choice the host
  offers, once before session before persistent; a stop sends `abort`, or the
  denial when there is none. The server-request forms are declined.
- A missing login ends the turn with `authRequired`, which the driver turns into
  a sentence saying to sign the account in from Providers.
- `threads.compact` sends `session/compact`; a `noop` answer ends the turn
  with a `nothing_to_compact` notice carrying Muse's reason. `session/todoListChanged` fills the thread's tasks, a
  cancelled item left out, and `session/contextUsage` feeds the context meter.
- Each startup step, `initialize` and then `session/start` or `session/resume`,
  has 90 s. A host that misses it is closed and the turn fails with the step's
  name. A stop during startup closes the host at once and ends the turn
  stopped, and a stop that lands before `turn/start` or `session/compact` sends
  neither, so a stopped turn never reaches the model.
- `session/closed` retires the host, idle or not. The turn it interrupts fails
  with Muse's reason, and the next turn resumes the session on a new host.
- Closing the host ends the thread's whole process tree on Windows. On Linux
  and macOS only the direct child is killed.
- The profile sets `MUSE_NO_AUTO_UPDATE=1`, so the launcher never updates what
  Boite pinned, and unsets `META_API_KEY`, so a key in the user's environment
  never replaces the account's login.
- From Muse 1.4.13, read from `.muse-version` beside a `muse` executable, the
  host starts with `MUSE_HOST_SETTINGS` (`drivers/muse/mapping.ts`). Older
  hosts refuse `-c`, so they start as before.
  - `run.reminder_roster={}` stops Muse's skill, goal and verify reminder
    agents. Each one calls the thread's model again at every step, and the
    blocking ones hold the turn open after the answer. On 2026-10-25, through
    Douane, `muse exec --json --model muse-wonder-full-1.0-contributor
    --reasoning-effort xhigh --workspace <empty dir> "<list this folder with a
    tool, then answer ok>"`, alternated with and without
    `-c 'run.reminder_roster={}'`, took 24.1 s and 25.1 s with the reminders and
    14.8 s and 16.3 s without.

Protected shared Muse sessions require native 1.4.13 and MSP fingerprint
`sha256:7fddaf646dbc317e5fcac0785e135eb04df14fbb0db1863089dfd6da21730e5b`.
`drivers/muse/protected.ts` writes a private native configuration with only
`mcp__boite_protected__boite_exec` and `mcp__boite_protected__boite_commit` in
`run.toolset`. The native registry rejects forged calls to other tools; a
required MCP failure or unresolved name stops run preparation before inference.
The native host reads selected auth through its private config root and retains
its account refresh, model, transport and approval semantics. Only model tool
commands enter the common offline OS executor. Native discovery sees an empty
workspace and core-owned HOME/XDG roots, including foreign `CODEX_HOME` and
Claude/plugin discovery roots. External hooks/MCP/plugins and experimental
environment overrides are excluded. Native shell and writes are also
disabled. Protected cold starts create a new private session and use the core's
captured continuation; ordinary local resume is unchanged. Native 1.3.0 and
unverified versions/fingerprints remain refused. These guarantees depend on the
verified native registry gate, not its shell sandbox or a permission callback.

### DeepSeek Harness

Use Node and `@deepseek-ai/dsh` (tested at `0.3.0-rc.3`). The native driver
in `packages/core/src/drivers/dsh.ts` loads on demand. One traced SDK process
serves a thread and stays warm under the usual retention policy. Its
Cordis server wraps the installed SDK JSON-RPC server. It projects text and
reasoning deltas, tool calls and results, questions, approval requests,
hook reports and token counts. A prompt receipt opens steering. Stop cancels
the current agent and a deadline closes an unresponsive process. A change of
permission or account starts a new process. [Context](context.md) covers
checkpoints and the compaction engine.

Only Douane can supply this agent. `crates/core/src/gateway/dsh/sources.rs`
builds its list from `GET /v1/models`: the DeepSeek models from V4 on, the newest
checkpoint of each line per route, `:tee` twins and `-latest` aliases left
out. A row's name ends with who serves it (`dshSourceName`). Its levels are the
row's own among off, low, high and max, or all four when the row lists no way
to think that the agent knows; the highest is the default. The quota rows are
those of the route's pool (`dshPool`).

An `auto/*` row is a model that Douane makes, from sources, an order
and a version that only Douane knows. Boite lists each as Douane names it, and
has no quota for it. `auto/deepseek-flash` is the default where it is listed,
and otherwise the first Flash of the list. Before that list is read, the default is
OpenCode Go. Douane moves a refused request to the next
source and keeps a conversation on the one that answered. The relay sends one
request, reads the source from the `x-douane-source` response header and logs
it as `dsh: source=<source>`.

The built-in DeepSeek adapters, DeepSeek session logging and telemetry are
disabled. The core runs a private loopback relay per process. It accepts POST
to one random chat completions path, builds its own authorization and
`x-opencode-session` headers, and refuses redirects. The real key stays in the
core. The agent always sees the same model id, and the relay replaces it with
the thread's route, so a session resumes and forks across a change of source.
Titles use Auto, or a subscription's Flash when Douane has no Auto, and side
questions use the thread's model. The relay drops `thinking` and `store`, which Mistral
and Fireworks refuse, and sends `reasoning_effort` alone (`none` for off).
Mistral also refuses earlier `reasoning_content`, which the relay removes for
it.

On an OpenCode Go route the relay checks `usage.opencode.billing_source` on
streamed and JSON responses. Missing or non-Go billing at completion stops the
session and blocks retries on that relay, on Auto too when Go answered. The
relay removes historical image blocks. It keeps the SDK's paths to normalized
copies for later `read_image` calls. Images after the last assistant message
keep their order.

Each account has a private `DSH_HOME`. Boite builds a temporary SDK patch
and two JS modules outside the project. It starts the CLI with an environment
allowlist and a local placeholder key. Linux requires `setpriv` with
Landlock, including truncate rules, and seccomp. Boite omits the BoiteOS
daemon environment and denies new Unix sockets on Linux. Bun reads its
own memory map at startup. A per-session Node shim passes the arguments
and streams of `boite` to a traced copy of the real CLI. It starts with
the same policy and access to its own `/proc/self/maps` only. Linux still
allows directory listings outside the grants. The SDK opens each parent
of `DSH_HOME` up to `/` to sync image attachments. Landlock would extend
a directory grant on `/` to the whole tree. File contents stay restricted.
On both systems `OPENSSL_CONF` is `/dev/null`: Node reads the machine's
OpenSSL settings before it runs anything, and stops when it may not.
On macOS the system sandbox allows outbound connections only to loopback
IP addresses. It grants the SDK each parent directory by its exact path.
The agent and shell inherit access to the checkout, its registered project's
Git metadata, runtime, scratch and isolated account. Keep project secrets
out of the granted checkout. The core refuses
a project overlapping its own data directory and refuses to launch without
an OS boundary. Windows clients can use an eligible remote machine.
Protected execution for contacts is unavailable.

Boite passes the thread's MCP registration through `mcp-manager`. Native
subagent tools are disabled. Use `boite delegate` or a workflow with a model
such as `dsh/auto/deepseek-flash` so Boite owns the child. In a light
context the native tool registry enforces the requested allowlist.

For the SDK test, install the CLI and both hook packages at the same
version. Set `BOITE_DSH_BIN` to the absolute path of the package's
`lib/bin.js`. Run `bun test test/dsh-sdk.test.ts` in `packages/core`.
It uses a local model fixture. The separate `test/dsh.live.test.ts`
uses a real Go subscription only with `BOITE_E2E_DSH=1`,
`BOITE_SUBSCRIPTION_PROXY_URL` (including `/v1`) and
`BOITE_SUBSCRIPTION_PROXY_KEY`. Add `BOITE_E2E_DSH_COMPACT=1` for the
long turn. The ordinary driver tests use a fake CLI and a temporary core.

### pi

`packages/core/src/drivers/pi.ts` and the modules under `drivers/pi/` speak
pi's RPC mode: JSON lines over the stdio of `pi --mode rpc`.

- Account sign-in opens an interactive `pi --no-session` terminal with the
  account's `PI_CODING_AGENT_DIR`. The card prompts the user to type `/login`
  to choose a provider. The profile keeps an account usable with status
  `unknown` when it has no stored credentials. pi can get credentials from
  the environment or the account's own `models.json`.
- A turn ends on `agent_settled`, never on `agent_end`. pi retries an overloaded
  or dropped request by itself inside the same run (`auto_retry_start`,
  `auto_retry_end`) and recovers from a context overflow by compacting, so only
  the outcome of the last assistant message counts. A 529 that pi recovered
  from ends the turn done; one it gave up on fails the turn with pi's final
  error.
- An extension command or input handler can answer `prompt` without starting
  a run or sending `agent_settled`. The driver reads `get_state` after prompt
  acceptance unless the turn already settled. It ends an idle run when
  `isStreaming` is false and races the read against the terminal event. The
  read expires after five seconds; a refused read gets the same bounded window
  for a terminal event. Missing both fails and retires the session. A reported
  active model run has no default duration deadline.
- Stop sends `abort`, after `clear_queue` when coordination steered the run. A
  pi that has not settled 15 s later is closed and the turn ends stopped. The
  same holds for a pi still in its prompt preflight, which answers `abort` and
  `get_state` but holds the answer to `prompt`. A stopped turn also ends
  stopped when the core shuts down before then.
  Closing a session ends the thread's whole process tree on Windows, so a dev
  server a tool left running goes with it. On Linux and macOS only the direct
  child is killed.
- Extension dialogs (`select`, `confirm`, `input`, `editor`) become question
  cards. A dialog with a `timeout` loses its card when the time runs out,
  because pi then answers it with its default. `notify` is drawn in the turn,
  and an error notice becomes an error card that does not fail the turn.
  `setStatus`, `setWidget`, `setTitle` and `set_editor_text` get no answer and
  are not drawn.
- A new process takes a listed model as `--provider <provider> --model
  <provider>/<id>`, the pair the catalog names, which pi reads as that exact
  pair rather than by a partial match. A model no probe listed goes as `--model`
  alone. Titles and side questions pass their launch effort as `--thinking`.
  Conversation turns apply the thread's effort over RPC before the prompt.
  The catalog is the one image admission reads: the probe,
  the list held while it refreshes, else the list saved before a restart. With a
  relative configuration folder the probe read another folder's providers, so
  the model goes as `--model` alone there too. Titles, `/btw` and a contact
  review's inference launch the same way.
- A warm process follows a change of model or level with `set_model` and
  `set_thinking_level`. `set_model` takes the pair the catalog names, the one
  image admission checked, else the pair pi's own `get_available_models` spells
  the thread's `provider/id` with, the longest provider among them as at a cold
  start, since a provider id may hold a `/`. A refresh that puts another pair
  behind the same id moves the warm process to it the same way, unless pi
  already runs that pair (a process launched on the text before any probe),
  where a switch would only reset pi's own level. pi matches `--model` without
  regard to case, so a launch where two ids differ only by it may start on the
  other one. Every process, a reopened one and a title or side question
  included, then switches to the catalog's pair before its first prompt.
  For conversation turns, only the profile supplies a launch `--thinking`.
  The last valid one takes precedence over Pi's configured model and account
  defaults. Without a launch effort, a corrected pair uses the level that
  `get_state` reports after the model selection hooks, with the exact pair's
  hook report as a fallback. Boite applies the thread's selected effort over
  RPC on the final model. Pi's `model_select` hook supplies the current model's
  effort scale, including when an extension selects the model. Boite reads the
  hook report, state snapshots and model selection replies in their wire order.
  Later Pi hook changes update the warm session's automatic effort. Boite's own effort writes
  preserve that default for when the explicit selection is cleared. Boite
  follows each sent setter's reply by RPC id, even if its local wait has ended.
  Pi can emit the changes from several setters before sending their replies.
  Boite keeps the batch until its replies settle, then matches echoes in send
  order between each write and its reply. A later reply bounds an earlier
  write whose reply is missing. A no-op emits no event. The level before each
  change lets Boite recognize no-ops alongside native changes. A model
  selection report establishes the new model's effort. Setters already sent
  can still run on that model, using its supported levels.
  Pi's effort events carry no source id. A hook selecting the same effective
  level as a pending setter can look identical to that setter's echo. Titles and
  side questions keep their launch effort and reapply it if `set_model`
  changed the model.
  Every start also checks that pi lists the catalog's pair, even when pi
  reports it: for an id its provider no longer lists, pi runs a custom model of
  that id with another model's capabilities. A process that does not list it
  fails the turn and asks to refresh the models list (its models changed, or
  its provider is no longer signed in); a title or side question goes to pi's
  own model instead, even when the profile pins that provider, since pi holds
  it. Every such fallback, one after an extension's provider included, asks
  only a model pi lists: a profile whose `--model` names an id pi no longer
  lists starts pi on a custom model of it, and the request fails. pi reads its models once, at
  start: a pair the catalog found since (a `models.json` edited after the
  launch) is not in the running process's listing, so a new process opens the
  same session on it with `--provider` once the old one has exited. Boite ends
  pi's input so its shutdown hooks can finish writing the session file on
  every platform. The listing is a control
  read, bounded like `get_state`; `set_model` and `set_thinking_level`, which pi
  answers after its `model_select` hooks, are bounded by the stop deadline during
  setup. An unanswered setup command fails the turn and drops the process. On a running
  turn, the core cancels an unanswered effort change after three seconds. A later
  selection can reapply the last confirmed level if pi applied the expired change.
  Live changes made during preparation keep the latest selection until the final
  peer is ready. The three-second write deadline starts when the core sends the
  change. Before the first prompt, Boite reads the latest setting for the turn's
  model and account, then records the applied effort and updates the transcript
  divider when it sends the prompt.
  If a newer choice replaces a write in flight, Boite cancels the wait and sends
  the new choice in RPC order within the original setup deadline. A refusal fails
  the turn while the refused effort is still selected.
  Boite records the native level at startup and after a warm model switch.
  Its startup extension uses Pi's CLI model resolver to tell an effort suffix
  from a literal or partial model match. The same explicit level is used if
  Boite must align Pi to the exact catalog model.
  On a resumed launch without an explicit profile effort, Boite's first Pi
  extension restores the loaded model's default from Pi's effective settings.
  Pi dispatches `session_start` in extension load order, so later hooks see that
  default and can choose another level. Boite restores a known native level
  before a warm switch if an earlier Boite choice is still applied. A model
  without a configured level can inherit the current one. Boite processes
  `get_state` replies and Pi effort events in their arrival order. If a reply
  times out, Boite uses the exact pair's latest report or applies an explicit
  choice. Pi emits no model selection event when `set_model` names
  the already active pair. Boite confirms a return to the default only when
  it knows which level to restore.
  A stop or a close meanwhile ends the turn's wait as during a cold start. If the
  old process stays alive past the shutdown grace period, Boite stops its process
  subtree. If reopening is abandoned or fails, Boite stops the tool processes
  identified under the old pi before EOF, after it exits. A successful ordinary
  reopen defers cleanup of those captured tools until the session closes.
  The orphan sweep can still stop tools whose parent exited, especially on Windows
  where native job events track descendants. On macOS, the capture
  follows current parent links, so tools reparented before the capture are outside
  its scope. A planned protected reopen stops admitting calls to the old channel
  and gives Bun up to the stop deadline to drain it. Bun's graceful stop
  waits for accepted handlers to return and lets the connection send their responses.
  The stop promise does not confirm the client received the whole response body.
  An expired drain revokes the capability before waiting for the old process to exit.
  Losing the channel with a tool pending also revokes the captured capability.
  The thread's next pi
  process, whatever closed the last one, a session closed before it launched
  pi included, starts only once every earlier process has exited; one still
  running at the stop deadline fails the turn that would open it, and a stop
  ends that wait at once. Input steered before pi accepted the turn's prompt,
  or after pi answered it `handled` (an extension command or an input hook took
  it without a run), waits for the next turn: the process may still be replaced
  or fail its switch, and pi would open a run of its own for it. Images steered into a running turn are checked
  against the list that turn was given, the one its process runs, not a list
  refreshed since. A protected process reads a private copy of the model
  configuration. An edit to its source opens a new process before the next prompt.
  The catalog can name a pair only if it matches the source bytes used for the new copy.
- Before a prompt with images of its own, the driver asks pi (`get_state`)
  whether the model it runs reads them: admission checked the list the turn
  was sent under, and a later attempt may run another pair. When the catalog
  says the pair pi runs reads images (it gained them after the launch, since pi
  reads `models.json` once), a new process opens, whatever model the thread
  names, `default` included; any other text-only model fails the turn with
  admission's sentence. Earlier images a continuation carries (a new session,
  a resume) are pi's to replace, as for any model that reads none. Images steered into a run
  on a text-only model wait for the next turn too, and so do they when pi does
  not give its state within the read deadline or the turn ends meanwhile, in
  Boite or in pi, so
  the steer is refused before anything is written rather than left
  unconfirmed. Any driver may answer a steer the end of its attempt cut short:
  `false` within 250 ms says nothing was written.
  There is no call that goes back to pi's own model or to no level, so either
  change starts a new process.
- Pi can refresh prompt caches during a turn. Refreshes between turns require
  an explicit `"cacheWarming": "idle"` in the selected Pi profile's
  `settings.json`.
- After each turn `get_session_stats` feeds the context meter with a five-second
  control-read expiry. A timed-out response is removed and cannot update a later
  turn's context.
- A pi profile whose `launch.args` hold `--api-key` as an option (not as
  another option's value) is rejected, with that
  argument's field. pi binds an inline key to whichever provider its own
  reading of the other flags starts on (case, fuzzy matches, raw ids, the
  saved scope and default), and Boite changes those flags: a named model, a
  light context's `--no-extensions`, a resumed session that makes pi ignore a
  `--models` scope, a one-shot without extensions. The key could then reach
  another provider. The provider's own variable in `env`
  (`ANTHROPIC_API_KEY`, `OPENAI_API_KEY`) or a pi `/login` is bound to one
  provider.
- A pi profile whose `launch.args` hold `--provider` without `--model` is
  rejected, with that argument's field: pi 1.6.1 exits on it ("--provider
  requires --model"), so every launch left to the profile would fail. So is
  one that ends on an option missing its value, which would take the first
  argument Boite adds, and one that holds `--`, after which pi reads every
  argument, Boite's own included, as the prompt's text. So is one that holds
  an option that picks or drops the session (`--continue`, `-c`,
  `--resume`, `-r`, `--session`, `--session-id`, `--fork`, `--no-session`):
  Boite gives every launch its session, and pi 1.6.1 exits on `--session-id`
  beside `--continue`, `--resume` or `--session`. A `--session-dir` stays:
  pi keeps its last value, which is Boite's.
  Boite reads the profile as pi's parser walks it
  (`drivers/pi/args.ts`), each option with the value it consumes, here and
  wherever it replaces or drops the profile's model flags: in
  `--append-system-prompt --model`, `--model` is the prompt's text.
- Titles use a separate, tool-free RPC process with no session file, extensions,
  MCP, context files, skills or prompt templates. Boite uses the selected title
  model or the thread's own model at low effort and allows 30 seconds per call.
  The profile's own tool and session flags, short aliases included, are
  dropped from these launches. Its `--model` and `--provider` are dropped when
  Boite names a model and kept when the thread leaves the model to pi.
  A model an extension
  registers is unknown without extensions: when pi exits at startup on it
  (`Unknown provider "..."` or `Model "..." not found`, each followed by `Use
  --list-models`), the same request goes once to pi's own model, with the same
  restrictions, unless the profile's last `--provider`, or its last `--model`
  spelled as the catalog lists it, names that provider. A prompt a running pi refuses keeps pi's own error, whatever pi
  warned on stderr before.
- `/btw` reuses that isolated launch, with a session and tools as below. At a
  settled checkpoint, it opens a temporary copy of the session cut at that
  checkpoint and keeps pi's read-only tools
  (`--tools read,grep,find,ls`): the copy's tool calls need tools defined, or
  Anthropic's Messages API refuses the request. When the current conversation
  has no matching checkpoint, it receives Boite's frozen text snapshot in
  memory, tool-free. The main session stays intact in either case.
- A completed turn records the last persisted JSONL entry from the session
  named by `get_session_stats`. Native fork and rewind copy that entry and its
  `parentId` ancestry into a new session ID in the destination thread's folder.
  A malformed line is skipped, as pi skips it on resume; a missing ancestor
  falls back to the seeded path.
  Rewind switches the thread to the copy after the journal and file checks pass.
  Older turns without checkpoints and cuts inside a turn use the seeded path.

### Hermes

Hermes Agent (Nous Research, MIT) speaks ACP through `hermes acp` on stdio. It
runs hosted models and local ones through any OpenAI-compatible server
(llama.cpp, Ollama, vLLM, LM Studio). Read against Hermes 0.21.5
(`v2026.9.24`) on Linux.

- Install, per user, no root:
  `curl -fsSL https://raw.githubusercontent.com/NousResearch/hermes-agent/main/scripts/install.sh | bash -s -- --skip-setup`
  puts a checkout under `~/.hermes/hermes-agent` and links
  `~/.local/bin/hermes`; on Windows `install.ps1` uses
  `%LOCALAPPDATA%\hermes\hermes-agent`. The descriptor looks on PATH, then in
  `~/.local/bin`, then in the checkout's `venv`, and on Windows in the
  checkout's `venv\Scripts\hermes.exe` first. A pinned install in a virtual
  environment of your own is
  `python3 -m venv ~/.local/lib/hermes-agent && git clone --depth 1 --branch v2026.9.24 https://github.com/NousResearch/hermes-agent ~/.local/lib/hermes-agent/src && ~/.local/lib/hermes-agent/bin/pip install -e "$HOME/.local/lib/hermes-agent/src[acp]" && ln -s ~/.local/lib/hermes-agent/bin/hermes ~/.local/bin/hermes`.
  `hermes acp --check` answers `Hermes ACP check OK`.
- Each account has its own `HERMES_HOME` (`~/.hermes`, or
  `%LOCALAPPDATA%\hermes` on Windows, for the default account). It holds the
  model and provider (`config.yaml`), keys (`.env`), sessions (`state.db`) and
  memories. An account reads `ok` once `config.yaml` exists, which `hermes`
  does not write on its own. Login runs `hermes model` in a terminal, Hermes'
  own picker for a provider and model. `skills` and `SOUL.md` are shared from
  the user's own home. The profile unsets `OPENAI_API_KEY`, `OPENAI_BASE_URL`,
  `OPENROUTER_API_KEY` and `OPENROUTER_BASE_URL`, which Hermes reads ahead of an
  account's own `.env`, plus `HERMES_SESSION_ID` and `HERMES_TUI_GATEWAY_URL`,
  which would tie the process to another Hermes.
- A local model: start the server with a window of at least 64K tokens, since
  Hermes refuses a model under that, for example
  `llama-server -m qwen2.5-0.5b-instruct-q4_k_m.gguf --alias qwen2.5-0.5b -c 65536 -fa on -ctk q8_0 -ctv q8_0 --host 127.0.0.1 --port 8089`.
  Then pick "Custom endpoint" in `hermes model`, or write the account's
  `config.yaml`:

  ```yaml
  model:
    provider: custom
    default: qwen2.5-0.5b
    base_url: http://127.0.0.1:8089/v1
    context_length: 65536
  ```

  No key is needed for a local server.
- Models: the descriptor carries `default`, Hermes' configured model. The probe
  reads `models.availableModels` from `session/new`, ids `provider:model`
  (`custom:qwen2.5-0.5b`). Hermes 0.21.5 answers no config options, so the
  model goes out as `session/set_model` with no effort; Hermes answers -32603
  while a turn runs and -32602 for a model it does not have. A refused switch,
  including a return to the configured default, stops the turn before its
  prompt. Switching can take seconds, since Hermes rebuilds its agent.
- Modes: `default` asks before edits and dangerous commands, `accept_edits`
  allows edits inside the workspace and `dont_ask` allows edits outside
  sensitive paths. `acceptEdits` and `dontAsk` map to those two, the others to
  `default`, where every request reaches Boite as a permission card answered
  with Hermes' `allow_once` or `deny`. There is no plan mode. An unanswered
  request is denied by Hermes after its own `approvals.timeout`, 300 seconds by
  default.
- Resume: `session/load` replays the history before it answers, which the
  driver drops. For a session it no longer has, Hermes answers an empty result
  instead of an error, and a prompt on that id stops with `refusal`; the `hermes`
  quirk reads a load answer without `modes` as gone, and the turn runs again on
  a new session carrying the conversation.
- Images go as ACP image blocks; `initialize` advertises them.
- Hermes' own `/` commands reach Boite as `available_commands_update`. A prompt
  sent while Hermes runs a turn is queued by Hermes for the next one; Boite
  does not send one.
- Hermes 1.1.0 runs its turns and commands in one gateway per `HERMES_HOME`.
  The first `hermes acp` starts it, and it ends after ten idle minutes. It keeps
  the environment of that conversation, so `boite` in the shell of another one
  speaks for the first. A gateway that is ended in the middle of a turn has
  Hermes refuse every later prompt of that session until `/discard <id>`. The
  Rust core therefore never ends it with a conversation (`SHARED` in
  `crates/host/src/os/unix/family.rs` and `os/windows/group.rs`). On Windows
  only a `hermes acp` that does not end by itself takes it along, in its job,
  and so does the end of the core.
- Live test: `BOITE_E2E_HERMES=1 HERMES_E2E_BASE_URL=http://127.0.0.1:8089/v1 HERMES_E2E_MODEL=qwen2.5-0.5b bun test test/hermes.live.test.ts`
  in `packages/core`. It refuses a non-loopback URL, so no turn leaves the
  machine.

### Mistral Vibe

Mistral Vibe speaks ACP through `vibe-acp` on stdio, a binary the
`mistral-vibe` Python package installs beside `vibe`. Read against Vibe 3.1.2.

- Install: `uv tool install mistral-vibe` (Python 3.12 or 3.13; its `rpds-py`
  does not build on 3.15 yet). The descriptor looks on PATH, then in
  `~/.local/bin`. No managed install: the release archives are PyInstaller
  folders of several hundred files.
- `VIBE_HOME` moves the whole configuration. Vibe keeps an API key in the
  system keyring when it can, else in `$VIBE_HOME/.env`. The profile sets
  `VIBE_TEST_DISABLE_KEYRING=1` on every account, the default one included, so
  the key always lands in `.env`: one keyring entry would be shared by every
  isolated account, and a key kept only there is invisible to the session
  check. A key stored in the keyring by the user's own `vibe` needs one
  sign-in from Providers.
- `MISTRAL_API_KEY` is unset at spawn, so the account's `.env` decides which
  key a turn runs on.
- Login runs `vibe-acp --setup` in a terminal: it opens Mistral AI Studio in
  the browser, or takes a key from `chat.mistral.ai/code/extensions`.
- Models come from `config.toml` and reach the probe as the `model` config
  option; effort is the `thinking` option, `off` or `high`. A proxy is a
  `[[providers]]` entry there; keep its `backend` on `mistral` for a Mistral
  model, since `generic` sends the reasoning back as message text.
- Modes: `ask` is Boite's `default`, `accept-edits` is `acceptEdits`,
  `auto-approve` is `bypassPermissions`, `yolo` and `dontAsk`. There is no plan
  mode. Vibe opens in `accept-edits`, so a thread on `default` moves it to `ask`.
- `hooks.toml` is shared but not listed as a hook source: its format is Vibe's
  own.
- Live test: `BOITE_E2E_VIBE=1 bun test test/vibe.live.test.ts` in
  `packages/core`, on the default account (`VIBE_HOME`, else `~/.vibe`). It
  spends tokens.
