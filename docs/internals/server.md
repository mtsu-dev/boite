# A core on a server

A headless core runs agents under its own user account, with that account's
logins and files. Desktop and phone clients connect through
[pairing](phone.md#adding-a-phone); they do not execute agents locally.

## Docker

The image includes the built UI, Bun, Node.js, Git, ripgrep and pinned Claude
Code, Codex, OpenCode and pi CLIs. It runs as UID 1000. Grok, Antigravity and
Muse Code are not preinstalled. Antigravity has a managed installer on Linux;
Grok and Muse Code have none there, so they need a custom image. The x64 image carries OpenCode's
baseline build only, which also runs on CPUs without AVX2. Agent
authentication is still required. No login is built into the image.

Release workflows publish `ghcr.io/mtsu-dev/boite/boite-server` for Linux x64 and ARM64.
Images built before the repository moved on 2026-10-26 stay at
`ghcr.io/beboite/boite/boite-server`, which gets no new tags. GHCR does not
redirect a moved package, so a Compose file that names it needs the new path.
Until the first image has been published, build it from this checkout:

```sh
docker build -t boite-server:local .
BOITE_IMAGE=boite-server:local docker compose up -d
```

For a published stable image, download [compose.yaml](../../compose.yaml) into an
empty directory, then:

```sh
docker compose pull
docker compose up -d
docker compose exec boite-server boite-server pair --owner
```

Open the printed one-time link. The default listener is
`http://127.0.0.1:7337` on the Docker host. Pairing links are credentials;
keep them out of logs and reports.

| Named volume | Container path | Contents |
| --- | --- | --- |
| `boite-data` | `/data` | Journal, accounts, settings and core token |
| `boite-home` | `/home/node` | Default CLI logins, sessions and user tools |
| `boite-workspace` | `/workspace` | Project repositories and worktrees |

Clone projects into `/workspace` or replace its volume with a bind mount.
Bind-mounted files must be writable by UID 1000. Paths entered in boite refer
to the container. Do not mount the Docker socket or the host's complete home.

The container has no CPU cap and a 4 GB memory cap by default. Set `BOITE_CPUS`
in a local `.env` file to cap its CPUs, for example `BOITE_CPUS=2`; the value
must not exceed the host's CPU count, or Docker refuses to start the container.
`BOITE_MEM` sets the memory cap, for example `BOITE_MEM=2g`.

For a Codex login, for example:

```sh
docker compose exec boite-server codex login --device-auth
```

For isolated accounts, use the Providers page. Default CLI logins persist in
the home volume; isolated accounts persist in the data volume. See
[accounts](accounts.md). Install additional system tools in a derived image,
or user tools under `/home/node/.local`, whose `bin` directory is on `PATH`.

The image ships its agents in `/opt/agents`, owned by root. npm's global prefix
is `/home/node/.local` (`NPM_CONFIG_PREFIX`), and its `bin` comes before
`/opt/agents` on `PATH`. An agent update, from the Providers page or the
agent's own command (`codex update`, `pi update self`), installs there, in the
home volume, and that copy runs from then on. It outlives an image update, so
it is the copy Boite updates next. `npm uninstall -g <package>`
(`npm uninstall -g @openai/codex`) removes its `bin` entry and its
`lib/node_modules` copy, and the image's runs again.

### Updates and rollback

Record the current image digest and stop the core before backing up:

```sh
docker image inspect ghcr.io/mtsu-dev/boite/boite-server:latest --format '{{index .RepoDigests 0}}'
docker compose stop
```

The core ends within Docker's ten seconds. Its agents end with the container.
The core that starts within an hour (`resumeAfterAbsence`) takes their turns up again
([closing and restart](architecture.md#closing-and-restart)). The TypeScript core
waits up to 30 seconds for tool calls first, so give it `-t 60`
([restart handoff](restart-handoff.md)).

Back up all three volumes, including the complete SQLite data directory. Then:

```sh
docker compose pull
docker compose up -d
docker compose ps
```

The image health check polls `/health` on the port and host the running core
wrote to `/data/core.json`, so a `--port` passed in `command:` is followed.
Compose restarts exited containers;
Docker does not automatically restart an unhealthy process.

To pin a release, set `BOITE_IMAGE=ghcr.io/mtsu-dev/boite/boite-server:v<version>` in
a local `.env` file. To roll back, stop the server, restore the matching volume
backup and set `BOITE_IMAGE` to the old recorded digest before starting again.
An older binary may not understand a journal migrated by a newer one.
`docker compose down -v` deletes the named volumes and is not an update command.

Nightlies use the `nightly` image tag after [activation](ci.md). Use a separate
Compose directory and project name, such as `boite-nightly`, with a different
host port and separate volumes. Never share a stable journal with a nightly.

### Remote access

Keep the localhost binding for a local reverse proxy. For a private network or
VPN, set `BOITE_BIND` to the host's private interface address. Change only the
host part of the printed pairing URL to that reachable address.

The core does not terminate TLS. Public access needs an HTTPS reverse proxy
that forwards WebSocket upgrades and preserves `Host` and `Origin`. Serve the
UI and `/rpc` from the same origin. Do not expose plain HTTP to the internet.
Set `BOITE_PUBLIC_URL` or `--public-url` to that exact HTTPS origin so pairing
links and the WebSocket origin check use it. [Phone setup](phone.md) includes
a Caddy example, installation steps and Web Push configuration.

`publicUrl` permits that exact HTTPS origin. A browser connecting to additional
cores needs its page's origin in each core's Machines > Allowed browser origins
([machines](machines.md#browser-and-phone-connections)). The origin includes
scheme, host and optional port. Preserve existing entries still in use.
An unapproved origin receives HTTP 403 on `/rpc`, even with a valid credential;
do not strip `Origin` to bypass the check.

### Trusted proxies

Behind a reverse proxy, every outside client reaches the core from the
proxy's address, so the refusal count of one sender with bad tokens would
turn the others away with it. The owner setting `trustedProxies` lists the
proxies' IP addresses or CIDR ranges (empty by default, at most 32, such as
`127.0.0.1` or `10.0.0.0/8`); `BOITE_TRUSTED_PROXIES`, a comma list, replaces
it when set and not empty. A bad setting entry is refused naming
`trustedProxies`; a bad variable entry is ignored with a warning naming
`BOITE_TRUSTED_PROXIES`.

When the TCP peer is one of them, the mochi trigger webhook
(`/hooks/mochi/`) and remote access (`/mcp/mochi/`) routes count a request
under the right-most `X-Forwarded-For` entry that is not itself a trusted
proxy (`crates/core/src/server/proxies.rs`). An entry that is not an
address, or only trusted hops, leaves the request counted under the peer.
RPC, pairing and every other route never read the setting: they take the last
entry of the header, and only from a proxy on this machine
([running it](#running-it)).
List only proxies that overwrite or append that header themselves.

### Image verification

From a Linux checkout with Docker:

```sh
docker build -t boite-server:test .
bash docker/smoke.sh boite-server:test
```

The test creates its own container and data volume. It verifies the built UI,
authentication, installed provider executables, an echo turn, graceful shutdown
and persistence after restart, then removes its container and volume. It makes
no real provider call and uses no existing login directory. In an image of the
TypeScript core it also runs
`docker/launcher-smoke.ts` under Docker's default seccomp filter. The group
launcher beside bun must be mode 755 and run. An agent spawned the way the core
spawns one must end with that core once it is killed, and the probe's own answer
says how: ready, the agent must be admitted natively in its own group; refused
for a kernel before 6.9, or a pidfd syscall the filter denies that the smoke's
own call to it fails with the same errno, it must fall back to the sh watcher,
and the smoke claims no native admission. Any other refusal, such as a launcher
that does not speak the core's protocol or whose setup or exec fails while
pidfds work, fails the smoke. A second agent goes through the watcher on every
kernel.

## Updating from the app

Open Settings, Machines and updates. A remote server whose row says Update
available has a signed release waiting: the updates card at the top lists it
under the app's own, with its installed and offered versions, and its Update
button installs it with everything else waiting. While that server downloads
or waits for its agents, its line offers Cancel. A Docker or hand-made server
says on its row how it updates.

The sidebar's update card lists that release too, and its Update all
installs it after the machine's agents
([update everything](updates.md#update-everything)).

Server updates require an owner connection, including on a phone. Ordinary
paired devices cannot stop or update the server. The action always goes to the
machine on the card, even after switching to another machine.

Automatic server installation supports standalone Linux x64 and ARM64 cores
started by a systemd user service, and the managed [Android server](android-server.md#releases-and-updates)
in Termux. Android uses its signed controller and its own configured channel,
with the same cancellation and the same wait. The systemd
installation described below keeps `boite-core`, `boite`
and `ui` together in one directory, outside the data directory. The account of the
service must be able to write that directory and the one around it, and `ExecStart`
must name that core directly (`crates/core/src/update/place.rs`). The TypeScript
core also wants the service called `boite.service`, or as `BOITE_SERVER_SERVICE` in
its environment says, and `Restart` set to `on-failure` or `no`. Desktop sidecars,
source runs, symlinked installs and containers keep their own installation method.
When a release is available, a Docker core's row has a tip with the Compose
update command and another unmanaged core's tip points to this guide. A core predating this feature needs one manual update first.

The server checks eight seconds after startup, then every six hours. An owner
client that connects, or whose window is shown again, asks it to check at once
when its last check is more than 15 minutes old; an offer, a download, a wait
or a failure is left as it is. The native window also asks again after a check
that failed.

An install goes straight to the newest build. When the check that found the
offer is more than a minute old, the core asks the channel again before it
downloads, for 10 seconds at most, and installs what it finds: the request can
name 2.0.1 and the status then says 2.0.2. Installing the version shown, then
finding the next one at the restart, once stopped a server twice in two
minutes and copied its data twice. The offer in hand installs when the channel
does not answer in time, answers an error, or names nothing better: a build
that cannot read the data, an older one or none. The channel's feed only moves
forward, so an older answer comes from a cache behind it; a release withdrawn
from GitHub has no archive left, and its download fails with the server still
running. Cancel works during that check, and a change of channel is refused as
during the download. The Android server asks its controller the same way.

The server follows
its [channel](#update-channel): it reads the channel's tag from the desktop
feed (`desktop-feed-<channel>` branch, moved by `scripts/ci/desktop-feed.ts`),
then that release. Without a feed there is nothing to offer. It then downloads an
immutable release's
signed server archive, and verifies the publisher signature and embedded
version before staging the complete core, CLI and UI. The archive is
checked over every byte before anything unpacks. The download and the wait after
it can be cancelled.

A busy server installs too: agents and terminals are in the host, which goes on
with them. Only an agent updater that runs holds the install, since the restart
would cut a half-written one; an agent update that still waits for a turn goes
to the next core ([agent updates](agent-updates.md#restarts)). A release that
speaks another host protocol waits for turns and terminals to end, since its core
replaces the host with all it runs. Waiting for idle on every install once held a
machine with an agent working for hours on "Waiting for work to finish" for
good.

No other job takes part from here on, and nothing is copied: the process of the
service becomes the new core, or the old one again when the new one does not start
within a minute, or 20 minutes when it has the journal to change
([the next Boite](rust.md#the-next-boite)). The row then says why. The same version
is not tried again by itself.

From a terminal on the server, the same owner actions need no thread:

```sh
boite server check
boite server update
boite server cancel
boite server channel
boite server channel stable
boite server channel nightly --yes
```

Use `--data-dir <directory>` or `--channel dev` when that server uses a different
data directory. An agent's thread token cannot use these owner-only methods.

### How the TypeScript core installs

A server that still runs the TypeScript core does all of this, also when what it
installs is the Rust one. The first Rust core that stays removes the backup of that
update.

It looks and downloads as above, and reads GitHub's release listing, 20 releases a
page, when the feed is missing; every answer is capped at 4 MB. An idle server
installs through the idle gate. A busy one hands its turns to the next core at once
([restart handoff](restart-handoff.md)): each running turn ends its tool call,
30 seconds at most, queued turns stay queued, and all resume after the restart.

An independent systemd user job survives the core's shutdown. After the core
stops, it backs up the installation and the data directory, switches the
staged installation into place, and restarts the same service. The data
snapshot holds the journal and the state files beside it; checkpoints,
browser profiles, attachments, artifacts, logs and dictation models stay out,
since a release does not rewrite them. Copying them kept a server with 1,300
threads down 2 min 25 s for 8.9 GB, and filled its disk once mid-copy; a
rollback keeps the live ones. Bots' workspaces (`agent-workspaces`) stay out
as well. A rollback renames each of these stores into the restored data, so
the directory keeps its inode. A BoiteOS sandbox binds a bot's workspace by
inode and outlives the core: when a rollback put the snapshot's copy there
instead, the sandbox kept writing to `<data>.failed-<id>` while the core read
the copy, and a routine's script edits never reached it. On Linux the core
also reads every process's `mountinfo` a minute after it starts, then hourly.
A mount whose source is the data moved aside (`.failed-`, `.restore-`,
`.unused-`) or deleted becomes a `sandbox/sandbox.stale-data-bind` warning
in `boite logs problems`. Its message counts the sandboxes and gives
`os thread reclaim <thread> --yes`, to run once its jobs and services end; a
restart now stops what runs there. One info record per sandbox
(`sandbox.stale-data-bind.sandbox`) names its thread or unit, which the
owner's `boite logs --search sandbox.stale-data-bind` prints as it is. The
warning names none: the summary cuts a message at 500 characters and rewrites
a name equal to a project's, and a record's data is cut at 300. Each account's launch scratch
(`accounts/<id>/tmp`, an agent's TMPDIR) stays out too: only a running agent
uses it, and whatever its tools left there can block a reader. A test suite
killed in an agent's TMPDIR once left a folder of mode 000 in it, and reading
that folder failed every update before the copy. Before the core admits the
update, so while its turns still run, the job checks that the disk holds the
snapshot plus 1 GB; otherwise the server goes on working with the reason in its
status, kept while the same version is on offer. That check once came only after
the admission: on a full disk the update cut 34 running turns, then was not
installed. The core gives the job 15 minutes, since adding up the data directory
is slow on a cold disk, and reports a job that ended sooner at once. The job
checks again once admitted; if the room went in the meantime, it starts the
untouched server again. When the data directory sits on another filesystem than
the installation, the same room is checked beside the data directory too,
since a rollback must then copy the snapshot across; the live data already
sits on that disk, so the copy is the only thing added there. A copy cut short is
deleted. Within 30 seconds the worker must see a healthy reply and verify
the target version and new main PID. Loopback `/health` reports both fields.
Public requests get liveness only. For a service bound to a non-loopback
address, the worker verifies the version, PID and endpoint in `core.json`.
Failure restores both the previous installation and its data snapshot before
restarting. The snapshot is renamed back into place, never copied a second
time, so a rollback needs no room beyond what the update checked: a second
copy once failed the rollback of a disk left with only the spare 1 GB and
left the service stopped. Every step is a rename that a resumed rollback
picks up, so the data directory is either the new data or the restored one.
Across filesystems the copy takes its final name only once complete, and its
source is renamed aside before it is deleted, so a half-deleted snapshot never
passes for a backup. The previous installation starts only once the data is
back, or when the new version never ran on it; failing to delete the used
snapshot does not hold it back. If the data cannot be put back (an I/O error, a
disk another process filled) after the new version ran, the service stays
stopped, since the previous core would open data the new one migrated. The
reason goes in `server-update-result.json` in the data directory and the job's
journal, and the recovery below retries the restore. Once the data is back the
server's update status reports the failed update. The restarted core logs that
reason as a warning, and a check that offers the same version again keeps it
in the status, so the Update card shows why instead of offering the same
update as if nothing had happened; a newer version replaces it. The rejected data stays beside it as `<data>.failed-<id>`, without the stores
the snapshot left out, which move back with the restored data.
Pairings and conversations survive; clients reconnect normally.
Backups remain private beside the installation as `.boite-backup-<id>`, each
with a `backup.json` naming its installation. A successful update keeps only
its own: once the new version answered its health check, it deletes the older
complete ones of the same installation. An update that fails or is killed
deletes none of them. The job runs the replaced version's code, so this rule
applies from the first update that a core with it starts; earlier cores kept
the newest older one too. It never
touches a backup another installation in the same folder made, or one without
that marker, older releases' included: remove those by hand.
Failure artifacts also remain for diagnosis; inspect them before removing them.

The job runs under `MemoryHigh=1G`, which throttles it, rather than a hard
memory limit: copying a 19 GB data directory once filled a 512 MB limit with
page cache under writeback, and the kernel killed the job 30 seconds into the
copy, leaving the service stopped. Its unit now has an `ExecStopPost` that
runs `boite-core update-recover` however the job ends, a kill included. It
reads where the update stood from the disk: a job that never stopped the
service only closes the admission, a new version that answers health is kept,
and anything else is rolled back as above before the service starts again.
The recovery runs from a hard link of the job's executable,
`.boite-recover-<id>`, which it deletes when done. If the recovery itself
never ran, as after a power cut, the next update deletes the unfinished
operation directory and the incomplete snapshot it left, a half-deleted
used one (`data.consumed`) included. It only deletes
those of its own installation: each operation directory holds an
`owner.json` naming the installation from the moment it exists, so a second
installation in the same folder never deletes an update another one is
running. An operation or snapshot that names no installation is left alone.
Before the previous installation goes back in place, a rollback publishes
`<data>.rollback.json` beside the data directory, naming its operation and
snapshot: written whole to a temporary name, flushed and renamed in, and left
as it is when a retry finds it valid. It is removed only once the swap is
complete and flushed. A power cut in between leaves no recovery running, and
the service starts the previous version at boot. A start that finds the record
takes `<data>.maintenance.lock`, a kernel `flock` the job and its recovery hold
while they restore, so neither moves the data under the other. The restore
starts no process while it holds it, so the kernel drops it with a killed
holder. Whoever restores takes the data directory's `core.lock` and refuses
while a live core holds it. It also locks the restored copy before the swap.
Windows cannot rename these directories with the lock handles open, so the
restorer publishes PID records without `osLock` from its first acquisition in
both directories, closes their handles without rewriting those records, then
takes the native lock again under the final data name. Rewriting a published
record would expose an empty file during truncation to an older PID-only core,
which could replace it and enter. The maintenance lock stays held throughout.
Both older cores and current cores honor these
live PID records, including a start that checked for a rollback before its
record was published. If the restorer dies mid-swap, its PID records no longer
block the next restore. It finishes that
operation's restore before anything opens the data: it uses the
`<data>.restore-<id>` the record names, never the newest one on disk, keeps
the rejected data as `<data>.failed-<id>` (or `<data>.unused-data` when that
name is taken) and reports the interrupted rollback in its update status. The
swap counts as complete only when the data directory holds
`server-update-restored` with the operation's id, written into the restored
copy just before it takes the name; a missing folder never passes for one. The
mark and the restored directory's entries are flushed before the swap, and a
flush that fails on Linux stops it with the record kept, so on a filesystem
that can flush a directory a power cut cannot keep the swap and lose the mark.
One that answers `EINVAL` or `ENOTSUP` to that flush gets the swap without
that guarantee. After a completed swap, every other
`<data>.restore-*` beside the
data directory is renamed to `<data>.unused-restore-*`, so no later start
replays an older copy. A recorded restore that is a file rather than a
directory is set aside the same way and moved again from the snapshot.
Whatever else stops the restore (a failed rename or copy, a missing snapshot,
a record it cannot read) refuses the start and keeps the record, the restored
copy and the data as they are: the data in place may be the rejected
version's, and the previous core must not open it. The next start tries again.
A start that finds no record writes nothing outside the data directory, so the
server image, whose data directory is a mount point in an unwritable `/`, and
a first start that creates the data directory's parents work as before. It
takes `core.lock`, then admits itself only if the record is still absent and
the data directory is still the one it locked (same inode); otherwise it
releases and looks again, and after three tries it takes the maintenance
lock as a start with a record does. A core lock is only removed by the process
that wrote it.

### Update channel

Only a managed systemd server keeps a channel of its own
(`crates/core/src/update/channel.rs`, and `packages/core/src/server-update/channel.ts`
in the TypeScript core, which reads and writes the same two files). A Docker server
follows its image tag, a hand-made one its installed build, and the Android server
the channel set in the Boite Server app. Its status says `choosesChannel: false`,
and a change of channel is refused there with that reason. Two files sit in
the data directory:

| File | Content | Written | Removed |
| --- | --- | --- | --- |
| `server-update-channel.json` | `{ "channel": "stable" \| "nightly", "consent"?: { "at", "version" }, "moving"?: { "at", "from" } }` | by a change of channel, and by the move below; whole, through a temporary name | never; Release drops `consent`, any choice drops `moving` |
| `server-moved-to-release.json` | `{ "at": <ISO date>, "from": <build> }` | once, by the move: written aside, then linked to its name, so it never replaces a valid one | never |

Without a readable file the build's channel is in force, as before. The
status's `channel` is the channel in force, so a moved nightly build says
`stable`.

**The rule.** It is the desktop's
([consent to Nightly](updates.md#consent-to-nightly)). Each start of a managed
server settles the channel before any check: a Nightly build with no channel
file becomes Release, and the same write
stores the move under way as `moving`. The marker follows. A start cut short
between the two, or a marker that could not be written (a warning in
the logs), is finished by the next start from `moving`. The marker is history
and never rewritten. A consent
keeps Nightly, so an owner who confirms Nightly after the move is never moved
again. Boite writes Nightly only with a consent, so a file naming Nightly
without one was written by hand (a 2.0.0 CLI has no `boite server channel`):
the start keeps Nightly and records that choice as the consent, with the date
and the running build. A move whose channel
file cannot be written leaves Release in force for that run, logs a warning,
and the next start tries again. A hand-written Nightly whose consent cannot be
saved stays on Nightly for that run, with the same warning and retry. The status carries the
marker as `movedToRelease: { at, from }` and the move under way as
`pendingMove: { at, from, install }`; the row shows its notice only while
`pendingMove` is set.

**The change.** `core.updateChannel` takes `{ channel: "stable" | "nightly",
consent?: boolean }`, for an owner only, and is not offered to paired devices
or agents. Nightly without `consent: true` is refused as invalid params naming
`consent`, before anything changes. Nightly
records the consent with the date and the running build, or keeps the one
already there. Release drops it. Either choice drops `moving`: the owner chose,
so nothing installs by itself afterwards, whatever the marker says. A change is
refused while an update downloads, waits or installs. It drops the check under way,
saves and checks the new channel at once, and answers with that status, so an
offer always comes from the channel in force. `updates.server: "off"` refuses the
change like the other update actions. In Settings, Machines and updates, a managed server's
row offers the same Release and Nightly buttons as the app's card
(`ChannelChoice.svelte`), with the same confirmation dialog before Nightly.
`boite server channel nightly` asks for `--yes` as that confirmation.

**Offers across channels.** When the channel in force differs from the
build's, the check offers the newest build of that channel even when its
version is lower, as the desktop's `offer_version` does: a nightly server on
Release is offered the newest Release. A build of the same channel is offered
only when newer. The offer then passes the same
journal test as the desktop: `latest.json`'s `journal_schema` (0 without
the field) must be at least the number of this core's journal, which is
1000 and its steps (`JOURNAL` in `crates/core/src/update/release.rs`), so no release
of the TypeScript core follows a Rust one. A lower one answers with the `blocked`
phase, its version and `blocked: { schema, data }`; nothing installs it, an explicit
Update included, and the next check looks again. The row and `boite server` say why.

**The install after a move.** A moved server still running its nightly build
installs the Release by itself, at start and at every scheduled check, as
the owner's Update does, only when that Release's `latest.json` says
`server_channel: true`. `scripts/ci/updater-manifest.ts` writes the field beside
`journal_schema` for every release built with this code: its core reads the
stored channel back and offers the choice. v2.0.0 does not say it, and its core
would drop the choice, so a server that finds it stays on its nightly build;
`pendingMove.install` is `waits` and the row says it waits for the next
Release. `updates.server: "check"` holds the install for the owner (`held`);
`"off"` stops the check itself. Once a release build runs, the start drops
`moving` and nothing installs by itself again.

## Building without Docker

```bash
bun run build:ui
bun apps/shell/scripts/build-core.ts
```

The second command builds [the core that `package.json` names](releasing.md#which-core-is-packed),
for the machine it runs on, and writes it to `packages/core/dist/boite-core`. Copy it to
the server with `packages/ui/dist` beside it, renamed `ui`, and
`packages/core/shims/boite`, the shim behind the `boite` command an agent runs
([CLI](cli.md)). The core puts that directory on the PATH of every agent it starts.

```
~/.local/lib/boite/
  boite-core      (the executable, mode 755)
  boite           (the CLI shim, mode 755)
  ui/             (packages/ui/dist)
```

For the TypeScript core, `bun run build:core:linux` builds on another system too.
It is `build:core` followed by `bun build --compile --target=bun-linux-x64-baseline --bytecode --format=esm`,
which writes `packages/core/dist/boite-core-linux-x64`: one executable for x64
glibc Linux that carries its own Bun, in the baseline build that also runs on
CPUs without AVX2. The precompiled bytecode cuts its start to ready by about
a third (bench/results/2026-10-15-perf-media.md) and ties the binary to the Bun
that built it, which the build pins. The image's Bun comes from `oven/bun`, whose x64 build is the
baseline one too. Cross-compiling works from Windows. The build also writes the
shim as `packages/core/dist/boite`. Both go in the same places.

## Running it

The core binds `127.0.0.1` unless told otherwise. On a server, give it the
address of a private network the other computers share, a VPN interface say, and
a fixed port:

```bash
~/.local/lib/boite/boite-core --host <private address> --port <port>
```

`BOITE_MACHINE_NAME` sets the name the core reports to clients and its group;
otherwise it uses the operating system's hostname
(`crates/core/src/server/about.rs`). The value is trimmed and limited to 100
characters. Set it in the core's environment before starting it, for example
with an `Environment=BOITE_MACHINE_NAME=build-server` line in the unit below.
Client-side names and icons in [Machines](machines.md) remain device preferences.

There is no TLS on the socket. Never bind a public address: the key a pairing
link becomes travels in the first frame, and `ws://` carries it in the clear.

Anything on that network can still knock, so the core bounds what an
unauthenticated peer costs it. A socket gets 5 seconds to say hello, and a
frame over 64 KB before hello closes it unread. At most 32 sockets from other
machines may wait for their hello, or for the answer to it, at once, and 8 from any one address; the
next upgrade gets a 429, and so does an address that was wrong 20 times within a
minute (`crates/core/src/server/strangers.rs`). The address is the TCP peer's, so
it cannot be forged.
A socket from this machine that also dialled a loopback name is never counted,
so a flood cannot lock the owner's shell or agents out. Peers behind a tunnel or a
proxy on this machine arrive from loopback with a public `Host`: they count under
the last address of `X-Forwarded-For`, which that proxy wrote. Behind one that
writes none they all have its address, so only the 32 of the machine bound them
and nobody's mistakes shut the door on the others. An HTTP connection
that asks nothing for 30 seconds is closed. An authenticated socket reads frames up to 16 MB, the
limit the attachments of one turn are sized for. The UI page is served with
`frame-ancestors 'self'`, so no other site can frame it.

A systemd user unit keeps it running, with `loginctl enable-linger <account>` so
it starts at boot without a login:

```ini
# ~/.config/systemd/user/boite.service
[Unit]
Description=Boite core
After=network-online.target

[Service]
ExecStart=%h/.local/lib/boite/boite-core --host <private address> --port <port>
Environment=PATH=%h/.local/bin:/usr/local/bin:/usr/bin:/bin
Restart=on-failure
RestartSec=5
KillMode=mixed
TimeoutStopSec=60
OOMPolicy=continue

[Install]
WantedBy=default.target
```

Agents, terminals and commands are children of the host, a process apart. In a
user unit such as this one the core has systemd start its host in a unit of its
own, `boite-host-<ms>`, with the `MemoryHigh`, `MemoryMax` and `CPUWeight` of the
service (`crates/host/src/os/linux/service.rs`). So
`systemctl --user restart boite` cuts no turn, whoever asks for it: the core ends on
`SIGTERM` within seconds, the host goes on, and the next core takes it over. That is
also how files replaced by hand come into use. `systemctl --user stop boite` ends
the agents too: `SIGTERM` is all a service hears in both cases, so the core asks
systemd which of the two it is (`systemctl --user list-jobs`). The next core takes
the cut turns up again, for an hour.

A service without limits of its own puts its agents in the scope
`boite-agents-<pid>` of `background.slice`, so that a machine that is also somebody's
desk serves the person first (`crates/host/src/os/linux/behind.rs`). The scope is
bound to the unit of the host and ends right after it, so that a machine that goes
down ends the core first, which then says that its turns were stopped. With a
`MemoryHigh`, a `MemoryMax` or a `CPUWeight` in the service, the agents stay in
the unit of the host, under those limits.

In a unit of the system (`/etc/systemd/system`) or in a container the host stays in
the group of the service and ends with it. The next core then takes the cut turns
up again, for an hour. `KillMode=mixed` sends `SIGTERM` to the core alone, then ends
whatever is left there. `OOMPolicy=continue` keeps the unit up when the kernel kills
one of its processes for memory: with systemd's default, `stop`, everything in it
would end.

Each child leads a session of its own. Ending it ends its group and all that still
has a parent in it, also in another session. What lost its parent there was left
on purpose, such as a server started with `nohup` or `setsid`: it goes on until
the unit of the host ends (`crates/host/src/os/unix/family.rs`).

Under the TypeScript core the agents are in the group of the service unless its
[keeper](keeper.md) holds them, and `SIGTERM` starts a
[restart handoff](restart-handoff.md), up to 30 seconds, which `TimeoutStopSec=60`
covers. There an agent that restarts the unit from one of its own commands uses
`--no-block`, or its command is the tool call the core waits for.

A launcher that moves each agent into a cgroup of its own (`systemd-run
--scope` under a capped slice) must not bind that scope to the unit with
`PartOf=` or `BindsTo=`: systemd then stops every agent the moment the unit
stops.

The data directory is `~/.local/share/boite2` on the stable channel and
`~/.local/share/boite2-dev` on the dev one, or whatever `--data-dir` or
`BOITE_DATA_DIR` names: the journal, the accounts, `core.json` with the core
token (mode 600) and `core.lock`. An absolute `$XDG_DATA_HOME` takes the place of
`~/.local/share`, unless conversations are only in the usual one
(`crates/client/src/folder.rs`).

## Pairing the desktop app with it

On the server, as the account that runs the core:

```bash
~/.local/lib/boite/boite-core pair --owner
```

The command reads the port and the core token from `core.json`, asks the running
core for a one-time link over its own socket, and prints it on stdout; stderr
says which role it carries and until when it works. Without `--owner` the link
is a phone's. `--data-dir` and `--channel` name another core, as they do at
start.

`boite-core accounts` asks the running core the same way for the agent
accounts Settings › Providers shows, one line per account with its provider,
status and label, or the list as JSON with `--json`. `--refresh` first reloads
the providers, which adopts a login made with an agent's own CLI, then checks
every account against its agent.

A server that belongs with your other machines joins their [group](groups.md)
instead, with `boite-core group join`, which reads the invitation on its
standard input: the desktop app of every member then drives it, and it needs
no link per desktop.

To reach the core from a phone over HTTPS through Tailscale:

```bash
~/.local/lib/boite/boite-core tailscale          # status
~/.local/lib/boite/boite-core tailscale on       # serve it on https://<machine>.<tailnet>.ts.net
~/.local/lib/boite/boite-core tailscale off
```

`on` runs `tailscale serve` for this core's port and sets the public URL; it
refuses to take 443 from another target unless given `--replace`. The command
exits 0 when the state is on or off, 2 when Tailscale needs something first
(the line says what, with the page to open), 1 on an error. The account running
it must be allowed to change Tailscale's serve config (on Linux, `sudo tailscale
set --operator=$USER` once). See [phone.md](phone.md#through-tailscale).

Paste the link into Settings, Machines and updates, Add machine. Full control
permits
accounts, projects, settings and further pairing. Removing the local connection
forgets its key; revoking it on the server invalidates it. [Machines](machines.md)
owns routing/reconnection and [phone pairing](phone.md#adding-a-phone) owns grant
exchange, roles, hashing and revocation.

## What changes when the core is elsewhere

- Paths are the server's. The native folder picker is hidden while the shell
  drives a core that is not its own, and a project is added by typing the path
  on the server.
- Agent logins happen on the server, for the account running the core. A login
  that opens a browser needs a way to reach that browser, which a headless
  machine does not have; the device-code flows in [accounts.md](accounts.md)
  work.
- Windows alone has the CPU cap, the focus guard and the muted sound of agents.
  Every system ends a child with all that came from it, and protects its memory
  ([what runs](rust.md#what-runs)).
