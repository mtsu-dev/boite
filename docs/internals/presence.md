# Discord rich presence

The `discord-presence` experiment, tagged `nightly`, shows "Playing Boite"
in the profile of the chat apps open on the computer that runs the desktop
app. The app builds the words, always in English, and the core sends them over
Discord's local IPC protocol to every chat app listening there. User guide:
[experiments](../experiments.md#discord-rich-presence).

## Pieces

| Piece | File | Role |
| --- | --- | --- |
| Contract | `packages/contracts/src/presence.ts` | `presence.set`, the `presence.status` event, the application id, the heading and logo of each build kind (`PRESENCE_BRANDS`), the link and Discord's limits |
| Protocol | `packages/core/src/presence/ipc.ts` | Frames, the socket list, one connection per chat app |
| Service | `packages/core/src/presence/service.ts` | One activity, every socket, pacing, rescans, clearing |
| RPC | `packages/core/src/presence/rpc.ts` | Registers `presence.set`, refuses it in a build without the experiment and from any connection but this machine's owner |
| Words | `packages/ui/src/lib/presence/activity.ts` | Active threads and the day's tokens to `details`, `state`, `startedAt` and `button` |
| Publisher | `packages/ui/src/lib/presence/publisher.svelte.ts` | Reads the day's tokens, sends the words to the local core when they change, clears them when the switch goes off |
| Settings | `packages/ui/src/components/presence/PresenceSettings.svelte` | The project-name switch, a preview card and the list of chat apps that show it |

The core enters through `packages/core/src/presence-entry.ts` and the UI
through `packages/ui/src/lib/presence-entry.svelte.ts`. Each one writes
`__BOITE_HAS_DISCORD_PRESENCE__` in full, so a Release bundle holds none of
these modules ([out of the build](experiments.md#out-of-the-build)).

## The protocol

A frame is a little-endian `int32` op, a little-endian `int32` length and that
many bytes of UTF-8 JSON. Ops: 0 handshake, 1 frame, 2 close, 3 ping, 4 pong.
The core opens the socket, sends `{ v: 1, client_id }`, and waits up to 5 s
for the `READY` dispatch, which names the account (`global_name`, else
`username`). Each update is a `SET_ACTIVITY` command with
`{ pid, activity }` and a nonce; a command without `activity` clears it. The
chat app answers each command with the same `cmd`: `evt: null` when it shows
the activity, `evt: "ERROR"` when it refuses it. A `Close` frame or a dropped
socket ends that chat app's connection and leaves the others alone. A frame over 64 KB closes the
connection.

Sockets are `discord-ipc-0` to `discord-ipc-9`:

- Windows: the named pipes `\\.\pipe\discord-ipc-N`.
- Linux and macOS: Unix sockets under `XDG_RUNTIME_DIR`, `TMPDIR`, `TMP`,
  `TEMP` and `/tmp`, and in the sandbox folders of the Flatpak and Snap
  packages of Discord, Canary, PTB, Vesktop, Equibop, Legcord and WebCord
  (`SANDBOXES` in `ipc.ts`). A path that does not exist is not dialled.

A chat app takes the first free number. Discord and a bridge for another app
listen side by side, so the core sends to every socket that answers, not
only the first. That is what makes one presence show in Discord and in a
second client at the same time.

## Clients

| Client | How it shows |
| --- | --- |
| Discord, Canary, PTB | Native IPC server |
| Vesktop, Equibop, Legcord, WebCord | arRPC, the same protocol; Linux sockets also in their Flatpak folders |
| Fluxer | No presence API yet. A community bridge that listens on `discord-ipc-N` and copies the activity to a Fluxer custom status shows it |
| Root | No presence or RPC API. Nothing shows until Root has one or a bridge exists |

arRPC answers `READY` with a placeholder user or none, so a target can have
`user: null`; Settings names it "a client without an account name".

## The service

- `presence.set(activity)` adopts the calling socket as owner. When that
  socket closes (the app quits or reloads), the presence is cleared.
- Each chat app gets at most one update every 4 s (`PRESENCE_PACE_MS`):
  Discord accepts five in 20 s. Updates inside the pause collapse into the
  last one, sent when the pause ends. An activity identical to the last sent
  is not sent again.
- While an activity is set, the sockets are looked for again every 15 s
  (`PRESENCE_SCAN_MS`): a chat app opened later shows it within that time.
- A chat app is listed in the status only once it answered the last
  activity without an error; one that refuses it stays connected but unlisted.
  `presence.status` goes to the owner when that list changes.
- A clear from any other socket leaves the presence as it is: a second
  window cannot take away the desktop app's.
- A clear sends an empty `SET_ACTIVITY`, then closes each socket with
  `end()`, so the clear frame is flushed before the close; a peer that keeps
  its side open is destroyed after 1 s.

The core adds the fixed parts: `type: 0` (Playing), the heading and logo of
its build kind (`buildKindOf(core.version)`, `PRESENCE_BRANDS`), and one
button to `https://mtsu.dev/projects/boite`, all under Discord application
`1575628367301058630`:

| Build | `name` and `large_text` | `large_image` |
| --- | --- | --- |
| Release | Boite | the art asset `boite` uploaded to the application |
| Nightly | boite (de nuit) | `icons-nightly/128x128@2x.png` on raw.githubusercontent.com |
| Dev | Boite Dev | `icons-dev/128x128@2x.png` on raw.githubusercontent.com |

Each name is the one the build's window title and tray show
([Desktop updates](updates.md)): a Nightly is boite (de nuit), in lowercase.

The two URLs point at commit `69fb0766` of `mtsu-dev/boite`, so moving the
icons in the repo cannot break them. Discord fetches an HTTPS `large_image`
through its media proxy; only the large image takes a URL. Discord's desktop
app shows the activity's `name` as the heading over the application's own
name; an arRPC client may keep the application's name, "Boite".

Discord shows the button to everyone but the account that sets it: on your
own profile there is none, and a friend sees it.
`presenceParamsProblem` refuses lines outside 2 to 128 characters, a button
label over 32, a `startedAt` that is not a positive integer in milliseconds,
and any unknown field.

`presence.set` is owner only, and refused from a connection that is not
loopback (`ctx.connection.remote !== false`): the chat apps' sockets are on
the machine that runs the core, so a phone or a group member could only set
someone else's presence. An activity is also refused from a loopback
connection whose hello did not name the client `shell`: a browser tab on the
same machine never replaces the desktop app's presence. A build without the experiment refuses an activity
with `experimentRefusal` and still accepts a clear.

## The words

`storeWork` counts on every connected machine what the rail counts there
(`work-counts.ts`): the agents are the conversations the Threads button
counts (`threadsWorkingIn`) plus each mochi at work that the rail's mochi
badge counts (`agentsWorkingIn`), one thread once, so a thread entrusted to a
mochi is one agent; the sub agents are the Threads button's second number
(`subagentsWorkingIn`). A mochi waiting on the user is left out, as a
conversation asking is. The publisher keeps every machine's agents snapshot
loaded while it shows (`followAgentDirectories`). It then leaves out private work. A thread below an incognito conversation is stored
like any thread, here or on the machine that runs it; the core marks every
one at any depth `incognitoParent` (`HIDDEN_THREADS` in `thread-rows.ts`:
parent rows, workflow steps, and the `incognito` a remote parent sent in
`delegation.start`). A child started by an older caller, which sends no
such flag, is treated as private. Only a row whose core says
`incognitoParent: false` counts: an older core sends no such field, and a
row it sent is still held for a moment after an upgrade, until the new
list arrives. No model, account or thread title is ever shown:

| Work | `details` | `state` |
| --- | --- | --- |
| None | Idle | the day's tokens |
| Names hidden | `2 agents - 3 sub agents` | `4.2M tokens burned today` |
| Names shown | `2 agents - 3 sub agents on boite +1` | `4.2M tokens burned today` |

The words are fixed English (`WORDS` in `activity.ts`) and the token count
uses English compact notation (`4.2M`), whatever language the app speaks:
every friend reads the profile, each in their own language. Only the
Settings around the preview card are translated.

A count of one is singular and a count of zero is left out (`3 sub agents`).
The project named is the one whose thread changed last. Lines over 128
characters are cut. The timer starts at the earliest active thread's
`runningSince` and holds while any agent works, so a finished thread does not
reset it; it is dropped when nothing works.

The day's tokens are `usage.history` over the local midnights of today
(`dayEdges(1)`), every token of every row, cache included, less its
`incognito` total, summed over the connected machines that answered. An open
incognito conversation and the threads below it, archived subagents and
those started from another machine included,
stay in the rows until it is erased; the core sums them in the same read, so
no list of threads on the client can miss one. A machine whose core does not
send `incognito` counts nothing. The publisher reads them again 1.5 s after
a conversation starts or ends or a machine connects, since a turn's usage is
recorded as it ends, and every minute, which also turns the day at
midnight. No answer from any machine: no `state` line. A day with no tokens
reads `0 tokens burned today`.

Project names are off by default, per device (`localStorage`
`boite.presence.projects`): a profile is seen by everyone on the friend list.

The publisher runs in the desktop shell only. It talks to the store whose
core this shell started (`localCore`, connection `ready`) and calls
`presence.set` only when the JSON of the activity changes. Turning the switch
off, or that core going away, sends `null` to the core that showed it. A
reconnect has a new socket: the old one's close already cleared it, and the
next pass sets it again.

## Network

Boite opens no connection off the machine for this: it writes to local
sockets. The chat app then publishes the status to its own service, and it
fetches the logo: a Release's from Discord's CDN by the asset key, a Nightly's or a Dev's from GitHub through Discord's media proxy; Boite itself fetches neither. Network flow row 50
lists it ([network](network.md)).

## Tests

- `packages/core/test/presence.test.ts`: fake chat apps on Unix sockets;
  broadcast to two, pacing, clear when the owner leaves, a late app, a `Close`
  frame, an app that refuses the activity, a clear from another socket, the
  socket list and the RPC refusals, a local browser tab included.
- `packages/ui/src/lib/presence/activity.test.ts`: the words.
- `packages/ui/src/lib/presence/publisher.test.ts`: the day's tokens.
- `tests/contract/presence.ts`: the same refusals and clear on the real core
  and the in-memory client.
- `packages/ui/src/components/ExperimentsPage.test.ts`: the preview under the
  switch, with a Nightly's heading and icon.

Not covered by an automated test: Windows named pipes, which Bun's
`node:net` reaches by path, and a real Discord client.
