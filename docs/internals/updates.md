# Desktop updates

## Downloading Boite

Open the [download page](https://github.com/mtsu-dev/boite/releases). New releases
list direct downloads by platform at the top of their notes: the Windows x64
installer, macOS DMGs for Apple Silicon and Intel, and Linux x64/ARM64 packages.
Choose `.deb` for Debian or Ubuntu, or AppImage for other supported distributions.
[Installation notes](portability.md#installing-a-release) cover system requirements
and macOS permissions. The Android app and Boite Server APKs appear when
attached to that release; [Android app](android-native.md) and
[Android server setup](android-server.md) describe their different roles.

> [!WARNING]
> Nightly builds are unstable and may contain bugs or unfinished changes. Back up
> your Boite data before installing or switching channels. Current published
> builds are nightly prereleases; the Release channel becomes available after
> the first stable release.

## Finding updates

Settings, Machines and updates opens on one card that folds nothing: the
version this desktop app runs, the release found with its changelog on GitHub,
the channel (Nightly or Release), Check for updates and Update
([machines](machines.md#the-machines-page)). The card belongs to this
computer, even while another machine's conversation is open. Check reads the
desktop app, every server and every agent again; every other pending update is
listed under it by machine, and Update starts all of them. A release already
downloaded, with nothing else waiting, makes the button Restart, which installs
after a restart confirmation. Each machine's row below says in one word where
its updates stand (Up to date, Update available, Updating, Update failed).
Agent versions, with their own update and skip controls and the automatic
update switch, are on each machine's Providers page ([agent updates](agent-updates.md)).
Under them, **Install updates by itself when nothing runs** lets the app
install a release without a click ([installing by itself](#installing-by-itself)).

## Update everything

An update button sits at the foot of the sidebar, beside the limits and Settings,
whenever something can update: this desktop app, Boite on a machine connected
with full control, or an agent there. Its card opens beside the sidebar, bottom
left, and lists each machine with what it would install, the running version
beside the new one. A dot on the button marks a release not yet put off.

On a wide window the card opens by itself once per release, as soon as a
check finds it, and never during the tour. It takes no focus. It has two
buttons:

- Update the app downloads this desktop app's release alone. It shows only
  when the app has a release; once that release is downloaded it becomes
  Restart.
- Update all (Update when there is one thing) starts everything at once. With
  only the app to update, Update the app is the one button.

Its close button, Remind me later, puts off those releases, after a restart
too. A newer release lights the dot and opens the card again. A press
elsewhere only closes the card.

In the native window the head of the card also says when the machines last
looked, and its round arrow has all of them look now: this app, the server and
the agents of each, but for what a rule of the machine forbids. While the window
is in front, a machine that nobody asked for 15 minutes looks again by itself.
What was offered stays on the card meanwhile, and a server that could not look
says so on its line.

On a phone the card stays closed until the button is pressed, and opens as a
sheet. Settings, Machines and updates has the same thing as its Update button,
beside Check for updates.

Update all sends one `core.updateEverything` request to each machine, all at
once, naming the agents and the Boite release the card showed. Each core then
orders its own work, so a remote machine needs nothing more from this window
and no machine waits for another:

1. Every agent's update starts, pausing its running threads between two tool
   calls ([agent updates](agent-updates.md#turns-in-flight)).
2. Boite's own download starts beside their updaters, once each agent counts
   as updating: an update can first wait on a version check, and a quick
   download must not reach the idle gate in that gap. A build published since
   the card's last check installs in place of the one it showed
   ([server](server.md#updating-from-the-app)).
3. The release installs once no agent updater runs: the restart cannot cut a
   half-written agent install. Nothing else is waited for: the turns, the
   terminals and the commands go on in the host while the core is replaced
   ([server](server.md#updating-from-the-app)). An agent update that still
   waits for a turn, which can take hours, goes to the next core, which runs
   it before those turns go on ([agent updates](agent-updates.md#restarts)).

This computer's app downloads at the same moment and never restarts by
itself. Once its release is verified, the card offers Restart, disabled while
the updater of an agent runs on this computer's core, because the restart
stops that core. An agent update that waits for a conversation leaves it
enabled. Remote machines go on without it.

Each part shows its own progress in the card: download percentage, the
threads an agent waits for, Waits for work to finish, Restarting, or Failed
with the reason on hover. A part that lands keeps its row with a check and Up
to date for about a second, then the row slides away, so the list empties
one row at a time. A machine whose core is restarting keeps its row on
Restarting until it answers again. A failed part stays in the card and the
button tries it again. The card ends on Everything is up to date, which
puts itself away after a few seconds, or on "Boite is ready: restart it to
finish." with Restart. A core released before this request receives the same
updates one call each, without that ordering.

### The desktop app of another PC

Another Windows PC of the group shows its desktop app as a Boite row under
its name, and Settings, Machines and updates lists it under the app's own
update, started by the same Update button.
Only that PC's own window can run its installer, so the request goes through
its core:

1. The window reports its updater to the core its shell started, on every
   change (`core.desktopUpdateReport`). The core accepts the report only from
   that window: the core token on loopback with client `shell`. A member of
   the group, a phone, a browser tab or a plugin is refused by field. The core
   keeps the last report until that window's socket closes, and relays it to
   owner connections (`core.desktopUpdateChanged`, `core.desktopUpdateStatus`).
2. Update all, or Update on the Machines updates card, sends `core.updateEverything` with
   `app`, the version the report offered. The core starts the agents named,
   waits until none of their updaters runs, then sends `ui.appUpdate` to that
   window alone. Meanwhile the row reads Waits for work to finish.
3. The window checks the version against its own offer, downloads it if
   needed and installs it with no dialog there: the owner's click on the other
   machine is the consent. It shows a short notice first. The shell then does
   what [an install here does](#download-and-restart) and relaunches on the new
   version.

The row follows the window's download, then Restarting while that PC is out of
reach. A window that closes to install keeps its last report on the core, so
the row never reads as done before that PC answers on the new version.

With no window open on that PC (its shell quit, the core left resident), the
answer carries `appError`, "Boite is not open on <machine>", and the row shows
Failed with that reason. A window hidden in the tray still counts as open.
Only Windows PCs get the row and the button: a .deb asks for the administrator
password through `pkexec` and the macOS installer can ask too, with nobody at
that machine to answer. A core without `features.desktopUpdates` in its hello
shows no desktop row, as before.

## Installing by itself

**Install updates by itself when nothing runs** (FR "Installer les mises à
jour tout seul quand rien ne tourne"), the `autoInstallUpdates` setting of the
core this window's shell started, is off by default. The switch sits on the
updates card of an installed desktop app; a browser has no updater and no
switch. An agent proposes it with `boite settings request autoInstallUpdates
true`, whose card flips it in the chat.

When it is on, each automatic check (eight seconds after start, then every six
hours) that finds a release downloads it at once, then asks the shell to
install it quietly (`app_update_install_quietly`). The shell checks machine
policy again just before asking the core to stop and after it exits, before
launching the installer. It installs quietly only if
policy permits automatic installation and both conditions hold:

- the main window is not on screen: hidden in the tray. A window on screen may
  be in use even with nothing running, and its restart would take it away. It
  is checked again right before the core is asked, so a window restored from
  the tray while the install waited calls it off;
- a running core grants `POST /shutdown-if-idle`, asked once. It refuses while a
  turn runs or waits to, an agent left something running, a side question is open
  or an agent's program is being updated.

On Linux and macOS the shell takes `core.lock` after an acknowledged stop
and holds it through installation, until restart or failure. It writes
its own pid there as a core does, so a core older than the OS lock, which
reads only that record, stays out too; the record goes when the lock is
let go, unless another core replaced the file meanwhile. It can also
repair a failed startup if it can take the lock and confirm no core is
starting or running. On Windows, installers with `windows_data_lock` can
also repair a failed startup. The shell exits as NSIS launches, and NSIS
holds the startup lock while it copies the files.

Otherwise the release stays downloaded and ready, offered as before,
and the next check tries again without downloading it a second time. An
admitted install says Installing, then runs the quiet installer as a clicked
one does. Before it runs, the shell leaves `update-quiet-restart` in its data
directory; the shell the installer starts reads and deletes it and comes back
in the tray, as a login start does, with no window and no focus taken. A file
older than 15 minutes counts for nothing.

It never touches the agents: their updates keep their own automatic switch
(`autoUpdateHarnesses`, [agent updates](agent-updates.md)). Update all, by
contrast, does cover them: it starts every agent's update before Boite's own.

The setting follows the group's default machine (`SYNCED_SETTINGS`): it is how
the owner wants Boite kept current, not something one machine can or cannot
do. A Docker server cannot update itself, but as the default machine its
value still reaches every desktop of the group, set once there from a settings
card of one of its threads. A desktop that turns it off from its own window
keeps its own value ([synchronization](machines.md#automatic-settings-synchronization)).

## Boite and Boite Nightly

Choose Release for regular releases or Nightly for checked daily builds from
`main` ([CI schedule](ci.md#boite-de-nuit)). Nightlies may contain unfinished
changes.

Changing the channel immediately checks for its newest signed release and,
when it is a build of the other channel, downloads it (`switchChannel` in
`app-update.svelte.ts`): the card's next button is Restart. Returning from
nightly to Boite permits a lower version. Both
channels use the same install location, bundle identifier and `boite2` data
directory. Projects, accounts and journal files stay in place. The Windows
installer retains the name Boite. A nightly build calls itself boite (de nuit)
in the window title and tray tooltip, and uses the violet and magenta icon. The
title bar inside the window never shows the app's name: its room goes to the
project, the thread or settings.

A release is offered only when it reads the journal this build left on disk.
Each `latest.json` carries `journal_schema`, which
`scripts/ci/updater-manifest.ts` reads in the sources, and the shell's `build.rs`
compiles the same number in. For the Rust core it is 1000 and the number of steps
of `crates/core/src/store/steps.rs`; for the TypeScript core it was the
`SCHEMA_VERSION` of `packages/core/src/journal/schema.ts`, 55 at the end. So a build of
the TypeScript core is never offered to data that the Rust core has taken over. A
release whose schema is lower answers the check with the `blocked` phase: the card
names it and offers nothing, and it is not reported to other machines. A manifest without
the field is trusted only for v0.1.0, which writes schema 50; nightlies before
the field wrote 49 or 50, so one of them is never offered to data of schema 50.
The channel stays chosen, so the first release that reads the data is offered
by the next check.
Since the server channel, each `latest.json` also carries `server_channel: true`:
its server core keeps a stored channel, so a server moved off Nightly may install
it by itself ([update channel](server.md#update-channel)).

Keep a backup before trying nightlies: the check covers the journal, not every
file a nightly may write. A core refuses a journal of a newer Boite: it says so
on stderr, leaves the file untouched and exits with code 1. Going back to a
TypeScript core by hand is [going back](rust.md#going-back). The
separate `build:shell:dev` build still uses `com.boite.two.dev` and `boite2-dev`, and does not receive these updates. Older manually built
nightlies using that development identifier remain separate; their data is not
silently moved.

## Consent to Nightly

Nightly is followed only on the owner's confirmation. Two files sit in the
shell's data directory, beside `update-channel.json`, whose format (`"stable"`
or `"nightly"`) is unchanged so older builds still read it
(`apps/shell/src-tauri/src/updater/consent.rs`):

| File | Content | Written | Removed |
| --- | --- | --- | --- |
| `nightly-consent.json` | `{ "at": <ISO date>, "version": <build> }` | by the first Nightly check that carries the consent | by a Release check, once the preference says Release |
| `moved-to-release.json` | `{ "at": <ISO date>, "from": <build>, "seen": false }` | once, by the move below; `seen` turns true | never |

**The rule.** When `AppUpdater::new` starts and the channel in force would be
Nightly (the stored preference, or no readable preference on a nightly build)
while no valid consent file exists, the channel becomes Release, the
preference is rewritten and the marker is created with `create_new`, so a later
start never replaces it. The rule names no version: every nightly that carries
it applies it at its first start, so an owner who updates a month later moves
too. A consent keeps Nightly, so the move never fires for an owner who
confirmed. A first start counts as consent: when the data directory has
neither `update-channel.json` nor the core's `journal.db`, nobody but the
owner chose this nightly, since they downloaded and installed it. The shell
then records `nightly-consent.json` and the preference `"nightly"` and logs
`shell.update.consent-installed`, so a fresh nightly never downgrades itself
to the last Release, which on Linux would also open an administrator password
prompt before the window shows. It runs only where the updater is supported: Boite Dev, debug
builds, hidden test shells and packages the updater cannot replace keep their
preference.

**The command.** `app_update_check` takes `consent: Option<bool>`. A check of
Nightly without a consent file and without `consent: true` is refused with
`Nightly needs your consent: choose Nightly in Settings, Machines and updates
and confirm Switch to Nightly (<dir>/nightly-consent.json is missing)`, before
anything changes, so a UI bug or an older webview cannot skip the dialog. With
`consent: true` the shell records the file, then saves the preference and
checks. The card's Nightly button opens the app's confirmation dialog
(`UpdatesCard.svelte`, `confirm.ask`) and only its confirmation calls
`switchChannel('nightly', true)`; Release asks nothing.

**The notice.** The snapshot carries `movedToRelease: { at, from, seen } | null`.
`app_update_moved_seen` sets `seen` and answers the snapshot; the marker stays
for a later list of messages. In the UI, `appUpdater.movedNotice` is the move
while unseen and `appUpdater.markMovedSeen()` the command, both usable from any
component. The rail's update card (`UpdatesNotice.svelte`) shows the notice at
its top and opens by itself once per window, as for a release. Closing the card,
pressing Got it, or starting an update or restart marks the notice seen. With
the Release found in the `blocked` phase
the notice adds the blocked text and that the move ends with the next Release.

**The install.** A moved app whose build is still a nightly installs the
Release without asking: `appUpdater.finishMove()` checks Release at once,
downloads what it finds and calls `install`, at start and on each tick of the
timer, whatever `autoInstallUpdates` says. It waits for an agent's updater, as
[any install](#download-and-restart) does. A Release that is absent or
`blocked` installs nothing, and the notice stays unseen so the Release that
starts shows it. An owner back on Nightly by choice is left alone. The Android
app only opens an APK, so it keeps its Update button.

**Android.** The Android app keeps its channel in local storage
(`app-update-android.ts`), so it applies the same rule with the keys
`boite.app-update-nightly-consent` and `boite.app-update-moved-to-release`.

**Fixtures.** With `?fake=1&appUpdate=<phase>`, `appUpdateMoved=1` adds an
unseen move and `appUpdateConsent=1` a recorded consent; without it, a check of
Nightly from Release is refused unless it carries the consent, as in the shell.
`appUpdate` also accepts `current` and `blocked`.

## Download and restart

The first automatic check starts eight seconds after the desktop UI mounts,
then repeats every six hours. Showing or focusing the window checks again when
the last check is more than 15 minutes old, so a release published since
appears without waiting for the timer; the same rule asks each connected
machine to check its Boite and its agents
(`packages/ui/src/lib/update-freshness.ts`). The card's Check for updates button checks at
once; it stays in the card during a check, disabled, and only makes way for
the download progress and the install action. Checks and downloads run one at
a time.

GitHub allows 60 anonymous API calls an hour per network address, shared with
every other program behind it (#991). An automatic check of the channel whose
answer is under five minutes old reuses that answer, and a check asked while
one of that channel runs waits for its result. A 403 or 429 that is GitHub's
rate limit holds automatic checks for the time it names (`Retry-After`, else
`X-RateLimit-Reset`), or for one minute doubled per refusal in a row when it
names none, always between one minute and one hour. The card shows the wait
when the refusal blocks the lookup and no cached package can be restored (a
refused tag lookup after the feed reads the manifest instead, without a wait),
and the log gets one `shell.update.limited` warning per refusal instead of an
error. Check for updates and a channel change always ask GitHub
(`apps/shell/src-tauri/src/update_throttle.rs`). A check reads the channel's
tag from its `desktop-feed-<channel>` branch on `raw.githubusercontent.com`,
which counts against no API quota, then asks the API for that release's notes.
When the API refuses that one call for its rate limit, the check reads the
release's `latest.json` from its download URL instead and offers the release
without notes (#1390). A release found is announced at once and downloads only when asked:
an automatic download first held the announcement back for as long as the
download took. Install and restart downloads it after the confirmation and
installs as soon as it is verified. A ready update is kept until installation
or a channel change, without downloading the same version every six hours.
The verified package stays on disk with its manifest beside it
(`verified-update.bin` and `verified-update.<identity>.json` in the shell's
data directory, the identity hashing the package's version and signature). A
download writes the new manifest before it replaces the package, so a stop
between the two leaves the old package with its own manifest. When a check fails, after a restart included, the shell reads that
manifest back with the updater's `restore_update`, which requires the package
signature to name the manifest's version, verifies the package again and
offers it as ready if it is still an update on the checked channel; the log
gets one `shell.update.restored` warning. A failed check that finds none shows
its error with a Download it manually link: the page of the release found, else
`releases/latest` on Release and the releases list on Nightly.

No request has a total deadline, because an installer on a slow link may take
minutes. Each one gets 15 seconds to connect and fails after 30 seconds without
receiving a byte, so a link that stops sending gives the updater back instead of
holding it until the app restarts. The release listing is requested gzipped.

Downloads show bytes received and a percentage when a total is known. The shell
checks the updater signature before offering installation, writes the verified
payload to disk and releases the download buffer. Progress events are limited
to ten per second. Installation checks the payload against its retained digest
before handing those bytes to Tauri's installer.

Installing requires a click and an in-app confirmation. Boite does not wait
for the threads to finish. The shell sends the owner-authenticated
`POST /shutdown-for-update` with the expected core PID. The core ends at once and
its host stays with the agents, terminals and commands: the new core goes on with
them where the last one stopped ([closing and restart](architecture.md#closing-and-restart)).
No turn is cut, unless the release changed how a core speaks to its host
(`VERSION` in `crates/host/src/frame.rs`): the new core then ends the old host with
all it runs, and takes the turns up again with new agents.

While an agent's updater runs, the core answers 409 and keeps running: the
shell asks again every 250 ms, and Cancel still works. An accepted request
commits the installation: there is nothing left to cancel. The shell allows 60
seconds for the core to exit and never force-kills it for an update. No
installer runs if the request is refused or the exit
cannot be confirmed. The shell holds reconnects until installation takes over,
so the window cannot relaunch the old executable. An installation failure
releases that hold; the core then starts again and goes on with the threads as it
would after the update. The desktop updater never installs on another
machine by itself: another PC's app installs through that PC's own window
([the desktop app of another PC](#the-desktop-app-of-another-pc)).

An installed TypeScript core that updates to this one still hands its turns off:
it gives active tool calls up to 30 seconds, stops them, and the next core resumes
them ([restart handoff](restart-handoff.md)). One released before that handoff
answers 404 to the request. The shell then
falls back to the earlier rule, once, for that update: it polls
`POST /shutdown-if-idle` and the core refuses while a turn, queued execution,
RPC, signed peer request or tracked process is active, or while a provider
reports background work, terminals and warm provider sessions included. The
app stays usable, new work extends the wait, and Cancel restores the downloaded
update without downloading it again. Once admitted, the core drains and exits
within 12 seconds. Peer bodies awaiting authentication do not block that
admission; they are limited to 262144 bytes and five seconds, and a peer
authenticated after admission is refused.

The in-app update stops the core before the Windows installer starts. For an
installer run by hand, its hooks (`windows/hooks.nsh`, `windows/stop-shell.ps1` and
`windows/stop-core.ps1`) first close a running shell, with the installer's own
"Boite is running" question: an open window would start the core again within
seconds, from the file about to be replaced. Only a shell running from that
install's directory counts, under the build's binary name or the one the
previous install registered; the template's own check, which matches a file
name across the session and would close Boite Dev's window from Boite's
installer, is skipped. They then find the
`boite-core.exe` processes running that install's exact file, plus a core
hosted by `bun.exe` when its PID matches `core.json` and its parsed arguments
name that install's `core/main.js` and data directory. Other Bun processes
are left alone. The program of the Rust core is also the command line of its
agents and what listens to a dictation: a process of that file whose first
argument is a word other than `core` is no core. It never holds an installation
back; once the core is gone it has ten seconds to end, then it is ended, since
it holds the file. Accepting the interactive prompt authorizes the stop of an
update, which leaves the agents of a Rust core at work. The installer verifies the
expected PID in the reply and gives the core up to 60 seconds to exit. Silent and passive installations, and
cores without handoff support, require idle admission with a 15-second exit
deadline. Installation aborts before replacing files if admission or exit
cannot be confirmed. Explicit uninstall still requests ordinary shutdown, which
ends the agents too, and ends any core of that install left after 15 seconds. Boite
Dev's core runs another file and is left alone. The stop script opens no window. Once the core
is stopped, the install hook removes the install's `core/` and `ui/`
directories before the copy, and the uninstall hook removes them as well, so
no earlier build's hashed chunks remain ([releasing](releasing.md#what-the-installer-holds)).
The host of the agents and their terminals, which outlives the core, runs from a
copy in the data folder, so the installer finds nothing of the install in use.
`scripts/ci/installer-hooks.test.ts` builds the
hooks into the generated installer script and runs them over a shell that
restarts its core; it needs a Windows `build:shell` first. Local runs skip without fixtures;
desktop CI sets `BOITE_CI_INSTALLER_REQUIRED=1` and fails if they are missing.
`scripts/ci/stop-core.test.ts` also runs the stop script directly, without a
packaged shell, and checks that busy and legacy cores remain running.

The first silent upgrade from a core without idle admission needs an explicit
stop after its work finishes, followed by a manual installer. An older in-app
updater retains its previous interrupting behavior until it is replaced.
Installers published with `windows_data_lock` let the shell repair an
installation whose core cannot reach its endpoint. The shell checks the core's
process identity and acquires the startup lock before proceeding without an
endpoint. NSIS acquires the same lock before replacing files and aborts if a
core obtained it during the handoff. A running core still grants authenticated
admission.
For signed Windows `-setup.exe` releases, the shell writes and pins the
installer before offering to restart. It launches that prepared file after
admission. NSIS extracts and installs the files after the old shell exits.
An update replaces the whole application; it does not load a new core or UI
alongside agents executing on the old version.

Both in-app updates and downloaded Windows installers replace an existing
installation in place. They keep its Start menu and desktop shortcuts intact
when the executable path is unchanged, preserving the shortcuts used by pinned
entries. Switching between stable and nightly uses that same path. Removing
Boite through Windows' installed apps still removes its shortcuts and pins.
The custom NSIS template and its upstream version are documented in
`apps/shell/src-tauri/windows/VENDOR.md`.

Linux and macOS have no installer hook. A .deb, AppImage or application
replaced by hand while its core runs leaves that core running the deleted file
until the next shell starts, which then replaces it as described below.

When the new shell starts, it reads the version the running core reports on
`/health`. A core of another version is stopped with `POST /shutdown`, so its
agents end with it, and the shell starts its own. A reinstall of the same version
leaves the running core alone. An install that holds the TypeScript core on
Windows also compares the SHA-256 of `core/main.js` with the hash that core
captured at its start, and replaces it when they differ.

Offline checks, missing releases, signature failures and installation failures
appear in the card with a retry action. They do not display a system dialog or
restart the application. A panic inside a check or a download ends the same
way: an async Tauri command that panics never answers the window, so each one
runs its work under `catch_unwind` and reports the panic as an error. Nightlies
through 2026-09-26 predate that guard and can remain on Checking for updates
after a release-client panic; they need one manual replacement. Downloads are
written in chunks to a bounded temporary file. If the server supplies a strong
ETag, a retry can continue from the downloaded byte offset. The shell verifies the complete
package before publishing the verified cache and keeps the verified bytes for
installation retries. After a restart it checks the release again and
reverifies the cached package against its version and signature. The channel
preference persists in `update-channel.json`, the consent to Nightly and the
move to Release beside it ([consent to Nightly](#consent-to-nightly)).

## Scope

Automatic desktop updates support the packages a release publishes: the
Windows x64 installer, the macOS application bundle on Intel and Apple Silicon,
and the Linux .deb and AppImage on x64 and ARM64. The Linux bundler stamps the
package type into the executable, and `latest.json` names one payload per type
(`linux-x86_64-deb`, `linux-x86_64-appimage` and their ARM64 twins), so an
AppImage never downloads a .deb. A Linux executable with no stamped type, such
as a bare `cargo build`, is not updatable. A .deb installs through `pkexec`,
which asks for the administrator password; an AppImage replaces its own file,
which must stay writable. The macOS update replaces the application bundle in
place, so a copy still running from the mounted DMG cannot update. Debug builds, Boite Dev, hidden test shells and browser clients cannot install
an update. The updater belongs to the local desktop, even while the UI displays
a remote machine; another machine asks it through its core, never directly. [Agent updates](agent-updates.md) are separate, as are
[server image updates](server.md).

The first version containing this updater must be installed manually. It only
offers published releases containing a signed installer and `latest.json`.
Drafts and unsigned historical builds are excluded. The native shell checks the
published index for its selected channel with an ETag. When the index names an
eligible update, the shell asks GitHub for that release's notes and manifest.
If the index has never been published and returns 404, it checks at most ten
pages of the release list.

[Releasing](releasing.md) describes signature generation and the CI artifacts.
