# Admin policy

An administrator can lock what Boite does on a machine with one JSON file.
Every key is optional. A key that is absent leaves the choice to the user, and
a machine without the file behaves exactly as before. The core enforces the
file: a client, the `boite` CLI or an agent asking for something a key forbids
gets a refusal that names the key and the file. Every outbound connection and
the key that governs it are listed in [network](network.md).

## Where the file goes

| Platform | Path |
|---|---|
| Linux | `/etc/boite/policy.json` |
| macOS | `/Library/Application Support/Boite/policy.json` |
| Windows | `%ProgramData%\Boite\policy.json` |

Only when no file exists at that path does the core read the file named by the
`BOITE_POLICY_FILE` environment variable. This suits a container or a server
whose administrator cannot write to the system location. A user who can set
environment variables can also point it elsewhere, so a machine-wide policy
belongs at the system path, writable only by administrators. On Windows,
`C:\ProgramData\Boite\policy.json` still counts when the `ProgramData` variable
points elsewhere, and a location that cannot be checked is read anyway, so the
read fails closed instead of falling back to the variable.

The core reads the file each time a rule is asked for, so an edit counts at once.
The system tells the core that the file changed, and a tenth of a second later
the rest follows (within 5 minutes on a disk that tells nothing, or at the next
client read of the policy): settings it locks change, providers it blocks show as off, addresses of the network
and Tailscale Funnel routes it forbids close, and clients receive `policy.changed`
(`crates/core/src/policy/mod.rs`). In the TypeScript core `network.lan` and those
routes wait for a restart. The owner's
own `contacts` setting ([contacts](contacts.md#the-owners-switch)) refuses the
same calls without the policy. Local contact links and their extra listener follow
`network.lan` immediately, including on a standalone core. Group LAN listeners
also follow it at the next group check (15 seconds at most).

Windows registry policies are not read yet; the file is the only source.

## Keys

| Key | Values | Effect |
|---|---|---|
| `analytics` | `"off"`, `"basic"` | `off` sends nothing to the analytics relay, consent receipts, deletions and exports included. `basic` allows Off or Basic and refuses Enhanced. |
| `updates.app` | `"off"`, `"check"`, `"auto"` | Desktop app updates. `off` stops checks, downloads and installs, including installs of payloads already downloaded. `check` lets the user see and install an update but turns off automatic installs. `auto` turns automatic installs on. |
| `updates.server` | `"off"`, `"check"`, `"auto"` | Updates of a standalone server core. `off` stops the release check and the install. `check` and `auto` both allow the check and a manual install. A server moved off Nightly without consent installs the Release by itself, unless the value is `check` ([update channel](server.md#update-channel)). |
| `updates.agents` | `"off"`, `"check"`, `"auto"` | Agent CLI updates. `off` stops version checks and updates. `check` turns automatic updates off; `auto` turns them on. |
| `providers.allow` | array of provider ids | Only these providers may run. Every other one is off and cannot be turned on, installed, probed or signed in. |
| `providers.deny` | array of provider ids | These providers are off, as above. |
| `gateway` | `false`, or `{ "allowedBaseUrls": [...] }` | `false` turns any subscription gateway off and refuses configuring one, its key, its quotas and credential moves. With `allowedBaseUrls`, only a gateway whose address starts with one of these URLs (on a path boundary) may be used. DeepSeek Harness has no direct API fallback when this disables Douane. |
| `quotaReads` | `false` | No quota read sends an account's token to its provider. Limits rows read "disabled" with the reason; quota resets are refused. |
| `plugins.install` | `false` | No plugin install, reinstall or update, from the catalog or from a Git URL. Installed plugins keep running. |
| `plugins.recommended` | `false` | The recommended plugins' Git sources are never fetched for update checks. |
| `issueReports` | `false` | Report an issue is refused; nothing goes to GitHub. The owner can still export anonymized logs from the selected core. |
| `dictation` | `"local"`, `"off"` | `local` refuses cloud transcription engines and the cloud fallback. `off` refuses dictation and its downloads. |
| `previews.remoteResources` | `false` | Figma URL imports and HTTPS reads by panel apps are disabled. Design artboards, HTML previews and views may load only their own files. A content security policy blocks remote scripts, images, styles, fonts and requests. |
| `agentBrowser` | `false`, or `{ "searchUrl": "https://...{query}..." }` | `false` refuses every agent browser command, from an agent, the CLI or the panel. `searchUrl` is the address used for text typed in the browser's address bar that is not a URL; it must be https and contain `{query}`. |
| `mcp` | `false` | Blocks tests and revokes access to [Boite-managed MCP servers](mcp.md). No OAuth sign-in starts, and no token renewal or revocation goes out. It applies to the registry, not a provider's own configuration. |
| `agentDesktop` | `false` | Refuses the agents' [virtual desktop](desktop.md): starting one, running a program on it and the agent-desktop download, and `boite desktop point`, so no frame goes to a [Dexter server](desktop.md#dexter-pointer) (row 54 of [network flows](network.md)); a play under way stops with its buttons released. Its status and stop stay open. |
| `network.lan` | `false` | The core listens on loopback only, whatever the setting or `--lan`/`--host` say, and group and contact listeners stay off private LAN addresses. Local contact links close. Neither side can start a local connection or change a contact to a private LAN address. An explicit loopback `--host` is kept. |
| `network.tailscaleServe` | `false` | Serving the core over Tailscale HTTPS is refused. |
| `network.groups` | `false` | Creating, joining and inviting to groups is refused, group exchanges with other machines stop, the extra tailnet and LAN listeners close, no build comes from another machine or goes to one (`groupBuilds`), and the group settings are off. Adding a device of the user's own (the pairing link of Settings > Devices) stays available. |
| `network.contacts` | `false` | Contact joins, invitations, direct messages, exchanges over kept links, contact relays through groups and the Tailscale API are refused. Kept links are not dialed, and Funnel routes close at startup. |
| `network.push` | `false` | Web Push subscriptions are refused and nothing is sent to subscriptions kept from before. |
| `pullRequests` | `false` | Boite runs no `gh` command: pull request discovery, linking, watching and the merged-PR question stop. |
| `modelPrices` | `false` | The core never fetches public model prices from models.dev. The usage page prices with the rates the core already has: the last fetched table, else the one shipped with the build. |
| `mailTriggers` | `false` | No mailbox is connected and none is read: a mochi's Mail trigger plan, client hand-over and access card, and the owner's Connect, are refused, and the Mail trigger reads stop. Connected mailboxes and their mails wait for the key to lift. Mail triggers read through the Gmail server of MCP Servers, so `mcp: false` closes them the same way, and also stops that server's sign-in, renewals and revocations. The Gmail server itself stays under the `mcp` key. |
| `mochiRemoteAccess` | `false` | No outside agent reaches a mochi: the remote access route (`/mcp/mochi/<id>`) answers 404, no notice goes out, and adding, editing, testing or rotating the token of an access is refused naming the key, as is `boite mochi notice`. Existing accesses wait for the key to lift; removing one stays allowed. |

`true` on a boolean key, or a missing key, leaves the choice to the user. A
setting a key locks reads back with the locked value, and an attempt to change
it is refused. The user's own stored choice is kept: removing the key brings it
back.

## Examples

Cloud agents allowed, nothing sent to the project:

```json
{
  "analytics": "off",
  "issueReports": false,
  "plugins": { "recommended": false },
  "updates": { "app": "check", "server": "check", "agents": "check" }
}
```

Local models only, nothing leaves the machine but what the user opens:

```json
{
  "analytics": "off",
  "updates": { "app": "off", "server": "off", "agents": "off" },
  "providers": { "allow": ["opencode"] },
  "gateway": false,
  "quotaReads": false,
  "plugins": { "install": false, "recommended": false },
  "issueReports": false,
  "dictation": "local",
  "previews": { "remoteResources": false },
  "agentBrowser": false,
  "agentDesktop": false,
  "network": { "lan": false, "tailscaleServe": false, "groups": false, "contacts": false, "push": false },
  "pullRequests": false,
  "mailTriggers": false,
  "mochiRemoteAccess": false
}
```

The provider listed must be configured for a local model server; the policy
does not inspect where an allowed agent sends its own model traffic.

## A bad file

A bad file never stops the core.

- A file that is not valid JSON, is not a JSON object, cannot be read or is
  larger than 256 KB fails closed: every key takes its strictest value, until
  the file is fixed. That is the "local models only" example with
  `providers.allow` empty, so no provider is allowed at all.
- In a file that parses, a key with a bad value takes that key's strictest
  value, an unknown key is ignored, and every other key applies.

Each problem names the file, the field and the value expected, for example
`/etc/boite/policy.json: dictation is "cloud"; expected "local" or "off"`. It is
logged with source `policy` and returned to clients in `policy.get`.

## What clients see

`policy.get` returns the file path, whether it exists, the parsed values, the
locked keys, the problems and whether the file failed closed. The core pushes
the same state as `policy.changed` when the file changes. Paired devices may
read it, so a phone shows which controls are locked and why. A refusal is an
RPC error with code `Refused` and `data: { policy, file }`; a provider the
policy blocks carries the same `policy` object in its summary.

The app draws each control a key locks disabled, with a lock that opens the
key and the file that hold it. Settings > General lists the active keys under
"Managed by your organization", and a banner above every settings page lists
the problems while the file has any. A provider the policy blocks shows as
turned off by the organization, with no switch to turn it back on. The agent
browser's address bar searches at `agentBrowser.searchUrl`. Pull request links
and watches have no control in the app: the `boite` CLI meets the refusal.

The in-memory client takes the same three states for development:
`?fake=1&policy=managed` locks every key a control shows,
`?fake=1&policy=broken` adds problems, and `?fake=1&policy=closed` stands for a
file that does not parse. Its gate lists the core's gated methods one for one,
which `packages/ui/src/lib/fake-client/policy.test.ts` checks.

The desktop shell reads the same file for `updates.app` before it checks for
or downloads an app update.

The core's fetch of the team's [announcements](announcements.md) reaches the
same host as the update checks: `updates.app` or `updates.server` set to `off`
stops it, and the list carries the refusal instead.

Installed release notes work offline. Translate sends an uncached note to
the title model through a provider permitted by `providers.allow` and
`providers.deny`. Update policy does not control this user request.
