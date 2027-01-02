# The phone

A phone is a device of a [group](groups.md): added once on any machine of the
group, it reaches all of them with one key of its own. It opens the UI served by
a machine and connects over authenticated WebSockets. Agents and the journal remain on the machine
hosting the core. The [native Android app](android-native.md) carries this same UI;
the separate [Android server](android-server.md) can host a core and agents on
the phone itself in Termux.

## Settings on a phone

The bottom bar opens Conversations, Limits, Activity and Mochis.
Contacts and Settings are pages, not tabs: the Contacts button and the gear at
the end of every list's header open them, and their header Back (or the
system's back gesture) returns to the list it came from. With several machines, or while the link is down, the gear
also wears the machine's dot and its name, and opens the machine settings.
The conversation list's header holds the display menu, the search and New
([the app on the phone](#the-app-on-the-phone)). A conversation
hides the bottom bar; its header holds Back, which carries a mark while
another thread waits on the user, the title menu and a Browser button. The
display menu offers the view, by project or recent, the project order, by last
activity or custom, and the grouping switches; an open search field carries the
same menu at its right end. The machine filter and a project's rules for
finished work stay in the desktop's menu. Project cards have a menu
for renaming them, their archived conversations and management. Renaming is
available to paired devices and changes only the display name. An existing custom order
also adds Move up and Move down. Actions follow the
connection's owner or paired-device permissions. The composer stays at the
bottom of the available viewport, above the keyboard when it is open. A touch
keyboard has no Shift+Enter, so where the primary pointer is coarse
(`pointer: coarse`, the question the app's other touch rules ask) plain Enter
writes a new line and the send button sends; Send now, when it appears under
the queue, interrupts the running turn or resumes a held queue. Plain Enter still
picks a slash or mention row. With a physical keyboard attached, Ctrl/Cmd+Enter
keeps its desktop behaviour ([keybindings](keybindings.md)). A browser does not report a physical
keyboard connected to such a device, so that keyboard's Enter writes a new
line too. A touchscreen laptop whose primary pointer is a mouse keeps Enter's
send.

Opening a conversation or draft, browsing projects and models, and dismissing
an overlay keep the touch keyboard closed. Automatic focus returns to the
composer frame or the dialog instead of a text field. This follows
`pointer: coarse`, including landscape phones and tablets. Tapping a field,
choosing Answer in writing, editing a message, or opening search explicitly
still starts typing. A terminal opens on its output and waits for a tap before
taking the keyboard. Desktop autofocus stays available.

At phone widths, Settings opens the desktop's families in order: App
(General, Voice, Appearance), Agents (Providers, Plugins and Brain for an
owner, then Limits and Usage), Connections (Browser for an owner, Machines)
and Advanced (System, Memory and processes, the task manager, Experiments in
a build that lists one, and Diagnostics; a paired phone gets the task manager
and Experiments only). General opens an index of
Conversations, Notifications, Archived threads and, for an owner, Worktrees,
with the Privacy and analytics switches at its foot. Experiments, when a build
lists one, follow the computer's desktop app until the phone flips one of its
own ([experiments](experiments.md)).
Each opens a screen of its own; the back button or browser
Back returns to the list. Theme and accent belong to the current device;
Appearance also holds the chat's files and previews switch, and leaves the
column width, the terminal, the workspace and the header's buttons to the
desktop. The notification screen names the connected machine that will send
its alerts, and offers to install the app while it is not installed.
Machines shows the group: its machines, which the phone switches to or
reconnects, and its devices, this phone marked as such. A phone that reaches no
machine shows **Scan the code** and **Paste the link** there, as on its first
screen ([adding a phone](#adding-a-phone)). Chrome uses `BarcodeDetector` when
available; the fallback loads jsQR on the first scan. Decoding stays on the
device. Other QR content leaves the scanner open. The camera requires HTTPS and
closing the view stops its tracks. A machine takes the hostname reported by its
core; its card can rename it.
Voice shows the connected core's dictation readiness. Engine installation and
API credentials stay in desktop Voice settings, including for owner sessions.
Usage has two tabs: Usage shows the connected core's tokens and API cost per
day, provider and model; Limits draws the core's subscription bars, read-only
([usage.md](usage.md)), under the switch that turns the owner's saved Douane or
CLIProxyAPI gateway on or off
([providers](providers.md#switching-the-gateway-from-limits)).

Owner sessions have an Automatic compaction row with common defaults and
independent settings for conversations, subagents and mochis.

Owner sessions also get Plugins, the same page as the desktop's: the grid
takes one card per row and a card's gear opens as a bottom sheet
([plugins](plugins.md)).

Keyboard shortcuts, the tour and server configuration have no row in the
phone's settings list. A link to the old Memory and processes or task manager
sections of Diagnostics lands on their own pages (`MOVED` in
`settings-tabs.ts`). A link or a
card can still open a supported detail page, subject to its permissions;
`MobileSettings.svelte` defines those pages. Project management is available
from each project card's menu. This smaller phone menu also applies to owner
sessions; it does not change RPC permissions. A paired device's Machines
page lists devices but leaves adding and removing them to the owner.

Device sessions receive only events corresponding to the state they may read.
Account login output, process traces, plugin state and core diagnostics
remain owner-only. Event permissions are deny-by-default in
`packages/contracts/src/access.ts`, just like RPC permissions, and `?fake=1`
with `principal=session` withholds the same events.

[Phone settings](../images/phone-settings.png) · [Desktop settings](../images/phone-settings-desktop.png)

## Listening on the LAN

The core binds `127.0.0.1` by default, which no other device can reach. `--lan`
binds `0.0.0.0` instead, and `--host` takes a specific address:

```bash
cargo run -p boite-cli -- core --lan
```

Settings, System, Phone app, Reachable on the local network saves
`listenOnLan`. The core opens a listener on each address of the network, and closes
it, as the switch says ([the door](rust.md#the-door)). Explicit `--host` or `--lan`
flags take precedence. The TypeScript core reads the setting at startup alone and
binds `0.0.0.0`.

So in the desktop app the switch also restarts the core through `core.restart`, owner
only: agents go on in the host ([closing and
restart](architecture.md#closing-and-restart)), and the shell starts that core again.
A link to add a device that names a loopback address gets no QR
code: on a phone it would name the phone. The Add a device panel says
so instead and offers Make it reachable on the local network, which saves the
setting, asks for the firewall rule on Windows, restarts and shows the new link. For a core the
desktop app did not start, a browser or another machine, the same button only saves
the setting: the core opens its listeners while it runs, and the panel draws the link
again once the setting is on and when the core says its new addresses
(`LanReach.svelte`; `?fake=1&lan=off` mints loopback links).

Without `--port`, the core reuses the port in `core.json`. A first run, or one
whose port another program took, tries 7337 to 7346 (7347 to 7356 for
`--channel dev`, `PREFERRED_PORTS` in `server.ts`), then any free port, and logs
the move; a phone then needs a new link. The fixed ports sit below 49152:
Windows lends 49152 to 65535 to outgoing connections and Hyper-V reserves blocks
of it at boot, so a random port from there could be gone at the next start. An
explicit `--port` fails when occupied. A listener on all interfaces puts the machine's
LAN address in the links that add a device, rather than loopback.

### Windows Defender Firewall

On Windows the core is Bun's own signed runtime renamed `boite-core.exe`
([releasing](releasing.md)), so the first listener outside loopback makes
Windows ask whether to let "Bun", published by "Oven", through. Windows creates
inbound block rules for it before anyone answers, and they stay if the prompt is
dismissed. An answer covers only the category of the network the machine was on,
public or private, so the same network classified the other way later blocks the
core again. In every case a phone gets a page that never loads.

Boite opens the core on private networks only. A public network (a café, a
hotel) is one Windows means to keep closed, so the core stays closed there too:
the owner marks the network private in Windows settings to reach the machine
from it.

`firewall.status` reads the enabled inbound rules naming the core's executable
and the category of each connected network, Tailscale's adapter aside since
Tailscale opens it itself, and judges the private networks alone. A block wins
over an allow, and a profile with the firewall off counts as allowed. A machine
on public or work networks only reads `public`, with no button: no rule of
Boite's applies there. `firewall.allow` runs one script as administrator
through Windows' own prompt: it deletes every inbound rule naming the executable,
then adds one named Boite that allows its TCP connections on the Private
profile. A rule from an older Boite that allowed every profile stays as it is
while the private network reads allowed: `firewall.allow` changes nothing then,
and only deletes it when it asks for a new rule. A refused prompt answers
`detail: 'cancelled'` and changes nothing. Both methods are owner only;
elsewhere than Windows the status is `unsupported`.

Turning on Reachable on the local network calls `firewall.allow` at once, while
the owner is at the switch, so once the rule is in place Windows' own prompt
never comes up; a refused or failed allow leaves it to come up at the next
start. While the core
listens on the network and Windows does not let it through, the Phone app card
and the Add a device panel say so, with Allow in Windows Firewall.
`?fake=1&firewall=blocked`, `?fake=1&firewall=unset` and
`?fake=1&firewall=public` show those states; `?fake=1&firewall=refused` shows
`blocked` with an administrator prompt nobody accepts.

Two things guard the socket whatever it is bound to. The `Origin` header must be
absent, one of the shell origins, the core's own origin, or an origin a machine
of its group gives or is served at ([groups](groups.md#devices)), and the first
frame must be `hello` carrying a credential within five seconds, or the socket
closes with `4001`. A phone reaching the core over the LAN passes the first check
with the core's own origin, and the second with its device signature.

## Adding a phone

On any machine of the group, Settings, Machines, **Add a device** draws a QR
code of this link:

```
https://boite.example.com/?grant=<32 random bytes, hex>
```

The phone's app opens on a screen with two buttons and nothing else: **Scan the
code** reads the QR code through the camera, and **Paste the link** takes the
same link, copied on the machine and sent to the phone, for a camera that cannot
read it. Either way the app makes its device key if it has none and is admitted
to the group with it ([groups](groups.md#devices)): it then lists every machine
of the group and opens on the one the link names. The link names the machine
that drew it, so it works from the native app as from a page a machine
serves. The installed iPhone app needs its own scanner because the Camera app
hands a link to Safari, whose storage the home-screen app does not share.

The owner must ask for a link, and startup logs contain neither grant nor key.
The grant inside the link is not the core token: it is 32 random bytes the core
remembers for ten minutes. The device's `hello` carries the grant with the
device's public key and its signature over that grant; the core spends the
grant, writes the device in the group, and forgets the grant on the spot. A link
used twice, or after its time, is refused by name; the same device asking again
after a lost answer gets the same answer. The core token itself stays in
`<dataDir>/core.json`, where the shell reads it, and travels nowhere.

On a machine with no HTTPS address, the link names an address written as
numbers, its tailnet one when it has one (`http://100.x.y.z:<port>/?grant=`):
a name over plain HTTP could be answered by the LAN's resolver
([groups](groups.md#the-network)). When its Tailscale is ready to serve it
(`tailscale.status` answers `off`), the card also offers **HTTPS via
Tailscale**, for the owner only and unless an admin policy locks
`network.tailscaleServe`: one click runs `tailscale.enable`, as the switch of
[Through Tailscale](#through-tailscale) does, and draws a new link through
`https://<machine>.<tailnet>.ts.net`, which names the machine. Tailscale in
any other state shows nothing more there; that switch explains it.

Close hides the QR code; the link stays valid until it is used or expires. The
devices of the group are listed in the same card as its machines, each with the
machine it was added on; **Remove from the group** takes one out on every
machine. A computer copies the same link and pastes it under **Join**: its own
core joins the group ([groups](groups.md#using-it)).

### When the phone cannot connect

A page sees a bare socket error whatever blocked it, and the machine never
sees a socket that did not reach it. Android adds a lock of its own: the app
that opens the page, a browser or the [native app](android-native.md), needs
Android's local network permission, shown as Nearby devices in its app
settings, before it reaches the local network. Android 17 makes it a runtime
permission (`ACCESS_LOCAL_NETWORK`); a Titanium install on Android 16 needed it
too (2026-10-15). No page can read it.

Under the waiting screen's buttons, **Troubleshoot**
(`ConnectTroubleshoot.svelte`) unfolds the checks one by one: Nearby devices,
on Android only, and the machine's own address to open in a tab, where a page
that does not load means the phone cannot reach it at all (Tailscale, VPN,
Wi-Fi).

The page is served by a machine, or packaged in the native app. Boite once
published it at a public address of its own; that site is retired, and no
core trusts its origin any more.

### Older links

`pairing.grant` still mints a link of the older kind, and `boite-core pair
--owner` one for another computer with full control ([server.md](server.md)).
Exchanged without a device key, such a grant becomes a session key for that core
alone. A phone that holds one sends its device key the next time it connects,
and signs from then on. Session keys are stored hashed in the journal.
`sessions.list` shows the owner every session with the client it said it was, its role and
when it was last seen, and a paired device its own row only; `sessions.revoke` closes its sockets and deletes the row,
and for a device of the group removes the device on every machine.

## What a paired device may call

`packages/contracts/src/access.ts` defines the paired-device method/event
allowlists; the real router and in-memory client enforce them before handlers.
They cover conversation lists, prompts, agent cards and permitted read-only
settings. Methods absent from the list remain owner-only, including newly
added methods. A refusal names the method, such as
`settings.set is for the owner only`.

An incognito conversation is hidden from every paired device but the one that
started it, in lists, counts, events and notifications
([drafts](drafts.md#incognito)).

A paired device adds projects with the same Add a project form, on the machine
it picks in it, once that machine's core says so (`CoreInfo.features.deviceProjects`;
an older core offers no button, and the form names it as too old). It browses folder
names with `projects.browse` and registers one with `projects.add`; nothing in
a folder is read before then. Browsing leaves out Boite's data folder, the login
folders below and the key folders such as `.ssh`, and refuses one that is asked
for by its path, with the same data as `projects.add`. The home folder and
folders such as `.config` stay open, since projects are found through them. That core checks the path, absolute and an
existing directory there, and refuses Boite's data folder, a folder inside it,
the home folder, a folder that contains it, a disk root, and a folder that is or is inside `.git`, `.ssh`, `.gnupg`, `.aws`, `.azure`,
`.kube` or `.docker`, and a folder that is, holds or is inside one of the home
folder's known login folders (each shipped agent's default folders, Muse Code's
and OpenCode 2's XDG folders included, `.config/gh`, `.config/gcloud`, the key
stores, `AppData`, `Library` apart from its cloud drives; `workdir.ts` has the
list, and `access.test.ts` checks it against every shipped descriptor), so a device's reads, which start from its
projects, never begin in one of them. Other folders of `.config` and boite's
own data folder stay usable. A project the owner already registered inside one
of those login folders gives a device no read either: Files and Changes refuse
it by the folder's name. The refusal names the path and the reason, and its data
(`ProjectBrowseRefusedData`, reason `device-kept`) lets the form say it in the
app's language. A paired device can
already start agents that run commands in those projects. `settings.set` and
`accounts.add` stay the owner's.

A paired device applies a mochi's setting card as it was proposed, once that
machine's core says so (`CoreInfo.features.deviceAgentSettings`; on an older
core the card keeps Refuse and the line that says only the computer changes a
mochi). `agents.settings.apply` runs the owner's checks and refuses a device
that sends a `value`. This holds for every paired device, a script paired to
send `agents.event` included, and a device can prompt a thread whose agent
then draws the card: pair only what you trust with your mochis' instructions,
model and rights. The mochi's settings page, creating a mochi, Boite's own
settings and mailbox access stay the owner's
([mochis](mochis.md#asking-to-change-a-mochis-settings)).

A paired device can manage project todos with
`todos.list`, `todos.add`, `todos.update` and
`todos.remove`, with `todos.updated` for every project. It confirms and removes
cards as the owner does; an agent only claims one.

The Changes and Files panels are read-only on a paired device: `git.status`,
`git.diff`, `files.list` and `files.read`, never `files.write`, Tasks or the
trace. The core runs git itself, refuses a device diff against any revision but
`HEAD`, and before every read checks that the thread's real working directory is
inside its project or the core's worktree folder for it; each path is then held
inside that directory, links included. A diff's old side is checked as the file
git reads at `HEAD`: a rename's origin, named by the device or taken from the
status, answers to the same rules and stays inside the thread's directory. Both
the name `HEAD` records and where today's links lead are checked, so a
`.aws/notes.txt` moved out stays refused after `.aws` becomes a link elsewhere. Inside
it a device still cannot read
boite's data folder, folders such as `.git`, `.ssh` and `.aws`, or files that
hold credentials (`.env`, `.envrc`, `.netrc`, `.pgpass`, Terraform variables and
state, private keys, Java keystores; `workdir.ts` has the list). Where every
CLI keeps its login is denied as a whole rather than by name: when the thread's
folder or its project is the home folder or holds it, a device reads none of the
home folder's hidden entries, `AppData` or `Library`, so a new agent CLI's folder
is covered before anyone lists it. `projects.files`, which the `@` menu of the
composer asks, names no file that the device could not read by these rules. The temporary folder and the cloud drives under
`Library/CloudStorage` and `Library/Mobile Documents` are not among them. A project
or shared worktree folder the owner keeps inside one of them (`~/.worktrees`, iCloud
Drive, the data folder) is a root of its own and keeps its reads. In a shared
XDG folder, the provider's declared login files and SQLite sidecars stay private,
including the targets of links. A paired device cannot add a nested folder
that directly holds a declared login file as a project. It can add projects
beside or inside that folder. A provider's declared dedicated roots stay
private as a whole. At a phone's width the Changes panel shows
the list, then one diff with Back and previous/next file; a file reads as wrapped,
numbered lines with no editor.

An owner holds the core token from `core.json` or an owner-paired session key.
Only owners can choose arbitrary host paths, administer providers or change
what the core trusts. [Machine routing](machines.md#isolation-and-tests) keeps
each connection's IDs, Store and actions on their owning core.

The link carries `?grant=` alone, with no `core=`, because the page it opens is
the one the core is serving: an absent `core` parameter means the origin of this
page. `?core=<url>` is the other form, for a UI served from somewhere else and
pointed at a core elsewhere, and `?token=` opens a page on a token one already
holds. The UI strips all three from the address bar on the first load and
never stores a grant: what it keeps is its device key, or the session key that
came back for a link of the older kind.

A link never replaces the stored core before its target has answered a hello.
When `core=` names a core that is neither this page's origin, nor one this
device already holds a key for, nor a machine of its group (as its members last
listed them), the page first asks whether to connect to that host. Anyone can
send a link that points at a core they run, and that core would see every prompt
typed afterwards. Cancel opens the stored core as before. A `core=` link to a
core the device already knows, or to a machine of its group, asks nothing. A
link scanned or pasted in the app asks nothing either: the owner just showed it.

## The app on the phone

The browser uses mobile navigation at 720 px and below. A bar along the bottom edge
(`MobileTabs.svelte`) holds the places: Conversations, Limits, Activity,
and Mochis when they are on. Limits (`MobileLimits.svelte`) shows the accounts'
quotas as Settings' Limits page reads them, and its tab wears the rail foot's
dot (`limitsNotice`) once an account runs low or out. Activity's tab counts the
conversations and contact requests waiting for you. Contacts, when they are on,
is a button in the list header beside the gear, with its unread count. Mochis counts the mochis
at work on every machine, as the desktop's switch does, in the waiting colour
once one needs you. Conversations lists
threads across connected machines. Activity lists waiting requests and unread
interruptions ahead of finished work. Move to Done and a middle click on the
desktop Activity button use `readableThreads` to call `threads.markRead` for
finished conversations only, on their respective machines. Mark news as read
dismisses announcements independently. Each list's header shows the
screen's name, its tab's word. The conversation list adds the display menu
(`DisplayOptions.svelte`, the desktop's own, with Projects or Recent under
View and the machine filter), the search, which opens the command palette, and
New, whose menu starts a conversation or, for owners, adds a project. A
project's head and the line under a title are the sidebar's own components
(`ProjectName.svelte`, `ThreadRowMeta.svelte`), and a limit is drawn once for
the bottom bar's page and Settings (`QuotaWindow.svelte`). A conversation, a mochi's
page and an open keyboard hide the bar; the conversation's header shows its
title over its project, and its machine once there are two.

Each row in the list leads with who runs the thread, the mochi's picture or the
provider's logo. A finger that slides a row left uncovers Pin and Archive
(`lib/swipe-row.ts`); a vertical drag stays the list's scroll and one row is
open at a time. A phone has no right-click, so the actions a desktop finds
there open from a tap: the conversation's title in its header lists Browser,
files and tools (the right panel), pin, rename, find in this thread, Subagents
when the thread has some, its branch to copy, archive and delete, and the `...` button of a row in
the list offers the same actions a thread keeps on a phone, with Mark done in
the list. A new title by the agent, moving to a project, the path,
coordination and the terminal stay on the desktop. A draft has no name yet:
its header draws no title, only Back and its Incognito switch
(`components/ThreadHeader.svelte`), and its screen's own heading asks what to
do, over its project and machine.

Under a conversation, the copy, edit and retry buttons show under the last
prompt and the last answer; any other message shows its row when tapped, until
a second tap on it or one elsewhere (`lib/message-reveal.svelte.ts`). A phone
offers no fork. The turn's footer line, time, duration and tokens, stays. The
composer's model chip names the model alone, without its account, and drops
whole words when the row is short.

Model, effort and action menus open as bottom sheets. The browser's Back, the
Android Back gesture and a mouse's back button close the top sheet, dialog,
context popup or right panel first, then return from a conversation to the
list it was opened from. Each of those owns one history entry
(`lib/mobile-history.ts`); closing it by a button removes that entry, so Back
never lands on something already closed. The conversation the app opens on has
no list behind it, and Back from there leaves the app as before.

Screens move as a phone's own do (`lib/screen-slide.svelte.ts`). A
conversation slides in from the right edge over the list it opens from, which
shifts a quarter of the width left under it, and slides back out on the way
back; a Settings page does the same over the Settings home. The right panel
comes in from the right edge and leaves by it, and a bottom sheet rises from
the bottom edge and goes back down. Only transforms move, over `--dur-3` with
`--motion-curve`, and the conversation keeps its full height on the way, so
nothing inside it reflows. Between the bottom bar's places, from one Settings
page to another and wider than 720 px nothing slides; under reduced motion
nothing moves. Safari's swipe from the edge, and Chrome's where it draws one,
already slides a picture of the screen underneath before the Back lands: what
that Back closes, a conversation, a page, the panel or a sheet, then leaves at
once instead of sliding a second time. The browser says so on the
`popstate` event (`hasUAVisualTransition`, Safari 18 and Chrome 118); on an
older one, a Back within a second of a finger lifted from the screen's edge
counts as the browser's. The app's own Back, from its buttons, always slides.

Every button on the chat, the list, the panel and Appearance registers a tap
19 px from its centre on either axis, and `--touch-target` is 44 px. Some controls
keep a small look and get a larger hit box, such as the machine's name in the
header, a panel tab's icon, which closes the tab, and the accent dots. Under a
finger, the outline rail beside the conversation is 44 px wide and says the
prompt that the finger is over as it moves along, and the text starts past the
rail. A switch sits in a label that
covers its whole row, so the row is its target. The end-to-end sweep in
`tests/e2e/mobile.test.ts` measures this with touch emulation on.
CSS `100dvh` sets the app height in a browser tab. An installed iPhone app uses
`100vh` when its top safe-area inset shows that the page extends behind the
status bar. WebKit can under-report `dvh` as well as `visualViewport.height`
on launch ([WebKit 254868](https://bugs.webkit.org/show_bug.cgi?id=254868)).
The root containers use the same height as the app. While a text field is focused and the keyboard
reduces the visible viewport, `visualViewport` keeps the composer above it and
the bottom navigation hides. Closing the keyboard restores the mode's height;
a shorter viewport reported during an iPhone app launch does not leave a gap
below the navigation.
Safe-area insets keep controls clear of the home indicator and screen cutouts:
the chat header, the full-screen right panel, and the Mochis and Settings pages
all start below the status bar of an installed app on a notched iPhone.

Draft text stays with its conversation. Four recent timelines are retained in
memory, each limited to 2,000 messages and 4 MB of text/image data, to preserve
reading positions across switches. The journal remains on the core. Settings
loads on demand, separately from the chat's initial JavaScript and stylesheet.

[Reconnection and prompt retries](machines.md#connecting-a-machine) replace
unresponsive sockets and reload messages/cards without replaying arbitrary RPCs.
Uncertain prompt retries retain `clientRequestId`; schema 11 atomically records
the accepted turn and content fingerprint. Different content is refused, and
changing a selection before retry creates a new ID. This applies to every driver.

### Oldest browsers

The UI starts on Safari 15.4 (iOS and iPadOS 15.4) and Chrome 111 or newer. The
build target lowers syntax only, so what those engines lack is refused where it
would ship: `packages/ui/vite.config.ts` fails the build on a regex lookbehind, a
copying array method (`toSorted`, `toReversed`, `toSpliced`),
`AbortSignal.timeout` (Safari 16) or `URL.canParse` (Safari 17, `parseUrl`
instead) in any chunk, and
`src/lib/browser-floor.test.ts` checks the sources the same way. A lookbehind is
a parse error before Safari 16.4, and one in a startup chunk used to leave iOS 15
with a blank page.

The floor check covers syntax and methods. The CSS/DOM features below require
Safari 17 and Chrome 114 for the complete layout:

| Feature | Safari | Chrome | Without it |
| --- | --- | --- | --- |
| `color-mix()` | 16.2 | 111 | The shared accent tint has a plain fallback; a few one-off tints are not drawn. |
| Container queries | 16.0 | 105 | The narrow rules are ignored and the wide layout stays at phone width: the panel's Agents surface and the usage limits (`<= 520px`), the usage table's hidden columns (`<= 560px`, `<= 420px`), the plugins toolbar and grid (`<= 560px`), the onboarding scenes (`<= 400px`). The changes list keeps the diff under it, which is its phone layout anyway. |
| Popover API | 17.0 | 114 | `lib/floating.ts` calls `showPopover` only when it exists, so the phone menus and their backdrop are not moved to the top layer. A menu inside the composer is then placed against the composer's glass layer instead of the viewport, and can land off its anchor. |

This table describes features in the built CSS and `lib/floating.ts`. It does
not record real Safari 15/16 device testing.

The HTML paints a localized Starting message while the app files load. On a
fresh phone, the scan and paste controls can open before the conversations
navigation is fetched. A browser under the floor fails to parse the app, so
`main.ts` never runs. On `load`, an inline script in `index.html` replaces the
status with a notice listing the browser versions Boite needs. A
browser that has `Array.prototype.at`, `Object.hasOwn`, `structuredClone` and
`oklch()`, which Safari 15.4 and Chrome 111 are the first to have together,
failed before the entry ran instead, most often on a chunk lost on the way
(offline, a dropped connection), sometimes on a startup module that threw: the
page says the app could not load, offers Try again, and loads again by itself
once the browser is back online.

## Pictures and videos

Screenshots and photos shrink before they leave the phone: 2000 px on the long
edge, JPEG or PNG, HEIC converted to JPEG by Safari. A turn takes fifty
files ([development.md](development.md#file-attachments)). While a question
waits, the composer's paperclip attaches them to the answer.

A picture or a video in the thread opens full screen (`ImageViewer.svelte`).
Pinch or double-tap to zoom, drag a zoomed picture to pan, swipe sideways to
the thread's other pictures and videos, and drag down to close. Share opens
the system sheet with the file itself, so Save Image or Save to Files keeps it;
where the browser has no share sheet, the file downloads. A remote file is
fetched on the first tap, which may come too late for iOS to open the sheet:
the viewer then says the file is ready, and the next tap shares it.

## HTTPS and installation

HTTP on a LAN opens the chat, but service workers and push need a secure origin.
Use HTTPS for a phone; `localhost` is the development exception. The core does
not terminate TLS. A reverse proxy serves the UI and `/rpc` on one HTTPS origin.
For example, with Caddy on the same machine as a core listening on port 7337:

```caddyfile
boite.example.com {
    encode zstd gzip
    reverse_proxy 127.0.0.1:7337
}
```

### Through Tailscale

On a tailnet the phone is already on, Settings, System, Phone app has
**HTTPS through Tailscale**. It reads the `tailscale` CLI (found on `PATH`, or
where the installers put it on Windows, macOS and Linux; `BOITE_TAILSCALE_CLI`
names another) and says which of these it found, with the way out of each:

| State | Meaning | Offered |
|---|---|---|
| `missing` | no CLI | the download page |
| `stopped` | the daemon does not answer or is not running | connect, then **Check again** |
| `needs-login` | signed out | Tailscale's sign-in page |
| `https-disabled` | MagicDNS or HTTPS certificates off for the tailnet | the admin DNS page |
| `off` | ready, nothing served on 443 | **Enable HTTPS via Tailscale** |
| `on` | 443 proxies to this core | **Pair a phone**, **Disable** |
| `conflict` | 443 serves something else | **Replace…** after a confirmation |
| `error` | the CLI refused (operator rights) or timed out | **Check again** |

Enabling runs `tailscale serve --bg --https=443 http://127.0.0.1:<port>`, sets
the public URL to `https://<machine>.<tailnet>.ts.net` (the origin gate already
admits it) and mints a phone link through it. The **Add a device** card offers
the same action, **HTTPS via Tailscale**, when it shows a plain HTTP link and
the state is `off`. A tailnet that never allowed Serve
answers with a consent page, offered as **Allow Serve**. Disabling runs
`tailscale serve --https=443 off` and clears the public URL if it is still the
tailnet one. Another target already on 443 is never replaced without the
owner's confirmation. The CLI's own output never reaches a client, since a
failing command can echo an auth key: failures are reduced to a label. The
three methods, `tailscale.status`, `tailscale.enable` and `tailscale.disable`,
are owner only. A machine with no window has `boite-core tailscale [status|on
[--replace]|off]` ([server.md](server.md)).

Replace the example hostname with a domain pointing at the proxy. Caddy needs
access to the ports required for its certificate challenge and public HTTPS.
Keep the core bound to loopback when the proxy is local. A private VPN still
needs a certificate the phone trusts for PWA features.

Set the matching origin in Settings, System, Phone app, Use another HTTPS
address. A headless
core accepts `--public-url https://boite.example.com` or `BOITE_PUBLIC_URL`.
This saves `settings.publicUrl`, uses it in new links to add a device, and
permits that exact browser origin at the WebSocket gate; the other machines of
the group accept it too. An address copied from the browser bar with its
trailing `/` is stored as the bare origin; an address with a path is refused,
because those links cannot point into a proxy's subpath. Clearing
the setting returns links to the core's local address. No wildcard origin or
forwarded header is trusted.

On iPhone, open a machine's HTTPS address in Safari, choose Share, then Add to
Home Screen. On Android, use Install Boite in Phone app or the browser's
installation menu. Open the installed icon and add it
from inside Boite. On iPhone, installation does not copy the browser's
localStorage, where Boite keeps its device key, so the installed app is added on
its own even if Safari was. Its first screen offers **Scan the code** and **Paste
the link**, nothing else. Show a fresh QR code on any machine of the group and
scan it with that button, or copy its link there and paste it; the iPhone Camera
app opens the browser instead, which the installed app's screen says.

A missing or revoked key opens that recovery screen, narrow or wide (an iPhone
on its side), instead of a stale page. A network outage offers
reconnection without discarding the saved key. The scan and paste buttons stay
while a replacement key is being exchanged, and a rejected link can be replaced
without leaving the screen. After pairing, the saved device key is reused on
subsequent opens. Installing a PWA and using Web Push require no Apple Developer
account.

`packages/ui/public/sw.js` caches the files for later opens. It is plain
JavaScript that Vite copies to `dist/sw.js` with one change, the build id in
its cache name, and `lib/sw.ts` registers
it after the first paint, never before: the registration must not delay what the
user sees. It registers only where it helps: the core's own http(s) origin; the
native app's mobile build ships none. The Tauri shell loads the identical build from `tauri://`, where the
files are already on disk, and `?fake=1` runs on the in-memory client with no
core behind it; both are skipped. A registration that fails is one
`console.warn`, and the app runs on.

## What is cached, and what never is

Each build uses `boite-ui-v9-<build id>`, where the build ID hashes the asset
filenames. Vite stamps it into `dist/sw.js` before compression. Activation
removes the older `boite-ui-` caches with their hashed assets, but for the last
one: a phone whose core takes more than 100 ms to answer opens on the shell it
has, so after an update that page still asks for files that the core no longer
has. Other applications' caches are left alone. Development uses unstamped `boite-ui-v9`.

| Request | Rule |
|---|---|
| a navigation | network first, the precached shell after 100 ms; `/window.html`, the [window as a page](rust.md#the-window-as-a-page), falls back to its own copy |
| `/assets/` | cache first, then the cache of the build before, stored on its first whole 200 |
| `/fonts/`, `/icons/` | cache first |
| `/rpc` | never cached |
| anything carrying an `upgrade: websocket` header | never cached |
| `/sw.js` | never cached |
| `/manifest.webmanifest` | never cached |

`/window.html` is never precached: the page writes its own copy into the cache of the build once it runs.

Live conversation state stays on the socket. The worker and manifest must be
revalidated so a new build can replace cached assets.

The core serves the matching headers. `/assets/`, whose names are content
hashes, is `public, max-age=31536000, immutable`. The shell, `index.html`,
`/sw.js` and `/manifest.webmanifest` are `no-cache`, and every static answer
outside `/assets/` carries an `ETag` and a `Last-Modified`, so their revalidation is a 304.
`/fonts/` and `/icons/` keep their names across builds and are
`public, max-age=86400, stale-while-revalidate=604800`, which also spares a
phone on plain http, where no worker registers, the fonts on every load. `/sw.js` also carries
`Service-Worker-Allowed: /`, which is what lets a worker served from that path
take the whole origin as its scope. A header test in
`packages/core/test/server.test.ts` reads them out of the served build, and an
end to end test stops the core, reloads the page and watches the shell paint
anyway.

Installation reads the entry HTML and precaches the hashed assets it names in
a `src` or `href`, the default fonts, icon and manifest, and one catalogue from
the locale map of an inline script: the language the page last spoke, which it
writes beside the notification words, else the device's first language the
build has, else English. The app mounts only with a catalogue, so an offline
open needs it as much as the entry; the other languages stay on the wire until
someone picks one. Once a connection is accepted, the app asks the worker
to store the phone navigation, conversation list, chat and agent views listed in
`boite-offline-conversations`. An inline script of the build preloads the views
beside the entry, reusing the document's links: the desktop ones on a desktop,
the offline ones on a phone that already holds a machine. A fresh phone pairs
before the views load, so it preloads none. Every phone asks first for the 9 KB
that sign its hello, which used to wait behind the 256 KB of the conversations,
and asks right after its first picture, which those scripts held back by 40 to
56 ms with a processor four times slower
(`tests/e2e/phone-startup.test.ts`, `tests/e2e/offline-phone.test.ts`). Every
successful navigation refreshes the offline
HTML. Network errors and HTTP 5xx responses fall back to that cached shell.
Secondary screens are cached when opened; an uncached Settings screen names
the missing connection instead of silently failing.

## Notifications while closed

General, Phone app enables Web Push for the current pairing. On iPhone this
requires a Home Screen web app on iOS 16.4 or later. Permission is requested from
the Enable notifications button. Send test notification reports whether the
push service accepted a test; delivery still depends on the device and service.

The core generates VAPID keys on first use and keeps them in private journal
settings. `push.status`, `push.subscribe`, `push.unsubscribe` and `push.test`
operate only on the authenticated pairing. Subscription URLs and encryption
keys are not placed in events or logs. The encryption library loads on demand.
Each push is sent with a high urgency, since Android holds any other one back
while the phone sleeps, and the push service keeps it for half a day for a phone
that is off or without a network.

Finished turns, errors, permission requests and questions trigger notifications
through the shared core event bus. Stopped turns do not, and neither do the
turns under a thread that are not news of their own: a delegated agent's turns
(its parent's next turn reports the result), a parent's turn that ends while
its agents still work, a mochi's quiet wake
([mochis](mochis.md#quiet-turns)) and a context compaction. Permission
requests and questions notify whichever thread asks. A desktop toast follows
the same rule, from `notifiesOnFinish` in the contracts. A click opens the
conversation, preserving an existing page and its drafts. With no page open,
the worker opens `/?thread=<id>`, or `/window.html?thread=<id>` when it was the window
that had the pushes turned on, which leaves `/home` in the cache `boite-notify` to say so: the page's own core opens that thread as it
boots, in place of the new-thread draft, and does not wait for other
remembered machines to connect. The worker only opens
URLs on its own origin. Enable notifications from the machine's own page, not
while viewing it through another machine's UI. A push another machine of the
group sent through this one carries that machine's id: the worker opens
`/?thread=<id>&member=<core id>`, and the page opens the thread on that machine
once the group has connected it.

An event makes one notification on a device. iOS shows every push and does not
let a tag replace a notification the page shows, so a page stays quiet when a
push brings the same notice: its own core pushes to it, or the notice is about
a member of the group, which forwards it to the device's push home.
`pushCovers` in `lib/notify.ts` requires the page's push switch, the granted
permission and a live browser subscription. Otherwise the page shows the
notice through the service worker whenever one is registered, since Android
Chrome refuses `new Notification` on a page. It uses the tag and data a push about that thread would: `thread-<id>`
for this page's own core, `thread-<core>-<id>` with `{threadId, core}` for a
machine of the group (`GroupLinks.coreOf`, handed to `lib/notify.ts` by the
workspace), so a later push replaces it and a tap opens the thread there. A
machine with no group id gets a `key` in the data, which the open window reads
through `openNotification`, and which the worker puts in the address it opens
(`?thread=<id>&key=<key>`) when no window is open or one refuses focus. Only a page without a worker builds the
notification itself.

Routine turn notifications wait while someone watches their conversation.
A phone watching the conversation skips its own alert. A different paired
device still receives a request if it enabled that kind. The worker and
the page use the machine and request ID as the tag for each decision.
An answer dismisses that notice. On reconnect, a complete read of questions,
permissions and secret requests also clears notices settled while the page
was closed. A suspended page catches up when it runs again. The desktop
notification switch still disables local toasts. A page reports its
conversation `attentive` in `threads.focus` while it is visible, in front and
used in the last 45 seconds (`lib/attention.ts`): the phone app in the
foreground on that thread, or the desktop window in front with it open. The
desktop shell answers what a webview cannot (`user_presence`): whether its
window is the one in front, and on Windows how long the whole session has gone
without a key or a mouse move (`GetLastInputInfo`), so a window left in front
of an empty chair or a locked screen stops counting. A browser counts input on
the page; a pointer that stays in place is none, though WebKit sends it a
`pointermove` each time the page moves under it. The page repeats its report every 10 seconds and the core believes it
for 25, so a phone that iOS suspends before it can say so (`pagehide`,
`freeze`) stops counting within that time.

The core holds back finished-turn pushes about an attended thread rather than
dropping them (`PushStore.notify`). Requests for input bypass this hold. A core
with no push subscription and no other group member prepares nothing: no reply
excerpt, no badge count, no forwarding. The check runs when the news happens, so
a phone that subscribes mid-turn gets the next one.
Each report carries `idleMs`, how long ago the page was last used while
attentive; use after the news arrived means it was seen, and the held push is
dropped. The page reports its first use after a quiet spell at once, at most
every 5 seconds. Otherwise the push goes when nobody watches the thread any
more: the page looks away, goes 45 seconds without use, disconnects, or lets
its lease run out. Someone who sends from the PC and walks away gets the reply
on the phone at most 45 seconds after their last input. A locked phone, an app
in the background, a window behind another one or a PC left alone never hold
anything back.

Another thread on screen holds back `finished` alone, and only on a computer:
a client that says `shell` in its hello and has the rights of the owner
(`State::at_computer` in `crates/core/src/hub.rs`), since a phone comes in as
a guest and a browser on a computer cannot be told from one on a phone. It
waits two minutes at most from the end of the turn (`AT_COMPUTER` in
`crates/core/src/push.rs`), and `threads.markRead` drops it as a use of the
thread does. Each alert that waits is a row of `news`, and a core that ends
hands none over, so it outlives the core. For a turn that began before its
start, the next one gives the desktop app 25 seconds to come back before it
takes nobody to be there. The machine where the turn ended decides, for the devices
it reaches through another member too: a computer that shows a thread of one
machine holds back nothing of the others.

The filter lives in the core: iOS
may revoke the subscription of a service worker that receives a push and shows
nothing.
The title is the thread's title. A finished turn's body is the start of the
agent's last message, markdown removed, on one line and cut at a word near 140
characters; a question or a permission request shows its text, else the tool
and its command or path (`notification-text.ts` in the contracts, shared by
the core's push and the page's notice). When there is no such text, the core
sends a generic English body with a `label` (`done`, `failed`, `needsYou`,
`connected`). The language belongs to the page, so the page writes the words
for those labels in the language it speaks to the worker's `boite-notify`
cache, again on each language change; the worker shows them in place of the
English body, which stays the fallback until the page has run once.

### Answering from a phone

A question opens from a single line above the message draft. Back folds it
before leaving the thread. Picks and written answers belong to the question
on its machine and survive folding and paging. The separate message box
keeps its draft. The card waits for confirmation from the core, and a
refused answer leaves the choices available for another try. A response
from another device updates the receipt in the conversation.

### Choosing which notifications

A phone starts with Approvals, Questions, direct messages from mochis and
silent alerts for installable app updates. Android's updater announces each
version on the selected channel once. Questions are those that hold a turn,
and two that do not (`pressing` on the question): what an agent asks with
the tool of its harness, and a `boite ask --wait`. Optional questions, left
with a plain `boite ask`, finished turns, errors and [limit alerts](usage.md#alerts) are opt-in.
The phone keeps an explicit list in `boite.notifications.phone` and honors
previously muted categories when it first reads the settings. Existing
phones without an explicit list also switch to these quieter defaults.
The desktop
keeps its five categories in `boite.notifications.muted`. The rows sit
under the notifications switch in General on the desktop and in Notifications
on the phone.
Local toasts read it (`shouldNotify` in `lib/notify.ts`). For Web Push the core
sends, so a subscribed device hands it over: `push.subscribe` takes `kinds`,
`push.kinds` changes them without subscribing again, `push.status` returns
them, and the switch off sends an empty list. The page records which machine
holds the subscription (`boite.web-push.home`, its address in this page), so a
change made while another machine is shown still goes there; the kinds are one
state for every machine of the window. A subscription stored without
kinds gets every kind. Every push carries its `kind` beside the `label`; a push
forwarded through the group carries it too, and the device's home machine
filters it by that subscription's kinds. A phone adds its exact filter as
`phoneKinds`. The original `kinds` stays readable by older cores. Until the
home machine upgrades, it cannot separate optional questions from the
others or deliver private messages independently of finished turns. A group
member sends the original kind plus `specificKind` for these two cases.
The test notification has no kind and
always goes.

Disabling removes the server subscription and unsubscribes the browser.
Revocation deletes the subscription with the pairing. Push services returning
404 or 410 retire the destination. Other delivery failures leave it subscribed
and write a generic diagnostic without the provider's credential-bearing body.

### The icon badge

The installed app's icon carries the count the window title shows: the threads
of every connected machine waiting on an answer or finished unread, archived
ones aside (`lib/badge.ts`, through `navigator.setAppBadge`). A push carries
the core's own count in `badge`, which the worker sets on the icon as it shows
the notification; zero clears it, and the test notification leaves it alone.
iOS (16.4 or later, installed app, notifications allowed) only runs the worker
for a notification it shows, so with the app closed the badge moves only when
one arrives.

### iOS push, checked

The path is: the installed app's Enable notifications asks the permission from
the tap, subscribes with the core's VAPID key, and stores the subscription with
`push.subscribe` against its pairing. A notification's payload is
`{title, body, threadId, tag, label, kind, badge}` (`PushPayload` in the contracts),
plus `core` when another machine of the group sent it through this core;
tapping it focuses an open window and posts it the thread, or, if the page
refuses focus or none is open, opens `/?thread=<id>` on the worker's own
origin, with `&member=<core id>` for such a push.

### One app, several machines

An installed web app belongs to one origin, and a subscription is bound to the
VAPID key of the core that served it. So one installed app receives the
notifications of the machine it was installed from. The other machines of its
[group](groups.md#notifications-through-the-group) send theirs through that
machine, which pushes them with its own key; the Phone app section says so once
subscribed. A machine the
page reaches through its own core says, in place of the switch, that its
notifications come with the ones enabled there.

## The agent's browser on a phone

The phone shows the agent's browser the way every client does
([the agent's browser](browser.md#watching-it)): the browser runs on the
machine of the conversation, the panel opens covered when the agent opens a
tab, and **Show** starts the live view. The phone needs no setting and no
desktop has to be open.

The view shows the chosen tab under an address bar with back, forward and
reload. Tap to click and drag to scroll, as on the phone itself. Tap a page
field and type in the input below the preview: Return sends the text and then
Enter, and Backspace in the empty input erases on the page. Navigation keys
and scroll buttons remain available without a hardware keyboard. A double tap
selects a word and **Copy** puts the page's selection on the phone's
clipboard. A tap on a page's drop-down list opens its options over the preview
([the agent's browser](browser.md#watching-it)). A computer has none of these controls: it types, scrolls, selects,
copies and pastes on the page itself ([the agent's browser](browser.md#watching-it)).

While the view is shown and the app visible, the core pushes the page's
pictures to the phone on a websocket of their own
([the agent's browser](browser.md#watching-it)): JPEGs sized to the phone's
screen (at most twice its CSS width, and its CSS width when the browser draws
without a GPU), some twenty-five a second while the page moves on a link that
carries them, up to sixty for a second after a tap, a key or a scroll,
smaller only when a picture wider than 960 pixels scrolls, and nothing while
the page rests. The phone acknowledges each picture, so a
slow link is sent the next only once the last arrived, and decodes one at a
time, the newest first. A stream that closes is opened again with a growing
pause, up to ten seconds. Pause, Hide, closing the view or hiding the app
closes it; returning to the app, regaining the network or reconnecting opens
it again at once. A core from before 2026-11-11 pushes nothing: the phone asks
it for one frame at a time, at most four a second, as it did then. This is a
live picture of the page, not a video stream with audio.
The toolbar's **Display** button offers phone, tablet and PC resolutions, custom dimensions from
240 to 3840 pixels, rotation and a fit-to-screen action. A page nobody sized
takes the size of the phone's panel; turning the phone resizes it, the
keyboard and a folding address bar do not. A resolution chosen there changes
the agent's tab too, as `boite browser resize` does, and stays until
**Fit this screen**; the reset sets the browser's window size, which stays
too. Preview zoom stays on the viewing device. At 100,
150 or 200 percent, drag to pan the enlarged image and use the arrow buttons
to scroll the web page. Changing resolution waits for a new frame before
accepting more input.

The core permits the paired device's `browser.remoteStatus`,
`browser.remoteFrame`, `browser.remoteStream` and `browser.remoteInput` only
for a subscribed conversation. Inputs must refer to the page its stream shows
or to a recent frame issued to that connection;
a tap or key after the page navigates or its viewport changes is refused, and
the address bar accepts only http and https addresses. The phone cannot use
`browser.command` or execute JavaScript. It can interact with the visible web
page, including sites signed in on that machine's profiles, so pair only
devices you intend to give that control.
## The limits

- What a phone gets with the core asleep is the app shell painting from disk, an
  empty chat, and "Connecting" in the sidebar footer until the socket comes
  back on its own. A phone that holds keys for other machines, those of a
  [group](groups.md), opens on one of them instead
  ([machines](machines.md#connecting-a-machine)). No offline history: the
  journal is on the core. Prompts
  written in a thread that was open before the connection went wait in the
  device's outbox (`docs/internals/machines.md`), and go out once it is back, even after
  the PWA was closed in between. Input that never reached the core requires a
  client to reconnect first. Once synchronized, the core runs pending prompts
  and draft starts with every app closed. Drafts, unsent replies and their
  attachments are shared by the owner's paired devices; incognito input stays
  in client memory.
- A phone is added with a QR code or a link somebody shows it, within ten
  minutes. There is no discovery on the network. Adding it
  once is enough for every machine of its [group](groups.md).
- The installed web app belongs to the origin it was installed from: it reaches
  the group of the machine serving it, and no other group.
- There is no iOS package. The Android package carries the UI itself
  ([android-native.md](android-native.md)).
- Push is a notification channel, not background execution. The core must stay
  running to run agents and send notifications; delivery is not guaranteed.
- The core must be reachable. A different network, a VPN, or a firewall that
  blocks the port all end at the same screen.
