# Machines and groups

Connect your own computers and servers in a group to use them from one
window. Each machine runs its agents against its own files. To share a
project with another owner, use [Contacts](contacts.md).

## Make a group

![The Machines tab with Add a device and Link from another machine](images/settings-machines.png)

1. On the first computer, open Settings, Machines and updates. The page opens
   on its Machines tab; under Connect, after the list of machines, press Add a
   device. A machine in no group starts one named after itself.
2. Press Copy link.
3. On the other computer, open the same page and paste the link under Link
   from another machine, in the same Connect section, then press Join. That
   machine joins the group, with the phones added on it. A machine already in
   a group with other machines must leave it first, so it shows no Join.

The link works once, for ten minutes, and whoever holds it joins: send it like
a password. Once the ten minutes are over, the card hides the code and the
link, says it expired and offers New link. Closing the card with its X cancels
a link nobody used yet: it lets no one in after that. A phone scans the QR code of the same card instead
([phone](phone.md)). Click the group's name to rename it.

A machine without a window joins from a terminal, on the account that runs
it. `join` reads the invitation on its standard input: paste it, then press
Ctrl+D.

```sh
boite-core group create Home
boite-core group invite
boite-core group join
boite-core group status
boite-core group leave
```

## Trust

Every machine of a group has full control of the others: it can invite or
remove a machine and add or remove a device. Group only machines that are
yours: a friend's computer or a shared server stays out. To work with another
person's Boite, see [contacts](contacts.md). A phone or a browser joins as a
device: it reads and drives conversations and configures nothing.

What machines say to each other is encrypted end to end. What a phone or a
browser says to a machine is as private as the network: private on Tailscale
or HTTPS, readable by anyone on a local network over plain HTTP.

## How machines reach each other

Tailscale is the expected network: each machine gives the others its tailnet
address. On one local network, machines also find each other once they listen
on it. When a device cannot reach a machine itself, it goes through another
machine of the group that can; Settings, Machines and updates shows Connected
through and the name of that machine.

If an update fails, the machine row names the app, server or agent and gives
the reason. For agents it distinguishes a failed version check from a failed
installation.

On Windows, Boite opens the local network only on private networks. The group
card says when the firewall keeps it closed, with Allow on private networks,
or when the network is public and must be marked private in Windows settings.

## Switch between machines

- Opening a conversation switches the chat and the composer to its machine.
- The machine button at the foot of the sidebar, or the display menu over
  the conversation list, narrows the list from All machines to one machine.
- The command palette (Ctrl+K) finds conversations, projects and machine
  names, this computer's too; picking a machine opens its Machines and
  updates page. It lists conversations by state: Needs you, Running, Recent,
  Done, then Archived once you type, each most recent first, before projects,
  mochis and commands. A conversation under Needs you says what it waits for,
  such as Answer or Allow or deny, with the question or command when it is
  known; Running holds the work agents do on their own. A new conversation's
  project picker lists every connected machine.
