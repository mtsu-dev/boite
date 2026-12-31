# Privacy

Boite stores conversations on your machines. Agents communicate with their
providers, and services you enable can make additional connections. Review
the table below before choosing what to share.

## What Boite sends over the network

To check the settings for a particular connection, find its destination
in the table. An administrator can [restrict network access](#the-admin-policy-file-for-organizations)
on a managed machine.

| Purpose | Destination | When | How to stop it |
| --- | --- | --- | --- |
| Usage analytics | Boite's analytics relay | Every 5 minutes, a daily ping | Settings, General, Privacy and analytics |
| App and server update checks | GitHub releases | After start, every 6 hours, Check for updates, Update on a server | Policy file only |
| News from Boite | A file on Boite's GitHub repository | When the app first shows the Activity button, then at most every 6 hours while it is open | Policy file only, with update checks |
| Agent version checks and updates | npm, the agent's vendor | After start, every 6 hours, Update | Turn the agent off, or policy `updates.agents: off` |
| Agent installs and sign-ins | The agent's vendor | When you press Install or Sign in | Do not press |
| Limits | Each provider's usage service, with the account's token | Limits page and sidebar bars | Quota monitoring off for the account |
| Subscription gateway | The gateway you saved | While it is on | Turn the gateway off |
| Model prices | `models.dev` | When Boite works out a cost, at most once a day | Policy `modelPrices: false` |
| Agent desktop tool, on Linux | `registry.npmjs.org` | Once, at an agent's first desktop of its own | Policy `agentDesktop: false` |
| Plugins | The plugin's Git repository and downloads, and GitHub once for Bun, which runs plugins that are a script | Install, update checks | Uninstall the plugin |
| MCP servers | Servers you add and their sign-in services | Setup, tests, tool calls and background sign-in renewal | Disconnect the account or remove the server |
| [Mail triggers](mail-trigger.md) | Gmail through the configured MCP server | While a connected mailbox has a Mail trigger | Disconnect the mailbox or remove the trigger |
| Cloud dictation | Groq or OpenRouter, with your key | Each dictation with the API engine | Settings, Voice: the Local engine, fallback off |
| Phone notifications | Your browser vendor's push service, or Google's for the Android app, encrypted | Each notification | Turn notifications off on the device |
| Issue reports | GitHub, through your `gh` or a prefilled issue page | When you report a problem | Do not report |
| Pull requests | GitHub, or the host in `GH_HOST`, through your `gh` | While `gh` is signed in | Policy file |
| Agent browser and previews | Any site the agent or you open | Agent browser commands, opening a preview | Policy file only |
| Machines, groups, contacts | Machines you added or joined, Tailscale | While connected | Remove the machine, leave the group |
| Discord rich presence | The Discord app on this computer, which shows it to your friends | While Show in Discord is on | Turn off Show in Discord |

A plugin you install is a program of its own and may reach any address.

## What stays on this device

A phone or computer connected as the owner or as a paired device keeps a copy
of the conversation list so it can draw projects, pinned conversations and
open groups while it connects. A browser that cannot encrypt its storage
keeps none. The list
remembers the last conversation you had open. The device also keeps the last
page of the 8 conversations you opened most recently on each machine.

The lists and pages each use up to 4 MiB on the device. Both are encrypted
with a key that stays in the browser or desktop app, and are scoped to the
machine and the credential used to connect. Incognito conversations and those
started under them stay out of the cache, and pages with a secret request are
excluded. Removing a
machine deletes its copies and their key. A revoked connection deletes the
copies made with it; another connection to the same machine keeps its own.

## Usage analytics

![Privacy and analytics before the owner has chosen what to share](images/privacy.png)

Boite can count how it is used, to know what to fix first. There are three
modes:

| Mode | What is sent |
| --- | --- |
| Off | Nothing, not even the choice of Off. |
| Anonymous counters | Active installations under a hashed random ID, and launches, conversations and turn outcomes under IDs that change every day. No profile. |
| Enhanced analytics | Also the public models you pick, reasoning level, speed, permission modes, durations and token volumes, under a stable random ID. Private models count as "other". |

Every event carries the app version, the system and its version, and the
processor type. Boite never sends prompts, answers, reasoning, tool arguments,
file contents, project names, paths, account details, error messages,
screenshots or recordings. The relay sees your IP address to find the
country, build the daily IDs and limit requests; it does not forward it.

On a new installation, Boite sends nothing until you choose. The question is
not part of the tour: after the tour, once an agent has answered and the
conversation in front of you has been quiet for a few seconds, a card titled
"Help improve Boite?" offers Counters only, Counters and models, or No
analytics. Closing that card keeps everything off and does not ask again on
this device; you can still pick in Settings. An update keeps the mode you
already had. Picking Anonymous counters or
Enhanced analytics counts that choice anonymously, without an installation ID.
Picking Off sends nothing, not even the choice.

### Turn analytics off

1. Open Settings, General, Privacy and analytics. On a phone, the card is at
   the foot of Settings, General.
2. Turn off Anonymous counters and Enhanced analytics.

Turning Enhanced analytics off also asks for its data to be deleted. Deletion
takes some time; until it is accepted, the page says it is pending and Retry
deletion sends it again. Export analytics data downloads your enhanced events
as JSON.

- A paired device or an agent cannot read or change these settings.
- A build you made yourself has no relay and says that nothing is sent.
- To turn off all analytics traffic on a machine, start Boite with the
  environment variable `BOITE_TELEMETRY_URL` set to an empty string.

## The admin policy file for organizations

An administrator can lock what Boite does on a machine with one JSON file. A
key that is absent leaves the choice to the user, and a machine without the
file behaves as usual.

| System | Path |
| --- | --- |
| Linux | `/etc/boite/policy.json` |
| macOS | `/Library/Application Support/Boite/policy.json` |
| Windows | `%ProgramData%\Boite\policy.json` |

Only when no file is at that path does Boite read the file named by the
`BOITE_POLICY_FILE` environment variable, which suits a container. A user who
can set environment variables can point it elsewhere, so a machine-wide policy
belongs at the system path, writable only by administrators.

This example turns analytics and issue reports off and keeps updates manual:

```json
{
  "analytics": "off",
  "issueReports": false,
  "plugins": { "recommended": false },
  "updates": { "app": "check", "server": "check", "agents": "check" }
}
```

Keys exist for analytics, app, server and agent updates, allowed and blocked
agents, the subscription gateway, quota reads, plugins, MCP servers, issue
reports, dictation, remote resources in previews, the agent browser, the agent
desktop, local network access, Tailscale, groups, contacts, push notifications and pull
requests. [Network flows](internals/network.md) maps each connection to its
key, and [admin policy](internals/enterprise.md) lists every value.

- Boite looks at the file every 3 seconds: an edit applies without a
  restart. Only `network.lan` needs one, and `network.contacts` needs one to
  open or close its Tailscale Funnel routes; contact links follow it at once.
- A locked control is drawn disabled with a lock that names the key and the
  file. Settings, General lists the locks under Managed by your organization,
  and a banner above every settings page lists problems in the file.
- A file that cannot be read or is not valid JSON locks every key to its
  strictest value, with no agent allowed, until it is fixed. A key with a bad
  value takes its strictest value; the others still apply.
- The policy does not inspect where an allowed agent sends its model traffic.

## Going further

- [Troubleshooting](troubleshooting.md): what an exported report contains.
- [Usage](usage.md): quota reads per account.
- [Voice](voice.md): local and cloud dictation.
- [Plugins](plugins.md) and [machines](machines.md): what they connect to.
- See the technical reference on [analytics](internals/analytics.md),
  [network flows](internals/network.md), [admin policy](internals/enterprise.md).
