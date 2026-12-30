# Updates

Open Settings, Machines and updates and select Updates to check Boite and
your servers. For an agent such as Claude or Codex, open
[Providers](#how-agents-are-updated). Before you restart, check [what happens
to running tasks](#what-happens-to-running-agents).

## How the app updates

The desktop app checks for a new release 8 seconds after it starts, then
every six hours, and again when you bring the window back after more than 15
minutes. When something can update, an update button appears at the foot of
the sidebar, beside Settings.

1. Press the update button. Its card lists each machine with the version it
   runs and the new one.
2. Press Update the app for this app alone, or Update all to update the app,
   your other machines and their agents at once.
3. Once the download is verified, press Restart.
4. Confirm in the Install the Boite update? dialog. Boite restarts on the new
   version.

On a wide window the card opens by itself once per release. Remind me later
puts that release off, even after a restart; a newer release shows it again.
On a phone the card opens only when you press the button, as a sheet.

Settings, Machines and updates has the same controls in its Updates tab,
beside the Machines tab: the installed version, the release found with its
changelog, the channel, Check for updates and Update. The tab counts what it
would install. Under it, On each machine lists this computer and your other
machines, with the Boite each one runs, a server's own channel, and what failed
there with Retry. Update all on a line brings the Boite and the agents of that
machine. A computer that you cannot update from here reads Update to install on
that computer once its own window found a new version, or once another of your
machines runs one. Each machine's row on the Machines tab reads Up to
date, Update available, Updating or Update failed; any state but Up to date
opens the Updates tab. In a browser, a paired phone included, the Updates tab
shows the version of the machine it shows and Check for updates: the channel,
Install updates by itself and the update itself stay in the desktop app.

### Install updates by itself

Turn on Install updates by itself when nothing runs, in Settings, Machines
and updates, Updates tab, to skip the click. It is off by default. A release found by the
six-hour check then installs only while the window is hidden in the tray and
no conversation, queued message or process runs. Boite comes back in the
tray. Otherwise it tries again at the next check. This setting only updates
Boite. An organization's policy can require manual installs or pause app
updates entirely, including an app update already downloaded. The card then
reads App updates are turned off by your organization, and Check for
updates looks only for agent and other machines' updates.

### Switch between Release and Nightly

Release is the channel for everyone. Nightly builds are unstable: they are
meant for developers and for people who want to contribute or test new
features.

1. Back up your Boite data. On Windows it is in `%LOCALAPPDATA%\boite2`, on
   macOS in `~/Library/Application Support/boite2`; on Linux,
   [install](install.md#install-on-linux) gives the folder.
2. In Settings, Machines and updates, Updates tab, press Release or Nightly. Nightly first
   asks Switch to Nightly?: press Switch to Nightly to go on, or Stay on
   Release to change nothing. Release asks nothing.
3. Boite checks that channel at once and downloads its newest release.
4. Press Restart, then confirm. Boite comes back on the other channel.

Boite asks again each time you go from Release to Nightly. The Android app
follows the same rule.

### Moved to Release automatically

An app that follows Nightly without having confirmed Switch to Nightly? moves
to Release by itself the first time it starts, then downloads the Release and
restarts into it without asking; work in progress gets a short wait first. The
Android app offers the Release on its Update button instead. The update button
at the foot of the sidebar shows Boite is out in Release!, and on a wide window
its card opens once with that message. Got it, closing the card or starting an
update from it puts the message away. To stay on Nightly, choose it again in
Settings, Machines and updates and confirm.

A nightly you download and install on a computer where Boite never ran stays
on Nightly: installing it counts as your confirmation, on Windows, macOS and
Linux.

When the Release found cannot read your data yet, the card says so and Boite
stays on the version it runs: the move finishes with the next Release that can
read it.

The same message is the first one in [News from Boite](announcements.md), at
the bottom of Activity. Dismissing it there puts it away too.

Going back from Nightly to Release is allowed even when the version number is
lower. Both channels keep the same conversations, accounts and settings. When
the other channel's newest build cannot read your data yet, or does not say
whether it can, the card says so and installs nothing: Boite stays where it is
and offers the first build of that channel that can read it.

### Limits

- Only installed builds update: the Windows x64 installer, the macOS app,
  the Linux `.deb` or AppImage, and the Android app, whose Update hands the
  new APK to Android's installer with no Restart step
  ([phone](phone.md#pick-an-app)). A browser cannot install an update.
- A `.deb` update asks for the administrator password. An AppImage needs its
  file to stay writable. A macOS copy running from the mounted DMG cannot
  update.
- Another Windows PC of your group can be updated from here, but only while
  Boite is open there, even hidden in the tray. Otherwise its row reads Boite
  is not open on, followed by the machine's name.
- A failed check or download shows in the card with a retry and a Download
  it manually link to the release on GitHub. When GitHub limits requests from
  your network and no downloaded update can be offered instead, the card shows
  how long it waits.
- An update already downloaded stays ready to install after a restart, even
  when the next check fails.

![The Updates tab with Check for updates and a connected machine on Release](images/updates.png)

## How agents are updated

Each machine checks its own agents every six hours. Open Settings, Providers
for that machine and find the Agent updates card:

- Each agent shows its installed and available version, with Update and Skip.
- Skip stops offering that version. A later one is offered again, and Offer
  it again brings back the skipped one.
- Check for updates reads the versions again; each agent then says Up to
  date, shows the newer version with Update, or says Checks by itself when
  only its own updater knows.
- Update agents automatically lets that machine update its agents even
  when nobody is connected. Other agents can keep working. After a restart,
  the machine checks pending releases again after ten minutes. The setting
  is off by default.
- An agent installed with npm that no longer starts after its update is
  reinstalled at the version it had before, and the broken version is
  skipped. If that reinstall fails too, the agent shows the error. An agent
  updated by its own tool, like Grok, gets no rollback: a failed update shows
  its error.
- An agent program you copied into a folder yourself, such as OpenCode 2's,
  is updated by Boite from the agent's published package. Only that file
  changes. If the new version does not start, the one you had comes back and
  the new version is skipped. If Boite cannot write that folder, the error says
  so and what to do instead.
- After a failed update, Update or Try again first checks the agent's version
  again. An agent that already has the newest version leaves the list.
- An agent whose newest version Boite cannot read shows Checks by itself and
  Run its updater.

The sidebar's update card and Update all include agent updates too.

## What happens to running agents

### During an app update

Agents and terminals keep working while Boite restarts. What they did
meanwhile shows once Boite is back.

- Queued messages stay queued and run on the new version.
- Some versions also replace the part of Boite that runs the agents. A server
  then waits until no turn and no terminal runs before it installs, and
  Cancel ends the wait.
- A turn that was cut all the same continues as Resumed after a restart. The
  agent is asked to check the results of interrupted commands before going
  on.
- If an agent is being installed or updated at that moment, Boite restarts
  when that ends.
- A conversation you stopped stays stopped, and so does work that you ended by
  closing Boite: the conversation shows a reason and a Resume button.

After a crash or a power cut, what was under way goes on as soon as Boite is
back. When many conversations come back, their agents start one second after
the other. After more than an hour all of it waits for you, and each
conversation has a Resume button.

Go on by itself after an outage, in Settings, General, under What agents may do
alone, changes that hour: Never, up to 1 hour, 6 hours, a day or a week, or
Always. It counts the same after an update, a restart, a crash and a power cut,
and each machine has its own. A longer time means that paid work starts alone on
a machine that was off. A conversation you stopped, and what you ended by
closing Boite, wait for you whatever it says.

An update that keeps conversations in another form brings yours into it once,
after it starts. When that lasts, Activity shows Bringing your conversations
into the new version. The conversation you open comes first, and until all are
there, search and usage know only some of them. The disk needs room for both
forms: when it lacks some, Activity shows The disk is nearly full with the space
to free, and the other conversations come in by themselves after that. What was
there before stays in the same data folder, unchanged. This one update ends the
terminals that are open: finish what runs in them first.

### During an agent update

The update card lists the conversations holding each agent update when the
machine reports them. Pick one to open it on that machine. Installation
continues automatically once the agent is free.

An agent update never cuts a tool call. Each running turn goes on until no
tool runs and no card waits for you, then pauses: the conversation shows, for
example, Paused while Codex updates. Once the update is done, the same turn
continues and shows Resumed after the Codex update, with the new version, or
Resumed: the Codex update failed.
Messages you send meanwhile wait in the queue and start on the new version.

- If other turns of the agent have not reached a pause 15 minutes after the
  first one, the paused turns go on and the update runs as soon as nothing of
  that agent runs.
- Stop during a pause ends the turn; the update goes on.
- An automatic update also waits, two hours at most, for background work an
  agent left running, such as a test loop or a dev server. An update you start
  by hand does not wait. Work it ended resumes on the new version.

## Going further

- [Install](install.md): downloads and channels.
- [News from Boite](announcements.md): release announcements and other messages from the team.
- [Machines](machines.md) and [server](server.md): updating other machines
  and a headless server.
- [Subagents](subagents.md) and [workflows](workflows.md): delegated work
  across restarts.
- See the technical reference on [desktop updates](internals/updates.md),
  [agent updates](internals/agent-updates.md),
  [restart handoff](internals/restart-handoff.md).
