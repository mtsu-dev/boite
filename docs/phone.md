# Use Boite from a phone

Pair your phone with a computer or server that runs Boite. The agents keep
running there while you read replies, send messages and approve requests on
the phone. Pair once to reach the machines in your [group](machines.md).

## Pick an app

| App | How to get it |
| --- | --- |
| Web app on iPhone | Open a machine's HTTPS address in Safari, then Share, Add to Home Screen. There is no iOS package. |
| Web app on Android | Open a machine's HTTPS address in the browser, then install Boite from the phone's Settings, General, Notifications screen, or the browser's install menu. |
| Android app, preview | Download `boite-mobile_<version>_android.apk` from a nightly release on the phone, allow the browser to install unknown apps, open Boite. It needs an ARM64 phone on Android 7 or later, and no Chrome. |
| Android app in Rust, on trial | Download `boite-window_<version>_android.apk` from a nightly release on the phone and open it. It installs as Boite Rust beside the app above, on an ARM64 phone with Android 13 or later. Its notifications come through Google Play services: it asks for them with your first message, or in Settings, Notifications. It is in the phone's Share list: what is shared waits in the box of the conversation you open next, and you send it. It finds no update by itself: install the file of a newer nightly over it. Remove a copy that came from elsewhere first: it has another key. |

The Android app checks for new builds. When Manage machines shows Update
available, tap Update. Open the APK your browser downloads and confirm
the installation. A nightly build carries the night icon, on the home
screen and in the app.

If your phone has the older Android app that opens Boite in Chrome, install
the one above, add the phone again from it, then uninstall the old one.

## Make your computer reachable

The phone talks to the machine directly. On the computer, open Settings,
System, Phone app and pick one way. Install, notifications and opening
offline need HTTPS.

| Way | Setting | What you get |
| --- | --- | --- |
| Tailscale | HTTPS through Tailscale, then Enable HTTPS via Tailscale | An HTTPS address on your tailnet. The phone needs Tailscale connected. |
| Local network | Reachable on the local network | The phone on the same Wi-Fi reaches the machine over plain HTTP. |
| Your own domain | Use another HTTPS address | Your reverse proxy's address, see [server](server.md#reach-it-from-other-devices). |

- The Tailscale card says what is missing and offers the way out. If Linux
  refuses the change, run `sudo tailscale set --operator=$USER` once.
- The local network switch applies at once, and running agents keep working.
  A link that only works on this computer offers Make it reachable on the
  local network, and a new link takes its place.
- On Windows, Boite opens only on private networks: press Allow in Windows
  Firewall when it blocks Boite, and mark a public network private first.

## Add the phone

1. On a computer, open Settings, Machines and updates, Add a device.
2. On the phone, open the Boite app and tap Scan the code, or send it the
   copied link and tap Paste the link.
3. The phone lists every machine of the group and opens on that computer.

- On a slow connection, Boite shows Starting while it loads.
- The code works once, for ten minutes: treat it like a password.
- Its row in Machines and updates is named after its system and browser,
  such as Android · Chrome.
- To take a phone out, press Remove from the group on its row there.
  A fresh link adds it again, including when the phone was offline during removal.
- On iPhone, add the Home Screen app from inside it, with its Scan button:
  it does not share Safari's storage, and the Camera app opens Safari.
- A link to a machine this device never met asks first: that machine sees
  everything you type.

## If the phone cannot connect

On Android, allow Nearby devices for the app that opens Boite, the browser or
the Boite app, in Android's Settings, Apps, Permissions. Troubleshoot, under
the waiting screen's buttons, walks through the checks; if the machine's own
address does not load either, check Tailscale, the VPN or the Wi-Fi.

## Use it

Conversations lists the same projects as the desktop. To list by project or
by recent activity, tap the filter button in its header and pick Projects or
Recent under View, as in the desktop's Filter menu, which also filters by
machine and shows or hides Done. The magnifying glass opens the search over
every conversation, project and command, as on the desktop. Tap a row to open
the chat. The gear opens [Settings](images/phone/menu.png).

