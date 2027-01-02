# Troubleshooting

If the desktop app stops responding, [restart the local
engine](#restart-an-unresponsive-desktop-app). If you can still open
Settings, choose Diagnostics on the affected machine. Check Problems before
exporting a report.

## Restart an unresponsive desktop app

If Boite on this computer stops answering for 30 seconds, the desktop app can
offer Force restart. Confirm to restart the local engine. Agents and terminals
keep working meanwhile, and what they did shows once Boite is back. A turn that
was cut all the same goes on from its last saved state. An open incognito draft stays in the desktop app during the restart.

## Read the log

![Diagnostics with grouped problems and the option to export anonymized logs](images/settings-diagnostics.png)

Open Settings, Diagnostics. Each machine keeps its own log. The page works
on the desktop and on a phone connected as the owner.

- Status: the errors and warnings of the last 24 hours, then Report a problem
  and Export anonymized logs. Open This machine for the Boite version, the
  system, how long the core has run and the log files with their sizes.
- Problems: warnings and errors of the last 24 hours, grouped by kind, errors
  first. It shows only when there is one. A row says what happened in the
  app's language, and a sign-in problem names the provider of the account.
  A kind Boite has no sentence for says where it happened: Boite on this
  machine, the desktop app or the interface. Open a row to see the latest log
  line, where it came from and the conversations it touched.
- Log: press Show the log to see the records, newest at the bottom. Filter by
  Level, Source, Conversation, text and Period. New records appear while it is open.
  Load older goes further back.

Settings, Memory and processes holds Resource limits and Task manager
([task manager](task-manager.md)).

The files themselves are in the `logs` folder of Boite's data folder, on the
machine that runs the agents. On Linux that is `~/.local/share/boite2/logs`,
or under `$XDG_DATA_HOME/boite2` when you set that variable.

If the page says Boite on a machine is older than these diagnostics, its log
still shows, but update that machine for the status, the export and the
report ([updates](updates.md)).

## Export a report

1. In Settings, Diagnostics, press Export anonymized logs.
2. The file holds the last 24 hours, up to 20,000 log records: environment,
   grouped problems, conversations and the timeline.

The desktop app saves the full report in Downloads, including reports larger
than 5 MiB, and the line under the buttons names the file and its folder. If it prompts you to update Boite on the machine that produced the
report, update it in Settings, Machines and updates, then retry. A phone offers
its share sheet when it can, and a browser downloads the file. The machine
that runs Boite also keeps its ten newest exports in `logs/exports`.

An export is anonymized: project paths and names, your user and machine
names, emails and private addresses become placeholders. Conversation ids stay, so
a developer can follow one conversation. A project keeps the same placeholder
across exports of one machine.

## Report a problem

1. In Settings, Diagnostics, press Report a problem.
2. Fill the Title and What happened: what you did, what you expected and what
   you saw. The title holds up to 200 characters; the count shows from 180.
   What you typed stays if the dialog closes with Escape or a click beside
   it, until you press Cancel or the issue is created.
3. Leave Include anonymized logs on, or turn it off.
4. Press Preview and read the text of the issue.
5. When the GitHub CLI is signed in on the machine that runs Boite, press
   Create the issue: the issue is created on the Boite repository and its
   link shows. Otherwise press Open on GitHub: a prefilled issue opens in your
   browser, with a shorter text than the preview, and the page names the
   export file to drag into it.

Agents can read anonymized logs is on by default. An agent can then check
whether Boite itself failed and draft an issue about it. It reads the
anonymized view only, and only records about its own conversation and the
ones it started. Turn the switch off on the same page to stop it.

## When saved data is damaged

A full disk, a power cut or an edit by hand can damage a file of Boite's data
folder. Boite never repairs, replaces or deletes that file by itself. It tells
you which one it is and leaves it as it was. Close Boite before you move or
copy any of these files.

- "Some of what Boite had saved cannot be read", in
  [News from Boite](announcements.md): one record, such as your settings, no
  longer reads. Boite starts with its default for it. Look over your settings,
  and change one to save them again. What was there is kept in the `unreadable`
  folder of the data folder. For as long as that folder is there, Boite deletes
  no old conversation or worktree by itself. Delete the folder once your
  settings are right. If the record was the list of your machines and devices,
  they wait until you put that right: move its file out of the folder to begin
  a new group, then add them again.
- "The keys of this machine cannot be read", in News from Boite: `keys.json` is
  damaged. Your conversations are all there, but your other devices, machines
  and contacts do not recognize this machine any more. Put a copy of the file
  you saved in its place, then start Boite again. Without a copy, move the
  file away: Boite makes new keys at its next start, and you add your devices
  again. Until then, phones get no notification from this machine.
- "boite.db is damaged, so Boite cannot open your conversations": Boite does
  not start. Move `boite.db` to another folder, with `boite.db-wal` and
  `boite.db-shm` if they are there, and keep them. Then put a copy you saved
  in its place. Without a copy, Boite starts with no conversations.

Once you have closed Boite, `boite.db` alone is a complete copy of your
conversations and settings. While Boite runs, its latest changes are in
`boite.db-wal`.

## Common problems on macOS

- If Boite says that this Mac has no Git, run `xcode-select --install` in a
  terminal and accept Apple's window, or install Git another way. Boite and
  its agents work without Git, but show no changes, branches or worktrees.
  Boite finds Git as soon as it is installed.
- Boite refuses to open the first time: that build is signed ad hoc, not
  with a Developer ID ([install](install.md#install-on-macos)). Allow it in
  System Settings, Privacy & Security, or run once
  `xattr -cr /Applications/Boite.app`.

## Common problems on Linux

- The package does not start: Boite needs glibc 2.35 or newer (Ubuntu 22.04
  or later) and WebKitGTK 4.1.
- An AppImage does not start: install FUSE 3 (the `fuse3` package) and make
  the file executable.
- An empty window, or one that closes by itself, on the NVIDIA proprietary
  driver: start Boite with `WEBKIT_DISABLE_DMABUF_RENDERER=1`, from a terminal
  or in its launcher. Boite sets it for you on X11 and with a driver older than
  620. On Wayland with a later one the card draws the window. A value you set
  yourself wins.
- The window is slow or stutters: Boite stills its animations by itself
  after a few seconds on a computer that cannot keep up, the Getting started
  pictures included. If it is still slow, start Boite with one of these
  variables set, from a terminal or in its launcher:
  - `WEBKIT_DISABLE_DMABUF_RENDERER=1` draws the window without the DMA-BUF
    renderer. It helps most on a computer without a working graphics driver.
    The AppImage sets it for you, unless an NVIDIA card draws the window;
    `WEBKIT_DISABLE_DMABUF_RENDERER=0` turns it back on.
  - `WEBKIT_DISABLE_COMPOSITING_MODE=1` draws without accelerated
    compositing. It helps the AppImage about as much, but with the .deb it
    costs more processor time and turns off accelerated drawing.
- No built-in browser in the side panel: the Linux app offers your system
  browser instead.
- Dictation says it is unavailable: the Linux app cannot use the microphone.
  Open Boite in a browser connected to the same machine to dictate.
- "This computer cannot show notifications": Boite shows them with
  `notify-send`, which is missing or does not start. Install it
  (`libnotify-bin` on Debian and Ubuntu, `libnotify` elsewhere), then turn
  notifications on again. A click on a
  notification does not open the conversation.
- Keep this machine awake says the machine has no sleep inhibitor: Boite
  holds it with `systemd-inhibit`. Without systemd, the machine sleeps by its
  own power settings.

## Common problems on every system

- An agent is not found: at startup Boite looks in the usual installation
  folders, but does not read your shell configuration or every Node version
  manager. An agent that only exists in an interactive shell may stay
  missing.
- On macOS and Linux, a hard crash of the app can leave its core running.
- The CPU cap, focus protection and audio muting work on Windows only, and
  their controls are greyed out elsewhere. The memory guard works everywhere.
- "Claude Code did not start within 90 s": Claude Code stayed silent at
  launch twice in a row, often because one of your MCP servers never answers.
  Boite stopped it and tried once more with a new conversation that carries
  the history. Check your MCP servers, then send the message again.

## Going further

- [Install](install.md): system requirements per platform.
- [Updates](updates.md): getting a fixed version.
- [Privacy](privacy.md): what leaves your machine, reports included.
- [Task manager](task-manager.md): processes and resources per machine.
- See the technical reference on [diagnostics](internals/diagnostics.md),
  [platform readiness](internals/portability.md).