- Each settings page that belongs to one machine has a machine picker in its header
  once there is more than one machine to pick. It opens on the computer you
  are on, or the main machine in a browser or on a phone, whatever machine the
  open conversation runs on. A shortcut from a project's menu or an agent's
  request opens on that project's machine, and Limits page in the Limits
  panel or a limit alert opens on the machine it names. Appearance belongs to
  this device; for Experiments, see
  [experiments](experiments.md#how-the-switches-work).
- In a browser or on a phone that reaches several machines, Main machine
  chooses where Boite opens; Last one used follows you. The desktop app
  always opens on the machine used last.

Each machine's row in the group card holds its Machine name and Machine icon.
They are saved on this device. A server can set its own name, see
[server](server.md).

## Move a conversation

On desktop or phone, open the conversation's menu and choose Move to
another machine. The destination needs Conversations from other machines
enabled and a project for the same Git repository. For a project without Git,
the folder name must match.

The new conversation starts with recent messages as text and uses the same
agent and model when available. For Git projects, the new worktree carries the
current commit, staged and unstaged changes, and untracked files. Git transfers
can carry up to 8 MiB. Ignored files stay in the original checkout.

A move requested during a turn waits for it to finish. Sending a message or
archiving the conversation in the meantime cancels the request. Send or clear
any queued messages before moving. If the destination stops answering while
it confirms the move, the original conversation stays locked and the move
resumes once that machine reconnects. If the prepared folder disappears or
the destination's branch, commit or transferred changes differ, the
conversation stays on the original machine. After a successful move, the
source stays read-only and Open conversation opens the destination, even from
the archive. You can still pin, archive or delete the source. An agent can
propose a move in chat. You choose the machine.

A failed move keeps its destination worktree if its files have changed or
Boite cannot rule out a local writer while cleaning up untracked files.

## When a machine is off

Its conversations stay listed, greyed, and still open with what was last
read. A prompt you send there waits on your device and goes out once the
machine is back; then it runs with the app closed. A machine that is off does
not hold the others back: the window opens on one that answers. A machine
out of reach shows a hollow grey ring beside Offline. The machine button at
the foot of the sidebar shows a monitor with a green dot while every
machine answers, with the ring while one is offline, and a crossed monitor
once none answers. Pointing at it shows the same card a click opens, in the
same place: each machine on its own line with its own state. Offline is a
machine switched off, left alone. Connection lost is a machine that dropped
while you depended on it, such as one running a turn, with Reconnect beside
it, so two machines with the same name still say which one needs you. A click
or Enter makes the lines clickable to narrow the list to one machine; on a
touch screen a tap opens the full menu at once. The button's label counts the
machines where you must act, such as a machine that refused this device's
key, which offers Add again.

When the app starts while a machine is off, its list and the last 8
conversations you opened there on this device still show. Boite keeps no copy
of an incognito conversation, of one holding a Secret Drop card, or of one
over 512 KB, and none in a browser that cannot encrypt its storage. Each
opens with the copy this device kept, under a notice that says it is a saved copy: you can
read it, but nothing sends until the machine answers. In the desktop app this
also holds for this computer when its Boite does not start. Reconnect, or the
machine coming back, brings every conversation up to date and keeps the one you
were reading open. Removing the machine, or
the machine refusing this device, erases these copies.

## Group roles and switches

| Setting | Where | What it does |
| --- | --- | --- |
| Settings | Group card | Every other machine follows this one's settings. A setting changed on a follower stays there with a star; click the star to follow again. |
| Mochis | Group card | Hosts new mochis and the Contacts mochi. |
| Conversations from other machines | A machine's row | Accept moved conversations. Agents on other machines may start conversations in this machine's projects and add its folders. Off by default. |
| Mochis from other machines | A machine's row | A personal mochi on another machine in your group may use all active projects here except drafts. Off by default. |
| Builds between machines | A machine's row | Machines with this on run commands for each other, such as builds and tests. Agents send the files of their checkout along, and each command runs in a folder of its own. Shown for a Linux machine that has the `fleet` program. Off by default. |

The settings copy runs from a window connected to both machines, while it is
open. It covers conversation options such as tool summaries and automatic
compaction, keybindings, Install updates by itself when nothing runs and the
brain switches. Network settings, public addresses, provider sign-ins,
automatic agent updates and the three switches above stay on each machine.

Agents of machines in a group can find and message each other
([coordination](coordination.md)).

## Tell the rows apart

- A phone or a browser shows when it was added and on which machine, then
  Online now, or the last time it was online.
- A machine this window cannot reach shows Offline and when the group last saw
  it. Connecting shows only while an attempt runs. Boite checks less often
  the longer a machine stays offline. Returning to the app or opening one of
  the machine's conversations prompts a fresh check.
- A machine's failed update or version check shows once, under its own row.

## Remove a machine or a device

| Action | Where | Effect |
| --- | --- | --- |
| Remove from the group | A machine's or a device's row | Every machine refuses it, as each one hears of it. Phones added on a removed machine stay in the group. |
| Leave the group | This machine, once another machine is in the group | This machine forgets the group; phones added on it leave too. A machine alone in its group has nothing to leave: it can still join another group. |
| Remove machine | A machine in the list | Forgets it on this device only, with the copies of its recent conversations. Agents and files stay. |

A machine that is off learns a removal when it comes back, and until then it
still trusts the removed machine. Remove a machine you think is compromised
while the others are on, or have every machine leave and start a new group.

## Limits

- A machine belongs to one group at most, of up to 32 machines and 200
  devices. Over its life, removed ones included, a group takes at most 64
  machines and 400 devices; past that, start a new group.
- Clocks of two machines may differ by one minute at most.
- Every machine needs a current Boite. An older one cannot add devices.
- A group gives keys, not reach: a machine that is asleep stays listed and
  unreachable.
- A page served from outside the group needs its origin in Settings, System,
  Allowed browser origins on each machine.

## Going further

- [Phone](phone.md): add a phone to the group.
- [Server](server.md): a machine without the desktop app.
- [Updates](updates.md): update every machine from one window.
- [Contacts](contacts.md): work with another person's Boite.
- [Coordination](coordination.md): agents talking across machines.
- See the technical reference on [machines](internals/machines.md), [groups](internals/groups.md).