| Conversation list | Open conversation |
| --- | --- |
| ![The conversation list with the bottom bar](images/phone/conversations.png) | ![An open chat with Panels in the header](images/phone/chat.png) |

- The bottom bar holds Conversations, Limits, Activity and Mochis. Limits
  shows how much each account has left; a dot on it means an account runs
  low. Activity's number counts what waits for you. New, in the conversation
  list's header, starts a conversation or adds a project.
- Contacts, when it is on, is the button beside the gear in the list's
  header. It opens the page that lists them and invites more. Its number counts
  unread messages; its arrow leads back to the list.
- Turned sideways, the phone keeps this layout.
- In Activity, tap a request type to see just those requests. All brings
  back the full list.
- At the top of Activity, Move to Done shows how many finished
  conversations and failures it will clear. Stopped turns, questions and
  permissions stay in the list.
  Mark news as read applies only to News from Boite.
- In a conversation the New messages line marks the first unread reply.
  Scroll to the bottom to clear it.
- Tap a question above the message box to open it. Answer in Activity opens
  it for you. Pick an option or type your answer in the question itself. Back
  folds it first. You can switch questions and come back to your picks without
  changing your message draft.
  Tap Answer to send. Sending stays visible until the machine replies. If
  the send fails, you can retry with the same choices.
- The gear at the end of each list's header opens Settings; Back, or the
  system's back gesture, returns to the list.
- A row reads as on the desktop: its status, or its time when it has none,
  beside the title, which may take two lines, then its project, its machine
  and its pull request, with the branch at the right. In Projects, a row with
  none of them leaves the branch to the conversation's three dots, which copy
  its name.
- Slide a row left for Pin and Archive. In a conversation, tap the three dots
  to pin, rename, find, archive or delete; Search all there opens the search
  over every conversation and command. Tap Panels to open the side panel.
  Archived, marked done or deleted, the conversation leaves you on the list,
  with its Undo. The app also opens on the list when it has no conversation
  to show you. Reloaded, the page reopens the conversation or the Settings
  page it showed.
- Enter writes a new line and the send button sends. With a physical
  keyboard, Ctrl+Enter or Cmd+Enter sends. Back closes the open sheet first;
  so does pulling its grabber down, or a tap above it.
