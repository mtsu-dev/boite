# Network flows

Every connection Boite opens beyond the machine it runs on, when it fires, what
it sends, how a user turns it off and the [admin policy](enterprise.md) key that
blocks it. Inventory taken from `origin/main` at `1654f1b0` (2026-10-28) over
the core, the UI, the desktop shell, the CLI and plugins.

Not listed: what an agent CLI sends to its model provider during a turn (choose
the agents with `providers.allow` or `providers.deny`), build and CI scripts,
the Android apps, and loopback-only traffic (local gateways, the speech server,
the OpenCode server, protected bridges, health checks).

| # | Flow | Destination | When | Data sent | Default | User switch | Policy key |
|---|---|---|---|---|---|---|---|
| 1 | Usage analytics | The analytics relay (`DEFAULT_TELEMETRY_URL` in `packages/core/src/telemetry.ts`), which forwards to the analytics store | Queue flushed every 5 min, a daily ping, product events | Install UUID (hashed by the relay in basic mode), event, time, app and OS version, arch, provider, outcome, durations; enhanced adds model, effort, permission mode, rounded token counts. The relay sees the IP | Nothing until the owner picks; then the pick, in published builds only | Settings > General > Privacy and analytics: Off; `BOITE_TELEMETRY_URL=""` | `analytics` |
| 2 | Analytics consent receipt | Same relay, `POST /consent` | The user picks Basic or Enhanced in the analytics card or Settings | Mode, receipt UUID, IP | On an explicit choice | `BOITE_TELEMETRY_URL=""` | `analytics` |
| 3 | Analytics deletion and export | Same relay, `POST /forget`, `POST /export` | Leaving enhanced mode (retried until accepted), Export | Enhanced install UUID | After enhanced was on | None: it is the deletion path | `analytics` (`off` holds a pending deletion until the key allows it) |
| 4 | Desktop app update check | Channel index on `raw.githubusercontent.com`, GitHub releases API and release assets of the app's repository | 8 s after the window opens, every 6 h, on focus after 15 min, Check for updates | GET, index ETag, user agent, IP | On, desktop app only | None | `updates.app: "off"` |
| 5 | Desktop app update download | GitHub release assets | Update click; by itself when automatic installs are on | GET, IP | On click; automatic off | `autoInstallUpdates` | `updates.app` (`off` refuses it, `check` locks automatic installs off) |
| 6 | Server core update check | Channel index on `raw.githubusercontent.com` (the desktop's), GitHub releases API and the release's `latest.json` | Standalone Linux server: 8 s after start, every 6 h, when an owner connects after 15 min | GET, IP | On for a standalone server | None | `updates.server: "off"` |
| 7 | Server core update download | GitHub release asset | Update click on the server's row | GET, IP | No | Do not click | `updates.server: "off"` |
| 8 | Agent version check (npm) | `registry.npmjs.org/<package>/latest` | 10 min after start, every 6 h, Check for updates | Package name, IP | On for each enabled agent | Turn the agent off | `updates.agents: "off"`; a provider the policy blocks is never checked |
| 9 | Agent version check (vendor manifest) | `downloads.claude.ai` release manifest | As row 8, for a Claude Boite installed | GET, IP | On | Turn Claude off | `updates.agents: "off"` |
| 10 | Agent version check run by the agent | The agent vendor, through the agent's own updater | As row 8 | What that updater sends | On while that agent is enabled | Turn the agent off | `updates.agents: "off"` |
| 11 | Agent update | The vendor's updater, `registry.npmjs.org` (npm's install, or the agent's platform package for a copy no installer owns), or the hosts of row 12 | Update click; by itself when automatic updates are on | Package and version, IP | On click; automatic off | `autoUpdateHarnesses` | `updates.agents` (`off` refuses it, `check` locks automatic updates off) |
| 12 | Agent managed install | `downloads.claude.ai`, GitHub releases of Codex and OpenCode, `dl.google.com`, `lookaside.facebook.com` | Install click | GET with range resume, IP | No | Do not click | `providers.allow` / `providers.deny` for a blocked provider; user-initiated for an allowed one |
| 13 | Claude quota read | `api.anthropic.com/api/oauth/usage` | Limits page, sidebar bars (60 s cache), limit auto-resume | The account's OAuth token | On per account | Per-account quota switch | `quotaReads: false` |
| 14 | Claude quota reset | `api.anthropic.com` usage and reset endpoints | Reset click on Limits | OAuth token, organization id | No | Do not click | `quotaReads: false` |
| 15 | Codex quota read and reset | OpenAI, through a `codex app-server` Boite starts | As rows 13 and 14 | The account's credentials, used by the CLI | On per account | Per-account quota switch | `quotaReads: false` |
| 16 | Antigravity quota read | `oauth2.googleapis.com`, `cloudcode-pa.googleapis.com` and its daily host | As row 13 | OAuth client and refresh token, access token, project id | On per account | Per-account quota switch | `quotaReads: false` |
| 17 | Grok quota read and token renewal | `auth.x.ai`, `cli-chat-proxy.grok.com` | As row 13 | Refresh token, client id, access token | On per account | Per-account quota switch | `quotaReads: false` |
| 18 | OpenCode Go quota read | `opencode.ai/zen/go/v1/usage` | As row 13 | OpenCode Go API key | On per account | Per-account quota switch | `quotaReads: false` |
| 19 | Subscription gateway | The gateway URL the user saved | Model discovery, Limits, gateway checks while it is on | Gateway key, model and quota requests | No | Gateway switch off | `gateway: false`, or `gateway.allowedBaseUrls` |
| 19a | DeepSeek Harness | Saved Douane URL, `POST /v1/chat/completions` | Turns, summaries, titles and side questions | Gateway key, thread session ID, prompts, tools and current images | No | Gateway switch off | `gateway: false`, or `gateway.allowedBaseUrls` |
| 20 | Credential move to a gateway | The saved gateway, `POST /admin/api/accounts/import` | The user confirms Move | The selected accounts' credential files and API keys | No | Do not use | `gateway: false` |
| 21 | Recommended plugin update check | GitHub repositories of the recommended plugins (`git fetch --depth 1`) | 1 min after start, every 6 h, opening Settings > Plugins, before install | Git request, IP | On once one is installed; Settings > Plugins always checks | Uninstall the plugin | `plugins.recommended: false` |
| 22 | Plugin install from a URL | The https Git repository the user pastes | Add from URL | Git fetch | No | Do not use | `plugins.install: false` |
| 23 | Plugin artifact download | Release assets the plugin's manifest names | Install, Update, Reinstall | GET, IP | No | Do not click | `plugins.install: false` |
| 24 | A plugin's own traffic | Whatever the plugin reaches | While an installed plugin runs | What the plugin sends | Runs after install | Stop it, Start with Boite off, uninstall | None: the plugin is a program the user installed; `plugins.install: false` keeps new ones out |
| 25 | Cloud dictation | `api.groq.com`, `openrouter.ai` transcription endpoints | Each dictation with the API engine, or the fallback | Audio, language, the API key | No | Settings > Voice: Local, fallback off | `dictation: "local"` or `"off"` |
| 26 | Local dictation download | `huggingface.co`, `registry.npmjs.org`, whisper.cpp GitHub releases | Set up dictation, pick a new model | GET, IP | No | Do not set up | `dictation: "off"`; user-initiated under `local` |
| 27 | Custom dictation model | The Hugging Face URL the user gives | Add a model from a link | GET | No | Do not use | `dictation: "off"` |
| 28 | Web Push | The browser vendor's push service (`fcm.googleapis.com`, `*.push.apple.com`, `updates.push.services.mozilla.com`, `*.notify.windows.com`) | Each notification for a device that enabled them | Encrypted title, body, thread and kind; VAPID signature | No | Disable on the device | `network.push: false` |
| 29 | Issue report | GitHub, through the user's `gh`, or a prefilled issue page | Report an issue click | Anonymized title, description and logs, the user's GitHub identity | No | Do not click; untick logs | `issueReports: false` |
| 30 | Pull request discovery, watch and done question | GitHub, through the user's `gh` | Sidebar discovery, linked PR panel, `boite pr watch`, merged-PR sweep | Repository, branch, PR URLs, the user's `gh` token | On when `gh` is signed in | Per-project Ask to finish after merge switch | `pullRequests: false` |
| 31 | Brain sync | The brain checkout's Git remote | Synchronize click; automatic pull when set | Git fetch; a push of local brain commits on manual sync | No | Automatic pull off; Disconnect | None: user-initiated, to a remote the user configured, off by default |
| 32 | Agent browser | Any site the agent or the user opens; a search page for text typed in its address bar | `boite browser` commands, panel navigation | Page traffic with the profile's cookies | On | None | `agentBrowser: false`; `agentBrowser.searchUrl` sets the search page |
| 33 | Agent-made HTML previews | Any URL the page references | A client opens an artboard, preview or `boite view` page | Client IP, referrer, what the page's script sends | On | None | `previews.remoteResources: false` |
| 34 | Group machine-to-machine requests | Other members' public URL, MagicDNS name, tailnet or LAN address | While in a group | Signed and sealed requests | No | Leave the group, `groupBots` off, `BOITE_TAILNET=0` | `network.groups: false` |
| 35 | Group relay socket | A member reached through another | A client reaching a member it cannot dial | Signed hello, relayed frames | No | Leave the group | `network.groups: false` |
| 36 | Tailnet name lookup | `100.100.100.100`, the local Tailscale resolver | Computing group addresses | PTR query for the machine's tailnet IP | On when Tailscale is up | `BOITE_TAILNET=0` | None: answered by the Tailscale daemon on the machine |
| 37 | Clients to connected machines | The local core or machine URLs the user added | While connected | RPC, attachment downloads | Local core only | Remove the machine | None: user-initiated, to machines the user added |
| 38 | Contacts: Tailscale API | `api.tailscale.com/api/v2` | Invite, join, Contacts page, the origin a host tells its guests on each sync (60 s cache) | Tailscale API key, tailnet IP, device id | No: needs a stored key and Contacts on | Remove the key, or turn Contacts off | `network.contacts: false` |
| 39 | Contact join and link | The inviter's tailnet name, Funnel address or explicitly invited private LAN address | Pasting a link, kept links, contact requests | Core id, keys, machine name, one-time token, then sealed requests | No: Contacts start off | Turn Contacts off, or remove the contact | `network.contacts: false` or, for private LAN connections, `network.lan: false` |
| 39b | Local contact listener | Private IPv4 interfaces on the inviter's computer | A local invitation is open or a local guest is linked | Contact join, link and sealed messages only on a dedicated listener | No | Cancel unused invitations and remove local contacts, or turn Contacts off | `network.lan: false` or `network.contacts: false` |
| 40 | Contact routes on Tailscale Funnel | The public internet, through Funnel on port 8443 | An "Elsewhere" invitation | Exposes `/contacts/*` publicly | No | Cancel invitations | `network.contacts: false` (refused; routes kept from before close at startup) |
| 41 | Funnel reachability check | The name servers of `ts.net` (DNS, UDP 53), else `dns.google`, `cloudflare-dns.com`, then the machine's own Funnel address | After an "Elsewhere" invitation and at start while routes are up, first delay 50 ms, doubling to 5 s, then every 30 s after 5 minutes | Funnel host name, an empty join request | No | As row 40 | `network.contacts: false` |
| 41b | Funnel name lookup, guest side | The name servers of `ts.net` (DNS, UDP 53) | A join, a link dial or a contact request whose `ts.net` name the system resolver does not know | The inviter's Funnel host name | No | Remove the contact | `network.contacts: false` |
| 42 | Tailscale Serve | Tailscale HTTPS on 443 and its certificate | Tailscale switch, `boite-core tailscale on` | Runs `tailscale serve` | No | Switch off | `network.tailscaleServe: false` |
| 43 | Agent sign-in | The agent vendor's login, run by the CLI | Connect click on Providers | The vendor's OAuth, handled by the CLI | No | Do not click | `providers.allow` / `providers.deny` for a blocked provider; user-initiated for an allowed one |
| 44 | External links | Docs, Tailscale admin, release notes, runtime downloads, in the system browser | A click | A normal browser request | No | Do not click | None: opened by the user in the system browser, outside Boite |
| 45 | agent-desktop download | `registry.npmjs.org`, the pinned `agent-desktop` release | A conversation's first virtual desktop or `boite desktop` command on a core without it | GET, IP | On; on Linux, with the desktop tools | None | `agentDesktop: false` |
| 46 | Worktree default branch lookup | The selected Git remote of the project | Making a worktree that starts from the project's default branch | Git HEAD lookup and, if the commit is missing, a fetch using the repository's Git configuration | Only for repositories with a remote | Use a project without a remote to work locally | None: initiated by creating a worktree in a project with a configured remote |
| 47 | Model prices | `models.dev/api.json` | The first price lookup when the cached rates are missing or a day old; a lookup of an unknown model, at most once an hour and once per model; an hour after a failure | GET with the user agent `boite` and the stored ETag, IP | On | None | `modelPrices: false` |
| 48 | Boite-managed MCP servers | The configured HTTP endpoint or the destinations opened by a configured stdio server | A connection test or an enabled server's first handshake, then tool requests | MCP messages and configured credentials; stdio launchers such as `npx` can download packages | No, install a server first | Disable or remove it in MCP Servers | `mcp: false` |
| 48b | MCP server sign-in | The server's protected resource metadata and its authorization server's metadata, registration, token and revocation endpoints; a listener on `127.0.0.1` for the browser's return | Connect on a server that signs in; token renewal while it is used; Disconnect, removal or a new URL | An unauthenticated `initialize`, Boite's registration (name, redirect address), the code and PKCE verifier, refresh and access tokens, the client ID and secret the owner gave | No: Connect is a click | Disconnect or remove the server | `mcp: false` (no sign-in, renewal or revocation goes out) |
| 49 | Anonymized log download | The core selected in desktop Diagnostics, directly or through a group relay | Export anonymized logs | Short-lived file ticket; the core returns its anonymized report | No | Do not click | The export requires owner access; the connection follows the core's network policy |
| 50 | Discord rich presence | The chat apps on this computer (Discord, Vesktop and other arRPC clients, a bridge to Fluxer), through local sockets `discord-ipc-N`; each publishes it to its own service; Discord fetches a Release's logo from its CDN and a Nightly's or Dev's from raw.githubusercontent.com through its media proxy | While this computer's `discordPresence` setting is on and the desktop app runs | Discord application id, `Playing Boite` with the build's name, the number of agents and sub agents at work, the tokens burned today, the start time; project names only when Show project names is on | No: off by default, in every build since 2026-12-03 | Settings > General > Discord rich presence: Show in Discord off | None yet |
| 51 | Announcements | `raw.githubusercontent.com/mtsu-dev/boite/announcements/announcements.json`, or `BOITE_ANNOUNCEMENTS_URL` | A client's first `announcements.list`, then at most every 6 h while a client that asked stays connected; nothing at startup | GET, IP | On | None | `updates.app: "off"` or `updates.server: "off"` |
| 51b | Translate a version note | The [title model](titles.md#which-model-writes-it) through its agent CLI | Translate in Activity or History, on a cache miss | English headings and changes, target language | No | Leave the note in English | `providers.allow` and `providers.deny` |
| 52 | Mail trigger | `gmailmcp.googleapis.com/mcp/v1` (`search_threads`, `get_message`) through the Gmail server of MCP Servers, with its sign-in as row 48b: `accounts.google.com` (page in the user's browser), `oauth2.googleapis.com` (token, renewal, revocation) | Connect on a Mail trigger or a mochi's access card signs the Gmail server in; then every 15 s per connected mailbox an enabled Mail trigger of an active mochi reads, even with the server off for conversations | The user's own OAuth client ID and secret, the code and PKCE verifier, refresh and access tokens, the `gmail.readonly` scope alone; Gmail searches and message ids; reads only, no mail is sent or changed | No: Connect is a click, and a mochi's setup waits for the owner's Go and sign-in | Disconnect on the trigger stops the reads; Disconnect on the Gmail server in MCP Servers revokes | `mailTriggers: false` or `mcp: false` (no sign-in, read or renewal goes out) |
| 53 | Figma import | `api.figma.com/v1/files/` | A Design URL import | File key, optional node ID and Figma API token | No | Import a local file | `previews.remoteResources: false` |
| 54 | Dexter pointer | The Dexter-1 server the owner set in `dexterPointerUrl` (`ws://` or `wss://`), usually one the owner runs on a GPU machine of the LAN or tailnet | Each `boite desktop point` while the Dev experiment `dexter-pointer` is on; nothing at startup | The server key as a bearer header, JPEG frames of the conversation's private Linux desktop with its cursor (about 30 a second), pointer state, the instruction text | No: the experiment is off and Dev builds only | The experiment switch off, or clear the address | `agentDesktop: false` |
| 55 | Panel app source | One approved public HTTPS URL per grant | Core GET on approval or restart and every minute while enabled | Host IP and approved path, no credentials, cookies, query or redirects | No, requires the machine switch and owner approval | Revoke the source, delete the app or turn off Panel apps | `previews.remoteResources: false` |

## Flows with no user switch

Each one is either blocked by a policy key or started by the user:

- Rows 4 and 6, the app and server update checks: `updates.app`, `updates.server`.
- Row 51, the announcements file: `updates.app` or `updates.server` set to `off`.
- Row 8, agent version checks: `updates.agents`.
- Row 21, recommended plugin checks, including on opening Settings > Plugins: `plugins.recommended`.
- Row 30, pull request discovery and watch: `pullRequests`.
- Row 32, the agent browser: `agentBrowser`.
- Row 45, the agent-desktop download: `agentDesktop`.
- Row 46, model prices for the usage page: `modelPrices`.
- Rows 33 and 53, remote preview resources and Figma imports: `previews.remoteResources`.
- Rows 5, 7, 20, 22, 23, 26, 27 and 29, downloads, installs, credential moves
  and reports the user clicks: blocked by `updates.app`, `updates.server`,
  `gateway`, `plugins.install`, `dictation` and `issueReports`.
- Rows 12 and 43, agent installs and sign-ins: blocked for a provider outside
  `providers.allow` or in `providers.deny`; for an allowed provider they run
  only on the user's click, since choosing the agent is the administrator's
  decision and installing it is the user's.
- Rows 31, 37, 44, 46 and 49: user-initiated toward a destination the user chose, as
  the table says.
- Row 50, the Discord rich presence: off by default, in every build since it
  left the experiments on 2026-12-03, with its own switch in Settings >
  General. Boite itself only writes to local sockets; no policy key blocks it
  yet.