- Pictures shrink to 2000 px on the long edge before they leave the phone.
- In the [agent's browser](browser.md), press Show, tap to click, drag to
  scroll and type in the field below the preview.
- Settings, General, In the conversation, Keep the screen on keeps the phone's
  screen lit while the conversation you look at, or one of its agents, works.
  It is off by default and set on each phone. Waiting for pull request checks
  or a merge alone lets the screen sleep. The screen may turn off again
  when the work ends, when the turn waits on your answer, when something
  covers the conversation, or when Boite goes to the background or loses its
  machine; it comes back on when you return to work still running. The web
  app needs HTTPS and a browser that can keep the screen on (Safari 18.4 for a
  Home Screen app). If the phone refuses, often under battery saver, the switch says
  so and Boite asks again at the next start of work.

Open the three-dot menu to move a conversation when it offers Move. Its plan
appears in the chat. On a phone connected as the owner, Settings includes
Providers, Plugins, MCP Servers, Instructions and skills, Browser, Voice,
Memory and processes, Task manager and Diagnostics, with Worktrees under
General. A paired phone gets Voice too, which shows whether the machine is
ready to dictate and turns dictation on or off on that phone alone, and the
task manager. The owner can open the terminal, with each shell in its own tab.
Keyboard shortcut settings, server settings and conversation forks are on desktop.

## Without a network

- The phone keeps the conversations you opened last, up to eight for each
  machine. Without a network they open from that copy: the line above the
  message box says how old it is, as in "copy as of 14:02". The copy is
  read-only until the machine answers, then it catches up in place.
- In a conversation that was open when the network went, keep writing. Your
  messages wait on the phone and go out in order, once each.
- Stop, and your answers to questions and permission requests, wait too, and
  the line above the message box says so. A Stop only ends the turn you
  pressed it for.
- A photo starts to leave as soon as it is in the message box, and a bar on it
  shows how much of it has left, before Send and after. If the network goes
  meanwhile, the photo goes again by itself. Take it out of the box and it stops.

## What a phone may do

A paired phone is limited to this:

| It can | It cannot |
| --- | --- |
| Read, start and answer conversations and the agents' cards | Change settings or sign agents in |
| Add, rename or archive a project on a machine of the group. Renaming or archiving moves no file | Use the home folder, a folder that contains it, a disk root, Boite's data folder, a login folder such as `~/.codex` or folders like `.git` and `.ssh` as one |
| Read the plan in a conversation, the task manager in Settings and the Changes and Files panels. Use an emulator in the Device panel, watch a window in the Window panel and answer its capture request | Edit files, type in a watched window or open the terminal |
| Click and type in the agent's browser, on sites signed in on that machine | Run scripts in it |
| See the devices in Machines. When it reaches no machine of the group, pair itself again there with a new link | Add or remove other machines and devices |
| Follow the mochis, stop subagents and apply or refuse a change a mochi proposes on a card, as it stands. Any paired device can, not only a phone | Create a mochi, change its settings page or resume subagents: those stay on the computer running Boite |
| See the version of the machine it shows and Check for updates | Pick the channel, turn on Install updates by itself or install an update |

When an existing project includes the home folder, the phone's Files and
Changes panels hide its login folders. A project kept inside a login folder,
such as `~/.codex` or `~/.config/gh`, shows nothing to the phone. Projects in
cloud storage and work folders such as `~/.worktrees` remain readable.

## Notifications

1. In an app installed from an HTTPS address (on iPhone, the Home Screen app
   on iOS 16.4 or later), open Settings, General, Notifications, Enable
   notifications. In the Android app, skip to step 3.
2. Tap Send test notification to check the push service accepts it.
3. Choose which alerts this phone receives. Approvals, Questions and
   Direct messages from a mochi start on.
   The Android app also offers App updates, a silent notice once per version
   when you can install an update on your channel. Boite respects alerts you
   already turned off.
4. Turn on Other questions to also hear of the cards an agent leaves with
   `boite ask` while it keeps working. Finished, Errors and Limits are
   also optional.

The app gets the notifications of the machine it was installed from, and
through it those of every other machine of the group. A finished turn waits
while you watch that conversation on another device, and reaches the phone at
most 45 seconds after you stop.

While you use the desktop app with another conversation of the same machine in
front of you, the Finished alert waits up to two minutes. It comes sooner once
you leave the computer, and not at all if you read the conversation first.
Boite in a computer's browser does not count, nor does a second phone: then
the alert comes at once. One that still waits when Boite stops comes after its
next start.

Errors, Direct messages, questions and approvals never wait for that.
Questions and approvals arrive at once
unless you're already reading the conversation on this phone. If you
answer elsewhere, the alert clears when the phone gets the answer or
refreshes the list of requests.
Opened over plain HTTP, the screen says so first and its switches stay greyed
out.

## When the connection drops

An installed HTTPS app opens even with the machine off and shows Connecting
until it is back, or opens on another machine of the group that answers.
Where it can, the phone keeps a saved copy of the lists and recent
conversations, as [machines](machines.md#when-a-machine-is-off) describes, and
names the machine as it last answered rather than by its address. A prompt typed in a conversation already open waits
on the phone and leaves when the machine is back, even if you closed the app.
Another network, a VPN or a blocked port all end on the Waiting for your
computer screen.

## Limits

- Boite needs Safari 15.4 or Chrome 111 (17 or 114 for the full layout).
- An installed web app reaches only the group of the machine it came from.
- Notifications need the machine on, and delivery is not guaranteed.
- Over plain HTTP on a local network, anyone on that network can read the
  traffic. Tailscale or HTTPS keeps it private.

## Going further

- [Machines](machines.md): groups, several computers and switching.
- [Server](server.md): a machine without the desktop app, or on Android.
- [Mochis](mochis.md): the Mochis tab.
- [Contacts](contacts.md): other owners' Boites, behind the Contacts button beside the gear.
- See the technical reference on [phone](internals/phone.md), [Android app](internals/android-native.md).
